//! The test suite's replay: a session recording played back to whoever
//! connects, byte for byte (`docs/design/2026-11-17-the-test-suite.md`, 3).
//!
//! Shared by the `session_replay` example, which is the program, and
//! `tests/session_replay.rs`, which holds it to a recording made of core's
//! scripted server.
//!
//! What it knows of RDP is little, and on purpose: the Connection Confirm
//! it answers with ([`session_capture::plain_tls_confirm`]), the CredSSP it
//! leaves out ([`session_capture::sign_in_len`]: CredSSP's, or RDSTLS's on
//! a redirected login), and where one PDU ends
//! and the next begins ([`session_capture::pdu_len`]). Everything else it
//! sends as it was recorded and nothing the client says is read for what it
//! means. Where it may *stop* is another matter: a picture is whole only
//! between two graphics frames, so before it serves a recording it runs it
//! through core's own session, a PDU at a time, and notes after which PDUs
//! no frame is open ([`between_frames`]). That session decides where a hold
//! may be, never what a picture should be.

#[path = "clock.rs"]
pub mod clock;

use remo_core::client::{LoginOptions, RdpEvent, RdpSession};
use remo_core::gfx_capture;
use remo_core::protocol::rdpgfx::MonitorArea;
use remo_core::protocol::redirection::ServerRedirection;
use remo_core::session_capture::{self, Connection};
use remo_core::testing::{poll_once, Inbox, Scripted};
use std::cell::RefCell;
use std::net::SocketAddr;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::rustls;
use tokio_rustls::TlsAcceptor;

/// The certificate a replay presents, and its key: the harness's own
/// self-signed fixture, which a client is given as a pin
/// (`tests/fixtures/server_cert.pem` is the same certificate).
const CERT_DER: &[u8] = include_bytes!("../../tests/fixtures/server_cert.der");
const KEY_PKCS8_DER: &[u8] = include_bytes!("../../tests/fixtures/server_key_pkcs8.der");

/// How long a client is given to send its Connection Request and to finish
/// the TLS handshake.
const OPENING: Duration = Duration::from_secs(10);

/// Why a replay stops where it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldKind {
    /// The server went quiet after this: the picture at rest.
    Rest,
    /// A frame boundary while the scene moves, one a while.
    Moving,
    /// The recording's end.
    End,
}

impl HoldKind {
    /// The word the program says it by.
    pub fn name(self) -> &'static str {
        match self {
            HoldKind::Rest => "rest",
            HoldKind::Moving => "moving",
            HoldKind::End => "end",
        }
    }
}

/// A place a replay stops and waits: after `pdus` PDUs have been sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hold {
    /// How many of the connection's PDUs are sent before it.
    pub pdus: usize,
    /// The recorded time of the last of them.
    pub millis: u32,
    /// Why here.
    pub kind: HoldKind,
    /// Whether an H.264 picture is among what was sent before it: from
    /// then on two correct clients agree only to within a bound.
    pub h264: bool,
}

/// Which of the places a session may be held at are taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldRule {
    /// The silence after a PDU that makes it the picture at rest.
    pub rest_ms: u32,
    /// How much recorded time passes between two holds while the server
    /// never rests.
    pub every_ms: u32,
}

impl Default for HoldRule {
    fn default() -> Self {
        HoldRule {
            rest_ms: 200,
            every_ms: 1000,
        }
    }
}

/// A PDU the server sent, with the time of the read that completed it.
pub type TimedPdu = (u32, Vec<u8>);

/// One connection of a recording, ready to be played.
pub struct Play {
    /// The Connection Confirm to answer with.
    pub confirm: Vec<u8>,
    /// The redirect the connection before ended with, which this one's
    /// client logged in with ([`Play::login`]); none for a recording's
    /// first connection.
    pub follows: Option<ServerRedirection>,
    /// How many bytes of sign-in the recording had after TLS, left out:
    /// CredSSP's, or on a redirected login RDSTLS's.
    pub credssp: usize,
    /// What the server sent after that, a PDU each with the time of the
    /// read that completed it.
    pub pdus: Vec<TimedPdu>,
    /// Where it stops.
    pub holds: Vec<Hold>,
    /// The PDUs after which the stage's clock first showed each of its
    /// counts ([`clock_marks`]); none where no clock is read.
    pub marks: Vec<(usize, u32)>,
    /// Why core's own run of the recording ended before the recording did,
    /// if it did: no hold is placed after that point but the end's.
    pub stopped: Option<String>,
}

impl Play {
    /// The login this connection's client made, for a session of
    /// `options`: those options, or after a redirect those options
    /// following it, as the recorded client's did. The server's own data
    /// says back what that login asked for (MS-RDPBCGR 2.2.1.4.2), so
    /// core's run of the connection has to ask the same.
    pub fn login(&self, options: &LoginOptions) -> LoginOptions {
        login_after(self.follows.as_ref(), options)
    }
}

/// `options`, following `redirect` where there is one.
fn login_after(redirect: Option<&ServerRedirection>, options: &LoginOptions) -> LoginOptions {
    redirect.map_or_else(|| options.clone(), |to| options.follow(to))
}

/// `connection`'s bytes after CredSSP cut into PDUs, and how many bytes of
/// CredSSP came before them. A PDU's time is that of the read that brought
/// its last byte. A last PDU the recording ends in the middle of is left
/// out.
///
/// # Errors
///
/// What [`session_capture::sign_in_len`] or [`session_capture::pdu_len`]
/// refuse.
pub fn pdus_of(connection: &Connection<'_>) -> Result<(usize, Vec<TimedPdu>), String> {
    let mut stream = Vec::new();
    // Where each read ends in the stream, and when it returned.
    let mut reads = Vec::with_capacity(connection.after_tls.len());
    for (millis, bytes) in &connection.after_tls {
        stream.extend_from_slice(bytes);
        reads.push((stream.len(), *millis));
    }
    let credssp = session_capture::sign_in_len(&stream)?;
    let mut pdus = Vec::new();
    let (mut at, mut read) = (credssp, 0usize);
    while let Some(len) = session_capture::pdu_len(&stream[at..])? {
        let end = at + len;
        if end > stream.len() {
            break;
        }
        while reads[read].0 < end {
            read += 1;
        }
        pdus.push((reads[read].1, stream[at..end].to_vec()));
        at = end;
    }
    Ok((credssp, pdus))
}

/// What core made of one PDU of a recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Step {
    /// The session is ready and no graphics frame is open after it: the
    /// picture is whole, and a replay may stop here.
    pub between: bool,
    /// It changed the picture: a bitmap, an H.264 picture, a new size.
    pub painted: bool,
    /// Every pixel of the desktop has been painted since its size last
    /// changed ([`Coverage`]): before that, what a client shows there is its
    /// own, and two correct clients differ.
    pub whole: bool,
    /// It brought an H.264 picture, which two correct clients draw alike
    /// only to within a bound.
    pub h264: bool,
    /// The count the stage's clock shows after it, where a clock is read
    /// ([`clocked_frames`]) and shows one: with every bitmap core handed
    /// on by then painted, as a frontend paints them, which in a frame is
    /// at its end (SC-25).
    pub clock: Option<u32>,
}

/// What of the desktop has been painted since its size last changed: a
/// hold stands only where all of it has (`Step::whole`). After an RDPGFX
/// ResetGraphics no surface exists, and what a client shows before the
/// server has painted every pixel of the new desktop is that client's own:
/// FreeRDP's new desktop is white and the page's canvas black (seen
/// 2026-11-18, a hold of every frame on Windows Server 2025, whose first
/// stood between the reset and the surface's creation). MS-RDPEGFX says
/// nothing of a desktop no surface covers. Only the monitors the reset
/// names are counted, since the gaps between them are shown nowhere; a
/// session that has had no new size, as one without the graphics channel
/// has, is whole.
#[derive(Debug, Default)]
pub struct Coverage {
    /// The desktop's width, the rows of what is still to be painted, a bit a
    /// pixel, and how many: `None` once every pixel has been.
    left: Option<(usize, Vec<u64>, u64)>,
}

impl Coverage {
    /// A desktop of `width` x `height` with `monitors` on it, none of it
    /// painted yet: all of it when no monitor is named.
    pub fn resize(&mut self, width: u16, height: u16, monitors: &[MonitorArea]) {
        let (w, h) = (usize::from(width), usize::from(height));
        let words = w.div_ceil(64);
        let mut rows = vec![0u64; words * h];
        let whole = [(0i64, 0i64, i64::from(width), i64::from(height))];
        let shown: Vec<(i64, i64, i64, i64)> = if monitors.is_empty() {
            whole.to_vec()
        } else {
            monitors
                .iter()
                .map(|m| {
                    (
                        i64::from(m.left),
                        i64::from(m.top),
                        i64::from(m.width),
                        i64::from(m.height),
                    )
                })
                .collect()
        };
        let mut count = 0;
        for (left, top, width, height) in shown {
            count += set_bits(&mut rows, w, h, (left, top, width, height));
        }
        self.left = (count > 0).then_some((w, rows, count));
    }

    /// `width` x `height` pixels at (`left`, `top`) painted.
    pub fn paint(&mut self, left: i64, top: i64, width: i64, height: i64) {
        let Some((w, rows, count)) = self.left.as_mut() else {
            return;
        };
        let h = rows.len() / w.div_ceil(64).max(1);
        *count -= clear_bits(rows, *w, h, (left, top, width, height));
        if *count == 0 {
            self.left = None;
        }
    }

    /// Whether every pixel to be painted has been.
    pub fn whole(&self) -> bool {
        self.left.is_none()
    }
}

/// The columns and rows of `rect` on a `w` x `h` desktop, as half-open
/// ranges, or `None` for none.
fn on_desktop(
    w: usize,
    h: usize,
    (left, top, width, height): (i64, i64, i64, i64),
) -> Option<(usize, usize, usize, usize)> {
    let clamp = |v: i64, max: usize| usize::try_from(v.max(0)).unwrap_or(0).min(max);
    let (x0, x1) = (clamp(left, w), clamp(left.saturating_add(width), w));
    let (y0, y1) = (clamp(top, h), clamp(top.saturating_add(height), h));
    (x0 < x1 && y0 < y1).then_some((x0, x1, y0, y1))
}

/// The mask of the bits `from..to` of the 64-bit word holding bit `at`.
fn word_mask(word: usize, from: usize, to: usize) -> u64 {
    let start = from.saturating_sub(word * 64).min(64);
    let end = to.saturating_sub(word * 64).min(64);
    let upto = |n: usize| if n >= 64 { u64::MAX } else { (1u64 << n) - 1 };
    upto(end) & !upto(start)
}

/// Sets the bits of `rect`, answering how many were not set.
fn set_bits(rows: &mut [u64], w: usize, h: usize, rect: (i64, i64, i64, i64)) -> u64 {
    change_bits(rows, w, h, rect, true)
}

/// Clears the bits of `rect`, answering how many were set.
fn clear_bits(rows: &mut [u64], w: usize, h: usize, rect: (i64, i64, i64, i64)) -> u64 {
    change_bits(rows, w, h, rect, false)
}

fn change_bits(rows: &mut [u64], w: usize, h: usize, rect: (i64, i64, i64, i64), set: bool) -> u64 {
    let Some((x0, x1, y0, y1)) = on_desktop(w, h, rect) else {
        return 0;
    };
    let words = w.div_ceil(64);
    let mut changed = 0;
    for y in y0..y1 {
        for word in x0 / 64..x1.div_ceil(64) {
            let mask = word_mask(word, x0, x1);
            let Some(bits) = rows.get_mut(y * words + word) else {
                continue;
            };
            let before = *bits;
            *bits = if set { before | mask } else { before & !mask };
            changed += u64::from((before ^ *bits).count_ones());
        }
    }
    changed
}

/// What of the desktop `event` paints, as (left, top, width, height).
fn painted_by(event: &RdpEvent) -> Vec<(i64, i64, i64, i64)> {
    match event {
        RdpEvent::Bitmap(bitmaps) => bitmaps
            .iter()
            .map(|b| {
                let (left, top) = (i64::from(b.dest_left), i64::from(b.dest_top));
                (
                    left,
                    top,
                    i64::from(b.dest_right) - left + 1,
                    i64::from(b.dest_bottom) - top + 1,
                )
            })
            .collect(),
        RdpEvent::H264Nal(pictures) => pictures
            .iter()
            .flat_map(|p| {
                let (left, top) = (i64::from(p.dest_left), i64::from(p.dest_top));
                let (width, height) = (i64::from(p.visible_width), i64::from(p.visible_height));
                match &p.regions {
                    None => vec![(left, top, width, height)],
                    Some(regions) => regions
                        .iter()
                        .map(|r| {
                            // Cut to the visible picture, then placed at its origin.
                            let (x0, y0) =
                                (i64::from(r.left).min(width), i64::from(r.top).min(height));
                            let (x1, y1) = (
                                i64::from(r.right).min(width),
                                i64::from(r.bottom).min(height),
                            );
                            (left + x0, top + y0, x1 - x0, y1 - y0)
                        })
                        .collect(),
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// For each of `pdus`, what core made of it ([`Step`]): `confirm` and then
/// the PDUs are fed, one at a time, to a session of core's own over the
/// scripted transport, logged in with `options`, which have to name the
/// static channels the recording's login named. Also why that session
/// ended early, if it did; the list then stops there.
#[allow(
    dead_code,
    reason = "one connection's steps, for the tests that include this file; the program reads \
              them through `prepare`"
)]
pub fn between_frames(
    confirm: &[u8],
    pdus: &[TimedPdu],
    options: &LoginOptions,
) -> (Vec<Step>, Option<String>) {
    let (steps, stopped, _) = walk(confirm, pdus, options, None, None);
    (steps, stopped)
}

/// [`between_frames`], with the stage's clock read after each PDU
/// ([`Step::clock`]): what core painted on `strip`'s cells so far, as a
/// count.
#[allow(
    dead_code,
    reason = "one connection's steps, for the tests that include this file; the program reads \
              them through `prepare`"
)]
pub fn clocked_frames(
    confirm: &[u8],
    pdus: &[TimedPdu],
    options: &LoginOptions,
    strip: clock::Strip,
) -> (Vec<Step>, Option<String>) {
    let (steps, stopped, _) = walk(confirm, pdus, options, None, Some(strip));
    (steps, stopped)
}

/// The PDUs after which the stage's clock first showed each of its counts:
/// (the PDU's index, the count), in order. A count that was there before
/// and comes again, as when the desktop covered the strip for a while, is
/// no new one.
pub fn clock_marks(steps: &[Step]) -> Vec<(usize, u32)> {
    let mut marks = Vec::new();
    let mut last = None;
    for (i, step) in steps.iter().enumerate() {
        if let Some(count) = step.clock {
            if last != Some(count) {
                marks.push((i, count));
                last = Some(count);
            }
        }
    }
    marks
}

/// The graphics channel of a connection as a capture
/// (`remo_core::gfx_capture`): every message of it in the order it came,
/// as `make live_capture` writes one, so that `make gfx_oracle` and `make
/// gfx_replay` hold core's decoders to FreeRDP's on a session recording
/// too, stream for stream. It holds what was on the remote screen, as the
/// recording does.
pub fn graphics_of(confirm: &[u8], pdus: &[TimedPdu], options: &LoginOptions) -> Vec<u8> {
    let capture = Rc::new(RefCell::new(Vec::new()));
    gfx_capture::begin(&mut capture.borrow_mut());
    let _ = walk(confirm, pdus, options, Some(&capture), None);
    capture.take()
}

/// [`between_frames`], with each graphics message added to `graphics` as
/// core comes to it.
fn walk(
    confirm: &[u8],
    pdus: &[TimedPdu],
    options: &LoginOptions,
    graphics: Option<&Rc<RefCell<Vec<u8>>>>,
    strip: Option<clock::Strip>,
) -> (Vec<Step>, Option<String>, Option<ServerRedirection>) {
    let mut line = strip.map(clock::Line::new);
    // The redirect the connection ends with, if it does: what the login of
    // the connection after it is made with.
    let mut redirect = None;
    let inbox: Inbox = Rc::new(RefCell::new(confirm.iter().copied().collect()));
    let transport = Scripted::over(Rc::clone(&inbox), Rc::default());
    let mut login = Some(Box::pin(RdpSession::login(transport, options)));
    let mut session = None;
    let mut coverage = Coverage::default();
    let mut between = Vec::with_capacity(pdus.len());
    for (i, (_, pdu)) in pdus.iter().enumerate() {
        inbox.borrow_mut().extend(pdu.iter().copied());
        if let Some(pending) = login.as_mut() {
            match poll_once(pending) {
                Poll::Pending => {
                    between.push(Step::default());
                    continue;
                }
                Poll::Ready(Ok(mut ready)) => {
                    if let Some(capture) = graphics.map(Rc::clone) {
                        ready.tap_graphics(Box::new(move |message| {
                            gfx_capture::append(&mut capture.borrow_mut(), message);
                        }));
                    }
                    session = Some(ready);
                    login = None;
                }
                Poll::Ready(Err(e)) => {
                    return (
                        between,
                        Some(format!("the login failed at PDU {i}: {e}")),
                        redirect,
                    );
                }
            }
        }
        let Some(session) = session.as_mut() else {
            between.push(Step::default());
            continue;
        };
        let (mut painted, mut h264) = (false, false);
        loop {
            let mut event = Box::pin(session.recv_event());
            match poll_once(&mut event) {
                Poll::Pending => break,
                Poll::Ready(Ok(RdpEvent::Redirect(to))) => {
                    // The session is over: nothing more of it is read.
                    redirect = Some(*to);
                    break;
                }
                Poll::Ready(Ok(event)) => {
                    if let (Some(line), RdpEvent::Bitmap(bitmaps)) = (line.as_mut(), &event) {
                        for bitmap in bitmaps {
                            line.paint(bitmap);
                        }
                    }
                    if let RdpEvent::Resize {
                        width,
                        height,
                        monitors,
                    } = &event
                    {
                        coverage.resize(*width, *height, monitors);
                    }
                    for (left, top, width, height) in painted_by(&event) {
                        coverage.paint(left, top, width, height);
                    }
                    h264 |= matches!(event, RdpEvent::H264Nal(_));
                    painted |= matches!(
                        event,
                        RdpEvent::Bitmap(_)
                            | RdpEvent::H264Nal(_)
                            | RdpEvent::Painted(_)
                            | RdpEvent::Resize { .. }
                    );
                }
                Poll::Ready(Err(e)) => {
                    return (
                        between,
                        Some(format!("the session ended at PDU {i}: {e}")),
                        redirect,
                    );
                }
            }
        }
        between.push(Step {
            between: !session.graphics_frame_open(),
            painted,
            whole: coverage.whole(),
            h264,
            // Read whether or not a frame is open: a frontend paints a
            // bitmap as it comes, so a count is there to see from the PDU
            // that brought its cells, not from its frame's end.
            clock: line.as_ref().and_then(clock::Line::count),
        });
    }
    (between, None, redirect)
}

/// The holds of a connection: of the PDUs after which the picture is whole
/// and has changed since the hold before (`steps`, as [`between_frames`]
/// gives them), each that is followed by `rule.rest_ms` of silence, one
/// every `rule.every_ms` of recorded time where there is no such silence,
/// and the end. A heartbeat on a still desktop is no new picture and no
/// hold.
pub fn choose_holds(pdus: &[TimedPdu], steps: &[Step], rule: &HoldRule) -> Vec<Hold> {
    let mut holds: Vec<Hold> = Vec::new();
    // The time the last hold stands at: none before the session is ready.
    let mut last = None;
    let (mut painted, mut h264) = (false, false);
    for (i, (millis, _)) in pdus.iter().enumerate() {
        let step = steps.get(i).copied().unwrap_or_default();
        painted |= step.painted;
        h264 |= step.h264;
        if !step.between {
            continue;
        }
        let since = *last.get_or_insert(*millis);
        if !painted || !step.whole {
            continue;
        }
        let silence = pdus
            .get(i + 1)
            .map_or(u32::MAX, |(next, _)| next.saturating_sub(*millis));
        let kind = if silence >= rule.rest_ms {
            HoldKind::Rest
        } else if millis.saturating_sub(since) >= rule.every_ms {
            HoldKind::Moving
        } else {
            continue;
        };
        holds.push(Hold {
            pdus: i + 1,
            millis: *millis,
            kind,
            h264,
        });
        last = Some(*millis);
        painted = false;
    }
    let end = Hold {
        pdus: pdus.len(),
        millis: pdus.last().map_or(0, |(millis, _)| *millis),
        kind: HoldKind::End,
        h264,
    };
    match holds.last_mut() {
        Some(last) if last.pdus == end.pdus => *last = end,
        _ => holds.push(end),
    }
    holds
}

/// A recording's connections, each ready to be played: its confirm turned
/// to plain TLS, its PDUs, and its holds by `rule`.
///
/// # Errors
///
/// A connection whose bytes before TLS are no Connection Confirm with a
/// negotiation response, or whose bytes after it cannot be cut into PDUs.
/// A connection that never began TLS has nothing to play and is left out.
pub fn prepare(
    connections: &[Connection<'_>],
    options: &LoginOptions,
    rule: &HoldRule,
    strip: Option<clock::Strip>,
) -> Result<Vec<Play>, String> {
    let mut plays: Vec<Play> = Vec::new();
    // The redirect the connection before ended with: a recording's next
    // connection was logged in to with it, and the server's own data says
    // back what that login asked for (MS-RDPBCGR 3.2.5.3.4), so core's run
    // of it has to ask the same.
    let mut redirect: Option<ServerRedirection> = None;
    for (i, connection) in connections.iter().enumerate() {
        if !connection.tls {
            continue;
        }
        let at = |e: String| format!("connection {i}: {e}");
        let confirm = session_capture::plain_tls_confirm(&connection.before_tls).map_err(at)?;
        let (credssp, pdus) = pdus_of(connection).map_err(at)?;
        let follows = redirect.take();
        let login = login_after(follows.as_ref(), options);
        let (steps, stopped, next) = walk(&confirm, &pdus, &login, None, strip);
        redirect = next;
        // A connection that ends with a redirect is left by its client
        // there: it is held nowhere, and so is every connection but the
        // last, where the desktop is.
        if let Some(before) = plays.last_mut() {
            before.holds.clear();
        }
        let holds = choose_holds(&pdus, &steps, rule);
        let marks = clock_marks(&steps);
        plays.push(Play {
            confirm,
            follows,
            credssp,
            pdus,
            holds,
            marks,
            stopped,
        });
    }
    Ok(plays)
}

/// How a replay is served.
#[derive(Debug, Clone, Copy)]
pub struct Serve {
    /// The recorded pace times this, or as fast as the client takes it for
    /// `None`.
    pub speed: Option<f64>,
    /// Whether it stops at its holds until told to go on. Without, it says
    /// nothing of them and plays through.
    pub hold: bool,
    /// The cipher suite its TLS takes.
    pub suite: Suite,
}

/// The cipher suite a replay's TLS takes: what decrypts the recording in
/// the client, which the recording itself does not say, since it holds the
/// session's bytes after TLS.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Suite {
    /// The first of the client's that the server has, as
    /// gnome-remote-desktop takes it: the browser's ChaCha20-Poly1305.
    #[default]
    Clients,
    /// TLS_AES_256_GCM_SHA384 under TLS 1.3 and nothing else, as Windows
    /// Server 2025 and Windows 11 take it whatever the client offers first.
    Aes256Gcm13,
    /// TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384 under TLS 1.2 and nothing
    /// else, as Windows 10, Server 2016 and 2019 take it.
    Aes256Gcm12,
}

impl Suite {
    /// The spelling `--suite` takes.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "client" => Some(Self::Clients),
            "aes-256-gcm" => Some(Self::Aes256Gcm13),
            "aes-256-gcm-tls12" => Some(Self::Aes256Gcm12),
            _ => None,
        }
    }
}

/// What a replay says as it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// A client connected and is being played connection `play`.
    Accepted {
        /// Which of the recording's connections it gets.
        play: usize,
        /// Who.
        peer: SocketAddr,
    },
    /// The replay stands at `hold`, the `index`th of the connection's, and
    /// waits to be told to go on.
    Hold {
        /// Which connection.
        play: usize,
        /// Which of its holds.
        index: usize,
        /// Where.
        hold: Hold,
    },
    /// A PDU that brought the stage's clock a new count has gone out.
    Clock {
        /// Which connection.
        play: usize,
        /// The PDU's index.
        pdu: usize,
        /// The count the clock shows from it on.
        count: u32,
        /// When its last byte was handed to the socket.
        at: SystemTime,
    },
    /// Every PDU of the connection has gone out, the last flushed: the
    /// picture it ends with stands until the client leaves (`Ended`).
    Played {
        /// Which connection.
        play: usize,
        /// How many PDUs it was sent.
        sent: usize,
    },
    /// The connection is over.
    Ended {
        /// Which connection.
        play: usize,
        /// How many of its PDUs were sent.
        sent: usize,
        /// Why, when it was not the client leaving after the last PDU.
        why: Option<String>,
    },
}

/// The fixture's certificate and key as a TLS acceptor: TLS 1.3 and 1.2 on
/// aws-lc-rs, as the harness's own tests accept, taking the client's first
/// suite or the one `suite` names alone.
fn acceptor(suite: Suite) -> TlsAcceptor {
    use rustls::crypto::aws_lc_rs::cipher_suite;
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let (provider, versions): (_, &[&'static rustls::SupportedProtocolVersion]) = match suite {
        Suite::Clients => (provider, rustls::DEFAULT_VERSIONS),
        Suite::Aes256Gcm13 => (
            rustls::crypto::CryptoProvider {
                cipher_suites: vec![cipher_suite::TLS13_AES_256_GCM_SHA384],
                ..provider
            },
            &[&rustls::version::TLS13],
        ),
        Suite::Aes256Gcm12 => (
            rustls::crypto::CryptoProvider {
                cipher_suites: vec![cipher_suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384],
                ..provider
            },
            &[&rustls::version::TLS12],
        ),
    };
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(versions)
        .expect("the provider's own protocol versions")
        .with_no_client_auth()
        .with_single_cert(
            vec![rustls::pki_types::CertificateDer::from(CERT_DER.to_vec())],
            rustls::pki_types::PrivateKeyDer::Pkcs8(KEY_PKCS8_DER.to_vec().into()),
        )
        .expect("the fixture certificate and its key");
    TlsAcceptor::from(Arc::new(config))
}

/// Play `plays` to each client `listener` accepts, one client at a time:
/// the first gets the first connection, the next the one after, and round
/// again, so a client that follows a recorded redirect meets the
/// connection the redirect led to. What happens is sent to `said`; each
/// message on `go` releases the hold the replay stands at.
///
/// Runs until `said` has no receiver.
pub async fn serve(
    listener: TcpListener,
    plays: Arc<Vec<Play>>,
    how: Serve,
    said: mpsc::UnboundedSender<Said>,
    mut go: mpsc::UnboundedReceiver<()>,
) {
    let acceptor = acceptor(how.suite);
    let mut turn = 0usize;
    while !plays.is_empty() {
        let Ok((tcp, peer)) = listener.accept().await else {
            continue;
        };
        let play = turn % plays.len();
        turn += 1;
        if said.send(Said::Accepted { play, peer }).is_err() {
            return;
        }
        let (sent, why) = play_one(tcp, &acceptor, &plays[play], play, how, &said, &mut go).await;
        if said.send(Said::Ended { play, sent, why }).is_err() {
            return;
        }
    }
}

/// One client's connection: how many PDUs it was sent, and why it ended if
/// not by the client leaving after the last.
async fn play_one(
    mut tcp: TcpStream,
    acceptor: &TlsAcceptor,
    play: &Play,
    index: usize,
    how: Serve,
    said: &mpsc::UnboundedSender<Said>,
    go: &mut mpsc::UnboundedReceiver<()>,
) -> (usize, Option<String>) {
    let _ = tcp.set_nodelay(true);
    let opening = async {
        // The client's Connection Request, one TPKT (RFC 1006), read and
        // not looked at: the confirm is the recording's whatever it asks.
        let mut header = [0u8; 4];
        tcp.read_exact(&mut header).await?;
        let len = usize::from(u16::from_be_bytes([header[2], header[3]]));
        let mut request = vec![0u8; len.saturating_sub(4)];
        tcp.read_exact(&mut request).await?;
        tcp.write_all(&play.confirm).await?;
        acceptor.accept(tcp).await
    };
    let tls = match tokio::time::timeout(OPENING, opening).await {
        Ok(Ok(tls)) => tls,
        Ok(Err(e)) => return (0, Some(format!("the opening failed: {e}"))),
        Err(_) => {
            return (
                0,
                Some("the client did not finish the opening in time".to_owned()),
            )
        }
    };
    let (mut reader, mut writer) = tokio::io::split(tls);
    // What the client sends is read and dropped; the read's end is how its
    // leaving is seen.
    let mut left = tokio::spawn(async move {
        let mut sink = vec![0u8; 16 * 1024];
        while matches!(reader.read(&mut sink).await, Ok(n) if n > 0) {}
    });
    let mut holds = play.holds.iter().enumerate().peekable();
    let mut marks = play.marks.iter().peekable();
    let mut clock = play.pdus.first().map_or(0, |(millis, _)| *millis);
    let mut sent = 0usize;
    loop {
        // Every hold that stands before the next PDU.
        while let Some((i, hold)) = holds.next_if(|(_, hold)| hold.pdus == sent) {
            if !how.hold {
                continue;
            }
            if writer.flush().await.is_err() {
                return (sent, Some("the client left".to_owned()));
            }
            let at = Said::Hold {
                play: index,
                index: i,
                hold: *hold,
            };
            if said.send(at).is_err() {
                return (sent, Some("nobody is listening to the replay".to_owned()));
            }
            tokio::select! {
                _ = &mut left => return (sent, Some("the client left at a hold".to_owned())),
                told = go.recv() => if told.is_none() {
                    return (sent, Some("nobody is left to release the hold".to_owned()));
                },
            }
        }
        let Some((millis, bytes)) = play.pdus.get(sent) else {
            break;
        };
        if let Some(speed) = how.speed {
            let wait = f64::from(millis.saturating_sub(clock)) / speed;
            if wait >= 1.0 {
                // Nothing waits in the TLS writer while the replay does.
                if writer.flush().await.is_err() {
                    return (sent, Some("the client left".to_owned()));
                }
                tokio::select! {
                    _ = &mut left => return (sent, Some("the client left".to_owned())),
                    () = tokio::time::sleep(Duration::from_secs_f64(wait / 1000.0)) => {}
                }
            }
        }
        clock = *millis;
        if writer.write_all(bytes).await.is_err() {
            return (sent, Some("the client left".to_owned()));
        }
        // A PDU the clock changed with goes out at once and is timed: when
        // the page shows that count is measured from here.
        if let Some(&(pdu, count)) = marks.next_if(|(pdu, _)| *pdu == sent) {
            if writer.flush().await.is_err() {
                return (sent, Some("the client left".to_owned()));
            }
            let at = Said::Clock {
                play: index,
                pdu,
                count,
                at: SystemTime::now(),
            };
            if said.send(at).is_err() {
                return (sent, Some("nobody is listening to the replay".to_owned()));
            }
        }
        sent += 1;
    }
    if writer.flush().await.is_err() {
        return (sent, Some("the client left".to_owned()));
    }
    if said.send(Said::Played { play: index, sent }).is_err() {
        return (sent, Some("nobody is listening to the replay".to_owned()));
    }
    // The last picture stands until the client leaves.
    let _ = left.await;
    (sent, None)
}
