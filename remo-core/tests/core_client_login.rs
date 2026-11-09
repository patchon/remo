//! The crate's public surface end to end: a scripted server takes
//! `RdpSession::login` through the connection sequence, the session then
//! delivers display events, sends input and follows a Server Redirection.
//!
//! Only public items are used, so this is also the contract a caller
//! (`remo-wasm`, `remo-live`) programs against.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use async_trait::async_trait;
use remo_core::protocol::pdu::{
    ShareControlHeader, ShareDataHeader, PDUTYPE2_CONTROL, PDUTYPE2_FONTLIST, PDUTYPE2_FONTMAP,
    PDUTYPE2_INPUT, PDUTYPE2_SAVE_SESSION_INFO, PDUTYPE2_STATUS_INFO_PDU, PDUTYPE2_SUPPRESS_OUTPUT,
    PDUTYPE2_SYNCHRONIZE, PDUTYPE_CONFIRMACTIVEPDU, PDUTYPE_DATAPDU, PDUTYPE_DEMANDACTIVEPDU,
    PDUTYPE_SERVER_REDIR_PKT,
};
use remo_core::protocol::redirection::{
    LB_LOAD_BALANCE_INFO, LB_PASSWORD, LB_USERNAME, SEC_REDIRECTION_PKT,
};
use remo_core::protocol::x224::{build_connection_request, requested_protocols, PROTOCOL_SSL};
use remo_core::protocol::Transport;
use remo_core::{
    Credentials, FollowRedirect, LoginOptions, RdpError, RdpEvent, RdpSession, RedirectBudget,
};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

const IO_CHANNEL: u16 = 1003;
const USER_CHANNEL: u16 = 1004;
/// One id for each channel a default login asks for (rdpsnd, drdynvc): login
/// joins only ids that pair with a requested channel.
const CHANNELS: [u16; 2] = [1005, 1006];
const SHARE_ID: u32 = 0x0007_0007;

type Inbox = Rc<RefCell<VecDeque<u8>>>;
type Sent = Rc<RefCell<Vec<Vec<u8>>>>;

/// Server bytes are queued in `inbox`, every client frame lands in `sent`;
/// a read that the script does not cover pends (without a waker), so a
/// single poll runs the client as far as the script goes.
struct Scripted {
    inbox: Inbox,
    sent: Sent,
    tls_starts: Rc<std::cell::Cell<u32>>,
}

#[async_trait(?Send)]
impl Transport for Scripted {
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        self.sent.borrow_mut().push(data.to_vec());
        Ok(())
    }

    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        let inbox = self.inbox.clone();
        std::future::poll_fn(move |_| {
            let mut inbox = inbox.borrow_mut();
            if inbox.len() >= n {
                Poll::Ready(Ok(inbox.drain(..n).collect()))
            } else {
                Poll::Pending
            }
        })
        .await
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        self.tls_starts.set(self.tls_starts.get() + 1);
        Ok(vec![0x30, 0x00])
    }
}

struct Harness {
    inbox: Inbox,
    sent: Sent,
    tls_starts: Rc<std::cell::Cell<u32>>,
}

impl Harness {
    fn new(script: &[u8]) -> (Self, Scripted) {
        let inbox: Inbox = Rc::new(RefCell::new(script.iter().copied().collect()));
        let sent: Sent = Rc::default();
        let tls_starts = Rc::new(std::cell::Cell::new(0));
        let transport = Scripted {
            inbox: inbox.clone(),
            sent: sent.clone(),
            tls_starts: tls_starts.clone(),
        };
        (
            Harness {
                inbox,
                sent,
                tls_starts,
            },
            transport,
        )
    }

    fn push(&self, bytes: &[u8]) {
        self.inbox.borrow_mut().extend(bytes.iter().copied());
    }

    fn sent(&self) -> Vec<Vec<u8>> {
        self.sent.borrow().clone()
    }

    fn drain_sent(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.sent.borrow_mut())
    }
}

fn poll_once<F: Future>(fut: &mut Pin<Box<F>>) -> Poll<F::Output> {
    fut.as_mut().poll(&mut Context::from_waker(Waker::noop()))
}

fn ready<F: Future>(fut: F) -> F::Output {
    match poll_once(&mut Box::pin(fut)) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("future parked before the script ran out"),
    }
}

fn pends<F: Future>(fut: F) {
    assert!(poll_once(&mut Box::pin(fut)).is_pending());
}

/// Take the event a session opens with, which is always `RdpEvent::Ready`
/// (see `login_reports_the_session_ready_before_the_first_display_event`).
fn take_opening_ready(session: &mut RdpSession<Scripted>) {
    match ready(session.recv_event()).expect("event") {
        RdpEvent::Ready => {}
        _ => panic!("a session opens by reporting itself ready"),
    }
}

// ── server side of the wire ─────────────────────────────────────────────

fn tpkt(payload: &[u8]) -> Vec<u8> {
    let len = (payload.len() + 4) as u16;
    let mut frame = vec![0x03, 0x00, (len >> 8) as u8, len as u8];
    frame.extend_from_slice(payload);
    frame
}

fn x224_data(mcs: &[u8]) -> Vec<u8> {
    tpkt(&[&[0x02, 0xF0, 0x80], mcs].concat())
}

fn connection_confirm(protocol: u32) -> Vec<u8> {
    let mut cc = vec![
        0x0E, 0xD0, 0x00, 0x00, 0x12, 0x34, 0x00, 0x02, 0x00, 0x08, 0x00,
    ];
    cc.extend_from_slice(&protocol.to_le_bytes());
    tpkt(&cc)
}

/// BER definite length, short or long form (X.690 8.1.3).
fn ber_len(len: usize) -> Vec<u8> {
    if len < 0x80 {
        vec![len as u8]
    } else {
        vec![0x82, (len >> 8) as u8, len as u8]
    }
}

fn connect_response() -> Vec<u8> {
    let mut gcc = vec![0x01, 0x0C, 0x08, 0x00, 0x04, 0x00, 0x08, 0x00]; // SC_CORE
    let mut net = vec![0x03, 0x0C];
    net.extend_from_slice(&((8 + 2 * CHANNELS.len()) as u16).to_le_bytes());
    net.extend_from_slice(&IO_CHANNEL.to_le_bytes());
    net.extend_from_slice(&(CHANNELS.len() as u16).to_le_bytes());
    for ch in CHANNELS {
        net.extend_from_slice(&ch.to_le_bytes());
    }
    gcc.extend_from_slice(&net);
    let mut inner = vec![0x0A, 0x01, 0x00]; // result: rt-successful
    inner.extend_from_slice(&[0x02, 0x01, 0x00]); // calledConnectId
    inner.extend_from_slice(&[0x30, 0x00]); // domain parameters
    inner.push(0x04);
    inner.extend_from_slice(&ber_len(gcc.len()));
    inner.extend_from_slice(&gcc);
    let mut mcs = vec![0x7F, 0x66];
    mcs.extend_from_slice(&ber_len(inner.len()));
    mcs.extend_from_slice(&inner);
    x224_data(&mcs)
}

/// The choice octet carries the initiator's presence bit, as servers send
/// it (0x2E, not 0x2C): core reads the initiator only with it set.
fn attach_user_confirm() -> Vec<u8> {
    x224_data(&[(11 << 2) | 0x02, 0x00, 0x00, (USER_CHANNEL - 1001) as u8])
}

/// The confirm of the join of `channel`, which core holds each confirm to.
fn channel_join_confirm(channel: u16) -> Vec<u8> {
    let [hi, lo] = channel.to_be_bytes();
    x224_data(&[15 << 2, 0x00, 0x00, 0x03, hi, lo, hi, lo])
}

/// The channels login joins, in its order: the user channel, the I/O
/// channel, then the static channels.
fn joins() -> Vec<u16> {
    [USER_CHANNEL, IO_CHANNEL]
        .into_iter()
        .chain(CHANNELS.iter().copied())
        .collect()
}

/// A server→client MCS Send Data Indication on `channel`.
fn indication(channel: u16, payload: &[u8]) -> Vec<u8> {
    let mut mcs = vec![26 << 2, 0x00, 0x01];
    mcs.extend_from_slice(&channel.to_be_bytes());
    mcs.push(0x70);
    if payload.len() < 128 {
        mcs.push(payload.len() as u8);
    } else {
        mcs.extend_from_slice(&(payload.len() as u16 | 0x8000).to_be_bytes());
    }
    mcs.extend_from_slice(payload);
    x224_data(&mcs)
}

fn data_pdu(pdu_type2: u8, body: &[u8]) -> Vec<u8> {
    let inner = [
        ShareDataHeader::build(SHARE_ID, pdu_type2, body.len()),
        body.to_vec(),
    ]
    .concat();
    [
        ShareControlHeader::build(PDUTYPE_DATAPDU, IO_CHANNEL, inner.len()),
        inner,
    ]
    .concat()
}

fn demand_active() -> Vec<u8> {
    let mut body = SHARE_ID.to_le_bytes().to_vec();
    body.extend_from_slice(&[4, 0, 4, 0]);
    body.extend_from_slice(b"RDP\0");
    body.extend_from_slice(&[0, 0, 0, 0]);
    [
        ShareControlHeader::build(PDUTYPE_DEMANDACTIVEPDU, IO_CHANNEL, body.len()),
        body,
    ]
    .concat()
}

/// The whole server script for a TLS login ending with the FontMap.
fn full_login_script() -> Vec<u8> {
    let mut bytes = connection_confirm(PROTOCOL_SSL);
    bytes.extend(connect_response());
    bytes.extend(attach_user_confirm());
    for channel in joins() {
        bytes.extend(channel_join_confirm(channel));
    }
    let mut license = vec![0x80, 0x00, 0x00, 0x00, 0xFF, 0x03, 0x10, 0x00];
    license.extend_from_slice(&[0x07, 0x00, 0x00, 0x00, 0x02, 0, 0, 0, 0, 0, 0, 0]);
    bytes.extend(indication(IO_CHANNEL, &license));
    bytes.extend(indication(IO_CHANNEL, &demand_active()));
    bytes.extend(indication(
        IO_CHANNEL,
        &data_pdu(PDUTYPE2_FONTMAP, &[0u8; 8]),
    ));
    bytes
}

/// A FastPath bitmap update with one 1x1 uncompressed 32-bpp rect.
fn fastpath_one_pixel() -> Vec<u8> {
    let mut rect: Vec<u8> = [0u16, 0, 0, 0, 1, 1, 32, 0, 4]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    rect.extend_from_slice(&[1, 2, 3, 4]);
    let mut payload = vec![0x01, 0x00, 0x01, 0x00]; // updateType BITMAP, numberRectangles 1
    payload.extend_from_slice(&rect);
    let mut update = vec![0x01]; // FASTPATH_UPDATETYPE_BITMAP, single, no compression
    update.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    update.extend_from_slice(&payload);
    let mut frame = vec![0x00, (update.len() + 2) as u8];
    frame.extend_from_slice(&update);
    frame
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn redirect_pdu(session_id: u32, token: &[u8], user: &str, password: &str) -> Vec<u8> {
    let mut rest = session_id.to_le_bytes().to_vec();
    rest.extend_from_slice(&(LB_LOAD_BALANCE_INFO | LB_USERNAME | LB_PASSWORD).to_le_bytes());
    for field in [token, &utf16z(user), &utf16z(password)] {
        rest.extend_from_slice(&(field.len() as u32).to_le_bytes());
        rest.extend_from_slice(field);
    }
    let mut body = vec![0, 0];
    body.extend_from_slice(&SEC_REDIRECTION_PKT.to_le_bytes());
    body.extend_from_slice(&((rest.len() + 4) as u16).to_le_bytes());
    body.extend_from_slice(&rest);
    [
        ShareControlHeader::build(PDUTYPE_SERVER_REDIR_PKT, IO_CHANNEL, body.len()),
        body,
    ]
    .concat()
}

// ── client side, decoded ────────────────────────────────────────────────

/// (channel, pduType, pduType2) of a recorded MCS Send Data Request.
fn share_pdu(frame: &[u8]) -> Option<(u16, u16, Option<u8>)> {
    if frame.len() < 14 || frame[7] >> 2 != 25 {
        return None;
    }
    let channel = u16::from_be_bytes([frame[10], frame[11]]);
    let mut pos = 13;
    pos += if frame[pos] & 0x80 != 0 { 2 } else { 1 };
    let sch = ShareControlHeader::parse(frame, &mut pos).ok()?;
    let pdu_type2 = (sch.pdu_type == PDUTYPE_DATAPDU)
        .then(|| ShareDataHeader::parse(frame, &mut pos).map(|h| h.pdu_type2))
        .transpose()
        .ok()?;
    Some((channel, sch.pdu_type, pdu_type2))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn options() -> LoginOptions {
    LoginOptions::new(
        Credentials {
            domain: String::new(),
            user: "alice".into(),
            password: "hunter2".into(),
        },
        1024,
        768,
    )
}

#[test]
fn login_runs_the_connection_sequence_to_a_ready_session() {
    let (h, transport) = Harness::new(&full_login_script());
    ready(RdpSession::login(transport, &options())).expect("login");
    assert_eq!(h.tls_starts.get(), 1, "TLS is started once");
    assert!(
        h.inbox.borrow().is_empty(),
        "every scripted PDU was consumed"
    );
    let sent = h.sent();
    assert_eq!(
        sent[0],
        tpkt(&build_connection_request("alice", None, requested_protocols(false)).unwrap())
    );
    // The first Send Data Request is the ClientInfo PDU: a SEC_INFO_PKT
    // security header (which also happens to parse as a share header).
    let client_info = sent
        .iter()
        .position(|f| f.len() > 7 && f[7] >> 2 == 25)
        .expect("ClientInfo");
    assert!(
        sent[client_info].ends_with(&[0x87, 0x01, 0, 0]),
        "performanceFlags"
    );
    let kinds: Vec<_> = sent[client_info + 1..]
        .iter()
        .filter_map(|f| share_pdu(f))
        .collect();
    assert_eq!(
        kinds,
        [
            (IO_CHANNEL, PDUTYPE_CONFIRMACTIVEPDU, None),
            (IO_CHANNEL, PDUTYPE_DATAPDU, Some(PDUTYPE2_SYNCHRONIZE)),
            (IO_CHANNEL, PDUTYPE_DATAPDU, Some(PDUTYPE2_CONTROL)),
            (IO_CHANNEL, PDUTYPE_DATAPDU, Some(PDUTYPE2_CONTROL)),
            (IO_CHANNEL, PDUTYPE_DATAPDU, Some(PDUTYPE2_FONTLIST)),
            (IO_CHANNEL, PDUTYPE_DATAPDU, Some(PDUTYPE2_SUPPRESS_OUTPUT)),
        ]
    );
    assert!(contains(&sent[client_info], &utf16z("alice")));
}

/// docs/design/2026-10-30-connect-progress.md: the server's own word on its
/// progress, a Status Info PDU (MS-RDPBCGR 2.2.5.2) or a Save Session Info
/// PDU (2.2.10.1.1), reaches the options' stage sink in the session as in
/// the login, and makes no event of its own.
#[test]
fn a_ready_session_hands_the_servers_status_and_logon_words_to_the_stage_sink() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut options = options();
    let sink = seen.clone();
    options.stage_sink = Some(Rc::new(move |stage: remo_core::Stage| {
        sink.borrow_mut().push(stage.name())
    }));
    let (h, transport) = Harness::new(&full_login_script());
    let mut session = ready(RdpSession::login(transport, &options)).expect("login");
    h.drain_sent();
    take_opening_ready(&mut session);
    assert_eq!(
        seen.borrow().last().map(String::as_str),
        Some("ready"),
        "the login's last stage"
    );
    seen.borrow_mut().clear();

    // TS_STATUS_VM_STARTING, then a Plain Notify, then Logon Info Extended
    // with ERROR_CODE_ACCESS_DENIED and LOGON_FAILED_BAD_PASSWORD.
    h.push(&indication(
        IO_CHANNEL,
        &data_pdu(PDUTYPE2_STATUS_INFO_PDU, &0x0000_0503u32.to_le_bytes()),
    ));
    pends(session.recv_event());
    let mut plain = 2u32.to_le_bytes().to_vec();
    plain.extend_from_slice(&[0u8; 576]);
    h.push(&indication(
        IO_CHANNEL,
        &data_pdu(PDUTYPE2_SAVE_SESSION_INFO, &plain),
    ));
    pends(session.recv_event());
    let mut extended = 3u32.to_le_bytes().to_vec();
    extended.extend_from_slice(&18u16.to_le_bytes()); // Length
    extended.extend_from_slice(&2u32.to_le_bytes()); // LOGON_EX_LOGONERRORS
    extended.extend_from_slice(&8u32.to_le_bytes()); // cbFieldData
    extended.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    extended.extend_from_slice(&0u32.to_le_bytes());
    extended.extend_from_slice(&[0u8; 570]);
    h.push(&indication(
        IO_CHANNEL,
        &data_pdu(PDUTYPE2_SAVE_SESSION_INFO, &extended),
    ));
    pends(session.recv_event());
    assert_eq!(
        seen.borrow().as_slice(),
        ["status:1283", "logged-on", "logon-error:4294967295:0"]
    );
    assert!(h.sent().is_empty(), "nothing is answered");
}

#[test]
fn a_ready_session_delivers_bitmaps_and_sends_input_on_the_io_channel() {
    let (h, transport) = Harness::new(&full_login_script());
    let mut session = ready(RdpSession::login(transport, &options())).expect("login");
    h.drain_sent();
    take_opening_ready(&mut session);

    // Nothing queued: recv_event parks, and the dropped future loses nothing.
    pends(session.recv_event());

    h.push(&fastpath_one_pixel());
    match ready(session.recv_event()).expect("event") {
        RdpEvent::Bitmap(bitmaps) => {
            assert_eq!(bitmaps.len(), 1);
            assert_eq!((bitmaps[0].width, bitmaps[0].height), (1, 1));
            assert_eq!(bitmaps[0].data, [1, 2, 3, 4]);
        }
        _ => panic!("expected a bitmap event"),
    }
    assert!(h.sent().is_empty(), "a bitmap update is not acknowledged");

    ready(session.send_key_down(0, 0x1E)).unwrap();
    ready(session.send_key_up(0, 0x1E)).unwrap();
    ready(session.send_mouse_move(10, 20)).unwrap();
    ready(session.send_mouse_button(1, true, 10, 20)).unwrap();
    ready(session.send_mouse_wheel(-120)).unwrap();
    ready(session.send_sync(0x02)).unwrap();
    let kinds: Vec<_> = h.sent().iter().filter_map(|f| share_pdu(f)).collect();
    assert_eq!(kinds.len(), 6);
    assert!(kinds
        .iter()
        .all(|k| *k == (IO_CHANNEL, PDUTYPE_DATAPDU, Some(PDUTYPE2_INPUT))));
}

#[test]
fn a_server_redirection_is_followed_with_the_routing_token_and_new_credentials() {
    let (h, transport) = Harness::new(&full_login_script());
    let options = options();
    let mut session = ready(RdpSession::login(transport, &options)).expect("login");
    take_opening_ready(&mut session);
    h.push(&indication(
        IO_CHANNEL,
        &redirect_pdu(
            0x42,
            b"Cookie: msts=3640205228.15629.0000\r\n",
            "bob",
            "p4ss",
        ),
    ));
    let RdpEvent::Redirect(redirect) = ready(session.recv_event()).expect("event") else {
        panic!("expected a redirect event");
    };
    assert_eq!(redirect.session_id, 0x42);
    assert_eq!(redirect.target_host(), None, "the routing token routes it");
    drop(session);

    let next = options.follow(&redirect);
    assert_eq!(next.redirected_session_id, 0x42);
    let (h2, transport) = Harness::new(&[]);
    pends(RdpSession::login(transport, &next));
    let cr = &h2.sent()[0];
    assert!(contains(cr, b"Cookie: msts=3640205228.15629.0000\r\n"));
    assert!(!contains(cr, b"mstshash"));
}

#[test]
fn login_reports_a_server_that_hangs_up_as_closed() {
    let mut script = connection_confirm(PROTOCOL_SSL);
    script.extend(connect_response());
    script.extend(attach_user_confirm());
    script.extend(x224_data(&[8 << 2, 0x00, 0x00, 0x00])); // Disconnect Provider Ultimatum
    let (_, transport) = Harness::new(&script);
    // CL-59: the hang-up is `Closed`, as `recv_data` reports it, not a
    // protocol error about the confirm that did not come.
    match ready(RdpSession::login(transport, &options())) {
        Err(RdpError::Closed) => {}
        Err(e) => panic!("unexpected error {e}"),
        Ok(_) => panic!("login succeeded on a hang-up"),
    }
}

#[test]
fn the_error_type_prints_its_variant() {
    assert_eq!(RdpError::Closed.to_string(), "Connection closed");
    assert_eq!(
        RdpError::Protocol("x".into()).to_string(),
        "Protocol error: x"
    );
    let io: RdpError = std::io::Error::other("disk").into();
    assert_eq!(io.to_string(), "IO error: disk");
}

#[test]
fn login_reports_the_session_ready_before_the_first_display_event() {
    // The Connection Finalization phase (MS-RDPBCGR 1.3.1.1, phase 10) ends
    // with the server's Font Map PDU (section 2.2.1.22, sent in response to
    // the Font List PDU), which `login` waits for. Nothing else in the
    // connection sequence follows it, so that is where the session is ready
    // and where `RdpEvent::Ready` belongs. It says only that, though: the
    // consecutive-redirect budget is cleared by a session that
    // served the desktop, not by this event, because a server that redirects
    // straight back also gets this far (REDIRECT-CAP-REGRESSION).
    let (h, transport) = Harness::new(&full_login_script());
    let mut session = ready(RdpSession::login(transport, &options())).expect("login");
    h.drain_sent();

    match ready(session.recv_event()).expect("event") {
        RdpEvent::Ready => {}
        _ => panic!("expected the session to report itself ready first"),
    }
    assert!(h.sent().is_empty(), "reporting it sends nothing");

    // Once per login: the next call waits for the server as it always did.
    pends(session.recv_event());
}

#[test]
fn a_server_that_redirects_straight_back_runs_out_of_budget() {
    // Every Server Redirection PDU is preceded by a successful `login`:
    // `recv_event` is the only place one is acted on, and a redirection that
    // arrives before activation is refused outright. A budget that is cleared
    // because a login succeeded is therefore handed a fresh one before it can
    // ever be spent, and a server that redirects straight back keeps a client
    // reconnecting for ever.
    let mut budget = RedirectBudget::new();
    let mut options = options();
    let mut followed = 0u32;
    let gave_up = loop {
        if followed > RedirectBudget::DEFAULT_MAX + 5 {
            break false;
        }
        let mut script = full_login_script();
        script.extend(indication(
            IO_CHANNEL,
            &redirect_pdu(0x42, b"Cookie: msts=1\r\n", "bob", "p4ss"),
        ));
        let (_h, transport) = Harness::new(&script);
        let mut session = ready(RdpSession::login(transport, &options)).expect("login");
        let redirect = loop {
            match ready(session.recv_event()).expect("event") {
                RdpEvent::Redirect(r) => break r,
                // What the wasm does with every other event.
                other => budget.observe(&other),
            }
        };
        drop(session);
        match budget.follow() {
            FollowRedirect::Follow(_) => followed += 1,
            FollowRedirect::GiveUp => break true,
        }
        options = options.follow(&redirect);
    };
    assert!(gave_up, "a redirect loop has to run out of budget");
    assert_eq!(followed, RedirectBudget::DEFAULT_MAX);
}

#[test]
fn a_handover_from_a_session_that_served_the_desktop_keeps_its_budget() {
    // The other half of "consecutive": gnome-remote-desktop hands a client
    // from its system daemon to the per-user session with the same PDU, and
    // that session paints before it redirects. However many such handovers a
    // run sees, none of them is a loop, so none may be refused.
    let mut budget = RedirectBudget::new();
    let mut options = options();
    for round in 0..(RedirectBudget::DEFAULT_MAX * 4) {
        let mut script = full_login_script();
        script.extend(fastpath_one_pixel());
        script.extend(indication(
            IO_CHANNEL,
            &redirect_pdu(0x42, b"Cookie: msts=1\r\n", "bob", "p4ss"),
        ));
        let (_h, transport) = Harness::new(&script);
        let mut session = ready(RdpSession::login(transport, &options)).expect("login");
        let redirect = loop {
            match ready(session.recv_event()).expect("event") {
                RdpEvent::Redirect(r) => break r,
                other => budget.observe(&other),
            }
        };
        drop(session);
        assert_eq!(
            budget.follow(),
            FollowRedirect::Follow(1),
            "handover {round} is the first in a row"
        );
        options = options.follow(&redirect);
    }
}

/// Static virtual channel data must never be read as a share-control PDU.
///
/// A share-control PDU arrives on the I/O channel, and the MCS channel is
/// what says which. Reading the payload of a channel this client does not
/// speak as one lets whatever bytes that channel carries steer the session:
/// a Demand Active re-runs activation, so traffic on an unhandled channel
/// that happens to start like one has the client answer with a ConfirmActive
/// burst and adopt the share id that came with it.
#[test]
fn data_on_a_channel_the_client_does_not_speak_cannot_reactivate_the_session() {
    let (h, transport) = Harness::new(&full_login_script());
    let mut session = ready(RdpSession::login(transport, &options())).expect("login");
    h.drain_sent();
    take_opening_ready(&mut session);

    // A channel handled by nobody: not the I/O channel, not rdpsnd, not
    // drdynvc.
    h.push(&indication(1008, &demand_active()));
    h.push(&fastpath_one_pixel());

    match ready(session.recv_event()).expect("event") {
        RdpEvent::Bitmap(bitmaps) => assert_eq!(bitmaps.len(), 1),
        _ => panic!("expected the bitmap"),
    }
    assert!(
        h.sent().is_empty(),
        "answered an unhandled channel as if it were the I/O channel: {:?}",
        h.sent()
            .iter()
            .filter_map(|f| share_pdu(f))
            .collect::<Vec<_>>()
    );
}
