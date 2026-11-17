//! The test suite's replay (`examples/support/replay.rs`), held to a
//! recording made of core's scripted server: cut into PDUs, held only
//! where a picture is whole, and played over loopback to remo's own client
//! (`docs/design/2026-11-17-the-test-suite.md`, 3).

#[path = "../examples/support/replay.rs"]
mod replay;

use remo_core::client::RdpEvent;
use remo_core::session_capture::{self, Record};
use remo_core::testing::{self, Script};
use remo_core::{RdpSession, CONNECT_TIMEOUT};
use remo_live::{dial, LiveConfig};
use replay::{Hold, HoldKind, HoldRule, Said, Serve};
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
    pdus.push((30, testing::gfx_reset_graphics(1280, 800)));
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

/// `pdus` as a recording: each PDU read as its first four bytes and then
/// its rest, as core's own reads go, after a Connection Confirm that
/// selects CredSSP and `credssp` bytes of it inside TLS.
fn recording(pdus: &[(u32, Vec<u8>)], credssp: &[u8]) -> Vec<u8> {
    let mut file = Vec::new();
    session_capture::begin(&mut file);
    let mut add = |record| session_capture::append(&mut file, record);
    add(Record::Meta(
        "server=scripted\nwidth=1280\nheight=800\naudio=1\n",
    ));
    add(Record::Connection);
    let confirm = testing::connection_confirm(Some(2));
    add(Record::Recv {
        millis: 1,
        bytes: &confirm[..4],
    });
    add(Record::Recv {
        millis: 1,
        bytes: &confirm[4..],
    });
    add(Record::Tls { millis: 5 });
    if !credssp.is_empty() {
        add(Record::Recv {
            millis: 6,
            bytes: credssp,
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
    file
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
    assert_eq!(at(1000), (false, true), "not with a frame open");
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
    )
    .unwrap();
    assert_eq!(plays.len(), 1);
    assert_eq!((plays[0].credssp, plays[0].holds.len()), (304, 5));
    assert_eq!(plays[0].stopped, None);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (said_tx, mut said) = mpsc::unbounded_channel();
    let (go, go_rx) = mpsc::unbounded_channel();
    let how = Serve {
        speed: None,
        hold: true,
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
