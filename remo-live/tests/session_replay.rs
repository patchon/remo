//! The test suite's replay (`examples/support/replay.rs`), held to a
//! recording made of core's scripted server: cut into PDUs, held only
//! where a picture is whole, and played over loopback to remo's own client
//! (`docs/design/2026-11-17-the-test-suite.md`, 3).

#[path = "../examples/support/replay.rs"]
mod replay;

use remo_core::client::RdpEvent;
use remo_core::protocol::rdpgfx::MonitorArea;
use remo_core::session_capture::{self, Record};
use remo_core::testing::{self, Script};
use remo_core::{RdpSession, CONNECT_TIMEOUT};
use remo_live::{dial, LiveConfig};
use replay::clock::{count_of, Line, Strip};
use replay::{Coverage, Hold, HoldKind, HoldRule, Said, Serve, Suite};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

/// RDPGFX PDUs (MS-RDPEGFX 2.2.1.5), each a command and its body, in one
/// uncompressed ZGFX segment, as one DVC Data PDU on the graphics channel.
fn gfx(pdus: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut zgfx = vec![0xE0, 0x04];
    for (cmd_id, body) in pdus {
        zgfx.extend_from_slice(&cmd_id.to_le_bytes());
        zgfx.extend_from_slice(&[0, 0]);
        zgfx.extend_from_slice(&u32::try_from(8 + body.len()).unwrap().to_le_bytes());
        zgfx.extend_from_slice(body);
    }
    testing::gfx_zgfx_payload(&zgfx)
}

/// START_FRAME (2.2.2.11): a timestamp and the frame's id.
fn start_frame(id: u32) -> (u16, Vec<u8>) {
    (0x000B, [0u32.to_le_bytes(), id.to_le_bytes()].concat())
}

/// END_FRAME (2.2.2.12).
fn end_frame(id: u32) -> (u16, Vec<u8>) {
    (0x000C, id.to_le_bytes().to_vec())
}

/// SOLIDFILL (2.2.2.4) of a corner of the key frame's surface: something
/// core paints itself.
fn fill(shade: u8) -> (u16, Vec<u8>) {
    let mut body = 1u16.to_le_bytes().to_vec();
    body.extend_from_slice(&[shade, shade, shade, 0xFF]);
    body.extend_from_slice(&1u16.to_le_bytes());
    for edge in [0u16, 0, 8, 8] {
        body.extend_from_slice(&edge.to_le_bytes());
    }
    (0x0004, body)
}

/// The stage's clock as the tests draw it: 8 bits in cells of 4 pixels, at
/// (4, 8) of the key frame's 64 x 64 surface, and so on the desktop from
/// where that surface is mapped.
const STRIP_ON_SURFACE: Strip = Strip {
    x: 4,
    y: 8,
    cell: 4,
    bits: 8,
};
const STRIP: Strip = Strip {
    x: STRIP_ON_SURFACE.x + testing::H264_FRAME_ORIGIN.0 as usize,
    y: STRIP_ON_SURFACE.y + testing::H264_FRAME_ORIGIN.1 as usize,
    ..STRIP_ON_SURFACE
};

/// Whether each cell of a strip showing `count` is white, left to right.
fn strip_cells(strip: &Strip, count: u32) -> Vec<bool> {
    let bits: Vec<bool> = (0..strip.bits)
        .rev()
        .map(|bit| count >> bit & 1 == 1)
        .collect();
    let odd = bits.iter().filter(|&&b| b).count() % 2 == 1;
    [vec![true, false], bits, vec![odd, false, true]].concat()
}

/// Two SOLIDFILLs (2.2.2.4) that draw `strip` showing `count` on the key
/// frame's surface: its white cells and its black ones.
fn strip_fills(strip: &Strip, count: u32) -> Vec<(u16, Vec<u8>)> {
    let cells = strip_cells(strip, count);
    [true, false]
        .into_iter()
        .map(|white| {
            let rects: Vec<usize> = (0..cells.len()).filter(|&i| cells[i] == white).collect();
            let shade = if white { 0xFF } else { 0x00 };
            let mut body = 1u16.to_le_bytes().to_vec();
            body.extend_from_slice(&[shade, shade, shade, 0xFF]);
            body.extend_from_slice(&u16::try_from(rects.len()).unwrap().to_le_bytes());
            for i in rects {
                let left = strip.x + i * strip.cell;
                for edge in [left, strip.y, left + strip.cell, strip.y + strip.cell] {
                    body.extend_from_slice(&u16::try_from(edge).unwrap().to_le_bytes());
                }
            }
            (0x0004, body)
        })
        .collect()
}

/// A scene whose frames move the stage's clock: the login and the graphics
/// channel, then a frame every 50 ms that draws the next of `counts`, the
/// first of them split over two PDUs.
fn clocked_scene(counts: &[u32]) -> Vec<(u32, Vec<u8>)> {
    let mut pdus = scene();
    pdus.truncate(pdus.iter().position(|(t, _)| *t == 1000).unwrap());
    let mut at = 1000;
    for (i, &count) in counts.iter().enumerate() {
        let id = 100 + u32::try_from(i).unwrap();
        let mut frame = vec![start_frame(id)];
        frame.extend(strip_fills(&STRIP_ON_SURFACE, count));
        if i == 0 {
            pdus.push((at, gfx(&frame)));
            pdus.push((at + 20, gfx(&[end_frame(id)])));
        } else {
            frame.push(end_frame(id));
            pdus.push((at, gfx(&frame)));
        }
        at += 50;
    }
    pdus
}

#[test]
fn a_strip_is_read_as_its_count_or_as_nothing() {
    let luma =
        |cells: &[bool]| -> Vec<u8> { cells.iter().map(|&w| if w { 235 } else { 16 }).collect() };
    for count in [0u32, 1, 2, 0x5A, 0xFF] {
        assert_eq!(count_of(&luma(&strip_cells(&STRIP, count))), Some(count));
    }
    // Sixteen bits, as the stage draws them.
    let wide = Strip { bits: 16, ..STRIP };
    assert_eq!(count_of(&luma(&strip_cells(&wide, 0xBEEF))), Some(0xBEEF));
    // Anything that is not the strip is no count: an end that is not its
    // own, a parity that does not hold, a cell neither white nor black,
    // and a row too short to be one.
    let good = luma(&strip_cells(&STRIP, 0x5A));
    for (cell, value) in [(0, 16), (1, 235), (12, 235), (11, 16), (5, 128), (10, 235)] {
        let mut bad = good.clone();
        bad[cell] = if bad[cell] == value {
            255 - value
        } else {
            value
        };
        assert_eq!(count_of(&bad), None, "cell {cell} as {value}");
    }
    assert_eq!(count_of(&good[..5]), None);
    assert_eq!(count_of(&[]), None);

    assert_eq!(Strip::parse("4, 8,4,8"), Ok(STRIP_ON_SURFACE));
    let strip = STRIP_ON_SURFACE;
    assert_eq!(
        (strip.cells(), strip.middle(0), strip.middle(12)),
        (13, (6, 10), (54, 10))
    );
    for bad in [
        "",
        "1,2,3",
        "1,2,3,4,5",
        "a,2,3,4",
        "1,2,0,8",
        "1,2,3,0",
        "1,2,3,33",
    ] {
        assert!(Strip::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_line_takes_from_each_bitmap_the_cells_it_paints() {
    use remo_core::bitmap::Bitmap;
    // A bitmap of one colour, 32 bits a pixel, blue first.
    let bitmap = |left: i32, top: i32, width: i32, height: i32, shade: u8| Bitmap {
        dest_left: left,
        dest_top: top,
        dest_right: left + width - 1,
        dest_bottom: top + height - 1,
        width,
        height,
        bits_per_pixel: 32,
        data: [shade, shade, shade, 0xFF].repeat(usize::try_from(width * height).unwrap()),
    };
    let strip = STRIP_ON_SURFACE;
    let mut line = Line::new(strip);
    assert_eq!(line.count(), None, "nothing painted");
    // The whole strip white, then each black cell of a count of 0x5A.
    line.paint(&bitmap(0, 0, 200, 40, 0xFF));
    assert_eq!(line.count(), None, "all white is no strip");
    let cells = strip_cells(&strip, 0x5A);
    for (i, _) in cells.iter().enumerate().filter(|(_, white)| !**white) {
        let left = i32::try_from(strip.x + i * strip.cell).unwrap();
        line.paint(&bitmap(left, 8, 4, 4, 0x00));
    }
    assert_eq!(line.count(), Some(0x5A));
    // A bitmap beside the strip, above it, or off the desktop's corner
    // changes nothing.
    line.paint(&bitmap(0, 0, 4, 40, 0x00));
    line.paint(&bitmap(0, 0, 200, 10, 0x00));
    line.paint(&bitmap(-8, -8, 4, 4, 0x00));
    assert_eq!(line.count(), Some(0x5A));
    // One over its first cell does.
    line.paint(&bitmap(4, 8, 4, 4, 0x00));
    assert_eq!(line.count(), None);
}

/// Core's own run of a recording reads the stage's clock after each PDU,
/// and a mark is where a count first showed.
#[test]
fn the_clocks_marks_are_the_pdus_that_first_showed_each_count() {
    let pdus = clocked_scene(&[1, 2, 2, 3, 0x5A]);
    let confirm =
        session_capture::plain_tls_confirm(&testing::connection_confirm(Some(2))).unwrap();
    let (steps, stopped) = replay::clocked_frames(&confirm, &pdus, &testing::options(), STRIP);
    assert_eq!(stopped, None);
    let first = pdus.iter().position(|(t, _)| *t == 1000).unwrap();
    assert!(steps[..first].iter().all(|step| step.clock.is_none()));
    // A frame's bitmaps reach a frontend with its END_FRAME (MS-RDPEGFX
    // 3.3.5.12, SC-25), so a count is there from the PDU that ends its
    // frame, not the one that brought its cells.
    assert_eq!(steps[first].clock, None, "with its frame still open");
    assert_eq!(steps[first + 1].clock, Some(1));
    assert_eq!(
        replay::clock_marks(&steps),
        [
            (first + 1, 1),
            (first + 2, 2),
            (first + 4, 3),
            (first + 5, 0x5A)
        ],
        "a count that stands is marked once"
    );
    // Without a clock asked for, none is read.
    let (steps, _) = replay::between_frames(&confirm, &pdus, &testing::options());
    assert!(replay::clock_marks(&steps).is_empty());
}

/// A replay says each PDU that moved the clock as it goes out, with the
/// moment, in order: what the page's showing of that count is timed from.
#[tokio::test]
async fn a_replay_times_each_pdu_that_moves_the_clock() {
    let pdus = clocked_scene(&[1, 2, 3]);
    let file = recording(&pdus, &[]);
    let session = session_capture::session(&file).unwrap();
    let plays = replay::prepare(
        &session.connections,
        &testing::options(),
        &HoldRule::default(),
        Some(STRIP),
    )
    .unwrap();
    let marks = plays[0].marks.clone();
    assert_eq!(marks.iter().map(|m| m.1).collect::<Vec<_>>(), [1, 2, 3]);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (said_tx, mut said) = mpsc::unbounded_channel();
    let (_go, go_rx) = mpsc::unbounded_channel();
    let how = Serve {
        speed: Some(1.0),
        hold: false,
        suite: Suite::default(),
    };
    let began = std::time::SystemTime::now();
    let server = tokio::spawn(replay::serve(
        listener,
        Arc::new(plays),
        how,
        said_tx,
        go_rx,
    ));
    let pin = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/server_cert.pem"
    );
    let config = LiveConfig::from_sources(|name| match name {
        "RDP_HOST" => Ok("127.0.0.1".to_owned()),
        "RDP_PORT" => Ok(port.to_string()),
        "RDP_USER" | "RDP_PASSWORD" => Ok("replayed".to_owned()),
        "RDP_SERVER_PIN" => Ok(pin.to_owned()),
        _ => Err(std::env::VarError::NotPresent),
    })
    .unwrap();
    let deadline = tokio::time::Instant::now() + CONNECT_TIMEOUT;
    let transport = dial(&config, None, deadline).await.unwrap();
    let options = testing::options();
    let mut client =
        RdpSession::login_with_deadline(transport, &options, tokio::time::sleep_until(deadline))
            .await
            .expect("the replayed login");
    let mut clocks = Vec::new();
    loop {
        tokio::select! {
            event = said.recv() => match event {
                Some(Said::Clock { play: 0, pdu, count, at }) => {
                    clocks.push((pdu, count, at));
                    if clocks.len() == marks.len() {
                        break;
                    }
                }
                Some(Said::Accepted { .. }) => {}
                other => panic!("the replay said {other:?} before its last count"),
            },
            // The client reads on, as a client does.
            event = client.recv_event() => { event.expect("the replayed session"); }
        }
    }
    assert_eq!(
        clocks.iter().map(|c| (c.0, c.1)).collect::<Vec<_>>(),
        marks,
        "each mark, as its PDU went out"
    );
    // In order, after the replay began, and at the recording's pace: the
    // counts are 50 ms apart there.
    assert!(clocks[0].2 >= began);
    assert!(clocks.windows(2).all(|pair| pair[1].2 >= pair[0].2));
    let apart = clocks[2].2.duration_since(clocks[1].2).unwrap();
    assert!(apart >= Duration::from_millis(40), "{apart:?}");
    drop(client);
    server.abort();
}

/// What the scripted server sends after TLS, a PDU each with its time: the
/// login, the graphics channel, a frame at rest, a frame split over two
/// PDUs with a pause in its middle, and two seconds of frames with no rest.
fn scene() -> Vec<(u32, Vec<u8>)> {
    let login = Script::default().complete();
    let mut pdus: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut rest = &login[19..];
    while let Some(len) = session_capture::pdu_len(rest).unwrap() {
        pdus.push((10, rest[..len].to_vec()));
        rest = &rest[len..];
    }
    assert!(rest.is_empty(), "the script is whole PDUs");
    pdus.push((20, testing::gfx_channel_open()));
    pdus.push((30, reset_on_the_key_frame()));
    pdus.push((40, testing::gfx_h264_key_frame()));
    // A frame whose two halves a pause parts: no hold in the pause.
    pdus.push((1000, gfx(&[start_frame(1), fill(1)])));
    pdus.push((1500, gfx(&[end_frame(1)])));
    // A frame that paints nothing, as a still desktop's heartbeat does not.
    pdus.push((1800, gfx(&[start_frame(2), end_frame(2)])));
    // Frames every 100 ms from 2100 to 4100, none at rest.
    for i in 0..=20 {
        let shade = u8::try_from(i).unwrap() + 2;
        let frame = [start_frame(10 + i), fill(shade), end_frame(10 + i)];
        pdus.push((2100 + i * 100, gfx(&frame)));
    }
    pdus
}

/// A RESET_GRAPHICS of a 1280 x 800 desktop whose one monitor is a pixel the
/// key frame paints, so that its picture is whole once the key frame has
/// come (`Coverage`).
fn reset_on_the_key_frame() -> Vec<u8> {
    let (x, y) = testing::H264_FRAME_ORIGIN;
    let on_the_key_frame = MonitorArea {
        left: i32::from(x) + 16,
        top: i32::from(y) + 16,
        width: 1,
        height: 1,
        primary: false,
    };
    testing::gfx_reset_graphics_with(1280, 800, &[on_the_key_frame])
}

/// `pdus` as a recording: each PDU read as its first four bytes and then
/// its rest, as core's own reads go, after a Connection Confirm that
/// selects CredSSP and `credssp` bytes of it inside TLS.
fn recording(pdus: &[(u32, Vec<u8>)], credssp: &[u8]) -> Vec<u8> {
    let mut file = Vec::new();
    session_capture::begin(&mut file);
    session_capture::append(
        &mut file,
        Record::Meta("server=scripted\nwidth=1280\nheight=800\naudio=1\n"),
    );
    connection(&mut file, 2, credssp, pdus);
    file
}

/// One connection added to a recording: a Connection Confirm that selects
/// `protocol`, and inside TLS `sign_in` and then `pdus`.
fn connection(file: &mut Vec<u8>, protocol: u32, sign_in: &[u8], pdus: &[(u32, Vec<u8>)]) {
    let mut add = |record| session_capture::append(file, record);
    add(Record::Connection);
    let confirm = testing::connection_confirm(Some(protocol));
    add(Record::Recv {
        millis: 1,
        bytes: &confirm[..4],
    });
    add(Record::Recv {
        millis: 1,
        bytes: &confirm[4..],
    });
    add(Record::Tls { millis: 5 });
    if !sign_in.is_empty() {
        add(Record::Recv {
            millis: 6,
            bytes: sign_in,
        });
    }
    for (millis, pdu) in pdus {
        let head = pdu.len().min(4);
        add(Record::Recv {
            millis: millis.saturating_sub(1),
            bytes: &pdu[..head],
        });
        add(Record::Recv {
            millis: *millis,
            bytes: &pdu[head..],
        });
    }
}

/// `script`'s bytes after its Connection Confirm, cut into PDUs, each at
/// `millis`.
fn timed(script: &[u8], millis: u32) -> Vec<(u32, Vec<u8>)> {
    let mut pdus = Vec::new();
    let mut rest = script;
    while let Some(len) = session_capture::pdu_len(rest).unwrap() {
        pdus.push((millis, rest[..len].to_vec()));
        rest = &rest[len..];
    }
    assert!(rest.is_empty(), "the script is whole PDUs");
    pdus
}

/// A recording of a redirect is the connections it was
/// (gnome-remote-desktop: its daemon's, then the desktop's): the second
/// was logged in to with what the first's redirect handed over, signed in
/// over RDSTLS (MS-RDPBCGR 5.4.5.3), and its Server Core Data says back the
/// protocols that login asked for (2.2.1.4.2), which core holds a server to
/// (3.2.5.3.4). So core's own run of the second connection follows the
/// first's redirect, its RDSTLS PDUs are left out as CredSSP's are, and
/// only the last connection, where the desktop is, is held.
#[test]
fn a_recording_of_a_redirect_is_run_as_the_logins_it_was_and_held_in_its_last_connection() {
    use remo_core::protocol::x224::{PROTOCOL_HYBRID, PROTOCOL_RDSTLS, PROTOCOL_SSL};
    let mut file = Vec::new();
    session_capture::begin(&mut file);
    session_capture::append(
        &mut file,
        Record::Meta("server=scripted\nwidth=1280\nheight=800\naudio=1\n"),
    );
    // The daemon's connection: a login, a picture, and the redirect.
    let mut first = timed(&Script::default().complete()[19..], 10);
    first.push((20, testing::gfx_channel_open()));
    first.push((30, reset_on_the_key_frame()));
    first.push((40, testing::gfx_h264_key_frame()));
    first.push((
        900,
        testing::redirection_with_guid(7, b"token", "one-time", "secret", &[0x11; 16]),
    ));
    connection(&mut file, PROTOCOL_HYBRID, &credssp(), &first);
    // The desktop's: RDSTLS selected, its two PDUs, and a Server Core Data
    // that says back what a login following the redirect asks for.
    let asked = PROTOCOL_SSL | PROTOCOL_HYBRID | PROTOCOL_RDSTLS;
    let script = Script {
        protocol: Some(PROTOCOL_RDSTLS),
        echoed_protocols: Some(asked),
        ..Script::default()
    }
    .complete();
    let sign_in = &script[19..19 + 18];
    assert_eq!(session_capture::rdstls_len(sign_in), 18);
    let mut second = timed(&script[19 + 18..], 10);
    second.push((20, testing::gfx_channel_open()));
    second.push((30, reset_on_the_key_frame()));
    second.push((40, testing::gfx_h264_key_frame()));
    second.push((2000, gfx(&[start_frame(2), fill(3), end_frame(2)])));
    connection(&mut file, PROTOCOL_RDSTLS, sign_in, &second);

    let session = session_capture::session(&file).unwrap();
    let plays = replay::prepare(
        &session.connections,
        &testing::options(),
        &HoldRule::default(),
        None,
    )
    .unwrap();
    assert_eq!(plays.len(), 2);
    assert_eq!((plays[0].credssp, plays[1].credssp), (304, 18));
    assert_eq!(
        (&plays[0].stopped, &plays[1].stopped),
        (&None, &None),
        "core's own run reads both connections to their ends"
    );
    assert!(
        plays[0].holds.is_empty(),
        "a client leaves the first connection at its redirect: nothing is held there"
    );
    assert_eq!(
        plays[1].holds.iter().map(|h| h.kind).collect::<Vec<_>>(),
        [HoldKind::Rest, HoldKind::End]
    );
    // Each connection's graphics are read with the login it was made with.
    for play in &plays {
        let login = play.login(&testing::options());
        let capture = replay::graphics_of(&play.confirm, &play.pdus, &login);
        let messages = remo_core::gfx_capture::messages(&capture).unwrap();
        assert!(
            !messages.is_empty(),
            "the connection's graphics are in its capture"
        );
    }
    // Run without the redirect, the second connection's login is refused
    // at its Server Core Data, as a server that says back other protocols
    // than were asked for is.
    let (_, stopped) =
        replay::between_frames(&plays[1].confirm, &plays[1].pdus, &testing::options());
    assert!(
        stopped
            .as_deref()
            .is_some_and(|why| why.contains("requested protocols")),
        "{stopped:?}"
    );
}

/// A TSRequest's shape: a DER SEQUENCE of 300 bytes.
fn credssp() -> Vec<u8> {
    let mut der = vec![0x30, 0x82, 0x01, 0x2C];
    der.extend_from_slice(&[0xA5; 300]);
    der
}

#[test]
fn a_recording_is_cut_into_its_pdus_each_timed_by_the_read_that_ended_it() {
    let pdus = scene();
    let file = recording(&pdus, &credssp());
    let session = session_capture::session(&file).unwrap();
    assert_eq!(session.meta("audio"), Some("1"));
    let (skipped, cut) = replay::pdus_of(&session.connections[0]).unwrap();
    assert_eq!(skipped, 304, "the CredSSP message is left out");
    assert_eq!(cut, pdus);

    // A recording that ends in the middle of a PDU plays what is whole.
    let mut short = pdus.clone();
    let last = short.last_mut().unwrap();
    last.1.truncate(last.1.len() - 3);
    let file = recording(&short, &[]);
    let session = session_capture::session(&file).unwrap();
    let (skipped, cut) = replay::pdus_of(&session.connections[0]).unwrap();
    assert_eq!((skipped, cut.len()), (0, pdus.len() - 1));
}

#[test]
fn a_session_is_held_only_where_no_frame_is_open() {
    let pdus = scene();
    let confirm =
        session_capture::plain_tls_confirm(&testing::connection_confirm(Some(2))).unwrap();
    let (steps, stopped) = replay::between_frames(&confirm, &pdus, &testing::options());
    assert_eq!(stopped, None);
    assert_eq!(steps.len(), pdus.len());
    let at = |millis: u32| {
        let i = pdus.iter().rposition(|(t, _)| *t == millis).unwrap();
        (steps[i].between, steps[i].painted)
    };
    let login = pdus.iter().filter(|(t, _)| *t == 10).count();
    assert!(
        steps[..login - 1].iter().all(|step| !step.between),
        "nowhere while the login runs"
    );
    assert_eq!(at(10), (true, false), "once the session is ready");
    assert_eq!(at(40), (true, true), "after a whole frame, which painted");
    assert_eq!(
        at(1000),
        (false, false),
        "not with a frame open, whose paint waits for its end"
    );
    assert_eq!(
        at(1500),
        (true, true),
        "after its end, where core counts its picture"
    );
    assert_eq!(at(1800), (true, false), "a frame of nothing paints nothing");

    // A recording core cannot follow is said, and held nowhere after.
    let mut broken = pdus.clone();
    let cut = login + 1;
    broken[cut].1 = vec![0x03, 0x00, 0x00, 0x05, 0xFF];
    let (steps, stopped) = replay::between_frames(&confirm, &broken, &testing::options());
    assert_eq!(steps.len(), cut);
    assert!(stopped
        .unwrap()
        .starts_with(&format!("the session ended at PDU {cut}: ")));
}

/// A recording's graphics channel as a capture (`make suite_decoders`):
/// every message of the channel in the order it came, each as core's
/// handler is handed it, and nothing of any other channel.
#[test]
fn a_recordings_graphics_channel_is_written_as_a_capture_of_its_messages() {
    let pdus = scene();
    let confirm =
        session_capture::plain_tls_confirm(&testing::connection_confirm(Some(2))).unwrap();
    let capture = replay::graphics_of(&confirm, &pdus, &testing::options());
    let messages = remo_core::gfx_capture::messages(&capture).unwrap();
    // The scene's graphics: what core's own run of it painted or framed.
    let (steps, _) = replay::between_frames(&confirm, &pdus, &testing::options());
    assert!(steps.iter().any(|step| step.painted));
    assert!(
        !messages.is_empty(),
        "the scene's graphics messages are in the capture"
    );
    // Each is a ZGFX-wrapped message a fresh handler reads, in order.
    let mut gfx = remo_core::protocol::rdpgfx::RdpgfxHandler::new();
    for message in &messages {
        gfx.process(message).unwrap();
    }
    // The same recording gives the same capture.
    assert_eq!(
        capture,
        replay::graphics_of(&confirm, &pdus, &testing::options())
    );
}

#[test]
fn the_holds_are_the_picture_at_rest_one_a_second_while_it_moves_and_the_end() {
    let pdus = scene();
    let confirm =
        session_capture::plain_tls_confirm(&testing::connection_confirm(Some(2))).unwrap();
    let (steps, _) = replay::between_frames(&confirm, &pdus, &testing::options());
    let holds = replay::choose_holds(&pdus, &steps, &HoldRule::default());
    let said: Vec<(u32, &str)> = holds.iter().map(|h| (h.millis, h.kind.name())).collect();
    assert_eq!(
        said,
        [
            // The key frame, then 960 ms of nothing.
            (40, "rest"),
            // Not 1000: the frame is open through its pause. Its end, then
            // 300 ms of nothing.
            (1500, "rest"),
            // Not 1800: that frame painted nothing new.
            // No rest from 2100 on: one a second of recorded time.
            (2500, "moving"),
            (3500, "moving"),
            (4100, "end"),
        ]
    );
    assert_eq!(holds.last().unwrap().pdus, pdus.len());
    assert!(
        holds.iter().all(|hold| hold.h264),
        "the key frame is H.264, and every hold comes after it"
    );

    // With nothing held between, the end alone; of nothing, the end at 0.
    let none = replay::choose_holds(&pdus, &[], &HoldRule::default());
    assert_eq!(
        none,
        [Hold {
            pdus: pdus.len(),
            millis: 4100,
            kind: HoldKind::End,
            h264: false
        }]
    );
    assert_eq!(
        replay::choose_holds(&[], &[], &HoldRule::default())[0].pdus,
        0
    );
}

#[test]
fn a_desktop_is_whole_once_every_pixel_its_monitors_show_was_painted_since_its_size_changed() {
    // A session that has had no new size is not held back.
    let mut coverage = Coverage::default();
    assert!(coverage.whole());

    // A new size of no monitors is the whole desktop, painted in two parts.
    coverage.resize(100, 50, &[]);
    assert!(!coverage.whole(), "nothing is painted on a new desktop");
    coverage.paint(0, 0, 100, 30);
    assert!(!coverage.whole());
    // Overlapping, and past the desktop's edges: only what lies on it counts.
    coverage.paint(-10, 20, 200, 40);
    assert!(coverage.whole());

    // A size again starts over, and a monitor bounds what has to be painted:
    // the gap between two monitors is shown nowhere and never painted.
    let monitor = |left, width| MonitorArea {
        left,
        top: 0,
        width,
        height: 10,
        primary: left == 0,
    };
    coverage.resize(100, 10, &[monitor(0, 40), monitor(60, 40)]);
    coverage.paint(0, 0, 40, 10);
    assert!(!coverage.whole());
    coverage.paint(60, 0, 39, 10);
    assert!(
        !coverage.whole(),
        "the last column of the second monitor is left"
    );
    coverage.paint(99, 9, 1, 1);
    coverage.paint(99, 0, 1, 9);
    assert!(coverage.whole());

    // A rectangle of nothing, or wholly off the desktop, paints nothing.
    coverage.resize(4, 4, &[]);
    for (left, top, width, height) in [(0, 0, 0, 4), (4, 0, 4, 4), (0, -4, 4, 4), (-1, -1, 1, 1)] {
        coverage.paint(left, top, width, height);
    }
    assert!(!coverage.whole());
    coverage.paint(0, 0, 4, 4);
    assert!(coverage.whole());
}

#[test]
fn no_hold_stands_on_a_new_desktop_before_every_pixel_of_it_was_painted() {
    // The key frame paints a 32 x 32 square of a 64 x 64 desktop; the fill
    // a frame later paints the rest of it but its corner, which the last
    // frame paints. Each is followed by a second of nothing.
    let mut pdus = scene();
    // The scene up to its graphics channel: its own reset and frames left out.
    pdus.truncate(pdus.len() - 26);
    let (x, y) = testing::H264_FRAME_ORIGIN;
    let desktop = MonitorArea {
        left: i32::from(x),
        top: i32::from(y),
        width: 64,
        height: 64,
        primary: false,
    };
    pdus.push((30, testing::gfx_reset_graphics_with(1280, 800, &[desktop])));
    pdus.push((40, testing::gfx_h264_key_frame()));
    let painted =
        |id, rects: &[[u16; 4]]| gfx(&[start_frame(id), (0x0004, fill_body(rects)), end_frame(id)]);
    // All of it but the 8 x 8 corner at its bottom right; then that corner.
    pdus.push((1000, painted(1, &[[0, 0, 64, 56], [0, 56, 56, 64]])));
    pdus.push((2000, painted(2, &[[56, 56, 64, 64]])));
    pdus.push((3000, painted(3, &[[0, 0, 8, 8]])));
    let confirm =
        session_capture::plain_tls_confirm(&testing::connection_confirm(Some(2))).unwrap();
    let (steps, stopped) = replay::between_frames(&confirm, &pdus, &testing::options());
    assert_eq!(stopped, None);
    let holds = replay::choose_holds(&pdus, &steps, &HoldRule::default());
    let said: Vec<(u32, &str)> = holds.iter().map(|h| (h.millis, h.kind.name())).collect();
    assert_eq!(said, [(2000, "rest"), (3000, "end")]);
}

/// A SOLIDFILL (2.2.2.4) body of the key frame's surface in one shade, of
/// each of `rects` (left, top, right, bottom, the last two exclusive).
fn fill_body(rects: &[[u16; 4]]) -> Vec<u8> {
    let mut body = 1u16.to_le_bytes().to_vec();
    body.extend_from_slice(&[7, 7, 7, 0xFF]);
    body.extend_from_slice(&u16::try_from(rects.len()).unwrap().to_le_bytes());
    for rect in rects {
        for edge in rect {
            body.extend_from_slice(&edge.to_le_bytes());
        }
    }
    body
}

/// The whole of it over loopback: remo's own client logs in to the replay
/// with the fixture pinned, is shown the recorded frames, and has seen
/// exactly what was sent before each hold.
#[tokio::test]
async fn a_recording_replays_to_remos_own_client_and_stops_at_its_holds() {
    let pdus = scene();
    let file = recording(&pdus, &credssp());
    let session = session_capture::session(&file).unwrap();
    let plays = replay::prepare(
        &session.connections,
        &testing::options(),
        &HoldRule::default(),
        None,
    )
    .unwrap();
    assert_eq!(plays.len(), 1);
    assert_eq!((plays[0].credssp, plays[0].holds.len()), (304, 5));
    assert!(plays[0].marks.is_empty(), "no clock is read unless asked");
    assert_eq!(plays[0].stopped, None);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (said_tx, mut said) = mpsc::unbounded_channel();
    let (go, go_rx) = mpsc::unbounded_channel();
    let how = Serve {
        speed: None,
        hold: true,
        suite: Suite::default(),
    };
    let server = tokio::spawn(replay::serve(
        listener,
        Arc::new(plays),
        how,
        said_tx,
        go_rx,
    ));

    let pin = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/server_cert.pem"
    );
    let config = LiveConfig::from_sources(|name| match name {
        "RDP_HOST" => Ok("127.0.0.1".to_owned()),
        "RDP_PORT" => Ok(port.to_string()),
        "RDP_USER" | "RDP_PASSWORD" => Ok("replayed".to_owned()),
        "RDP_SERVER_PIN" => Ok(pin.to_owned()),
        _ => Err(std::env::VarError::NotPresent),
    })
    .unwrap();
    let deadline = tokio::time::Instant::now() + CONNECT_TIMEOUT;
    let transport = dial(&config, None, deadline).await.unwrap();
    // The login completes on the bytes before the first hold.
    let options = testing::options();
    let mut client =
        RdpSession::login_with_deadline(transport, &options, tokio::time::sleep_until(deadline))
            .await
            .expect("the replayed login");
    assert!(matches!(
        said.recv().await,
        Some(Said::Accepted { play: 0, .. })
    ));

    let mut pictures = 0;
    let mut held = Vec::new();
    while let Some(event) = said.recv().await {
        let Said::Hold { index, hold, .. } = event else {
            panic!("the replay said {event:?} before its last hold");
        };
        // At a hold nothing more comes: what the client has not read by
        // now it reads within the wait, and then the stream is silent.
        while let Ok(event) =
            tokio::time::timeout(Duration::from_millis(150), client.recv_event()).await
        {
            if matches!(event.expect("the replayed session"), RdpEvent::H264Nal(_)) {
                pictures += 1;
            }
        }
        held.push((index, hold.kind, pictures));
        go.send(()).unwrap();
        if hold.kind == HoldKind::End {
            break;
        }
    }
    assert_eq!(
        held,
        [
            (0, HoldKind::Rest, 1),
            (1, HoldKind::Rest, 1),
            (2, HoldKind::Moving, 1),
            (3, HoldKind::Moving, 1),
            (4, HoldKind::End, 1),
        ],
        "each hold in turn, the key frame's picture seen by the first"
    );
    // Every PDU has gone out by the last hold, and the replay says so
    // before the client leaves.
    assert_eq!(
        said.recv().await,
        Some(Said::Played {
            play: 0,
            sent: pdus.len()
        })
    );
    drop(client);
    assert_eq!(
        said.recv().await,
        Some(Said::Ended {
            play: 0,
            sent: pdus.len(),
            why: None
        })
    );
    server.abort();
}

/// `--suite`'s spellings.
#[test]
fn the_replays_suite_is_spelled_as_session_replay_takes_it() {
    assert_eq!(Suite::parse("client"), Some(Suite::Clients));
    assert_eq!(Suite::parse("aes-256-gcm"), Some(Suite::Aes256Gcm13));
    assert_eq!(Suite::parse("aes-256-gcm-tls12"), Some(Suite::Aes256Gcm12));
    assert_eq!(Suite::parse("chacha20"), None);
}

/// A replay that takes AES-256-GCM alone, as a Windows server does, under
/// TLS 1.3 and under TLS 1.2: its server has no other suite, so a client
/// that logs in and is sent every PDU was sent them under that one.
#[tokio::test]
async fn a_replay_taking_aes_gcm_alone_plays_to_remos_own_client() {
    for suite in [Suite::Aes256Gcm13, Suite::Aes256Gcm12] {
        let pdus = scene();
        let file = recording(&pdus, &credssp());
        let session = session_capture::session(&file).unwrap();
        let plays = replay::prepare(
            &session.connections,
            &testing::options(),
            &HoldRule::default(),
            None,
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (said_tx, mut said) = mpsc::unbounded_channel();
        let (_go, go_rx) = mpsc::unbounded_channel();
        let how = Serve {
            speed: None,
            hold: false,
            suite,
        };
        let server = tokio::spawn(replay::serve(
            listener,
            Arc::new(plays),
            how,
            said_tx,
            go_rx,
        ));
        let pin = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/server_cert.pem"
        );
        let config = LiveConfig::from_sources(|name| match name {
            "RDP_HOST" => Ok("127.0.0.1".to_owned()),
            "RDP_PORT" => Ok(port.to_string()),
            "RDP_USER" | "RDP_PASSWORD" => Ok("replayed".to_owned()),
            "RDP_SERVER_PIN" => Ok(pin.to_owned()),
            _ => Err(std::env::VarError::NotPresent),
        })
        .unwrap();
        let deadline = tokio::time::Instant::now() + CONNECT_TIMEOUT;
        let transport = dial(&config, None, deadline).await.unwrap();
        let client = RdpSession::login_with_deadline(
            transport,
            &testing::options(),
            tokio::time::sleep_until(deadline),
        )
        .await
        .unwrap_or_else(|e| panic!("{suite:?}: the replayed login: {e}"));
        loop {
            match said.recv().await {
                Some(Said::Played { play: 0, sent }) => {
                    assert_eq!(sent, pdus.len(), "{suite:?}");
                    break;
                }
                Some(Said::Ended { why, .. }) => panic!("{suite:?}: ended early: {why:?}"),
                Some(_) => {}
                None => panic!("{suite:?}: the replay went quiet"),
            }
        }
        drop(client);
        server.abort();
    }
}
