// Native-only: the session loop is driven here with a scripted RDP peer from
// `remo_core::testing`, which needs no browser. The browser tests are the
// `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! `session::run` against a scripted server: what the page is told, what the
//! server is sent, and where a run of redirections stops.
//!
//! The loop used to take a concrete `WsTransport` and could only be reached
//! past its first statement by a real WebSocket speaking RDP, so none of this
//! was covered. It is now generic over a [`SessionHost`], and the host here
//! records every callback instead of calling into JS.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use async_trait::async_trait;
use remo_core::bitmap::{Bitmap, Painted};
use remo_core::display::monitors::{DesktopPart, PictureClip};
use remo_core::protocol::autodetect::{NetworkSeen, SEC_AUTODETECT_REQ};
use remo_core::protocol::drive::{DriveAsk, DriveEntry, DriveEvent};
use remo_core::protocol::rdpepc::{JobFailure, PrinterEvent};
use remo_core::protocol::rdpsnd::AudioFormat;
use remo_core::protocol::rdstls::build_authentication_request;
use remo_core::protocol::x224::PROTOCOL_RDSTLS;
use remo_core::testing::data_pdu;
use remo_core::testing::{
    block_on, fastpath_bitmap, fastpath_pointer_hide, gfx_channel_open, gfx_h264_key_frame,
    gfx_reset_graphics, gfx_reset_graphics_with, marker_forms, poll_once, program_result,
    program_windows, rail_handshake, rdpsnd_formats, rdpsnd_wave, redirection,
    redirection_with_guid, sent_on_channel, static_channel, Harness, Script, Scripted, SentChunk,
    AUDIO_BITS_PER_SAMPLE, AUDIO_CHANNELS, AUDIO_SAMPLE_RATE, CLIPRDR_CHANNEL, DOMAIN,
    DRDYNVC_CHANNEL, GRD_CLIPRDR_CAPS, H264_FRAME_ORIGIN, H264_KEY_FRAME, PASSWORD, RAIL_CHANNEL,
    RDPECLIP_4_1_2, RDPECLIP_4_1_6, RDPECLIP_4_4_1, RDPSND_CHANNEL, USER,
};
use remo_core::{
    unicode_text_len, ClipboardBytes, ClipboardControls, ClipboardDirection, ClipboardImage,
    ClipboardOffer, ClipboardText, ClipboardTextOffered, Clock, Credentials, DisplayScale,
    H264NalEvent, LicenseDevice, LicenseNews, LoginOptions, MonitorArea, NotCopied, PointerEvent,
    Program, RedirectBudget, CLIPBOARD_SLICE_BYTES,
};
use remo_core::{PictureStep, Readback};
use remo_tls::PolicyKind;
use remo_wasm::desk::{Desk, DeskRequest, DisplayRequest, Rect};
use remo_wasm::devices::{DeviceBytes, DeviceReport, DriveAnswer};
use remo_wasm::events::{audio_args, bitmap_args, ClipboardReport, HeldOffer};
use remo_wasm::events::{EndKind, EndStatus};
use remo_wasm::input::{input_channel, InputEvent};
use remo_wasm::late::{PathSeen, END_SETTLE};
use remo_wasm::link::Link;
use remo_wasm::login::{LoginRequest, MonitorRequest, SessionLogin};
use remo_wasm::paste::{prepare, PastedText, PIECE_UNITS};
use remo_wasm::session::{run, SessionHost};
use remo_wasm::socket::WsClose;
use remo_wasm::RdpController;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

/// A count of pictures of bitmaps as `run` said it: how many, and their
/// codecs' names.
type PaintedSaid = (u32, Vec<&'static str>);

/// The proxy URL the page connected to. `redirect_destination` reports the
/// target it names, so a "redirecting" status is checkable text.
/// A network result as `run` said it: its average round trip, how many
/// results the login had had, and how many round-trip requests.
type NetworkSaid = (Option<u32>, u64, u64);

const PROXY_URL: &str = "ws://proxy:8081/ws?target=srv%3A3389";
const TARGET: &str = "srv:3389";

/// The routing token the scripted server hands out in its redirections.
const TOKEN: &[u8] = b"Cookie: msts=1\r\n";

/// One call the loop made on the page, in the order it made them.
#[derive(Debug, Clone, PartialEq)]
enum Call {
    Status(String, String),
    Bitmap(i32, i32, u32, u32),
    /// An access unit's origin, whether it is a key frame, its length, and
    /// what of it is painted where (`part` and `clip` on the page's chunk).
    H264(i32, i32, bool, usize, Option<PictureClip>),
    /// A kept picture's step, and a read of one, as `onPicture` is told.
    Picture(PictureStep),
    Read(Readback),
    Audio(u32, u32, u32, usize),
    Pointer(String),
    Resize(u16, u16, Vec<Option<DesktopPart>>),
    /// What `onClipboard` is told. The test keeps a remote text to compare,
    /// which is the page's to have; the no-log test searches the records,
    /// not this.
    Clipboard(ClipboardReport),
    /// What a device's channel said, or core of a device.
    Device(DeviceReport),
}

/// The page, as the loop sees it: it records what it is told and hands out
/// the connections a redirect asks for.
#[derive(Clone, Default)]
struct Page {
    /// Each `onStatus('stage', name)`, in order; shared by the clones, as
    /// `calls` is, since `run` takes one.
    stages: Rc<RefCell<Vec<String>>>,
    calls: Rc<RefCell<Vec<Call>>>,
    /// The transports [`SessionHost::reconnect`] hands out, in order.
    legs: Rc<RefCell<VecDeque<Scripted>>>,
    reconnects: Rc<Cell<u32>>,
    /// When set, every reconnect fails the way a refused WebSocket does.
    refuse_reconnect: Rc<Cell<bool>>,
    /// When set, the login deadline is already due.
    deadline_is_due: Rc<Cell<bool>>,
    /// The time the page's clock reads, moved by hand.
    now: Rc<Cell<Duration>>,
    /// Every login's routing token, in the order the loop said them.
    tokens: Rc<RefCell<Vec<Option<Vec<u8>>>>>,
    /// What the logins said of a licence.
    licenses: Rc<RefCell<Vec<LicenseNews>>>,
    /// Every network result `run` said, in order.
    networks: Rc<RefCell<Vec<NetworkSaid>>>,
    /// Each count of pictures of bitmaps the loop handed on: how many, and
    /// their codecs' names (`SessionHost::painted`).
    painted: Rc<RefCell<Vec<PaintedSaid>>>,
    /// The TLS policy the page's connection ran under, as `tls_policy`
    /// answers: `None`, not known, unless a test sets it.
    policy: Rc<Cell<Option<PolicyKind>>>,
    /// The status beside each "closed", in order (D-7).
    ends: Rc<RefCell<Vec<EndStatus>>>,
    /// What the socket's Close event said, as `last_close` answers it: a
    /// test sets it to stand for a socket that closed.
    close: Rc<RefCell<Option<WsClose>>>,
    /// The breaths the loop may still take (`SessionHost::breath`): `None`,
    /// as many as it asks for, each at once; `Some(n)`, `n` more, after
    /// which a breath waits until a test gives another.
    breaths: Rc<Cell<Option<u32>>>,
    /// How many breaths the loop has taken.
    breaths_taken: Rc<Cell<u32>>,
    /// What the proxy's echo has said (`SessionHost::path_seen`): nothing,
    /// no ping answered, unless a test says otherwise. With the three
    /// below it stands for the path to the proxy in the tests of the
    /// workaround for gnome-remote-desktop's four seconds
    /// (docs/design/2026-11-24-a-text-that-arrives-late.md).
    path: Rc<Cell<PathSeen>>,
    /// When the loop asked the proxy for a round trip, each time
    /// (`SessionHost::ask_path`).
    pings: Rc<RefCell<Vec<Duration>>>,
    /// Each sleep the loop asked for (`SessionHost::sleep`).
    sleeps: Rc<RefCell<Vec<Duration>>>,
    /// How many of those sleeps are over.
    slept: Rc<Cell<usize>>,
    /// The text the loop last said core holds offered
    /// (`SessionHost::text_offered`).
    offered: Rc<RefCell<Option<ClipboardTextOffered>>>,
    /// The controller's link, which that is handed to as the browser's
    /// host hands it, once a test gives the page one.
    link: Rc<RefCell<Option<Link>>>,
}

impl Page {
    fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }

    /// The stage names, in order.
    fn stages(&self) -> Vec<String> {
        self.stages.borrow().clone()
    }

    /// The (state, detail) pairs, which is what `on_status` gets.
    fn statuses(&self) -> Vec<(String, String)> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::Status(state, detail) => Some((state, detail)),
                _ => None,
            })
            .collect()
    }

    /// The status beside each "closed", in order.
    fn ends(&self) -> Vec<EndStatus> {
        self.ends.borrow().clone()
    }

    /// The detail of the last "closed" status: the page's end-of-session text.
    fn closed_with(&self) -> String {
        let (state, detail) = self.statuses().pop().expect("a status");
        assert_eq!(state, "closed", "the last status ends the session");
        detail
    }

    fn queue(&self, transport: Scripted) {
        self.legs.borrow_mut().push_back(transport);
    }

    /// The proxy answers a ping sent at `asked`, the round trip `round_trip`.
    fn proxy_answers(&self, asked: Duration, round_trip: Duration) {
        let mut path = self.path.get();
        path.answers += 1;
        path.asked = Some(asked);
        path.round_trip = Some(round_trip);
        self.path.set(path);
    }
}

#[async_trait(?Send)]
impl SessionHost for Page {
    type Transport = Scripted;

    async fn reconnect(&self, _proxy_url: &str) -> Result<Scripted, String> {
        self.reconnects.set(self.reconnects.get() + 1);
        if self.refuse_reconnect.get() {
            return Err("websocket closed before open".into());
        }
        self.legs
            .borrow_mut()
            .pop_front()
            .ok_or_else(|| "the test scripted no further connection".to_string())
    }

    async fn login_deadline(&self) {
        if !self.deadline_is_due.get() {
            std::future::pending::<()>().await;
        }
    }

    async fn breath(&self) {
        let (breaths, taken) = (self.breaths.clone(), self.breaths_taken.clone());
        std::future::poll_fn(move |_| match breaths.get() {
            Some(0) => std::task::Poll::Pending,
            left => {
                breaths.set(left.map(|n| n - 1));
                taken.set(taken.get() + 1);
                std::task::Poll::Ready(())
            }
        })
        .await;
    }

    fn ask_path(&self) {
        self.pings.borrow_mut().push(self.now.get());
    }

    fn ask_path_behind(&self) {
        self.pings.borrow_mut().push(self.now.get());
    }

    fn path_seen(&self) -> PathSeen {
        self.path.get()
    }

    async fn path_answer(&self) {
        let (path, before) = (self.path.clone(), self.path.get().answers);
        std::future::poll_fn(move |_| {
            if path.get().answers == before {
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(())
            }
        })
        .await;
    }

    async fn sleep(&self, time: Duration) {
        let nth = {
            let mut sleeps = self.sleeps.borrow_mut();
            sleeps.push(time);
            sleeps.len()
        };
        let slept = self.slept.clone();
        std::future::poll_fn(move |_| {
            if slept.get() >= nth {
                std::task::Poll::Ready(())
            } else {
                std::task::Poll::Pending
            }
        })
        .await;
    }

    fn clock(&self) -> Clock {
        let now = self.now.clone();
        Rc::new(move || now.get())
    }

    fn status(&self, state: &str, detail: &str) {
        // The login's stages, kept apart from the states, so every state
        // sequence below reads as before (docs/design/2026-10-30-connect-progress.md).
        if state == "stage" {
            self.stages.borrow_mut().push(detail.into());
            return;
        }
        self.calls
            .borrow_mut()
            .push(Call::Status(state.into(), detail.into()));
    }

    fn closed(&self, text: &str, status: &EndStatus) {
        // As a status, so every sequence below reads as before, and the
        // kind beside it.
        self.calls
            .borrow_mut()
            .push(Call::Status("closed".into(), text.into()));
        self.ends.borrow_mut().push(status.clone());
    }

    fn last_close(&self) -> Option<WsClose> {
        self.close.borrow().clone()
    }

    fn bitmap(&self, bmp: &Bitmap) {
        let (left, top, width, height) = bitmap_args(bmp);
        self.calls
            .borrow_mut()
            .push(Call::Bitmap(left, top, width, height));
    }

    fn h264(&self, nal: H264NalEvent, clip: Option<PictureClip>) {
        self.calls.borrow_mut().push(Call::H264(
            nal.dest_left,
            nal.dest_top,
            nal.is_key,
            nal.data.len(),
            clip,
        ));
    }

    fn picture_step(&self, step: PictureStep) {
        self.calls.borrow_mut().push(Call::Picture(step));
    }

    fn picture_read(&self, read: &Readback) {
        self.calls.borrow_mut().push(Call::Read(*read));
    }

    fn audio(&self, format: &AudioFormat, data: &[u8]) {
        let (rate, channels, bits) = audio_args(format);
        self.calls
            .borrow_mut()
            .push(Call::Audio(rate, channels, bits, data.len()));
    }

    fn pointer(&self, ptr: PointerEvent) {
        // `PointerEvent` has no `Debug` (its pixels are not worth printing),
        // so the variant is recorded by name.
        let what = match ptr {
            PointerEvent::Hide => "hide".to_string(),
            PointerEvent::Cached(idx) => format!("cached {idx}"),
            PointerEvent::Update { idx, .. } => format!("update {idx}"),
        };
        self.calls.borrow_mut().push(Call::Pointer(what));
    }

    fn resize(&self, width: u16, height: u16, parts: &[Option<DesktopPart>]) {
        self.calls
            .borrow_mut()
            .push(Call::Resize(width, height, parts.to_vec()));
    }

    fn clipboard(&self, report: ClipboardReport) {
        self.calls.borrow_mut().push(Call::Clipboard(report));
    }

    fn device(&self, report: DeviceReport) {
        self.calls.borrow_mut().push(Call::Device(report));
    }

    fn license(&self, news: LicenseNews) {
        self.licenses.borrow_mut().push(news);
    }

    fn login_token(&self, token: Option<&[u8]>) {
        self.tokens.borrow_mut().push(token.map(<[u8]>::to_vec));
    }

    fn tls_policy(&self) -> Option<PolicyKind> {
        self.policy.get()
    }

    fn painted(&self, painted: Painted) {
        self.painted
            .borrow_mut()
            .push((painted.pictures, painted.codecs.names().collect()));
    }

    fn network(&self, seen: NetworkSeen) {
        self.networks.borrow_mut().push((
            seen.latest.map(|n| n.average_rtt_ms),
            seen.results,
            seen.rtt_requests,
        ));
    }

    fn text_offered(&self, offered: Option<ClipboardTextOffered>) {
        if let Some(link) = self.link.borrow().as_ref() {
            link.set_text_offered(offered.clone());
        }
        *self.offered.borrow_mut() = offered;
    }
}

impl Page {
    /// Every `onClipboard` report, in order.
    fn clipboard(&self) -> Vec<ClipboardReport> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::Clipboard(report) => Some(report),
                _ => None,
            })
            .collect()
    }
}

/// One connection: the whole CredSSP login sequence the browser really runs,
/// then `after`.
fn leg(after: &[u8]) -> (Harness, Scripted) {
    let mut script = Script::with_nla().complete();
    script.extend_from_slice(after);
    Harness::new(&script)
}

/// Core's scripted login, which asks for no layout, so the parts `onResize`
/// gets are the server's monitors.
fn no_layout() -> SessionLogin {
    SessionLogin::without_layout(remo_core::testing::options())
        .expect("testing::options() asks for no layout")
}

/// A redirection back to the same credentials, so the next leg's scripted
/// CredSSP server still recognises the client. Which credentials a redirect
/// applies is core's rule and is tested there; what is under test here is the
/// loop that follows it.
fn same_credentials_redirect() -> Vec<u8> {
    redirection(0x42, TOKEN, USER, PASSWORD)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn a_session_logs_in_delivers_a_frame_and_reports_the_server_hanging_up() {
    let (server, transport) = leg(&fastpath_bitmap());
    server.hang_up();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, mut login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        login_rx.try_recv(),
        Ok(Some(Err("RDP event error: Connection closed".into()))),
        "all in the poll the login finished in, so the promise rejects with the end (R2-01)"
    );
    assert_eq!(
        page.calls(),
        [
            Call::Status("connected".into(), String::new()),
            Call::Bitmap(0, 0, 1, 1),
            Call::Status("closed".into(), "RDP event error: Connection closed".into()),
        ]
    );
    // The frame's message is one picture, counted for the controller's
    // `pictures_painted()` once its bitmap has been handed on.
    assert_eq!(*page.painted.borrow(), [(1, vec!["Uncompressed"])]);
    assert_eq!(
        page.ends(),
        [EndStatus {
            kind: EndKind::Server,
            code: None,
            reason: String::new()
        }],
        "a stream that ended without a word is the server's end"
    );
    assert_eq!(
        page.stages(),
        [
            "negotiating",
            "securing",
            "authenticating",
            "connecting",
            "licensing",
            "activating",
            "ready"
        ],
        "each phase of the login, as onStatus('stage', name), before connected"
    );
    drop(controller);
}

/// R2-01 (docs/audit/2026-11-06-release-review/): a session whose end came
/// in the same websocket message as its login's last PDU ended in the poll
/// that answered its promise, so the page heard `onStatus('closed')` before
/// `connect()` had handed it the controller, ignored it, and then showed a
/// dead session as live, with no reconnect. The promise is answered the
/// first time the session waits, so a session that ends before then rejects
/// it, with the very text `onStatus('closed')` gave, from which the page
/// reads the end's kind (`lastClosed` in `index.html`).
#[test]
fn a_session_that_ends_before_it_ever_waits_rejects_the_promise_with_its_end() {
    let (server, transport) = leg(&[]);
    server.hang_up();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, mut login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        page.statuses(),
        [
            ("connected".to_string(), String::new()),
            (
                "closed".to_string(),
                "RDP event error: Connection closed".to_string()
            ),
        ],
        "the login finished, and the session ended in the same poll"
    );
    assert_eq!(
        login_rx.try_recv(),
        Ok(Some(Err(page.closed_with()))),
        "no live session to resolve with: the promise rejects with the end's own text"
    );
    drop(controller);
}

/// The other half of R2-01: a session that is waiting on the server when its
/// promise is read is live, and the promise resolves, before anything ends.
#[test]
fn a_session_that_waits_after_its_login_resolves_the_promise() {
    let (_server, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, mut login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    assert_eq!(
        login_rx.try_recv(),
        Ok(Some(Ok(()))),
        "the promise resolves"
    );
    drop(controller);
    assert!(poll_once(&mut task).is_ready(), "the closed queue ends it");
    assert_eq!(page.closed_with(), "", "the page's own Disconnect");
}

/// D4 of docs/design/2026-10-21-rejoin-after-a-drop.md: the page's rejoin
/// logs in with the lost session's routing token in place of the cookie,
/// asking for TLS and CredSSP alone.
#[test]
fn a_rejoin_carries_the_lost_sessions_token_in_its_first_login() {
    let (server, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, mut login_rx) = futures_channel::oneshot::channel();
    let mut rejoin = request(1280, 800, 0);
    rejoin.rejoin = Some(TOKEN.to_vec());

    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        rejoin.session_login().expect("no layout"),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    assert_eq!(login_rx.try_recv(), Ok(Some(Ok(()))), "the rejoin logs in");
    assert_eq!(*page.tokens.borrow(), [Some(TOKEN.to_vec())]);
    let request = &server.sent()[0];
    assert!(contains(request, TOKEN), "{request:02x?}");
    assert!(!contains(request, b"mstshash"));
    assert_eq!(&request[request.len() - 4..], &[3, 0, 0, 0]);
    drop(controller);
    assert!(poll_once(&mut task).is_ready(), "the closed queue ends it");
}

#[test]
fn the_servers_network_result_reaches_the_page() {
    // docs/design/2026-11-04-typing-modes.md: the round trip the server
    // measured, which the page's Automatic typing reads through the
    // controller, said after each event.
    let mut script = Script::with_nla();
    script.msg_channel = Some(remo_core::testing::MSG_CHANNEL);
    let mut bytes = script.complete();
    // A round-trip request first (MS-RDPBCGR 2.2.14.1.1), then the result.
    bytes.extend(round_trip_request());
    bytes.extend(network_result(950));
    // Nothing after them, and the connection kept open: a still desktop
    // sends no picture and no event comes, and what the server said of the
    // network reaches the page all the same, as it is handled.
    let (_server, transport) = Harness::new(&bytes);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    let mut session = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    for _ in 0..8 {
        assert!(
            poll_once(&mut session).is_pending(),
            "the session runs on, waiting"
        );
    }

    let networks = page.networks.borrow();
    assert_eq!(
        networks.last(),
        Some(&(Some(950), 1, 1)),
        "the result said once read, counted, and the request before it: {networks:?}"
    );
    drop(controller);
}

/// An RTT Measure Request on the message channel (MS-RDPBCGR 2.2.14.1.1),
/// the continuous one. A result is a measurement only after one (SC-18 of
/// docs/audit/2026-11-16-server-compatibility.md).
fn round_trip_request() -> Vec<u8> {
    let mut request = SEC_AUTODETECT_REQ.to_le_bytes().to_vec();
    request.extend_from_slice(&[0, 0, 0x06, 0x00]);
    request.extend_from_slice(&6u16.to_le_bytes());
    request.extend_from_slice(&0x0001u16.to_le_bytes());
    remo_core::testing::mcs_indication(remo_core::testing::MSG_CHANNEL, &request)
}

/// A Network Characteristics Result on the message channel (MS-RDPBCGR
/// 2.2.14.1.5), requestType 0x08C0: baseRTT, bandwidth and averageRTT, the
/// last `average_rtt_ms`.
fn network_result(average_rtt_ms: u32) -> Vec<u8> {
    let mut pdu = SEC_AUTODETECT_REQ.to_le_bytes().to_vec();
    pdu.extend_from_slice(&[0, 0, 0x12, 0x00]);
    pdu.extend_from_slice(&7u16.to_le_bytes());
    pdu.extend_from_slice(&0x08C0u16.to_le_bytes());
    for field in [3u32, 121_320, average_rtt_ms] {
        pdu.extend_from_slice(&field.to_le_bytes());
    }
    remo_core::testing::mcs_indication(remo_core::testing::MSG_CHANNEL, &pdu)
}

/// A redirected login's server has measured nothing yet, and the page hears
/// so before anything else of that login: `round_trip_ms()`,
/// `round_trip_reports()` and `round_trip_requests()` answer the current
/// login's `undefined`, 0 and 0, not the first server's numbers, which a
/// server that never measures left standing for the whole session (R1-01 in
/// docs/audit/2026-11-06-release-review/). Core's login tells the network
/// sink each login's counts start at 0 before it reads anything
/// (`LoginOptions::network_sink`), and this is that word reaching the page
/// through `run`, after grd's handover.
#[test]
fn a_redirected_login_tells_the_page_its_server_has_measured_nothing_yet() {
    let mut script = Script::with_nla();
    script.msg_channel = Some(remo_core::testing::MSG_CHANNEL);
    let mut first = script.complete();
    first.extend(round_trip_request());
    first.extend(network_result(950));
    first.extend(same_credentials_redirect());
    let (_first, transport) = Harness::new(&first);
    // The redirected login's server says nothing of the network, and hangs
    // up once it is in.
    let (second, next) = leg(&[]);
    second.hang_up();
    let page = Page::default();
    page.queue(next);
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(page.reconnects.get(), 1, "the redirect was followed");
    let networks = page.networks.borrow();
    assert!(
        networks.contains(&(Some(950), 1, 1)),
        "the first server's result reached the page: {networks:?}"
    );
    assert_eq!(
        networks.last(),
        Some(&(None, 0, 0)),
        "the redirected login's own, nothing heard yet: {networks:?}"
    );
    drop(controller);
}

#[test]
fn a_pointer_change_reaches_the_page() {
    let (server, transport) = leg(&fastpath_pointer_hide());
    server.hang_up();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert!(
        page.calls().contains(&Call::Pointer("hide".into())),
        "the page hides the cursor the server hid: {:?}",
        page.calls()
    );
    drop(controller);
}

#[test]
fn a_resize_and_an_h264_frame_reach_the_page_in_that_order() {
    // The browser's own path: it passes no AVC decoder, so a frame off the
    // graphics pipeline crosses to the page as H.264 for WebCodecs. The
    // resize comes first, because the page has to size the canvas and
    // restart its decoder before the frames drawn at the new size (WASM-08).
    let mut after = gfx_channel_open();
    after.extend(gfx_reset_graphics(1024, 768));
    after.extend(gfx_h264_key_frame());
    let (server, transport) = leg(&after);
    server.hang_up();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    let (left, top) = H264_FRAME_ORIGIN;
    // The script's one monitor is a TS_MONITOR_DEF of zeros: inclusive
    // bounds (0, 0)-(0, 0), one pixel. With no layout asked for, the parts
    // are the server's monitors, so the page is told of that one pixel.
    let one_pixel = DesktopPart {
        origin: (0, 0),
        size: (1, 1),
    };
    // That pixel does not hold the 64x64 surface's origin, so the picture
    // is no part's and is cut to the desktop, inside which it lies whole.
    let painted = PictureClip {
        part: None,
        area: DesktopPart {
            origin: (i32::from(left), i32::from(top)),
            size: (64, 64),
        },
    };
    assert_eq!(
        page.calls(),
        [
            Call::Status("connected".into(), String::new()),
            Call::Resize(1024, 768, vec![Some(one_pixel)]),
            Call::H264(
                i32::from(left),
                i32::from(top),
                true,
                H264_KEY_FRAME.len(),
                Some(painted)
            ),
            Call::Status("closed".into(), "RDP event error: Connection closed".into()),
        ]
    );
    drop(controller);
}

#[test]
fn audio_reaches_the_page_in_the_format_the_server_offered() {
    let mut after = rdpsnd_formats();
    after.extend(rdpsnd_wave(&[1, 2, 3, 4]));
    let (server, transport) = leg(&after);
    server.hang_up();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert!(
        page.calls().contains(&Call::Audio(
            AUDIO_SAMPLE_RATE,
            u32::from(AUDIO_CHANNELS),
            u32::from(AUDIO_BITS_PER_SAMPLE),
            4
        )),
        "the page plays what the server sent: {:?}",
        page.calls()
    );
    drop(controller);
}

const WAVE_FORMAT_PCM: u16 = 0x0001;
const WAVE_FORMAT_ADPCM: u16 = 0x0002;
/// The dynamic channel id the scripted server opens audio on, in the
/// one-byte form of the DVC header's cbChId (MS-RDPEDYC 2.2.1).
const AUDIO_DVC_ID: u8 = 7;

/// A Server Audio Formats PDU (MS-RDPEA 2.2.2.1), version 8, offering one
/// 16-bit stereo format at 44.1 kHz tagged `tag`: PCM is one this client
/// takes, ADPCM one it does not, so its answer lists none.
fn server_audio_formats(tag: u16) -> Vec<u8> {
    let mut body = vec![0u8; 14]; // dwFlags, dwVolume, dwPitch, wDGramPort
    body.extend_from_slice(&1u16.to_le_bytes()); // wNumberOfFormats
    body.push(0); // cLastBlockConfirmed
    body.extend_from_slice(&8u16.to_le_bytes()); // wVersion
    body.push(0); // bPad
    body.extend_from_slice(&tag.to_le_bytes());
    body.extend_from_slice(&2u16.to_le_bytes()); // nChannels
    body.extend_from_slice(&44_100u32.to_le_bytes());
    body.extend_from_slice(&176_400u32.to_le_bytes());
    body.extend_from_slice(&4u16.to_le_bytes()); // nBlockAlign
    body.extend_from_slice(&16u16.to_le_bytes()); // wBitsPerSample
    body.extend_from_slice(&0u16.to_le_bytes()); // cbSize
    let mut pdu = vec![0x07, 0]; // SNDC_FORMATS, bPad
    pdu.extend_from_slice(&(body.len() as u16).to_le_bytes());
    pdu.extend_from_slice(&body);
    pdu
}

/// A DYNVC_CREATE_REQ (MS-RDPEDYC 2.2.2.1) for `AUDIO_PLAYBACK_DVC`, the
/// channel gnome-remote-desktop plays over.
fn open_audio_dvc() -> Vec<u8> {
    let mut p = vec![0x10, AUDIO_DVC_ID];
    p.extend_from_slice(b"AUDIO_PLAYBACK_DVC\0");
    static_channel(DRDYNVC_CHANNEL, &p)
}

/// `pdu` in a DYNVC_DATA (2.2.3.2) on the audio dynamic channel.
fn on_audio_dvc(pdu: &[u8]) -> Vec<u8> {
    let mut p = vec![0x30, AUDIO_DVC_ID];
    p.extend_from_slice(pdu);
    static_channel(DRDYNVC_CHANNEL, &p)
}

/// The calls that say how the session stands and what it plays: every
/// status and every audio block, in order.
fn statuses_and_sound(page: &Page) -> Vec<Call> {
    page.calls()
        .into_iter()
        .filter(|call| matches!(call, Call::Status(..) | Call::Audio(..)))
        .collect()
}

/// R3-11, RD-14 (docs/audit/2026-11-06-release-review/): the page drew the
/// speaker on from what Connect asked for, whether or not the server ever
/// agreed a format. Core says when one is (`RdpEvent::AudioAgreed`), and the
/// page hears it as `onStatus('audio', 'agreed')`, after the login's
/// `connected` and before the sound played in the format agreed.
#[test]
fn an_audio_format_agreed_reaches_the_page_before_its_sound() {
    let mut after = rdpsnd_formats();
    after.extend(rdpsnd_wave(&[1, 2, 3, 4]));
    let (server, transport) = leg(&after);
    server.hang_up();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        statuses_and_sound(&page),
        [
            Call::Status("connected".into(), String::new()),
            Call::Status("audio".into(), "agreed".into()),
            Call::Audio(
                AUDIO_SAMPLE_RATE,
                u32::from(AUDIO_CHANNELS),
                u32::from(AUDIO_BITS_PER_SAMPLE),
                4
            ),
            Call::Status("closed".into(), "RDP event error: Connection closed".into()),
        ]
    );
    drop(controller);
}

/// gnome-remote-desktop plays over `AUDIO_PLAYBACK_DVC`. Its agreement
/// reaches the page, and so does its end, `onStatus('audio', 'none')`, when
/// the channel closes and takes the list with it (MS-RDPEDYC 2.2.4).
#[test]
fn an_audio_dynamic_channel_closing_tells_the_page_none_is_agreed() {
    let mut after = open_audio_dvc();
    after.extend(on_audio_dvc(&server_audio_formats(WAVE_FORMAT_PCM)));
    after.extend(static_channel(DRDYNVC_CHANNEL, &[0x40, AUDIO_DVC_ID]));
    let (server, transport) = leg(&after);
    server.hang_up();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        page.statuses(),
        [
            ("connected".to_string(), String::new()),
            ("audio".to_string(), "agreed".to_string()),
            ("audio".to_string(), "none".to_string()),
            (
                "closed".to_string(),
                "RDP event error: Connection closed".to_string()
            ),
        ]
    );
    drop(controller);
}

/// A server that offers no format this client takes agrees none, and the
/// page is told nothing: it shows sound as not set up from the login on,
/// though the login asked for it.
#[test]
fn a_server_that_agrees_no_format_tells_the_page_nothing() {
    let (server, transport) = leg(&static_channel(
        RDPSND_CHANNEL,
        &server_audio_formats(WAVE_FORMAT_ADPCM),
    ));
    server.hang_up();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        page.statuses(),
        [
            ("connected".to_string(), String::new()),
            (
                "closed".to_string(),
                "RDP event error: Connection closed".to_string()
            ),
        ]
    );
    assert!(
        sent_on_channel(&server.sent(), RDPSND_CHANNEL)
            .iter()
            .any(|chunk| chunk.data.first() == Some(&0x07)),
        "the server's list was answered all the same"
    );
    drop(controller);
}

/// Each login's agreement is its own: a redirected login is a new session
/// on the server, which says its own after its `connected`, and the page
/// forgets the last one at `redirecting`, as it forgets the clipboard's
/// channel there.
#[test]
fn a_redirected_login_says_its_own_agreement() {
    let mut first = rdpsnd_formats();
    first.extend(same_credentials_redirect());
    let (_first, transport) = leg(&first);
    let (second, next) = leg(&rdpsnd_formats());
    second.hang_up();
    let page = Page::default();
    page.queue(next);
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        page.statuses(),
        [
            ("connected".to_string(), String::new()),
            ("audio".to_string(), "agreed".to_string()),
            ("redirecting".to_string(), TARGET.to_string()),
            ("connected".to_string(), String::new()),
            ("audio".to_string(), "agreed".to_string()),
            (
                "closed".to_string(),
                "RDP event error: Connection closed".to_string()
            ),
        ]
    );
    drop(controller);
}

/// A session host asks, so the page hears it and can keep the identity it
/// made up; a login with none refuses the server and says nothing.
#[test]
fn a_server_that_asks_for_a_licence_is_said_to_the_page() {
    for known in [true, false] {
        let mut bytes = Script::default().until_joined();
        let ask =
            include_bytes!("../../remo-core/src/protocol/lic/spec/server_license_request.bin");
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &[&[0x80, 0, 0, 0], &ask[..]].concat(),
        ));
        let (server, transport) = Harness::new(&bytes);
        server.hang_up();
        let page = Page::default();
        let mut asked = request(1280, 800, 100);
        asked.license_device = known.then(|| LicenseDevice {
            hardware: [7; 16],
            name: "remo-070707".into(),
        });
        let (controller, input_rx) = input_channel();
        let (login_tx, _login_rx) = futures_channel::oneshot::channel();
        block_on(run(
            transport,
            PROXY_URL.into(),
            asked.session_login().expect("one desktop"),
            input_rx,
            login_tx,
            page.clone(),
        ));
        drop(controller);
        let heard: &[LicenseNews] = if known { &[LicenseNews::Asked] } else { &[] };
        assert_eq!(*page.licenses.borrow(), heard);
        let ended = page.statuses().pop().expect("an end").1;
        assert_eq!(
            ended.contains("has no device to ask for one with"),
            !known,
            "{ended}"
        );
    }
}

#[test]
fn a_login_that_fails_is_reported_to_the_page_and_to_the_promise() {
    // A peer that accepts the connection and hangs up during the sequence.
    let (server, transport) = Harness::new(&[]);
    server.hang_up();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, mut login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    let reason = page.closed_with();
    assert_eq!(reason, "Connection closed");
    assert_eq!(
        login_rx.try_recv(),
        Ok(Some(Err(reason))),
        "the promise rejects with the same text the page shows"
    );
    assert_eq!(
        page.statuses(),
        [("closed".to_string(), "Connection closed".to_string())],
        "a login that failed never reports the session connected"
    );
    assert_eq!(page.ends().last().map(|e| e.kind), Some(EndKind::Server));
    drop(controller);
}

/// COR-006 (D-11, D-7): a server that says why in a Set Error Info PDU
/// before it hangs up ends the session with its reason in the text and
/// `server` as the kind, the code and the specification's words beside it.
#[test]
fn a_server_that_said_why_ends_the_session_with_its_reason_and_kind() {
    let share_id = Script::with_nla().share_id;
    let logoff = mcs_indication(
        IO_CHANNEL,
        &data_pdu(share_id, 0x2F, &0x0000_000Cu32.to_le_bytes()),
    );
    let (server, transport) = leg(&logoff);
    server.hang_up();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    let reason = remo_core::ErrorInfo(0x0C).to_string();
    assert_eq!(
        page.closed_with(),
        format!("RDP event error: the server ended the session: {reason}")
    );
    assert_eq!(
        page.ends(),
        [EndStatus {
            kind: EndKind::Server,
            code: Some(0x0C),
            reason
        }]
    );
    drop(controller);
}

/// D-7: a socket that was cut (the browser's 1006, no Close frame) ends the
/// session as `lost`, with the code, which is what the page reconnects on;
/// the text still carries the code for a page from before the kind.
#[test]
fn a_socket_cut_ends_the_session_as_lost_with_its_code() {
    let (server, transport) = leg(&fastpath_bitmap());
    server.hang_up();
    let page = Page::default();
    *page.close.borrow_mut() = Some(WsClose {
        code: 1006,
        reason: String::new(),
    });
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        page.ends(),
        [EndStatus {
            kind: EndKind::Lost,
            code: Some(1006),
            reason: String::new()
        }]
    );
    drop(controller);
}

#[test]
fn a_login_the_server_never_answers_ends_on_the_deadline() {
    // The script covers nothing, so the login parks; the page's deadline is
    // what ends it (WASM-14).
    let (_server, transport) = Harness::new(&[]);
    let page = Page::default();
    page.deadline_is_due.set(true);
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    let reason = page.closed_with();
    assert!(
        reason.starts_with("IO error: login timed out after"),
        "unexpected reason {reason:?}"
    );
    drop(controller);
}

#[test]
fn freeing_the_controller_closes_the_session_without_a_reason() {
    let (_server, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    // What JS does with `controller.free()`: the input queue closes, and the
    // task reads that as the user's own disconnect.
    drop(controller);

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        page.statuses(),
        [
            ("connected".to_string(), String::new()),
            ("closed".to_string(), String::new()),
        ],
        "only a user disconnect closes without a reason"
    );
}

/// How many frames the client sends during the connection sequence, so a
/// test can look at what it sent after it. Measured rather than written
/// down: what the sequence sends is core's business, not this test's.
fn login_frame_count() -> usize {
    let (server, transport) = leg(&[]);
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    drop(controller);
    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        Page::default(),
    ));
    server.sent().len()
}

#[test]
fn queued_input_is_sent_and_the_user_disconnect_is_still_reported() {
    // The queue closes while it still holds events, which is the ordinary
    // case: the user was typing or moving the mouse when the page freed the
    // controller. Draining it must not lose the disconnect.
    let login_frames = login_frame_count();
    let (server, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    // Queued once the session is up: what is queued during a login is
    // decision 7's, below.
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");

    controller.key_down(0, 0x1E);
    controller.key_up(0, 0x1E);
    controller.sync(0x02);
    controller.mouse_move(10, 20);
    controller.mouse_move(11, 21);
    controller.mouse_button(1, true, 11, 21);
    controller.mouse_wheel(-120);
    controller.mouse_hwheel(120);
    controller.request_keyframe();
    drop(controller);
    assert!(poll_once(&mut task).is_ready(), "the closed queue ends it");

    assert_eq!(
        page.statuses().last().expect("a status"),
        &("closed".to_string(), String::new()),
        "a disconnect that arrives with input queued is still a disconnect"
    );
    // Nine events: the two consecutive mouse moves sent as one, the
    // horizontal wheel dropped unsent (the scripted server's Input
    // Capability Set, the spec's 0x0035, has no TS_INPUT_FLAG_MOUSE_HWHEEL,
    // and MS-RDPBCGR 2.2.8.1.1.3.1.1.3 forbids sending it then: COR-005),
    // and the force refresh sending a Suppress Output pair rather than one
    // PDU.
    assert_eq!(server.sent().len() - login_frames, 8);
}

#[test]
fn input_sent_while_the_session_is_live_reaches_the_server() {
    // The queue is drained but stays open, which is the case the disconnect
    // fix must not swallow: the loop goes back to waiting on both.
    let login_frames = login_frame_count();
    let (server, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    // Queued once the session is up: what is queued during a login is
    // decision 7's, below.
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    controller.key_down(0, 0x1E);
    controller.mouse_move(1, 2);
    controller.mouse_move(3, 4);
    assert!(
        poll_once(&mut task).is_pending(),
        "the session is up and waiting on the server and the queue"
    );
    assert_eq!(
        server.sent().len() - login_frames,
        2,
        "the key and one move: the second move replaced the first"
    );

    // Still open, so the disconnect is still read off `next()`.
    drop(controller);
    assert!(poll_once(&mut task).is_ready(), "the closed queue ends it");
    assert_eq!(
        page.statuses().last().expect("a status"),
        &("closed".to_string(), String::new())
    );
}

/// One program in place of a desktop
/// (docs/design/2026-12-28-one-program-in-the-tab.md): what becomes of it
/// reaches the page, and its Start again reaches the server.
#[test]
fn the_pages_program_starts_closes_and_starts_again() {
    let mut script = Script::with_nla();
    script.programs = Some(0x81);
    script.channels = vec![DRDYNVC_CHANNEL, RAIL_CHANNEL];
    let (server, transport) = Harness::new(&script.complete());
    let mut options = remo_core::testing::options();
    options.audio = false;
    options.program = Program::new("notepad", "").ok();
    let login = SessionLogin::without_layout(options).expect("no layout");
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        login,
        input_rx,
        login_tx,
        page.clone(),
    ));
    for bytes in [
        rail_handshake(),
        program_windows(&[]),
        program_result(0),
        program_windows(&[7]),
        program_windows(&[]),
    ] {
        server.push(&bytes);
    }
    let mut turn = || {
        for _ in 0..8 {
            assert!(
                poll_once(&mut task).is_pending(),
                "the session goes on: {:?}",
                page.calls()
            );
        }
    };
    turn();
    let said = |word: &str| Call::Status("program".into(), word.into());
    assert_eq!(
        statuses_and_sound(&page)[1..],
        [said("started"), said("shown"), said("closed")]
    );
    let asked = || {
        sent_on_channel(&server.sent(), RAIL_CHANNEL)
            .iter()
            .filter(|chunk| chunk.data.starts_with(&[1, 0]))
            .count()
    };
    assert_eq!(asked(), 1);
    assert!(controller.start_program());
    turn();
    assert_eq!(asked(), 2);
}

/// The page's printer (docs/design/2026-12-27-printing-to-this-computer.md):
/// a Client Drive Device List Remove (MS-RDPEFS 2.2.3.2) for device `id`.
fn printer_removed(id: u8) -> Vec<u8> {
    vec![0x72, 0x44, 0x4d, 0x44, 1, 0, 0, 0, id, 0, 0, 0]
}

/// A Device I/O Request (MS-RDPEFS 2.2.1.4) for the printer `id`.
fn printer_request(id: u32, file: u32, major: u32, body: &[u8]) -> Vec<u8> {
    let mut message = vec![0x72, 0x44, 0x52, 0x49];
    for field in [id, file, 0, major, 0] {
        message.extend_from_slice(&u32::to_le_bytes(field));
    }
    message.extend_from_slice(body);
    message
}

/// The printer the page shares is announced, one shared after it takes its
/// place, what is printed on it reaches the page in order, and one taken
/// away in the middle of a job fails that job at once.
#[test]
fn the_pages_printer_is_announced_and_its_jobs_reach_the_page() {
    const RDPDR_CHANNEL: u16 = 1011;
    let mut script = Script::with_nla();
    script.channels.push(RDPDR_CHANNEL);
    let mut bytes = script.complete();
    // The initialization (MS-RDPEFS 3.2.5.1): announce, client id, logon.
    for message in [
        &[0x72u8, 0x44, 0x6e, 0x49, 1, 0, 12, 0, 7, 0, 0, 0][..],
        &[0x72, 0x44, 0x43, 0x43, 1, 0, 12, 0, 7, 0, 0, 0],
        &[0x72, 0x44, 0x4c, 0x55],
    ] {
        bytes.extend(static_channel(RDPDR_CHANNEL, message));
    }
    let (server, transport) = Harness::new(&bytes);
    let mut options = remo_core::testing::options();
    options.printer = true;
    let login = SessionLogin::without_layout(options).expect("no layout");
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        login,
        input_rx,
        login_tx,
        page.clone(),
    ));
    let mut turn = || {
        for _ in 0..8 {
            assert!(poll_once(&mut task).is_pending(), "the session goes on");
        }
    };
    let printer_sent = || -> Vec<Vec<u8>> {
        sent_on_channel(&server.sent(), RDPDR_CHANNEL)
            .into_iter()
            .map(|chunk| chunk.data)
            .collect()
    };
    turn();
    let before = printer_sent().len();

    assert!(controller.share_printer(1, "remo"));
    assert!(controller.share_printer(2, "remo"));
    turn();
    let sent = printer_sent().split_off(before);
    assert_eq!(sent.len(), 3, "announced, taken away, announced again");
    assert_eq!(sent[0][12..16], [1, 0, 0, 0], "device 1");
    assert_eq!(sent[1], printer_removed(1));
    assert_eq!(sent[2][12..16], [2, 0, 0, 0], "device 2");

    let mut part = 7u32.to_le_bytes().to_vec();
    part.extend_from_slice(&[0; 28]);
    part.extend_from_slice(b"hunter2");
    for message in [
        vec![0x72, 0x44, 0x72, 0x64, 2, 0, 0, 0, 0, 0, 0, 0],
        printer_request(2, 0, 0, &[0; 32]),
        printer_request(2, 1, 4, &part),
        printer_request(2, 1, 2, &[0; 32]),
        printer_request(2, 0, 0, &[0; 32]),
    ] {
        server.push(&static_channel(RDPDR_CHANNEL, &message));
    }
    turn();
    assert!(controller.unshare_printer());
    turn();
    let devices: Vec<DeviceReport> = page
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Device(report) => Some(report),
            _ => None,
        })
        .collect();
    assert_eq!(
        devices,
        [
            PrinterEvent::Accepted,
            PrinterEvent::Started { job: 1 },
            PrinterEvent::Data {
                job: 1,
                bytes: b"hunter2".to_vec().into(),
            },
            PrinterEvent::Ended { job: 1 },
            PrinterEvent::Started { job: 2 },
            PrinterEvent::Failed {
                job: 2,
                why: JobFailure::Removed,
            },
        ]
        .map(DeviceReport::Printer)
    );
    assert_eq!(printer_sent().last(), Some(&printer_removed(2)));
}

/// The folder the page shares: what the server asks of it reaches the page
/// as a question, and a file's bytes leave as the proxy's answers say the
/// line takes them, a key pressed meanwhile between them. One shared after
/// it takes its place, and an answer for the one before is nobody's.
#[test]
fn the_pages_folder_is_asked_and_its_files_leave_at_the_lines_pace() {
    const RDPDR_CHANNEL: u16 = 1011;
    const SIZE: u32 = 200_000;
    let mut script = Script::with_nla();
    script.channels.push(RDPDR_CHANNEL);
    let mut bytes = script.complete();
    for message in [
        &[0x72u8, 0x44, 0x6e, 0x49, 1, 0, 12, 0, 7, 0, 0, 0][..],
        &[0x72, 0x44, 0x43, 0x43, 1, 0, 12, 0, 7, 0, 0, 0],
        &[0x72, 0x44, 0x4c, 0x55],
    ] {
        bytes.extend(static_channel(RDPDR_CHANNEL, message));
    }
    let (server, transport) = Harness::new(&bytes);
    let mut options = remo_core::testing::options();
    options.drive = true;
    let login = SessionLogin::without_layout(options).expect("no layout");
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        login,
        input_rx,
        login_tx,
        page.clone(),
    ));
    let mut turn = || {
        for _ in 0..60 {
            assert!(poll_once(&mut task).is_pending(), "the session goes on");
        }
    };
    let sent = || sent_on_channel(&server.sent(), RDPDR_CHANNEL);
    let ask = |page: &Page| match page.calls().last() {
        Some(Call::Device(DeviceReport::Drive {
            drive: 4,
            event: DriveEvent::Ask { ask, what },
        })) => (*ask, what.clone()),
        other => panic!("not the folder's question: {other:?}"),
    };
    let entry = |size: u32| {
        DriveAnswer::Found(DriveEntry {
            name: "a".into(),
            folder: false,
            size: size.into(),
            modified: 0,
        })
    };
    let answer = |drive, ask, answer| {
        assert!(controller.queue_device(InputEvent::DriveAnswer { drive, ask, answer }));
    };
    turn();
    assert!(controller.share_drive(3, "work"));
    assert!(controller.share_drive(4, "work"));
    // A Create of `\\a` with FILE_OPEN (MS-RDPEFS 2.2.1.4.1).
    let mut create = vec![0; 20];
    for field in [1u32, 0, 6] {
        create.extend_from_slice(&field.to_le_bytes());
    }
    create.extend_from_slice(&[b'\\', 0, b'a', 0, 0, 0]);
    turn();
    let request = |file, major, body: &[u8]| {
        server.push(&static_channel(
            RDPDR_CHANNEL,
            &printer_request(4, file, major, body),
        ));
    };
    request(0, 0, &create);
    turn();
    let (number, what) = ask(&page);
    let DriveAsk::Find { file, path } = what else {
        panic!("{what:?}");
    };
    assert_eq!(path.names(), ["a"]);
    let before = sent().len();
    answer(3, number, entry(1));
    turn();
    assert_eq!(sent().len(), before, "another folder's answer");
    // The server reads once it has the file, and the loop takes an answer
    // and a message waiting together in either order.
    answer(4, number, entry(SIZE));
    turn();
    let mut read = SIZE.to_le_bytes().to_vec();
    read.extend_from_slice(&[0; 28]);
    request(file, 3, &read);
    turn();
    let (number, _) = ask(&page);

    // 200,020 bytes are 13 parts of 16,000. Four leave, a ping behind
    // each, and no more until the proxy has answered.
    let (before, pings) = (sent().len(), page.pings.borrow().len());
    page.now.set(Duration::from_millis(1_000));
    let bytes = DeviceBytes(vec![7; SIZE as usize]);
    answer(4, number, DriveAnswer::Read(bytes));
    turn();
    assert_eq!(sent().len() - before, 40);
    assert_eq!(page.pings.borrow().len() - pings, 4);
    // A key goes at once, between the parts of the file.
    let frames = server.sent().len();
    controller.key_down(0, 0x1E);
    turn();
    assert_eq!(server.sent().len(), frames + 1);
    // Each answer lets the next go, and a line shown to be quick more.
    let mut answers = 0;
    while sent().len() - before < 126 {
        answers += 1;
        assert!(answers < 40, "the file does not come through");
        let asked = page.now.get();
        page.now.set(asked + Duration::from_millis(10));
        page.path.set(PathSeen {
            answers,
            asked: Some(asked),
            round_trip: Some(Duration::from_millis(10)),
        });
        turn();
    }
    let chunks = sent().split_off(before);
    assert_eq!(chunks.len(), 126, "125 whole chunks and one of 20 bytes");
    assert_eq!(
        chunks.iter().map(|chunk| chunk.data.len()).sum::<usize>(),
        20 + SIZE as usize
    );
    // The parts gone, nothing is asked or waited for any more.
    assert!(controller.unshare_drive(3), "one no longer there");
    turn();
    assert_eq!(sent().len(), before + 126);
    assert!(controller.unshare_drive(4));
    turn();
    assert_eq!(
        sent().last().map(|c| c.data.clone()),
        Some(printer_removed(4))
    );
    assert_eq!(
        page.calls().last(),
        Some(&Call::Device(DeviceReport::Drive {
            drive: 4,
            event: DriveEvent::Closed { file }
        }))
    );
}

/// A session whose login asked for no printer refuses one to the page, and
/// goes on.
#[test]
fn a_printer_the_session_has_no_channel_for_is_refused_to_the_page() {
    let (_server, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    assert!(controller.share_printer(1, "remo"));
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    assert!(
        matches!(
            page.calls().last(),
            Some(Call::Device(DeviceReport::PrinterRefused { reason }))
                if reason.contains("no channel for a printer")
        ),
        "{:?}",
        page.calls().last()
    );
}

/// A keystroke the socket would not take is dropped and the session goes
/// on, so its line is a `warn`: `error` is for what ends the session
/// (CLAUDE.md, "Logging conventions"; decided 2026-10-02).
#[test]
fn a_send_that_fails_is_reported_without_ending_the_session() {
    captured_log::install();
    let login_frames = login_frame_count();
    let (server, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");

    // The socket breaks under an input event. A keystroke that cannot be
    // sent is logged and dropped; ending the session on it would throw away
    // a connection the server may still be using.
    server.break_sends();
    controller.key_down(0, 0x1E);
    assert!(
        poll_once(&mut task).is_pending(),
        "a send that failed does not end the session"
    );
    assert_eq!(
        server.sent().len(),
        login_frames,
        "the failed send put nothing on the wire"
    );
    let records = captured_log::records();
    assert!(
        records
            .iter()
            .any(|(level, line)| *level == log::Level::Warn && line.starts_with("input not sent: ")),
        "{records:?}"
    );
    assert!(
        records.iter().all(|(level, _)| *level != log::Level::Error),
        "{records:?}"
    );

    drop(controller);
    assert!(poll_once(&mut task).is_ready());
    assert_eq!(
        page.statuses().last().expect("a status"),
        &("closed".to_string(), String::new())
    );
}

/// What the loop logs, for the one test that asserts on a level. Kept to
/// this test binary: the logger is process-wide, so it is installed once,
/// and the records are per thread, because the harness runs tests on several
/// threads at once and `run` is driven on the test's own by `block_on` and
/// `poll_once`.
mod captured_log {
    use log::{Level, LevelFilter, Log, Metadata, Record};
    use std::cell::RefCell;
    use std::sync::Once;

    thread_local! {
        static RECORDS: RefCell<Vec<(Level, String)>> = const { RefCell::new(Vec::new()) };
    }

    struct Capture;

    impl Log for Capture {
        fn enabled(&self, _: &Metadata) -> bool {
            true
        }

        fn log(&self, record: &Record) {
            RECORDS.with(|r| {
                r.borrow_mut()
                    .push((record.level(), record.args().to_string()));
            });
        }

        fn flush(&self) {}
    }

    static CAPTURE: Capture = Capture;
    static INSTALL: Once = Once::new();

    /// Install the logger, once, and clear this thread's records. Nothing
    /// else in this binary installs one; if something did, the records
    /// would stay empty and a test looking for a line would fail rather
    /// than pass.
    pub fn install() {
        INSTALL.call_once(|| {
            let _ = log::set_logger(&CAPTURE);
            // Everything, `trace` included: the tests tell `warn` from
            // `error`, read the task's own `debug` and `info` lines, and
            // look for clipboard text in every record at every level.
            log::set_max_level(LevelFilter::Trace);
        });
        RECORDS.with(|r| r.borrow_mut().clear());
    }

    /// Every record this thread logged since `install`.
    pub fn records() -> Vec<(Level, String)> {
        RECORDS.with(|r| r.borrow().clone())
    }
}

/// A desktop size the session cannot ask for leaves the session running,
/// and the page learns whether a request landed from whether a resize comes
/// back (MS-RDPEDISP has no acknowledgement). So the refusal is a `warn`
/// that names the request, and `error` stays for what ends a session
/// (CLAUDE.md, "Logging conventions").
#[test]
fn a_desktop_size_the_session_cannot_ask_for_is_a_warning() {
    captured_log::install();
    let (_server, transport) = leg_without_dynamic_channels();
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");

    // The server gave drdynvc no channel, so display control can never
    // open, and core refuses; one that has not opened yet would be held.
    controller.request_desktop_size(1280, 800, 200);
    assert!(
        poll_once(&mut task).is_pending(),
        "a refused request does not end the session"
    );
    let records = captured_log::records();
    assert!(
        records
            .iter()
            .any(|(level, line)| *level == log::Level::Warn
                && line.starts_with("desktop size request for 1280x800 not sent: ")),
        "{records:?}"
    );
    assert!(
        records.iter().all(|(level, _)| *level != log::Level::Error),
        "{records:?}"
    );

    drop(controller);
    assert!(poll_once(&mut task).is_ready());
    assert_eq!(
        page.statuses().last().expect("a status"),
        &("closed".to_string(), String::new())
    );
}

#[test]
fn a_server_redirection_opens_a_new_connection_and_logs_in_again() {
    let (_first, transport) = leg(&same_credentials_redirect());
    let (second, next) = leg(&[]);
    second.hang_up();
    let page = Page::default();
    page.queue(next);
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(page.reconnects.get(), 1, "one new transport was asked for");
    assert_eq!(
        page.statuses(),
        [
            ("connected".to_string(), String::new()),
            ("redirecting".to_string(), TARGET.to_string()),
            ("connected".to_string(), String::new()),
            (
                "closed".to_string(),
                "RDP event error: Connection closed".to_string()
            ),
        ]
    );
    let connection_request = &second.sent()[0];
    assert!(
        contains(connection_request, TOKEN),
        "the second login carries the redirection's routing token"
    );
    // What a rejoin of this session carries: the last login's token.
    assert_eq!(*page.tokens.borrow(), [None, Some(TOKEN.to_vec())]);
    drop(controller);
}

/// The RedirectionGuid grd's handover carries, as UTF-16 base64 with its
/// NUL, and its one-time credential.
const GUID: &[u8] = b"Q\0U\0I\0D\0=\0\0\0";
const ONE_TIME_USER: &str = "otu-zq7x";
const ONE_TIME_PASSWORD: &str = "otp";

/// The first leg of a handover with RDSTLS credentials, the second leg as
/// `second` scripts it, and the page that ran both with `policy`.
fn handover_under(policy: Option<PolicyKind>, second: &Script) -> (Harness, Page) {
    let (_first, transport) = leg(&redirection_with_guid(
        0x42,
        TOKEN,
        ONE_TIME_USER,
        ONE_TIME_PASSWORD,
        GUID,
    ));
    let (server, next) = Harness::new(&second.complete());
    server.hang_up();
    let page = Page::default();
    page.policy.set(policy);
    page.queue(next);
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    drop(controller);
    (server, page)
}

/// D2 of docs/design/2026-10-21-rejoin-after-a-drop.md: after a connection
/// whose certificate was checked, the redirected login asks for RDSTLS and,
/// when the server selects it, signs in with the redirect's GUID, one-time
/// user and Password as they came.
#[test]
fn a_redirect_after_a_checked_connection_signs_in_over_rdstls() {
    for policy in [PolicyKind::Roots, PolicyKind::Pins] {
        let rdstls = Script {
            protocol: Some(PROTOCOL_RDSTLS),
            ..Script::default()
        };
        let (second, page) = handover_under(Some(policy), &rdstls);
        let sent = second.sent();
        assert_eq!(&sent[0][sent[0].len() - 4..], &[7, 0, 0, 0], "{policy:?}");
        let password: Vec<u8> = ONE_TIME_PASSWORD
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let request = build_authentication_request(GUID, ONE_TIME_USER, DOMAIN, &password)
            .expect("a request");
        assert_eq!(sent[1], request.as_slice(), "{policy:?}");
        assert_eq!(
            page.statuses()
                .iter()
                .filter(|(state, _)| state == "connected")
                .count(),
            2,
            "{policy:?}"
        );
    }
}

/// D3: never RDSTLS after a connection whose certificate was not checked,
/// nor one whose policy is not known; the redirected login asks for TLS and
/// CredSSP alone and signs in as the person.
#[test]
fn a_redirect_after_an_unchecked_connection_signs_in_over_credssp() {
    for policy in [Some(PolicyKind::Insecure), None] {
        let (second, page) = handover_under(policy, &Script::with_nla());
        let sent = second.sent();
        assert_eq!(&sent[0][sent[0].len() - 4..], &[3, 0, 0, 0], "{policy:?}");
        assert!(
            sent[1..4].iter().all(|f| f[0] == 0x30),
            "TSRequests, {policy:?}"
        );
        assert_eq!(
            page.statuses()
                .iter()
                .filter(|(state, _)| state == "connected")
                .count(),
            2,
            "{policy:?}"
        );
    }
}

/// A redirected login lost on the way still leaves the redirect's token:
/// grd knows the session by it, and the page's next attempt rejoins with it
/// (D5 of docs/design/2026-10-21-rejoin-after-a-drop.md).
#[test]
fn a_redirected_login_that_is_lost_leaves_the_redirects_token() {
    let (_first, transport) = leg(&same_credentials_redirect());
    let page = Page::default();
    page.refuse_reconnect.set(true);
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(page.tokens.borrow().last(), Some(&Some(TOKEN.to_vec())));
    drop(controller);
}

#[test]
fn a_reconnect_the_page_cannot_open_ends_the_session() {
    let (_first, transport) = leg(&same_credentials_redirect());
    let page = Page::default();
    page.refuse_reconnect.set(true);
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        page.closed_with(),
        "reconnect after server redirection failed: websocket closed before open"
    );
    drop(controller);
}

#[test]
fn a_redirected_login_that_fails_is_reported_as_such() {
    let (_first, transport) = leg(&same_credentials_redirect());
    let (second, next) = Harness::new(&[]);
    second.hang_up();
    let page = Page::default();
    page.queue(next);
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        page.closed_with(),
        "redirected login failed: Connection closed"
    );
    drop(controller);
}

/// A Disconnect while a redirect's login is under way ends the task there:
/// the page has freed the controller, so the login it ended is not finished
/// with the person's credential and nothing is sent to its session, where
/// the task used to finish the login and send what was queued first (audit
/// 2026-10-22). The login is dropped, which closes its socket.
#[test]
fn a_disconnect_during_a_redirects_login_ends_it_there() {
    let (first, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    let (second, next) = leg_waiting_for_fontmap(&Script::with_nla());
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(
        poll_once(&mut task).is_pending(),
        "the redirect's login waits"
    );
    let sent = second.sent().len();
    controller.mouse_move(1, 2);
    drop(controller);
    assert!(
        poll_once(&mut task).is_ready(),
        "the task ends without the login"
    );
    assert_eq!(page.closed_with(), "");
    assert_eq!(
        second.sent().len(),
        sent,
        "nothing more went to the session the person ended"
    );
}

#[test]
fn a_disconnect_during_the_first_login_ends_it_there() {
    // COR-002 (docs/audit/2026-10-30-full-review/): the page's Cancel, which
    // closes the queue through `connect`'s AbortSignal, ended nothing until
    // the first login had settled: the task went on through TLS and CredSSP
    // with the typed credential, holding the proxy's slot, for up to the
    // login deadline. The first login is raced against the queue as a
    // redirect's is, and the attempt's promise is answered by the task's
    // end alone.
    let (server, transport) = leg_waiting_for_fontmap(&Script::with_nla());
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, mut login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(
        poll_once(&mut task).is_pending(),
        "the login waits for the FontMap"
    );
    let sent = server.sent().len();
    controller.mouse_move(1, 2);
    drop(controller);
    assert!(
        poll_once(&mut task).is_ready(),
        "the task ends without finishing the login"
    );
    assert_eq!(
        server.sent().len(),
        sent,
        "nothing more went to the server the person left"
    );
    assert!(
        login_rx.try_recv().is_err(),
        "the attempt's promise is told nothing but that the task ended"
    );
    assert_eq!(page.closed_with(), "");
}

#[test]
fn a_server_that_redirects_straight_back_runs_out_of_budget() {
    // REDIRECT-CAP-REGRESSION: every redirection is preceded by a login that
    // worked, so a budget cleared by `RdpEvent::Ready` would never be spent
    // and this loop would never end. Nothing here paints, so nothing clears
    // it and the cap has to fire.
    let (_first, transport) = leg(&same_credentials_redirect());
    let page = Page::default();
    for _ in 0..RedirectBudget::DEFAULT_MAX {
        let (_server, next) = leg(&same_credentials_redirect());
        page.queue(next);
    }
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        page.reconnects.get(),
        RedirectBudget::DEFAULT_MAX,
        "the cap is the number of reconnects, not one more"
    );
    assert_eq!(
        page.closed_with(),
        "giving up after 3 consecutive server redirections"
    );
    drop(controller);
}

#[test]
fn a_session_that_served_the_desktop_gets_a_fresh_budget() {
    // The other half of "consecutive": gnome-remote-desktop hands a client
    // from its system daemon to the per-user session with the same PDU, and
    // that session paints before it redirects. However many such handovers a
    // run sees, none of them is a loop, so none may be refused.
    let handovers = RedirectBudget::DEFAULT_MAX * 3;
    let mut painted_then_redirect = fastpath_bitmap();
    painted_then_redirect.extend(same_credentials_redirect());

    let (_first, transport) = leg(&painted_then_redirect);
    let page = Page::default();
    for _ in 1..handovers {
        let (_server, next) = leg(&painted_then_redirect);
        page.queue(next);
    }
    // The last leg ends the session rather than redirecting again.
    let (last, next) = leg(&[]);
    last.hang_up();
    page.queue(next);
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();

    block_on(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));

    assert_eq!(
        page.reconnects.get(),
        handovers,
        "a handover that painted is never refused"
    );
    assert_eq!(
        page.closed_with(),
        "RDP event error: Connection closed",
        "the run ended on the last leg, not on the budget"
    );
    assert_eq!(
        page.calls()
            .iter()
            .filter(|c| matches!(c, Call::Bitmap(..)))
            .count(),
        handovers as usize,
        "every handover painted once"
    );
    assert_eq!(
        page.painted.borrow().iter().map(|(n, _)| n).sum::<u32>(),
        handovers,
        "and each of those is one picture counted"
    );
    drop(controller);
}

/// A leg whose Connection Confirm advertises EXTENDED_CLIENT_DATA_SUPPORTED
/// (MS-RDPBCGR 2.2.1.2.1), as gnome-remote-desktop's does (flags 0x0b).
/// Without it Client Monitor Data "MUST NOT be sent" and core asks for the
/// primary alone, so a test against the plain script could not tell a layout
/// that went out from one that was never asked for.
fn leg_taking_monitor_data(after: &[u8]) -> (Harness, Scripted) {
    let mut script = Script::with_nla().complete();
    // TPKT's four bytes and the Connection Confirm's seven, then RDP_NEG_RSP:
    // its type, then its flags.
    assert_eq!(script[11], 0x02, "RDP_NEG_RSP is where the script puts it");
    script[12] |= 0x01;
    script.extend_from_slice(after);
    Harness::new(&script)
}

/// The MCS Connect Initial the client sent (T.125, BER tag 0x7F65): the
/// frame that carries the GCC client data blocks, after TPKT's four bytes
/// and X.224's three.
fn connect_initial(sent: &[Vec<u8>]) -> Vec<u8> {
    sent.iter()
        .find(|f| f.first() == Some(&0x03) && f.get(7..9) == Some(&[0x7F, 0x65][..]))
        .expect("the client sent a Connect Initial")
        .clone()
}

/// Every Connect Initial the client sent, one per leg, running `login`
/// through the session loop: over `legs` connections, each but the last
/// ending in a redirection with the same credentials.
fn connect_initials(login: SessionLogin, legs: usize) -> Vec<Vec<u8>> {
    let redirect = same_credentials_redirect();
    let after = |n: usize| -> &[u8] {
        if n + 1 < legs {
            &redirect
        } else {
            &[]
        }
    };
    let mut servers = Vec::new();
    let page = Page::default();
    let (first, transport) = leg_taking_monitor_data(after(0));
    servers.push(first);
    for n in 1..legs {
        let (server, next) = leg_taking_monitor_data(after(n));
        servers.push(server);
        page.queue(next);
    }
    servers.last().expect("one leg at least").hang_up();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    block_on(run(
        transport,
        PROXY_URL.into(),
        login,
        input_rx,
        login_tx,
        page.clone(),
    ));
    drop(controller);
    assert_eq!(
        page.reconnects.get() as usize,
        legs - 1,
        "{:?}",
        page.calls()
    );
    servers.iter().map(|s| connect_initial(&s.sent())).collect()
}

fn request(width: u16, height: u16, scale: u32) -> LoginRequest {
    LoginRequest {
        camera: false,
        microphone: false,
        usb: false,
        printer: false,
        drive: false,
        program: None,
        license_device: None,
        licenses: Vec::new(),
        domain: DOMAIN.into(),
        user: USER.into(),
        password: PASSWORD.into(),
        width,
        height,
        audio: true,
        audio_opus: false,
        scale,
        monitors: None,
        clipboard: None,
        clipboard_controls: ClipboardControls::Strip,
        clipboard_text_limit: remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES,
        rejoin: None,
    }
}

fn monitor(left: i32, top: i32, width: u32, height: u32, scale: u32) -> MonitorRequest {
    MonitorRequest {
        left,
        top,
        width,
        height,
        primary: (left, top) == (0, 0),
        scale,
    }
}

/// A block's header in the GCC client data (MS-RDPBCGR 2.2.1.3.1): its type,
/// little-endian.
const CS_MONITOR: [u8; 2] = [0x05, 0xC0];
const CS_MONITOR_EX: [u8; 2] = [0x08, 0xC0];

/// "Absent or one monitor keeps today's login block byte for byte", against
/// a server that would take monitor data: the options `connect` built before
/// it took `monitors`, the same request through `LoginRequest`, and that
/// request as a one-monitor layout all send the same Connect Initial.
#[test]
fn no_layout_or_one_monitor_sends_the_login_block_a_single_display_always_did() {
    for (width, height, scale) in [(1280, 800, 0), (1280, 800, 100), (2560, 1600, 200)] {
        // What `connect` wrote out itself until it took `monitors`.
        let mut before = LoginOptions::new(
            Credentials {
                domain: DOMAIN.into(),
                user: USER.into(),
                password: PASSWORD.into(),
            },
            width,
            height,
        );
        before.ack_frames_when_decoded = true;
        before.scale =
            DisplayScale::from_ratio(f64::from(scale) / 100.0).filter(|s| s.desktop() != 100);
        let before = SessionLogin::without_layout(before).expect("no layout");
        let before = connect_initials(before, 1);

        let plain = request(width, height, scale).session_login().unwrap();
        let mut one = request(640, 480, 0);
        one.monitors = Some(vec![monitor(0, 0, width.into(), height.into(), scale)]);
        let one = one.session_login().unwrap();

        assert_eq!(
            connect_initials(plain, 1),
            before,
            "{width}x{height} at {scale}%"
        );
        assert_eq!(
            connect_initials(one, 1),
            before,
            "{width}x{height} at {scale}%, one monitor"
        );
        assert!(!contains(&before[0], &CS_MONITOR));
    }
}

/// A layout goes out at login as Client Monitor Data, with Monitor Extended
/// Data for the monitor that has a scale (MS-RDPBCGR 2.2.1.3.6, 2.2.1.3.10),
/// and again on the login that follows a redirection: grd's system daemon
/// hands the session to the user's with one, and the layout has to survive
/// `LoginOptions::follow` or the user's desktop is one monitor.
#[test]
fn a_layout_goes_out_at_login_and_again_after_a_redirection() {
    let mut r = request(640, 480, 0);
    r.monitors = Some(vec![
        monitor(0, 0, 3200, 2000, 200),
        monitor(3200, 0, 1280, 720, 0),
    ]);
    let initials = connect_initials(r.session_login().unwrap(), 2);
    for (leg, initial) in initials.iter().enumerate() {
        // Header, then its length: 4 + 8 + 2 * 20 bytes of two monitors.
        assert!(
            contains(initial, &[CS_MONITOR[0], CS_MONITOR[1], 52, 0]),
            "leg {leg}"
        );
        assert!(contains(initial, &CS_MONITOR_EX), "leg {leg}");
    }
}

fn area(left: i32, top: i32, width: u32, height: u32) -> MonitorArea {
    MonitorArea {
        left,
        top,
        width,
        height,
        primary: (left, top) == (0, 0),
    }
}

fn part(x: i32, y: i32, width: u16, height: u16) -> Option<DesktopPart> {
    Some(DesktopPart {
        origin: (x, y),
        size: (width, height),
    })
}

/// The resizes the page is told of when `login` runs over one leg per entry
/// of `after`, every leg but the last ending in a redirection with the same
/// credentials and the last hung up.
fn resizes(login: SessionLogin, after: &[Vec<u8>]) -> Vec<Call> {
    let redirect = same_credentials_redirect();
    let script = |n: usize| {
        let mut bytes = after[n].clone();
        if n + 1 < after.len() {
            bytes.extend_from_slice(&redirect);
        }
        bytes
    };
    let page = Page::default();
    let (first, transport) = leg_taking_monitor_data(&script(0));
    let mut last = first;
    for n in 1..after.len() {
        let (server, next) = leg_taking_monitor_data(&script(n));
        last = server;
        page.queue(next);
    }
    last.hang_up();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    block_on(run(
        transport,
        PROXY_URL.into(),
        login,
        input_rx,
        login_tx,
        page.clone(),
    ));
    drop(controller);
    assert_eq!(
        page.reconnects.get() as usize,
        after.len() - 1,
        "{:?}",
        page.calls()
    );
    page.calls()
        .into_iter()
        .filter(|c| matches!(c, Call::Resize(..)))
        .collect()
}

/// A server that lists the monitors in another order than they were asked
/// for, and after the redirection serves the primary alone: the two cases in
/// which a layout's parts differ from the server's own list.
fn served_out_of_order_then_primary_alone() -> Vec<Vec<u8>> {
    let primary = area(0, 0, 3200, 2000);
    let right = area(3200, 0, 1280, 720);
    [
        (4480, 2000, vec![right, primary]),
        (3200, 2000, vec![primary]),
    ]
    .into_iter()
    .map(|(width, height, served)| {
        let mut after = gfx_channel_open();
        after.extend(gfx_reset_graphics_with(width, height, &served));
        after
    })
    .collect()
}

/// With a layout, `onResize` gets one part per monitor asked for, in the
/// order asked for and matched by position, and `null` for one the server
/// did not serve; the layout is the session's, so the login after a
/// redirection is matched against it too. This is `connect`'s own path from
/// the page's request to the parts: `LoginRequest::session_login` is what
/// it calls, and a layout it lost would give the server's order instead.
#[test]
fn a_layout_gets_one_part_per_monitor_it_asked_for_before_and_after_a_redirection() {
    let mut r = request(640, 480, 0);
    r.monitors = Some(vec![
        monitor(0, 0, 3200, 2000, 200),
        monitor(3200, 0, 1280, 720, 0),
    ]);
    assert_eq!(
        resizes(
            r.session_login().unwrap(),
            &served_out_of_order_then_primary_alone()
        ),
        [
            Call::Resize(
                4480,
                2000,
                vec![part(0, 0, 3200, 2000), part(3200, 0, 1280, 720)]
            ),
            Call::Resize(3200, 2000, vec![part(0, 0, 3200, 2000), None]),
        ]
    );
}

/// With no layout the parts are the server's monitors, one each in the
/// order it listed them, and never `null`.
#[test]
fn without_a_layout_the_parts_are_the_served_monitors() {
    let r = request(1280, 800, 0);
    assert_eq!(
        resizes(
            r.session_login().unwrap(),
            &served_out_of_order_then_primary_alone()
        ),
        [
            Call::Resize(
                4480,
                2000,
                vec![part(3200, 0, 1280, 720), part(0, 0, 3200, 2000)]
            ),
            Call::Resize(3200, 2000, vec![part(0, 0, 3200, 2000)]),
        ]
    );
}

// ---- where each picture is painted (R11) ------------------------------------
//
// `docs/design/2026-10-02-page-geometry-onto-core.md`: every `onH264` chunk
// carries `part` and `clip`, core's `picture_clip` of its surface's origin
// and visible size against the last resize's desktop and parts, or before a
// login's first resize against that login's own size and no parts.

/// The dynamic channel id `gfx_channel_open` opens RDPGFX on, which a
/// frame of the tests' own must be sent on: core's testing module keeps it
/// to itself, so `the_graphics_channel_is_where_the_frames_go` pins it.
const GFX_CHANNEL: u8 = 4;

#[test]
fn the_graphics_channel_is_where_the_frames_go() {
    let create = [
        &[0x10, GFX_CHANNEL][..],
        b"Microsoft::Windows::RDS::Graphics\0",
    ]
    .concat();
    assert!(contains(&gfx_channel_open(), &create));
}

/// RDPGFX_HEADER (MS-RDPEGFX 2.2.1.5) in front of `body`: its cmdId, flags
/// of 0, and a pduLength counting the header's 8 bytes.
fn gfx_pdu(cmd_id: u16, body: &[u8]) -> Vec<u8> {
    let mut pdu = cmd_id.to_le_bytes().to_vec();
    pdu.extend_from_slice(&0u16.to_le_bytes());
    pdu.extend_from_slice(&((8 + body.len()) as u32).to_le_bytes());
    pdu.extend_from_slice(body);
    pdu
}

/// One H.264 key frame on a surface of its own, `size` and mapped at
/// `origin`, as `gfx_h264_key_frame` sends one on its 64 x 64 surface:
/// CreateSurface (MS-RDPEGFX 2.2.2.9, XRGB), MapSurfaceToOutput (2.2.2.15)
/// and a WireToSurface1 (2.2.2.1) carrying an AVC420 bitmap stream
/// (2.2.4.4) of one region and `H264_KEY_FRAME`, in one DVC Data
/// (MS-RDPEDYC 2.2.3.2) on the graphics channel, one uncompressed ZGFX
/// segment (MS-RDPEGFX 2.2.5.1). The access unit is handed on at the
/// surface's origin and as large as the surface.
fn gfx_surface_frame(surface: u16, size: (u16, u16), origin: (u32, u32)) -> Vec<u8> {
    let mut create = surface.to_le_bytes().to_vec();
    create.extend_from_slice(&size.0.to_le_bytes());
    create.extend_from_slice(&size.1.to_le_bytes());
    create.push(0x20); // PIXEL_FORMAT_XRGB_8888
    let mut stream = gfx_pdu(0x0009, &create);

    let mut map = surface.to_le_bytes().to_vec();
    map.extend_from_slice(&0u16.to_le_bytes()); // reserved
    map.extend_from_slice(&origin.0.to_le_bytes());
    map.extend_from_slice(&origin.1.to_le_bytes());
    stream.extend(gfx_pdu(0x000F, &map));

    // destRect and the one region rectangle: left, top, right, bottom, the
    // last two exclusive. Neither is held to the surface's size.
    let region = [0u16, 0, 16, 16];
    let mut avc = 1u32.to_le_bytes().to_vec(); // numRegionRects
    for v in region {
        avc.extend_from_slice(&v.to_le_bytes());
    }
    avc.extend_from_slice(&[0x16, 0x64]); // qpVal and qualityVal
    avc.extend_from_slice(&H264_KEY_FRAME);
    let mut wts1 = surface.to_le_bytes().to_vec();
    wts1.extend_from_slice(&0x000Bu16.to_le_bytes()); // RDPGFX_CODECID_AVC420
    wts1.push(0x20);
    for v in region {
        wts1.extend_from_slice(&v.to_le_bytes());
    }
    wts1.extend_from_slice(&(avc.len() as u32).to_le_bytes());
    wts1.extend_from_slice(&avc);
    stream.extend(gfx_pdu(0x0001, &wts1));

    let mut data = vec![0x30, GFX_CHANNEL]; // DYNVC_DATA, a one-byte ChannelId
    data.extend_from_slice(&[0xE0, 0x04]); // one segment, RDP8, not compressed
    data.extend_from_slice(&stream);
    static_channel(DRDYNVC_CHANNEL, &data)
}

/// What the page is told of each access unit, over one leg per entry of
/// `after`, every leg but the last ending in a redirection with the same
/// credentials.
fn chunks(login: SessionLogin, after: &[Vec<u8>]) -> Vec<Call> {
    let redirect = same_credentials_redirect();
    let script = |n: usize| {
        let mut bytes = after[n].clone();
        if n + 1 < after.len() {
            bytes.extend_from_slice(&redirect);
        }
        bytes
    };
    let page = Page::default();
    let (first, transport) = leg_taking_monitor_data(&script(0));
    let mut last = first;
    for n in 1..after.len() {
        let (server, next) = leg_taking_monitor_data(&script(n));
        last = server;
        page.queue(next);
    }
    last.hang_up();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    block_on(run(
        transport,
        PROXY_URL.into(),
        login,
        input_rx,
        login_tx,
        page.clone(),
    ));
    drop(controller);
    assert_eq!(
        page.reconnects.get() as usize,
        after.len() - 1,
        "{:?}",
        page.calls()
    );
    page.calls()
        .into_iter()
        .filter(|c| matches!(c, Call::H264(..)))
        .collect()
}

/// An access unit at `origin` that `clip` says is painted.
fn chunk(origin: (i32, i32), clip: Option<PictureClip>) -> Call {
    Call::H264(origin.0, origin.1, true, H264_KEY_FRAME.len(), clip)
}

fn painted(part: Option<usize>, x: i32, y: i32, width: u16, height: u16) -> Option<PictureClip> {
    Some(PictureClip {
        part,
        area: DesktopPart {
            origin: (x, y),
            size: (width, height),
        },
    })
}

/// One desktop: the server's one monitor is the whole desktop, and a
/// picture padded past it, as an unmapped surface padded to 64 rows is, is
/// that monitor's and cut to the desktop.
#[test]
fn one_desktops_chunk_carries_part_0_and_the_whole_desktop() {
    let mut after = gfx_channel_open();
    after.extend(gfx_reset_graphics_with(1280, 800, &[area(0, 0, 1280, 800)]));
    after.extend(gfx_surface_frame(1, (1280, 832), (0, 0)));
    assert_eq!(
        chunks(no_layout(), &[after]),
        [chunk((0, 0), painted(Some(0), 0, 0, 1280, 800))]
    );
}

/// A ("Two monitors in this window"): 1280 x 720 beside 1280 x 800, each on
/// a surface grd pads to a multiple of 64 rows. The left one's 48 padding
/// rows would paint below its monitor; its part keeps them off. The right
/// one's picture is its own part's, from that part's origin.
#[test]
fn as_padded_left_surface_is_clipped_to_720_rows() {
    let mut r = request(640, 480, 0);
    r.monitors = Some(vec![
        monitor(0, 0, 1280, 720, 0),
        monitor(1280, 0, 1280, 800, 0),
    ]);
    let mut after = gfx_channel_open();
    after.extend(gfx_reset_graphics_with(
        2560,
        800,
        &[area(0, 0, 1280, 720), area(1280, 0, 1280, 800)],
    ));
    after.extend(gfx_surface_frame(1, (1280, 768), (0, 0)));
    after.extend(gfx_surface_frame(2, (1280, 832), (1280, 0)));
    assert_eq!(
        chunks(r.session_login().expect("A's layout"), &[after]),
        [
            chunk((0, 0), painted(Some(0), 0, 0, 1280, 720)),
            chunk((1280, 0), painted(Some(1), 1280, 0, 1280, 800)),
        ]
    );
}

/// A surface of no size has none of its picture on it (R10), so its chunk
/// carries `clip: null` and `part: null`, and the page paints nothing.
#[test]
fn a_surface_of_no_size_carries_no_clip() {
    let mut after = gfx_channel_open();
    after.extend(gfx_reset_graphics_with(1280, 800, &[area(0, 0, 1280, 800)]));
    after.extend(gfx_surface_frame(1, (0, 0), (0, 0)));
    assert_eq!(chunks(no_layout(), &[after]), [chunk((0, 0), None)]);
}

/// Before a login's first resize the desktop is the size that login asked
/// for, 1280 x 800 here, and no part is served; a redirect starts over, so
/// the first leg's two monitors are not the second's parts.
#[test]
fn a_chunk_before_a_logins_first_resize_is_clipped_to_the_logins_size() {
    let mut first = gfx_channel_open();
    first.extend(gfx_surface_frame(1, (1280, 832), (0, 0)));
    first.extend(gfx_reset_graphics_with(
        2560,
        800,
        &[area(0, 0, 1280, 800), area(1280, 0, 1280, 800)],
    ));
    first.extend(gfx_surface_frame(2, (1280, 832), (1280, 0)));
    let mut second = gfx_channel_open();
    second.extend(gfx_surface_frame(1, (1280, 832), (0, 0)));
    assert_eq!(
        chunks(no_layout(), &[first, second]),
        [
            chunk((0, 0), painted(None, 0, 0, 1280, 800)),
            chunk((1280, 0), painted(Some(1), 1280, 0, 1280, 800)),
            chunk((0, 0), painted(None, 0, 0, 1280, 800)),
        ]
    );
}

/// A resize replaces the desktop a picture no part holds is cut to. After
/// the 1280 x 800 login, a ResetGraphics of 1920 x 1080 that lists no
/// monitor (`monitorCount` 0, MS-RDPEGFX 2.2.2.14) serves no part, and a
/// surface padded to 1088 rows is cut to the new desktop: cut to the
/// login's, it would lose its right 640 columns and its bottom 280 rows.
#[test]
fn a_resize_replaces_the_desktop_a_picture_no_part_holds_is_cut_to() {
    let mut after = gfx_channel_open();
    after.extend(gfx_reset_graphics_with(1920, 1080, &[]));
    after.extend(gfx_surface_frame(1, (1920, 1088), (0, 0)));
    assert_eq!(
        chunks(no_layout(), &[after]),
        [chunk((0, 0), painted(None, 0, 0, 1920, 1080))]
    );
}

fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
    Rect {
        left,
        top,
        width,
        height,
    }
}

/// "Use all screens" on the two-display setup, with the session bar: the tab's view is
/// the stage below the bar on the laptop at 200%, the companion's the
/// whole EXT at 100%, to the laptop's right.
fn this_desk() -> Desk {
    Desk::new(&DeskRequest {
        displays: vec![
            DisplayRequest {
                screen: rect(0.0, 0.0, 1800.0, 1169.0),
                view: rect(0.0, 83.0, 1800.0, 1086.0),
                ratio: 2.0,
            },
            DisplayRequest {
                screen: rect(1800.0, 0.0, 3840.0, 1600.0),
                view: rect(1800.0, 0.0, 3840.0, 1600.0),
                ratio: 1.0,
            },
        ],
        primary: 0.0,
        match_density: true,
    })
    .expect("the two-display setup")
}

/// One TS_MONITOR_DEF as Client Monitor Data carries it (MS-RDPBCGR
/// 2.2.1.3.6.1): left, top, and the inclusive right and bottom, then the
/// flags, `TS_MONITOR_PRIMARY` for the primary.
fn monitor_def(left: i32, top: i32, width: i32, height: i32, primary: bool) -> Vec<u8> {
    [
        left,
        top,
        left + width - 1,
        top + height - 1,
        i32::from(primary),
    ]
    .iter()
    .flat_map(|v| v.to_le_bytes())
    .collect()
}

/// C's session from `connect` on: the page connects with `desk.monitors()`,
/// the layout goes out at login and again after grd's redirection, and each
/// `onResize` hands the page the parts it then feeds `desk.set_parts`,
/// measured from the union's corner, 166 pixels above the laptop's top.
/// The parts are what the Desk's own tests assume, so its pointer lands
/// where they say on both logins.
#[test]
fn use_all_screens_logs_in_with_the_desks_monitors_and_its_parts_feed_the_desk() {
    let mut desk = this_desk();
    let login = || {
        let mut r = request(640, 480, 0);
        r.monitors = Some(desk.monitors());
        r.session_login().expect("a layout the spec allows")
    };

    for (leg, initial) in connect_initials(login(), 2).iter().enumerate() {
        assert!(
            contains(initial, &[CS_MONITOR[0], CS_MONITOR[1], 52, 0]),
            "leg {leg}"
        );
        assert!(
            contains(initial, &monitor_def(0, 0, 3600, 2172, true)),
            "leg {leg}"
        );
        assert!(
            contains(initial, &monitor_def(3600, -166, 3840, 1600, false)),
            "leg {leg}"
        );
        assert!(contains(initial, &CS_MONITOR_EX), "leg {leg}");
    }

    let served = || {
        let mut after = gfx_channel_open();
        after.extend(gfx_reset_graphics_with(
            7440,
            2338,
            &[area(0, 0, 3600, 2172), area(3600, -166, 3840, 1600)],
        ));
        after
    };
    let parts = vec![part(0, 166, 3600, 2172), part(3600, 0, 3840, 1600)];
    let calls = resizes(login(), &[served(), served()]);
    assert_eq!(
        calls,
        [
            Call::Resize(7440, 2338, parts.clone()),
            Call::Resize(7440, 2338, parts),
        ]
    );
    for call in calls {
        let Call::Resize(_, _, parts) = call else {
            unreachable!("only resizes were kept");
        };
        desk.set_parts(parts);
        assert_eq!(desk.pointer(0, 1900.0, 100.0), Some((1, 3700, 183)));
        assert_eq!(desk.view_at(3599.0, 2337.0), Some(0));
        assert_eq!(desk.view_at(3600.0, 0.0), Some(1));
    }
}

// ---- a layout asked for mid-session (item 7) -------------------------------
//
// `docs/design/2026-09-29-use-all-screens-follow.md`, "The controller and the
// session task" and "Redirects". Imported here rather than in the list at the
// top, which the clipboard's session tests extend too.

use remo_core::testing::{
    attach_user_confirm, channel_join_confirm, connect_response, connection_confirm, demand_active,
    display_control_caps, display_control_open, fontmap, license_valid_client, mcs_indication,
    CHANNELS, IO_CHANNEL, USER_CHANNEL,
};

/// Item 6's window-mode login on the two-display setup: the tab maximised on the
/// laptop, 3600 x 1998 at 200%, and the external display 340 px above its top.
fn window_mode_login() -> Vec<MonitorRequest> {
    vec![
        monitor(0, 0, 3600, 1998, 200),
        monitor(3600, -340, 3840, 1600, 0),
    ]
}

/// Spike 2's window, the layout its room asks for (`Desk::follow`).
fn followed() -> Vec<MonitorRequest> {
    vec![
        monitor(0, 0, 2400, 1910, 200),
        monitor(2400, -384, 3840, 1600, 0),
    ]
}

fn laid_out(monitors: Vec<MonitorRequest>) -> SessionLogin {
    let mut r = request(640, 480, 0);
    r.monitors = Some(monitors);
    r.session_login().expect("a layout the spec allows")
}

/// grd's answer to the window-mode login: its layout, as asked.
fn served_as_logged_in() -> Vec<u8> {
    gfx_reset_graphics_with(
        7440,
        2338,
        &[area(0, 0, 3600, 1998), area(3600, -340, 3840, 1600)],
    )
}

/// `followed()` as the client sends it: a DYNVC_DATA (MS-RDPEDYC 2.2.3.2) on
/// the display control channel `display_control_open` opened, carrying a
/// DISPLAYCONTROL_MONITOR_LAYOUT_PDU (MS-RDPEDISP 2.2.2.2). Written out from
/// the spec, not by core's builder, so a builder that drifted from it fails
/// here rather than agreeing with itself.
const FOLLOWED_PDU: [u8; 98] = [
    0x30, 0x03, // DYNVC_DATA: Cmd 3, a one-byte ChannelId, which is 3
    // DISPLAYCONTROL_HEADER (2.2.1.1)
    0x02, 0x00, 0x00, 0x00, // Type: DISPLAYCONTROL_PDU_TYPE_MONITOR_LAYOUT
    0x60, 0x00, 0x00, 0x00, // Length: 96, the header's 8 bytes included
    0x28, 0x00, 0x00, 0x00, // MonitorLayoutSize: 40, one entry's
    0x02, 0x00, 0x00, 0x00, // NumMonitors: 2
    // DISPLAYCONTROL_MONITOR_LAYOUT (2.2.2.2.1): the laptop's
    0x01, 0x00, 0x00, 0x00, // Flags: DISPLAYCONTROL_MONITOR_PRIMARY
    0x00, 0x00, 0x00, 0x00, // Left: 0
    0x00, 0x00, 0x00, 0x00, // Top: 0
    0x60, 0x09, 0x00, 0x00, // Width: 2400
    0x76, 0x07, 0x00, 0x00, // Height: 1910
    0x00, 0x00, 0x00, 0x00, // PhysicalWidth: declined
    0x00, 0x00, 0x00, 0x00, // PhysicalHeight: declined
    0x00, 0x00, 0x00, 0x00, // Orientation: ORIENTATION_LANDSCAPE
    0xC8, 0x00, 0x00, 0x00, // DesktopScaleFactor: 200
    0x64, 0x00, 0x00, 0x00, // DeviceScaleFactor: 100
    // the external display's
    0x00, 0x00, 0x00, 0x00, // Flags
    0x60, 0x09, 0x00, 0x00, // Left: 2400
    0x80, 0xFE, 0xFF, 0xFF, // Top: -384
    0x00, 0x0F, 0x00, 0x00, // Width: 3840
    0x40, 0x06, 0x00, 0x00, // Height: 1600
    0x00, 0x00, 0x00, 0x00, // PhysicalWidth: declined
    0x00, 0x00, 0x00, 0x00, // PhysicalHeight: declined
    0x00, 0x00, 0x00, 0x00, // Orientation: ORIENTATION_LANDSCAPE
    0x00, 0x00, 0x00, 0x00, // DesktopScaleFactor: none, with the next,
    0x00, 0x00, 0x00, 0x00, // which the server MUST ignore
];

/// How many of `frames` carry a DISPLAYCONTROL_MONITOR_LAYOUT_PDU
/// (MS-RDPEDISP 2.2.2.2), found by the PDU's own header: Type 2 (2.2.1.1),
/// a Length of 16 bytes and 40 a monitor, MonitorLayoutSize 40, and
/// NumMonitors 1 to 16. Read from the PDU and not from the DYNVC header in
/// front of it, so that "nothing sent" holds for a layout in a
/// DYNVC_DATA_FIRST, or on another channel id, as well.
fn layouts_in(frames: &[Vec<u8>]) -> usize {
    frames.iter().filter(|f| carries_a_layout(f)).count()
}

fn carries_a_layout(frame: &[u8]) -> bool {
    let u32_at = |at: usize| {
        frame
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")))
    };
    (0..frame.len()).any(
        |at| match (u32_at(at), u32_at(at + 4), u32_at(at + 8), u32_at(at + 12)) {
            (Some(2), Some(length), Some(40), Some(n)) => {
                (1..=16).contains(&n) && length == 16 + 40 * n
            }
            _ => false,
        },
    )
}

/// The matcher reads the layout, not the chunk it came in: FOLLOWED_PDU
/// behind a DYNVC_DATA_FIRST (MS-RDPEDYC 2.2.3.1) on channel 7 is found as
/// it is behind the DYNVC_DATA on channel 3, and a frame that holds no
/// layout, the caps' Type 5 and a Length no layout has included, is not.
#[test]
fn a_layout_is_found_by_its_own_header_whatever_carries_it() {
    // Cmd 2, a two-byte Length (Sp 1) and a one-byte ChannelId: 0x24.
    let mut first = vec![0x24, 0x07, 0x60, 0x00];
    first.extend_from_slice(&FOLLOWED_PDU[2..]);
    assert_eq!(layouts_in(&[FOLLOWED_PDU.to_vec()]), 1);
    assert_eq!(layouts_in(&[first]), 1);

    let mut no_monitor_count = FOLLOWED_PDU.to_vec();
    no_monitor_count[6] = 0x5F; // a Length of 95, which no count of monitors gives
    assert_eq!(
        layouts_in(&[
            display_control_open(),
            display_control_caps(16, 8192, 8192),
            no_monitor_count,
        ]),
        0
    );
}

/// How many of `frames` carry `needle`.
fn carrying(frames: &[Vec<u8>], needle: &[u8]) -> usize {
    frames.iter().filter(|f| contains(f, needle)).count()
}

/// Display control opened and its caps sent: the test server's 16 monitors
/// and 2^30 square pixels, as grd sends them.
fn display_control_ready() -> Vec<u8> {
    let mut bytes = display_control_open();
    bytes.extend(display_control_caps(16, 8192, 8192));
    bytes
}

/// What a login's Connect Initial carries of `followed()`: Client Monitor
/// Data of two monitors, the laptop's first.
fn carries_followed(initial: &[u8]) -> bool {
    contains(initial, &[CS_MONITOR[0], CS_MONITOR[1], 52, 0])
        && contains(initial, &monitor_def(0, 0, 2400, 1910, true))
        && contains(initial, &monitor_def(2400, -384, 3840, 1600, false))
}

/// A layout asked for once display control is ready goes out on its channel,
/// once, as MS-RDPEDISP writes it. From then on it is the session's: the
/// next resize is matched to it, and a redirect logs in with it.
#[test]
fn a_layout_asked_mid_session_goes_out_and_is_the_sessions_from_then_on() {
    let mut after = gfx_channel_open();
    after.extend(display_control_ready());
    after.extend(served_as_logged_in());
    let (first, transport) = leg_taking_monitor_data(&after);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        laid_out(window_mode_login()),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    let before = first.sent().len();

    controller.queue_monitor_layout(followed());
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    let sent = first.sent();
    assert_eq!(carrying(&sent[before..], &FOLLOWED_PDU), 1, "sent once");
    assert_eq!(layouts_in(&sent), 1, "and nothing else");

    // grd serving the external display alone: matched to the layout asked by position,
    // it is the second monitor's part. Matched to the login's, where no
    // monitor was at (2400, -384), it would have been taken for the first.
    first.push(&gfx_reset_graphics_with(
        3840,
        1600,
        &[area(2400, -384, 3840, 1600)],
    ));
    assert!(poll_once(&mut task).is_pending());

    let mut again = gfx_channel_open();
    again.extend(gfx_reset_graphics_with(
        6240,
        2294,
        &[area(2400, -384, 3840, 1600), area(0, 0, 2400, 1910)],
    ));
    let (second, next) = leg_taking_monitor_data(&again);
    second.hang_up();
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(poll_once(&mut task).is_ready(), "the second leg hung up");

    assert!(
        carries_followed(&connect_initial(&second.sent())),
        "the redirected login asks for the layout asked"
    );
    let resizes: Vec<Call> = page
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::Resize(..)))
        .collect();
    assert_eq!(
        resizes,
        [
            Call::Resize(
                7440,
                2338,
                vec![part(0, 340, 3600, 1998), part(3600, 0, 3840, 1600)]
            ),
            Call::Resize(3840, 1600, vec![None, part(0, 0, 3840, 1600)]),
            Call::Resize(
                6240,
                2294,
                vec![part(0, 384, 2400, 1910), part(2400, 0, 3840, 1600)]
            ),
        ]
    );
    drop(controller);
}

/// grd ends a session sent a layout before its caps
/// (`disp_monitor_layout`), and its system connection never opens display
/// control at all. So a layout asked for before display control is ready is
/// held, the latest replacing the one before, and sent once the caps have
/// come, after the next event the session reads; once.
#[test]
fn a_layout_asked_before_display_control_is_ready_is_held_and_the_latest_sent_once() {
    let mut after = gfx_channel_open();
    after.extend(served_as_logged_in());
    let (server, transport) = leg_taking_monitor_data(&after);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        laid_out(window_mode_login()),
        input_rx,
        login_tx,
        page,
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");

    controller.queue_monitor_layout(vec![
        monitor(0, 0, 3000, 1800, 200),
        monitor(3000, -300, 3840, 1600, 0),
    ]);
    assert!(poll_once(&mut task).is_pending());
    controller.queue_monitor_layout(followed());
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(layouts_in(&server.sent()), 0, "not opened");

    server.push(&display_control_open());
    assert!(poll_once(&mut task).is_pending());
    server.push(&fastpath_bitmap());
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(layouts_in(&server.sent()), 0, "no caps yet");

    server.push(&display_control_caps(16, 8192, 8192));
    server.push(&fastpath_bitmap());
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(carrying(&server.sent(), &FOLLOWED_PDU), 1, "the latest");
    assert_eq!(layouts_in(&server.sent()), 1, "and it alone");

    server.push(&fastpath_bitmap());
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(layouts_in(&server.sent()), 1, "once");
    drop(controller);
}

/// A redirect drops a held layout: the redirected login already asks for it
/// in its Client Monitor Data, and sending it again over the new
/// connection's display control would reset every monitor for nothing.
#[test]
fn a_redirect_drops_a_held_layout_and_its_login_carries_it() {
    let mut after = gfx_channel_open();
    after.extend(served_as_logged_in());
    let (first, transport) = leg_taking_monitor_data(&after);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        laid_out(window_mode_login()),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    controller.queue_monitor_layout(followed());
    assert!(poll_once(&mut task).is_pending(), "held");

    let mut again = gfx_channel_open();
    again.extend(display_control_ready());
    again.extend(gfx_reset_graphics_with(
        6240,
        2294,
        &[area(0, 0, 2400, 1910), area(2400, -384, 3840, 1600)],
    ));
    again.extend(fastpath_bitmap());
    let (second, next) = leg_taking_monitor_data(&again);
    second.hang_up();
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(poll_once(&mut task).is_ready(), "the second leg hung up");

    assert_eq!(layouts_in(&first.sent()), 0);
    assert!(carries_followed(&connect_initial(&second.sent())));
    assert_eq!(
        layouts_in(&second.sent()),
        0,
        "not asked again over display control"
    );
    drop(controller);
}

/// Runs a session of `login` over `leg`, asks it for `monitors` once it is
/// idle, and answers what was logged, after checking that nothing was sent
/// and that the session went on and ended only when the controller was
/// freed.
fn logged_for(
    login: SessionLogin,
    leg: (Harness, Scripted),
    monitors: Vec<MonitorRequest>,
) -> Vec<(log::Level, String)> {
    captured_log::install();
    let (server, transport) = leg;
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        login,
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    controller.queue_monitor_layout(monitors);
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    let records = captured_log::records();
    assert_eq!(layouts_in(&server.sent()), 0, "nothing sent");
    drop(controller);
    assert!(poll_once(&mut task).is_ready());
    assert_eq!(
        page.statuses().last().expect("a status"),
        &("closed".to_string(), String::new())
    );
    assert!(
        records.iter().all(|(level, _)| *level != log::Level::Error),
        "{records:?}"
    );
    records
}

fn warned(records: &[(log::Level, String)], line: impl Fn(&str) -> bool) -> bool {
    records
        .iter()
        .any(|(level, text)| *level == log::Level::Warn && line(text))
}

/// A session that asked for one desktop has no layout to replace: the
/// request is a warning naming it, never an error, and the session goes on.
#[test]
fn a_layout_asked_of_a_one_desktop_session_is_a_warning() {
    let mut after = gfx_channel_open();
    after.extend(display_control_ready());
    let login = request(1280, 800, 0).session_login().expect("one desktop");
    let records = logged_for(login, leg_taking_monitor_data(&after), followed());
    assert!(
        warned(&records, |line| {
            line == "monitor layout request for 6240x2294 not sent: this session has one desktop"
        }),
        "{records:?}"
    );
}

/// A layout MS-RDPBCGR 2.2.1.3.6 forbids is no layout, and one the server's
/// caps refuse is core's refusal: each a warning, and the session goes on.
#[test]
fn a_layout_the_spec_or_the_server_refuses_is_a_warning() {
    let mut after = gfx_channel_open();
    after.extend(display_control_ready());
    let records = logged_for(
        laid_out(window_mode_login()),
        leg_taking_monitor_data(&after),
        vec![monitor(0, 0, 2400, 1910, 200), monitor(0, 0, 3840, 1600, 0)],
    );
    assert!(
        warned(&records, |line| line.starts_with(
            "monitor layout request not sent: monitor layout "
        )),
        "{records:?}"
    );

    // One monitor at most, which a two-monitor layout is over.
    let mut after = gfx_channel_open();
    after.extend(display_control_open());
    after.extend(display_control_caps(1, 8192, 8192));
    let records = logged_for(
        laid_out(window_mode_login()),
        leg_taking_monitor_data(&after),
        followed(),
    );
    assert!(
        warned(&records, |line| line
            .starts_with("monitor layout request for 6240x2294 not sent: ")
            && line.contains("MaxNumMonitors=1")),
        "{records:?}"
    );
}

/// A leg whose server gives drdynvc no channel: its Connect Response lists
/// one channel id for the client's two static channels (MS-RDPBCGR
/// 2.2.1.4.4), which is rdpsnd's, so no dynamic channel, display control
/// included, can ever open.
fn leg_without_dynamic_channels() -> (Harness, Scripted) {
    let script = Script::default();
    let mut bytes = connection_confirm(script.protocol);
    bytes.extend(connect_response(0, &CHANNELS[..1], None));
    bytes.extend(attach_user_confirm(3));
    // The user channel, the I/O channel and rdpsnd's.
    for channel in [USER_CHANNEL, IO_CHANNEL, CHANNELS[0]] {
        bytes.extend(channel_join_confirm(channel));
    }
    bytes.extend(license_valid_client());
    bytes.extend(mcs_indication(IO_CHANNEL, &demand_active(script.share_id)));
    bytes.extend(fontmap(script.share_id));
    Harness::new(&bytes)
}

/// With no dynamic channels a layout can never be sent, so it is a warning
/// rather than held.
#[test]
fn a_layout_asked_of_a_session_with_no_dynamic_channels_is_a_warning() {
    let records = logged_for(
        laid_out(window_mode_login()),
        leg_without_dynamic_channels(),
        followed(),
    );
    assert!(
        warned(&records, |line| {
            line == "monitor layout request for 6240x2294 not sent: this session has no dynamic \
                channels"
        }),
        "{records:?}"
    );
}

// ---- the scale a resize asks for (D3) --------------------------------------
//
// D3 and R13 of `docs/design/2026-10-02-page-geometry-onto-core.md`: a
// one-desktop resize asks for core's `PixelRatio::scale_to_ask` of the scale
// the session's desktop was last asked for, which `SessionLogin` keeps, where
// it used to ask for `DisplayScale::from_ratio` of the page's percent.

/// A one-desktop DISPLAYCONTROL_MONITOR_LAYOUT_PDU (MS-RDPEDISP 2.2.2.2) for
/// 1280 x 800, in a DYNVC_DATA (MS-RDPEDYC 2.2.3.2) on the channel
/// `display_control_open` opened, up to its scale pair: the 56-byte PDU less
/// its last eight bytes. Written out from the spec, not by core's builder, as
/// FOLLOWED_PDU is; the pairs that end it follow.
const DESKTOP_1280X800: [u8; 50] = [
    0x30, 0x03, // DYNVC_DATA: Cmd 3, a one-byte ChannelId, which is 3
    // DISPLAYCONTROL_HEADER (2.2.1.1)
    0x02, 0x00, 0x00, 0x00, // Type: DISPLAYCONTROL_PDU_TYPE_MONITOR_LAYOUT
    0x38, 0x00, 0x00, 0x00, // Length: 56, the header's 8 bytes included
    0x28, 0x00, 0x00, 0x00, // MonitorLayoutSize: 40, one entry's
    0x01, 0x00, 0x00, 0x00, // NumMonitors: 1
    // DISPLAYCONTROL_MONITOR_LAYOUT (2.2.2.2.1)
    0x01, 0x00, 0x00, 0x00, // Flags: DISPLAYCONTROL_MONITOR_PRIMARY
    0x00, 0x00, 0x00, 0x00, // Left: 0
    0x00, 0x00, 0x00, 0x00, // Top: 0
    0x00, 0x05, 0x00, 0x00, // Width: 1280
    0x20, 0x03, 0x00, 0x00, // Height: 800
    0x00, 0x00, 0x00, 0x00, // PhysicalWidth: declined
    0x00, 0x00, 0x00, 0x00, // PhysicalHeight: declined
    0x00, 0x00, 0x00, 0x00, // Orientation: ORIENTATION_LANDSCAPE
];

/// DesktopScaleFactor and DeviceScaleFactor (2.2.2.2.1), the PDU's last
/// eight bytes: none, which the server MUST ignore since neither is in range.
const NO_SCALE: [u8; 8] = [
    0x00, 0x00, 0x00, 0x00, // DesktopScaleFactor: none, with the next,
    0x00, 0x00, 0x00, 0x00, // which the server MUST ignore
];

/// 100% and 100%: what undoes a desktop scaled for a denser display.
const AT_100: [u8; 8] = [
    0x64, 0x00, 0x00, 0x00, // DesktopScaleFactor: 100
    0x64, 0x00, 0x00, 0x00, // DeviceScaleFactor: 100
];

/// 200% and 100%: a Retina display's.
const AT_200: [u8; 8] = [
    0xC8, 0x00, 0x00, 0x00, // DesktopScaleFactor: 200
    0x64, 0x00, 0x00, 0x00, // DeviceScaleFactor: 100
];

/// The scale pair of every 1280 x 800 request in `frames`, in order: the
/// eight bytes after [`DESKTOP_1280X800`], which end the PDU.
fn scales_asked(frames: &[Vec<u8>]) -> Vec<[u8; 8]> {
    let head = DESKTOP_1280X800.len();
    frames
        .iter()
        .filter_map(|f| {
            let at = f.windows(head).position(|w| w == DESKTOP_1280X800)?;
            f.get(at + head..at + head + 8)?.try_into().ok()
        })
        .collect()
}

/// A one-desktop session that logged in at `percent`, as `connect` passes
/// it, over a leg that sends `after` once logged in.
fn resizing_session(
    percent: u32,
    after: &[u8],
) -> (
    Harness,
    RdpController,
    std::pin::Pin<Box<impl std::future::Future<Output = ()>>>,
    Page,
) {
    let login = request(1280, 800, percent)
        .session_login()
        .expect("one desktop");
    session_over(login, after)
}

/// A session that logged in with `login` over a leg that sends `after` once
/// logged in.
fn session_over(
    login: SessionLogin,
    after: &[u8],
) -> (
    Harness,
    RdpController,
    std::pin::Pin<Box<impl std::future::Future<Output = ()>>>,
    Page,
) {
    let (server, transport) = leg(after);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        login,
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    (server, controller, task, page)
}

/// Ask for 1280 x 800 at `percent` and answer the scale pair of each request
/// `server` was sent for it, after checking that no other layout went out.
fn ask<F: std::future::Future>(
    server: &Harness,
    task: &mut std::pin::Pin<Box<F>>,
    controller: &RdpController,
    percent: u32,
) -> Vec<[u8; 8]> {
    let before = server.sent().len();
    controller.request_desktop_size(1280, 800, percent);
    assert!(poll_once(task).is_pending(), "the session goes on");
    let sent = &server.sent()[before..];
    let asked = scales_asked(sent);
    assert_eq!(layouts_in(sent), asked.len(), "no other layout went out");
    asked
}

/// On an ordinary display a resize asks for no scale, a zero pair, where it
/// asked for 100/100: there is nothing to undo, as at login, which leaves
/// Client Core Data's scale off (MS-RDPBCGR 2.2.1.3.2).
#[test]
fn an_ordinary_display_asks_a_resize_for_no_scale() {
    let (server, controller, mut task, _page) = resizing_session(100, &display_control_ready());
    assert_eq!(ask(&server, &mut task, &controller, 100), [NO_SCALE]);
    assert_eq!(ask(&server, &mut task, &controller, 100), [NO_SCALE]);
    drop(controller);
}

/// A desktop logged in at 200%, then asked from an ordinary display, is
/// asked back to 100% once; after that it has 100%, and the next request has
/// nothing to undo.
#[test]
fn a_desktop_logged_in_at_200_is_asked_back_to_100_once() {
    let (server, controller, mut task, _page) = resizing_session(200, &display_control_ready());
    assert_eq!(ask(&server, &mut task, &controller, 100), [AT_100]);
    assert_eq!(ask(&server, &mut task, &controller, 100), [NO_SCALE]);
    drop(controller);
}

/// A percent past 100 asks for the scale it always did, whatever the desktop
/// was last asked for.
#[test]
fn a_resize_at_200_asks_for_what_it_always_did() {
    for login in [0, 100, 200] {
        let (server, controller, mut task, _page) =
            resizing_session(login, &display_control_ready());
        assert_eq!(
            ask(&server, &mut task, &controller, 200),
            [AT_200],
            "{login}"
        );
        assert_eq!(
            ask(&server, &mut task, &controller, 200),
            [AT_200],
            "{login}"
        );
        drop(controller);
    }
}

/// 0 is the page saying nothing (`RdpController::request_desktop_size`), so
/// it asks for no scale even of a desktop at 200%, and leaves that 200% the
/// scale the next request has to undo.
#[test]
fn percent_0_asks_for_no_scale_whatever_the_desktop_has() {
    let (server, controller, mut task, _page) = resizing_session(200, &display_control_ready());
    assert_eq!(ask(&server, &mut task, &controller, 0), [NO_SCALE]);
    assert_eq!(ask(&server, &mut task, &controller, 100), [AT_100]);
    drop(controller);
}

/// A redirected login asks for the desktop the session last asked for, at
/// login's scale for its percent, and a resize after it starts from that
/// login's scale, whatever the session before it sent. Asked at 100, the
/// redirected login asks for no scale, so the first request at 100 after it
/// has nothing to undo; until 2026-10-03 it logged in at Connect's 200% and
/// had to be asked back to 100% again. Asked at 0, the desktop before the
/// redirect kept its 200%, since a zero pair changes nothing, but the
/// redirected login asks for none, so the request after it has nothing to
/// undo either.
#[test]
fn a_redirected_login_starts_from_the_scale_it_asked_for() {
    for (percent, sent) in [(100, AT_100), (0, NO_SCALE)] {
        let (first, controller, mut task, page) = resizing_session(200, &display_control_ready());
        assert_eq!(
            ask(&first, &mut task, &controller, percent),
            [sent],
            "{percent}"
        );

        let (second, next) = leg(&display_control_ready());
        page.queue(next);
        first.push(&same_credentials_redirect());
        assert!(poll_once(&mut task).is_pending(), "logged in again");
        assert_eq!(page.reconnects.get(), 1);

        assert_eq!(
            ask(&second, &mut task, &controller, 100),
            [NO_SCALE],
            "{percent}"
        );
        drop(controller);
    }
}

/// A request display control cannot take yet, here because its caps have
/// not come, is held, as a layout is, and goes out once they have, after
/// the next event the session reads, once, with its own size and scale
/// pair: 100/100, which undoes Connect's 200%. Its scale is recorded when it
/// is sent, not when it is held (R13), so the next request at 100 has
/// nothing to undo. Until 2026-10-03 such a request was a warning and
/// lost.
#[test]
fn a_request_held_while_caps_are_pending_goes_out_once_they_come() {
    captured_log::install();
    let (server, controller, mut task, _page) = resizing_session(200, &display_control_open());
    assert_eq!(
        ask(&server, &mut task, &controller, 100),
        Vec::<[u8; 8]>::new(),
        "held"
    );
    let records = captured_log::records();
    assert!(
        records.iter().any(|(level, line)| *level == log::Level::Debug
            && line == "[wasm] desktop size request for 1280x800 held until display control is ready"),
        "{records:?}"
    );
    assert!(
        !warned(&records, |line| line.starts_with("desktop size request")),
        "{records:?}"
    );

    server.push(&display_control_caps(16, 8192, 8192));
    server.push(&fastpath_bitmap());
    assert!(poll_once(&mut task).is_pending(), "display control ready");
    assert_eq!(scales_asked(&server.sent()), [AT_100], "sent");
    server.push(&fastpath_bitmap());
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(scales_asked(&server.sent()), [AT_100], "once");
    assert_eq!(layouts_in(&server.sent()), 1, "and nothing else");

    assert_eq!(ask(&server, &mut task, &controller, 100), [NO_SCALE]);
    drop(controller);
}

// ---- the desktop a redirected login asks for --------------------------------
//
// CLAUDE.md, "A redirected login asks for the desktop the session last asked
// for": a one-desktop session's resize is what the next login's Client Core
// Data asks for, sent or not.

/// Client Core Data (MS-RDPBCGR 2.2.1.3.2) in a login's Connect Initial: the
/// block from its header (2.2.1.3.1) to the one that follows it, CS_NET's,
/// which this client always writes next.
fn client_core_data(initial: &[u8]) -> &[u8] {
    (0..initial.len())
        .find_map(|at| {
            if initial.get(at..at + 2) != Some(&[0x01, 0xC0][..]) {
                return None;
            }
            let length = usize::from(u16::from_le_bytes(
                initial.get(at + 2..at + 4)?.try_into().ok()?,
            ));
            let next = initial.get(at + length..at + length + 2);
            (next == Some(&[0x03, 0xC0][..])).then(|| &initial[at..at + length])
        })
        .expect("the Connect Initial carries Client Core Data")
}

/// Client Core Data's header and first three fields for 1280 x 800 with no
/// scale, as the session logs in. Written out from the spec, not by core's
/// builder, as `FOLLOWED_PDU` is.
const CORE_1280X800: [u8; 12] = [
    0x01, 0xC0, // type: CS_CORE
    0xEA, 0x00, // length: 234, the header's 4 bytes and the 230 of every login
    0x07, 0x00, 0x08, 0x00, // version: RDP_VERSION_10_2
    0x00, 0x05, // desktopWidth: 1280
    0x20, 0x03, // desktopHeight: 800
];

/// The same for 1600 x 900 at 200%: the same length, since the tail always
/// goes (docs/design/2026-10-30-client-core-data-tail.md).
const CORE_1600X900_SCALED: [u8; 12] = [
    0x01, 0xC0, // type: CS_CORE
    0xEA, 0x00, // length: 234
    0x07, 0x00, 0x08, 0x00, // version: RDP_VERSION_10_2
    0x40, 0x06, // desktopWidth: 1600
    0x84, 0x03, // desktopHeight: 900
];

/// Client Core Data's optional tail on an ordinary display, the block's last
/// 18 bytes: all five fields always go (2.2.1.3.2; a block without them has
/// FreeRDP warn at every connection), the pair at 100% saying no scale.
const CORE_TAIL_AT_100: [u8; 18] = [
    0x00, 0x00, 0x00, 0x00, // desktopPhysicalWidth: under 10 mm, ignored
    0x00, 0x00, 0x00, 0x00, // desktopPhysicalHeight: ignored
    0x00, 0x00, // desktopOrientation: ORIENTATION_LANDSCAPE
    0x64, 0x00, 0x00, 0x00, // desktopScaleFactor: 100
    0x64, 0x00, 0x00, 0x00, // deviceScaleFactor: 100
];

/// The same at 200%.
const CORE_TAIL_AT_200: [u8; 18] = [
    // 1600 x 900 at 200 %, 96 to the inch at 100 %: a scale brings its
    // physical size (SC-12 of docs/audit/2026-11-16-server-compatibility.md).
    0xD3, 0x00, 0x00, 0x00, // desktopPhysicalWidth: 211 mm
    0x77, 0x00, 0x00, 0x00, // desktopPhysicalHeight: 119 mm
    0x00, 0x00, // desktopOrientation: ORIENTATION_LANDSCAPE
    0xC8, 0x00, 0x00, 0x00, // desktopScaleFactor: 200
    0x64, 0x00, 0x00, 0x00, // deviceScaleFactor: 100
];

/// One desktop of 1280 x 800 on an ordinary display, as `connect` asks for it.
fn ordinary_1280x800() -> SessionLogin {
    request(1280, 800, 100)
        .session_login()
        .expect("one desktop")
}

/// A session logged in with `login`, over a leg that sends `after` once
/// logged in, asks for 1600 x 900 at 200 and is then redirected. Answers
/// each login's Client Core Data and how many layouts the first leg was
/// sent.
fn resized_then_redirected(login: SessionLogin, after: &[u8]) -> (Vec<u8>, Vec<u8>, usize) {
    let (first, controller, mut task, page) = session_over(login, after);
    controller.request_desktop_size(1600, 900, 200);
    assert!(poll_once(&mut task).is_pending(), "the session goes on");

    let (second, next) = leg(&[]);
    second.hang_up();
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(poll_once(&mut task).is_ready(), "the second leg hung up");
    assert_eq!(page.reconnects.get(), 1);
    assert_eq!(
        page.closed_with(),
        "RDP event error: Connection closed",
        "the redirected login worked"
    );
    drop(controller);

    let core = |server: &Harness| client_core_data(&connect_initial(&server.sent())).to_vec();
    (core(&first), core(&second), layouts_in(&first.sent()))
}

/// grd's system connection opens the graphics channel and never display
/// control, so a resize at its greeter is held and never sent; the redirect
/// into the account's session is what carries it. The redirected login asks
/// for 1600 x 900 at 200%, where it used to ask for Connect's 1280 x 800.
#[test]
fn a_desktop_size_held_at_the_greeter_is_what_the_redirected_login_asks_for() {
    captured_log::install();
    let (before, after, layouts) =
        resized_then_redirected(ordinary_1280x800(), &gfx_channel_open());
    assert_eq!(layouts, 0, "held: display control is not open");
    let records = captured_log::records();
    assert!(
        records.iter().any(|(level, line)| *level == log::Level::Debug
            && line == "[wasm] desktop size request for 1600x900 held until display control is ready"),
        "{records:?}"
    );
    assert!(
        !warned(&records, |line| line.starts_with("desktop size request")),
        "{records:?}"
    );

    assert!(before.starts_with(&CORE_1280X800), "{before:02x?}");
    assert!(before.ends_with(&CORE_TAIL_AT_100), "{before:02x?}");
    assert!(after.starts_with(&CORE_1600X900_SCALED), "{after:02x?}");
    assert!(after.ends_with(&CORE_TAIL_AT_200), "{after:02x?}");
}

/// A request sent before the redirect is what the redirected login asks for
/// too: the desktop grd's handover makes is the one the session asked for
/// last, not Connect's.
#[test]
fn a_desktop_size_sent_before_a_redirect_is_what_the_redirected_login_asks_for() {
    let (before, after, layouts) =
        resized_then_redirected(ordinary_1280x800(), &display_control_ready());
    assert_eq!(layouts, 1, "sent");
    assert!(before.starts_with(&CORE_1280X800), "{before:02x?}");
    assert!(after.starts_with(&CORE_1600X900_SCALED), "{after:02x?}");
    assert!(after.ends_with(&CORE_TAIL_AT_200), "{after:02x?}");
}

/// A `connect()` given one monitor is the one desktop it is, sent as Client
/// Core Data alone, and the page's Size control and Fit ask it for sizes as
/// for any one desktop (`sizeLocked`): held at the greeter, a size is still
/// what the redirected login asks for, where it used to be a warning and
/// Connect's monitor again.
#[test]
fn a_desktop_size_asked_of_one_monitor_is_what_the_redirected_login_asks_for() {
    let one_monitor = laid_out(vec![monitor(0, 0, 1280, 800, 100)]);
    let (before, after, layouts) = resized_then_redirected(one_monitor, &gfx_channel_open());
    assert_eq!(layouts, 0, "held: display control is not open");
    assert!(before.starts_with(&CORE_1280X800), "{before:02x?}");
    assert!(after.starts_with(&CORE_1600X900_SCALED), "{after:02x?}");
    assert!(after.ends_with(&CORE_TAIL_AT_200), "{after:02x?}");
}

/// A session that asked for two monitors or more keeps asking for them at a
/// redirect: a desktop size, which the page never asks of such a session
/// (`sizeLocked`), is a warning naming it and leaves the layout the next
/// login's, as a layout asked of a one-desktop session leaves its desktop.
#[test]
fn a_desktop_size_asked_of_a_session_with_monitors_leaves_the_redirect_its_layout() {
    captured_log::install();
    let (first, transport) = leg_taking_monitor_data(&gfx_channel_open());
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        laid_out(window_mode_login()),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    controller.request_desktop_size(1600, 900, 200);
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    let records = captured_log::records();
    assert!(
        warned(&records, |line| {
            line
            == "desktop size request for 1600x900 not kept for a redirected login: this session \
                has 2 monitors"
        }),
        "{records:?}"
    );

    let (second, next) = leg_taking_monitor_data(&[]);
    second.hang_up();
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(poll_once(&mut task).is_ready(), "the second leg hung up");
    let initial = connect_initial(&second.sent());
    assert!(contains(&initial, &[CS_MONITOR[0], CS_MONITOR[1], 52, 0]));
    assert!(contains(&initial, &monitor_def(0, 0, 3600, 1998, true)));
    assert!(contains(
        &initial,
        &monitor_def(3600, -340, 3840, 1600, false)
    ));
    drop(controller);
}

/// Redirects a session that `first`, `task` and `page` run to a leg that
/// sends `after` and hangs up, and answers what that leg was sent.
fn redirected<F: std::future::Future>(
    first: &Harness,
    task: &mut std::pin::Pin<Box<F>>,
    page: &Page,
    after: &[u8],
) -> Vec<Vec<u8>> {
    let (second, next) = leg(after);
    second.hang_up();
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(poll_once(task).is_ready(), "the second leg hung up");
    assert_eq!(page.reconnects.get(), 1);
    assert_eq!(
        page.closed_with(),
        "RDP event error: Connection closed",
        "the redirected login worked"
    );
    second.sent()
}

/// The page's "already there" sends nothing, since the running desktop is
/// the one it wants, and tells the wasm so (`keep_desktop_size`): a size
/// held at the greeter, where display control is not open, and never sent,
/// is then not what the redirected login asks for once the window has gone
/// back to the running size. Until 2026-10-03 the redirect logged in at
/// the 1600 x 900 asked on the way.
#[test]
fn a_desktop_kept_after_a_held_request_is_what_the_redirected_login_asks_for() {
    let (first, controller, mut task, page) =
        session_over(ordinary_1280x800(), &gfx_channel_open());
    controller.request_desktop_size(1600, 900, 200);
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    controller.keep_desktop_size(1280, 800, 100);
    assert!(poll_once(&mut task).is_pending(), "the session goes on");

    let second = redirected(&first, &mut task, &page, &[]);
    drop(controller);
    assert_eq!(layouts_in(&first.sent()), 0, "nothing sent");
    let after = client_core_data(&connect_initial(&second)).to_vec();
    assert!(after.starts_with(&CORE_1280X800), "{after:02x?}");
}

/// Keeping a desktop asks the server for nothing, with display control
/// ready as well, and the desktop kept is what the redirected login asks
/// for, at login's scale for its percent.
#[test]
fn a_desktop_kept_sends_nothing_and_is_what_the_redirected_login_asks_for() {
    let (first, controller, mut task, page) =
        session_over(ordinary_1280x800(), &display_control_ready());
    controller.keep_desktop_size(1600, 900, 200);
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    assert_eq!(layouts_in(&first.sent()), 0, "nothing sent");

    let second = redirected(&first, &mut task, &page, &[]);
    drop(controller);
    let after = client_core_data(&connect_initial(&second)).to_vec();
    assert!(after.starts_with(&CORE_1600X900_SCALED), "{after:02x?}");
    assert!(after.ends_with(&CORE_TAIL_AT_200), "{after:02x?}");
}

// ---- a request display control cannot take yet -----------------------------
//
// CLAUDE.md, "And a one-desktop request display control cannot take yet":
// held as a layout is (`layout_pending`), sent once display control is
// ready, replaced by a newer request or a kept desktop, and dropped at a
// redirect, whose login already asks for it.

/// Of two requests made before display control has opened, the latest
/// alone goes out, once its caps have come, at its own size and scale.
#[test]
fn of_two_requests_held_until_display_control_is_ready_the_latest_alone_goes_out() {
    let (server, controller, mut task, _page) = resizing_session(200, &gfx_channel_open());
    controller.request_desktop_size(1600, 900, 200);
    assert!(poll_once(&mut task).is_pending());
    controller.request_desktop_size(1280, 800, 100);
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(layouts_in(&server.sent()), 0, "not opened");

    server.push(&display_control_open());
    server.push(&fastpath_bitmap());
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(layouts_in(&server.sent()), 0, "no caps yet");

    server.push(&display_control_caps(16, 8192, 8192));
    server.push(&fastpath_bitmap());
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(scales_asked(&server.sent()), [AT_100], "the latest");
    assert_eq!(layouts_in(&server.sent()), 1, "and it alone");
    drop(controller);
}

/// A redirect drops a held request: the redirected login already asks for
/// it in its Client Core Data, and asking again once the new connection's
/// display control is ready would ask the server for the desktop it has.
#[test]
fn a_redirect_drops_a_held_request_and_its_login_asks_for_it() {
    let (first, controller, mut task, page) =
        session_over(ordinary_1280x800(), &gfx_channel_open());
    controller.request_desktop_size(1600, 900, 200);
    assert!(poll_once(&mut task).is_pending(), "held");

    let mut again = display_control_ready();
    again.extend(fastpath_bitmap());
    let second = redirected(&first, &mut task, &page, &again);
    drop(controller);
    assert_eq!(layouts_in(&first.sent()), 0);
    assert_eq!(
        layouts_in(&second),
        0,
        "not asked again over display control"
    );
    let after = client_core_data(&connect_initial(&second)).to_vec();
    assert!(after.starts_with(&CORE_1600X900_SCALED), "{after:02x?}");
    assert!(after.ends_with(&CORE_TAIL_AT_200), "{after:02x?}");
}

/// A desktop the page keeps replaces a held request: the page has come back
/// to the running desktop, and the request it made on the way is not sent
/// once display control is ready.
#[test]
fn a_kept_desktop_replaces_a_held_request() {
    let (server, controller, mut task, _page) =
        session_over(ordinary_1280x800(), &display_control_open());
    controller.request_desktop_size(1600, 900, 200);
    assert!(poll_once(&mut task).is_pending(), "held");
    controller.keep_desktop_size(1280, 800, 100);
    assert!(poll_once(&mut task).is_pending(), "kept");

    server.push(&display_control_caps(16, 8192, 8192));
    server.push(&fastpath_bitmap());
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(layouts_in(&server.sent()), 0, "nothing sent");
    drop(controller);
}

/// A session of several monitors holds no desktop size: its redirected
/// login asks for its layout, not the size, and a size sent once display
/// control was ready would fold that layout into one desktop. The session
/// task refuses it at once, so both warnings name the request, and nothing
/// goes out once display control is ready, whether its channel had not
/// opened or its caps had not come.
#[test]
fn a_desktop_size_asked_of_a_session_with_monitors_is_not_held() {
    for opened in [false, true] {
        captured_log::install();
        let mut after = gfx_channel_open();
        if opened {
            after.extend(display_control_open());
        }
        let (server, transport) = leg_taking_monitor_data(&after);
        let page = Page::default();
        let (controller, input_rx) = input_channel();
        let (login_tx, _login_rx) = futures_channel::oneshot::channel();
        let mut task = Box::pin(run(
            transport,
            PROXY_URL.into(),
            laid_out(window_mode_login()),
            input_rx,
            login_tx,
            page,
        ));
        assert!(
            poll_once(&mut task).is_pending(),
            "{opened}: logged in and idle"
        );
        controller.request_desktop_size(1600, 900, 200);
        assert!(
            poll_once(&mut task).is_pending(),
            "{opened}: the session goes on"
        );
        let records = captured_log::records();
        assert!(
            warned(&records, |line| {
                line == "desktop size request for 1600x900 not kept for a redirected login: this \
                         session has 2 monitors"
            }),
            "{opened}: {records:?}"
        );
        assert!(
            warned(&records, |line| line
                .starts_with("desktop size request for 1600x900 not sent: ")),
            "{opened}: {records:?}"
        );

        if !opened {
            server.push(&display_control_open());
        }
        server.push(&display_control_caps(16, 8192, 8192));
        server.push(&fastpath_bitmap());
        assert!(
            poll_once(&mut task).is_pending(),
            "{opened}: display control ready"
        );
        assert_eq!(layouts_in(&server.sent()), 0, "{opened}: nothing sent");
        drop(controller);
    }
}

/// Nor is one sent to such a session once its display control is ready:
/// core would send it as a one-monitor layout and fold the session's
/// monitors into one desktop, while its redirected logins went on asking for
/// the layout (audit 2026-10-22, TST-011). The page asks such a session for
/// no desktop size (`sizeLocked`); the session task holds to that too.
#[test]
fn a_desktop_size_asked_of_a_session_with_monitors_is_not_sent_when_ready() {
    captured_log::install();
    let (server, transport) = leg_taking_monitor_data(&display_control_ready());
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        laid_out(window_mode_login()),
        input_rx,
        login_tx,
        page,
    ));
    assert!(
        poll_once(&mut task).is_pending(),
        "logged in, display control ready"
    );
    let before = layouts_in(&server.sent());
    controller.request_desktop_size(1600, 900, 200);
    server.push(&fastpath_bitmap());
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    assert_eq!(layouts_in(&server.sent()), before, "nothing sent");
    let records = captured_log::records();
    assert!(
        warned(&records, |line| line
            .starts_with("desktop size request for 1600x900 not sent: ")),
        "{records:?}"
    );
    drop(controller);
}

/// A request refused for its size, here an odd width, which MS-RDPEDISP
/// 2.2.2.2.1 forbids whatever the caps, is a warning naming that once and is
/// not held: whether display control was ready when it was asked or became
/// ready while it waited, nothing goes out, and the events after it bring
/// no second warning. It records no scale either (R13), since it asked the
/// server for nothing: from a desktop logged in at 200%, the next request
/// at 100 still asks for 100/100, where one recorded at the refusal would
/// ask for no scale and leave the desktop its 200%.
#[test]
fn a_request_refused_for_its_size_is_not_held() {
    for ready in [true, false] {
        captured_log::install();
        let after = if ready {
            display_control_ready()
        } else {
            display_control_open()
        };
        let (server, controller, mut task, _page) = resizing_session(200, &after);
        controller.request_desktop_size(1281, 800, 100);
        assert!(poll_once(&mut task).is_pending(), "{ready}");
        if !ready {
            server.push(&display_control_caps(16, 8192, 8192));
        }
        for _ in 0..2 {
            server.push(&fastpath_bitmap());
            assert!(poll_once(&mut task).is_pending(), "{ready}");
        }
        let records = captured_log::records();
        let refused = records
            .iter()
            .filter(|(level, line)| {
                *level == log::Level::Warn
                    && line.starts_with("desktop size request for 1281x800 not sent: ")
                    && line.contains("is odd")
            })
            .count();
        assert_eq!(refused, 1, "{ready}: {records:?}");
        assert_eq!(layouts_in(&server.sent()), 0, "{ready}");
        assert_eq!(
            ask(&server, &mut task, &controller, 100),
            [AT_100],
            "{ready}: no scale recorded"
        );
        drop(controller);
    }
}

// ---- the clipboard (docs/design/2026-09-28-clipboard.md, "wasm") -----------

/// One connection of a session that shares the clipboard: the login names
/// `cliprdr` after rdpsnd and drdynvc, and the server gives it
/// `CLIPRDR_CHANNEL`.
fn clipboard_leg(after: &[u8]) -> (Harness, Scripted) {
    let mut script = Script::with_clipboard(true).complete();
    script.extend_from_slice(after);
    Harness::new(&script)
}

/// Core's scripted login with the clipboard shared both ways.
fn sharing() -> SessionLogin {
    let mut options = remo_core::testing::options();
    options.clipboard = Some(ClipboardDirection::Both);
    SessionLogin::without_layout(options).expect("no layout")
}

/// The Connect Initial a session of `r` sends a server that runs `script`.
fn connect_initial_of(r: LoginRequest, script: &Script) -> Vec<u8> {
    let (server, transport) = Harness::new(&script.complete());
    server.hang_up();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    block_on(run(
        transport,
        PROXY_URL.into(),
        r.session_login().expect("no layout"),
        input_rx,
        login_tx,
        Page::default(),
    ));
    drop(controller);
    connect_initial(&server.sent())
}

/// `clipboard: 'off'` names no `cliprdr` channel in Client Network Data
/// (MS-RDPBCGR 2.2.1.3.4.1), which is what keeps grd from opening its
/// clipboard for the session; every direction names it. From the page's
/// request, as `connect` reads it, to the wire.
#[test]
fn clipboard_off_names_no_channel_and_a_direction_names_it() {
    let off = request(1280, 800, 0);
    assert!(!contains(
        &connect_initial_of(off, &Script::with_nla()),
        b"cliprdr"
    ));
    for direction in [
        ClipboardDirection::Both,
        ClipboardDirection::ToRemote,
        ClipboardDirection::ToLocal,
    ] {
        let mut on = request(1280, 800, 0);
        on.clipboard = Some(direction);
        assert!(
            contains(
                &connect_initial_of(on, &Script::with_clipboard(true)),
                b"cliprdr\0"
            ),
            "{direction}"
        );
    }
}

/// What `onClipboard` is told of a login that asked for the clipboard: that
/// it got the channel.
fn open() -> ClipboardReport {
    ClipboardReport::Channel { open: true }
}

/// And that the server's clipboard has started, its first Monitor Ready
/// (SC-10 of docs/audit/2026-11-16-server-compatibility.md).
fn started() -> ClipboardReport {
    ClipboardReport::Started
}

/// A login that asked for the clipboard tells the page whether it got the
/// channel, `{ kind: 'channel', open }`, after every login, the first and a
/// redirected one, before any other clipboard report of that login: asking
/// is not having, since a server may give `cliprdr` no id, or one login
/// refuses (core's `has_clipboard`), and the page shows what the session
/// has. Here the redirected login's server gives it the I/O channel's id.
/// Each login's report comes before an offer the page queued while that
/// login was under way, which the loop reads the moment it starts.
#[test]
fn every_login_that_asked_for_the_clipboard_reports_whether_it_got_the_channel_first() {
    let (first, transport) = clipboard_leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        sharing(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    // Queued before the first login, as the redirect's offer is below: the
    // page has no controller then today, but the order must not rest on it.
    controller.share_clipboard_text("early");
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    cliprdr_init(&first, &mut task);
    controller.share_clipboard_text("first");
    assert!(poll_once(&mut task).is_pending());

    // An offer the page queued while the redirect's login was under way goes
    // out straight after it: the report still comes first.
    let refused = Script {
        channels: vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, IO_CHANNEL],
        ..Script::with_clipboard(true)
    };
    let (second, next) = leg_waiting_for_fontmap(&refused);
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(
        poll_once(&mut task).is_pending(),
        "the redirect's login waits"
    );
    controller.share_clipboard_text("second");
    second.push(&fontmap_and(&[]));
    assert!(poll_once(&mut task).is_pending(), "logged in again");

    let told: Vec<Call> = page
        .calls()
        .into_iter()
        .filter(|call| matches!(call, Call::Status(..) | Call::Clipboard(_)))
        .collect();
    assert_eq!(
        told,
        [
            Call::Status("connected".into(), String::new()),
            Call::Clipboard(open()),
            Call::Clipboard(offered(ClipboardOffer::NotReady, "early")),
            // The server's clipboard starts, and an offer goes.
            Call::Clipboard(started()),
            Call::Clipboard(offered(ClipboardOffer::Sent, "first")),
            Call::Status("redirecting".into(), TARGET.into()),
            Call::Status("connected".into(), String::new()),
            Call::Clipboard(ClipboardReport::Channel { open: false }),
            Call::Clipboard(offered(ClipboardOffer::NoChannel, "second")),
        ]
    );
    drop(controller);
}

/// A Format Data Response with CB_RESPONSE_OK (MS-RDPECLIP 2.2.5.2) carrying
/// `text` as CF_UNICODETEXT: UTF-16LE and a closing NUL.
fn text_response(text: &str) -> Vec<u8> {
    let data: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    static_channel(CLIPRDR_CHANNEL, &cliprdr_pdu(0x0005, 0x0001, &data))
}

/// A Format Data Response with CB_RESPONSE_FAIL (MS-RDPECLIP 2.2.5.2).
fn failed_response() -> Vec<u8> {
    static_channel(CLIPRDR_CHANNEL, &cliprdr_pdu(0x0005, 0x0002, &[]))
}

/// A session sharing the clipboard, and what a test drives it with.
struct Sharing<F> {
    server: Harness,
    page: Page,
    controller: RdpController,
    task: std::pin::Pin<Box<F>>,
}

/// A session of `r`, whose clipboard is on, logged in over a clipboard leg
/// with grd's clipboard init done.
fn sharing_session(r: LoginRequest) -> Sharing<impl std::future::Future<Output = ()>> {
    let (server, transport) = clipboard_leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    *page.link.borrow_mut() = Some(controller.link());
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        r.session_login().expect("no layout"),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    cliprdr_init(&server, &mut task);
    Sharing {
        server,
        page,
        controller,
        task,
    }
}

/// A remote copy as grd makes one after the user's key: the key, grd's list
/// with text, the client's request for it, and `answer`.
fn remote_copy<F: std::future::Future>(
    server: &Harness,
    task: &mut std::pin::Pin<Box<F>>,
    controller: &RdpController,
    answer: &[u8],
) {
    let requests = text_requests(server);
    controller.key_down(0, 0x2E);
    assert!(poll_once(task).is_pending());
    server.push(&format_list(&[1, 13]));
    assert!(poll_once(task).is_pending());
    assert_eq!(text_requests(server), requests + 1, "fetched");
    server.push(answer);
    assert!(poll_once(task).is_pending());
}

fn remote_text(text: &str) -> ClipboardReport {
    ClipboardReport::Text(ClipboardText::from(text.to_string()))
}

/// What the remote's clipboard brought reaches `onClipboard`: a copy's
/// text, and a copy the server failed.
#[test]
fn a_remote_copy_reaches_on_clipboard() {
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    remote_copy(
        &s.server,
        &mut s.task,
        &s.controller,
        &text_response("hello world"),
    );
    remote_copy(&s.server, &mut s.task, &s.controller, &failed_response());
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            listed_text(),
            remote_text("hello world"),
            listed_text(),
            ClipboardReport::NotCopied(NotCopied::Failed)
        ]
    );
}

/// The report of grd's list for a text, `1, 13`: CF_UNICODETEXT, and
/// CF_TEXT as another format, after the person's key.
fn listed_text() -> ClipboardReport {
    ClipboardReport::RemoteList {
        text: true,
        image: false,
        files: false,
        other: true,
        intent: true,
    }
}

/// What the remote clipboard holds and the server's answer to the page's
/// offer reach `onClipboard`
/// (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3), after
/// the login's channel report: a list that follows no key, and so is not
/// fetched, as a copy made with the mouse alone, and grd's OK to an offer.
#[test]
fn a_remote_list_and_the_answer_to_an_offer_reach_on_clipboard() {
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    let requests = text_requests(&s.server);
    s.server.push(&format_list(&[1, 13]));
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(text_requests(&s.server), requests, "not fetched");

    s.controller.share_clipboard_text("mine");
    assert!(poll_once(&mut s.task).is_pending());
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            ClipboardReport::RemoteList {
                text: true,
                image: false,
                files: false,
                other: true,
                intent: false,
            },
            offered(ClipboardOffer::Sent, "mine"),
            ClipboardReport::OfferAnswered { ok: true },
        ]
    );
}

/// A server clipboard that starts over, Monitor Ready again as a restarted
/// rdpclip.exe sends it (MS-RDPECLIP 2.2.2.2), forgets the offer the page
/// made, which no answer had settled, and the page hears it, `{ kind:
/// 'offer-dropped' }`, after the offer's own report, so a send of files it
/// shows can end (Q2-10 of docs/audit/2026-11-06-release-review/). The
/// session goes on.
#[test]
fn a_server_clipboard_that_starts_over_tells_the_page_its_offer_is_gone() {
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    s.controller.share_clipboard_text("mine");
    assert!(poll_once(&mut s.task).is_pending());
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_2));
    assert!(poll_once(&mut s.task).is_pending(), "the session goes on");
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            offered(ClipboardOffer::Sent, "mine"),
            ClipboardReport::OfferDropped,
        ]
    );
}

/// A remote text with an escape sequence, a C1 control, DEL, TAB, LF and
/// two bidirectional controls: the design's case ("Tests in core", the
/// control-character setting).
const CONTROLS: &str = "a\u{1b}[201~b\u{9b}c\u{7f}\td\ne\u{202e}f\u{2067}g";

/// `clipboardControls` reaches core as the page passed it, and core cleans
/// the remote's text under it before the page sees it: `keep` hands the
/// server's control characters on whole, `strip` removes the C0 controls
/// but TAB and LF, DEL and the C1 controls, and `strip-bidi` the
/// bidirectional controls as well.
#[test]
fn keep_delivers_the_servers_control_characters_whole_and_strip_removes_them() {
    for (controls, delivered) in [
        (ClipboardControls::Keep, CONTROLS),
        (ClipboardControls::Strip, "a[201~bc\td\ne\u{202e}f\u{2067}g"),
        (ClipboardControls::StripBidi, "a[201~bc\td\nefg"),
    ] {
        let mut r = request(1280, 800, 0);
        r.clipboard = Some(ClipboardDirection::Both);
        r.clipboard_controls = controls;
        let mut s = sharing_session(r);
        remote_copy(
            &s.server,
            &mut s.task,
            &s.controller,
            &text_response(CONTROLS),
        );
        assert_eq!(
            s.page.clipboard(),
            [open(), started(), listed_text(), remote_text(delivered)],
            "{controls}"
        );
    }
}

/// Each clipboard message the client sent in one chunk, with the index of
/// the frame that carried it among `frames`.
fn cliprdr_sent(frames: &[Vec<u8>]) -> Vec<(usize, Vec<u8>)> {
    frames
        .iter()
        .enumerate()
        .flat_map(|(i, frame)| {
            sent_on_channel(std::slice::from_ref(frame), CLIPRDR_CHANNEL)
                .into_iter()
                .map(move |chunk| (i, chunk.data))
        })
        .collect()
}

/// The long-name Format List (MS-RDPECLIP 2.2.3.1.2) this client offers a
/// text with: CF_UNICODETEXT (13) and an empty name.
const OFFER_LIST: [u8; 14] = [
    0x02, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// The empty Format List this client sends at every Monitor Ready.
const EMPTY_LIST: [u8; 8] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

fn offered(outcome: ClipboardOffer, text: &str) -> ClipboardReport {
    ClipboardReport::Offer {
        outcome,
        bytes: unicode_text_len(text),
        image: false,
        files: false,
        clear: false,
        held: None,
    }
}

/// What `onClipboard` is told of a clear: an offer's outcome, with `clear`
/// and no bytes.
fn cleared(outcome: ClipboardOffer) -> ClipboardReport {
    ClipboardReport::Offer {
        outcome,
        bytes: 0,
        image: false,
        files: false,
        clear: true,
        held: None,
    }
}

/// The page's offer goes on the one input queue, so an offer queued before
/// the paste chord's keys reaches the wire before them: grd fetches an
/// offered text as its list arrives, and a paste that followed at once
/// pasted the new text in all 40 of spike A's tries. The page is told the
/// offer went, with its size, and grd's request for it gets the text.
#[test]
fn an_offer_queued_before_a_key_goes_out_before_it() {
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    let before = s.server.sent().len();

    s.controller.share_clipboard_text("pasted åäö");
    s.controller.key_down(0, 0x2F);
    assert!(poll_once(&mut s.task).is_pending());
    let sent = &s.server.sent()[before..];
    let list_at = cliprdr_sent(sent)
        .into_iter()
        .find(|(_, message)| message == &OFFER_LIST)
        .map(|(at, _)| at)
        .expect("the offer's Format List");
    let key_at = sent
        .iter()
        .position(|frame| input_kinds(std::slice::from_ref(frame)) == ["key"])
        .expect("the key");
    assert!(
        list_at < key_at,
        "the list at {list_at}, the key at {key_at}"
    );
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            offered(ClipboardOffer::Sent, "pasted åäö")
        ]
    );

    let before = s.server.sent().len();
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_4_1));
    assert!(poll_once(&mut s.task).is_pending());
    let unicode: Vec<u8> = "pasted åäö"
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(
        cliprdr_sent(&s.server.sent()[before..])
            .into_iter()
            .map(|(_, message)| message)
            .collect::<Vec<_>>(),
        [cliprdr_pdu(0x0005, 0x0001, &unicode)],
        "grd's request is answered with the text"
    );
}

// ---- a paste in slices (docs/design/2026-11-23-a-paste-in-slices.md, 6) ----

/// A text of lines whose CF_UNICODETEXT is `wire` bytes or a line under.
fn lines_of(wire: usize) -> String {
    let mut text = String::new();
    let mut bytes = 2;
    for line in 0usize.. {
        let next = format!("{line:06} a line of the pasted text, räksmörgås\n");
        let cost = unicode_text_len(&next) - 2;
        if bytes + cost > wire {
            break;
        }
        text.push_str(&next);
        bytes += cost;
    }
    text
}

/// How often the page was told a clipboard message began to leave in
/// slices, and how often that the last slice had gone.
fn leaving_and_left(page: &Page) -> (usize, usize) {
    let said = page.clipboard();
    let count = |what: &ClipboardReport| said.iter().filter(|r| *r == what).count();
    (
        count(&ClipboardReport::Leaving),
        count(&ClipboardReport::Left),
    )
}

/// A pasted text past one slice leaves a slice a breath: the page's sound
/// and typing share the thread a paste is sent on, and a megabyte sent in
/// one go held it long enough to be heard. The loop asks the host for a
/// breath only while a slice waits, sends one slice for each, and what
/// crosses is the answer whole. The page hears when it begins to leave and
/// when the last slice has gone, once each, which is what it holds a
/// paste's keys for.
#[test]
fn a_large_answer_leaves_a_slice_a_breath() {
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    assert_eq!(
        s.page.breaths_taken.get(),
        0,
        "no breath with nothing waiting"
    );
    s.page.breaths.set(Some(0));

    let text = lines_of(5 * CLIPBOARD_SLICE_BYTES);
    let message = 8 + unicode_text_len(&text);
    let slices = message.div_ceil(CLIPBOARD_SLICE_BYTES);
    assert_eq!(slices, 5);
    s.controller.share_clipboard_text(&text);
    assert!(poll_once(&mut s.task).is_pending());
    let before = s.server.sent().len();
    let sends = s.server.sends();
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_4_1));
    assert!(poll_once(&mut s.task).is_pending());
    assert!(
        cliprdr_sent(&s.server.sent()[before..]).is_empty(),
        "nothing of the answer leaves before a breath"
    );
    assert_eq!(leaving_and_left(&s.page), (1, 0), "said as it begins");

    // The sends that are not slices: the one key below.
    let mut keys = 0;
    for slice in 1..=slices {
        s.page.breaths.set(Some(1));
        assert!(poll_once(&mut s.task).is_pending());
        // The answer's last chunk is a send of its own, straight behind the
        // last slice here: core holds it back for the workaround for
        // gnome-remote-desktop's four seconds, and with no word from the
        // proxy to go by, as in this test, the loop sends it at once.
        let end = usize::from(slice == slices);
        assert_eq!(
            s.server.sends(),
            sends + keys + slice + end,
            "a slice a breath"
        );
        assert_eq!(s.page.breaths_taken.get(), slice as u32);
        // A key meanwhile goes at once, the rest of the answer still here.
        if slice == 1 {
            let frames = s.server.sent().len();
            s.controller.key_down(0, 0x1E);
            assert!(poll_once(&mut s.task).is_pending());
            assert_eq!(
                input_kinds(&s.server.sent()[frames..]),
                ["key"],
                "the key between two slices"
            );
            keys = 1;
            assert_eq!(s.server.sends(), sends + keys + slice);
        }
        let left = usize::from(slice == slices);
        assert_eq!(leaving_and_left(&s.page), (1, left), "slice {slice}");
    }
    assert_eq!(s.page.clipboard().last(), Some(&ClipboardReport::Left));
    // Nothing waits any more, so no breath is asked for.
    s.page.breaths.set(Some(1));
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(s.page.breaths_taken.get(), slices as u32);

    let unicode: Vec<u8> = text
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let answer: Vec<u8> = cliprdr_sent(&s.server.sent()[before..])
        .into_iter()
        .flat_map(|(_, data)| data)
        .collect();
    assert_eq!(answer.len(), message);
    assert!(
        answer == cliprdr_pdu(0x0005, 0x0001, &unicode),
        "the text whole"
    );
}

// ---- THE WORKAROUND FOR GNOME-REMOTE-DESKTOP'S FOUR SECONDS ----
// docs/design/2026-11-24-a-text-that-arrives-late.md. gnome-remote-desktop
// drops a text's answer that completes more than 4 s after its request and
// asks again when the application pastes. Core holds the answer's last
// chunk back, and the loop lets it go by the proxy's echo: at once for a
// text that arrived in time, behind the paste's keys for one that arrived
// late, where it completes the answer to the application's own request.

/// The server's Format Data Request for CF_UNICODETEXT.
fn request_for_text() -> Vec<u8> {
    static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_4_1)
}

/// What a test of the workaround starts from: a session whose proxy has
/// answered a ping (round trip 20 ms), a text of five slices offered, the
/// server's request for it read at 1 s on the page's clock, and every slice
/// gone at 1.1 s. `before` is where the answer begins in what was sent.
/// The request comes before any key, as gnome-remote-desktop's does as the
/// text is offered ([`text_gone`]), or behind a key, as a server's that
/// asks only when an application pastes ([`text_gone_behind_a_key`]).
struct TextGone<F> {
    s: Sharing<F>,
    before: usize,
    text: String,
}

fn text_gone() -> TextGone<impl std::future::Future<Output = ()>> {
    text_gone_with(false)
}

fn text_gone_behind_a_key() -> TextGone<impl std::future::Future<Output = ()>> {
    text_gone_with(true)
}

fn text_gone_with(key_first: bool) -> TextGone<impl std::future::Future<Output = ()>> {
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    s.page
        .proxy_answers(Duration::from_millis(500), Duration::from_millis(20));
    let text = lines_of(5 * CLIPBOARD_SLICE_BYTES);
    s.controller.share_clipboard_text(&text);
    assert!(poll_once(&mut s.task).is_pending());
    if key_first {
        s.controller.key_down(0, 0x2F);
        assert!(poll_once(&mut s.task).is_pending());
    }
    let before = s.server.sent().len();
    s.page.now.set(Duration::from_millis(1_000));
    s.server.push(&request_for_text());
    s.page.breaths.set(Some(0));
    assert!(poll_once(&mut s.task).is_pending());
    s.page.now.set(Duration::from_millis(1_100));
    s.page.breaths.set(None);
    assert!(poll_once(&mut s.task).is_pending());
    TextGone { s, before, text }
}

/// The answer's chunks sent since `before`, as (how many, whether the last
/// of them closes the message).
fn answer_sent<F>(s: &Sharing<F>, before: usize) -> (usize, bool) {
    let chunks: Vec<SentChunk> = sent_on_channel(&s.server.sent()[before..], CLIPRDR_CHANNEL);
    let closed = chunks.last().is_some_and(|chunk| chunk.flags & 0x02 != 0);
    (chunks.len(), closed)
}

/// The text's answer whole, as it crosses the channel.
fn whole_answer(text: &str) -> Vec<u8> {
    let unicode: Vec<u8> = text
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    cliprdr_pdu(0x0005, 0x0001, &unicode)
}

/// What crossed the channel since `before`, put together.
fn crossed<F>(s: &Sharing<F>, before: usize) -> Vec<u8> {
    cliprdr_sent(&s.server.sent()[before..])
        .into_iter()
        .flat_map(|(_, data)| data)
        .collect()
}

/// The text gone, its last chunk stays, a ping follows it, and the page is
/// not yet told the text has left: its keys wait.
#[test]
fn a_texts_last_chunk_waits_for_the_proxys_word_that_the_text_has_arrived() {
    let t = text_gone();
    let chunks = whole_answer(&t.text).len().div_ceil(1600);
    assert_eq!(answer_sent(&t.s, t.before), (chunks - 1, false));
    assert_eq!(*t.s.page.pings.borrow(), [Duration::from_millis(1_100)]);
    assert_eq!(leaving_and_left(&t.s.page), (1, 0), "the keys still wait");
}

/// In time, 0.6 s after the request: the chunk goes at the proxy's answer,
/// and then the page hears the text has left, as before the workaround.
#[test]
fn a_text_that_arrived_in_time_has_its_last_chunk_sent_at_once() {
    let mut t = text_gone();
    // An answer to the ping that waited when the text left says nothing of
    // the text: the loop asks again.
    t.s.page.now.set(Duration::from_millis(1_300));
    t.s.page
        .proxy_answers(Duration::from_millis(1_050), Duration::from_millis(20));
    assert!(poll_once(&mut t.s.task).is_pending());
    assert!(!answer_sent(&t.s, t.before).1, "the chunk stays");
    assert_eq!(t.s.page.pings.borrow().len(), 2, "asked again");
    assert_eq!(leaving_and_left(&t.s.page), (1, 0));

    t.s.page.now.set(Duration::from_millis(1_600));
    t.s.page
        .proxy_answers(Duration::from_millis(1_300), Duration::from_millis(20));
    assert!(poll_once(&mut t.s.task).is_pending());
    assert!(
        crossed(&t.s, t.before) == whole_answer(&t.text),
        "the text whole"
    );
    assert_eq!(leaving_and_left(&t.s.page), (1, 1));
    assert_eq!(t.s.page.clipboard().last(), Some(&ClipboardReport::Left));
    assert!(t.s.page.sleeps.borrow().is_empty());
    assert_eq!(t.s.page.pings.borrow().len(), 2, "no ping behind any keys");

    // In time, the server holds the text: a paste of it again is still
    // offered (docs/design/2026-12-11-an-offer-sent-once.md).
    t.s.controller.share_clipboard_text_again(&t.text);
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(
        t.s.page.clipboard().last(),
        Some(&still_offered(&t.text, false, false, true))
    );
    assert_eq!(text_lists(&t.s, t.before), 0);
}

/// Late, 4.2 s after a request that came as the text was offered:
/// gnome-remote-desktop has dropped it. The page is told the text has left,
/// so the paste's keys go; the application asks, and the chunk completes the
/// answer to that request. The text crosses once. Until that request the
/// chunk stays, however long: no application waited on the early one, and
/// the paste may be minutes away, or made from the remote desktop's own
/// menu with no keys of the page's at all.
#[test]
fn a_text_that_arrived_late_keeps_its_last_chunk_for_the_request_the_paste_makes() {
    let mut t = text_gone();
    t.s.page.now.set(Duration::from_millis(5_200));
    t.s.page
        .proxy_answers(Duration::from_millis(1_100), Duration::from_millis(20));
    assert!(poll_once(&mut t.s.task).is_pending());
    assert!(!answer_sent(&t.s, t.before).1, "the chunk stays");
    assert_eq!(leaving_and_left(&t.s.page), (1, 1), "the keys may go");
    assert_eq!(t.s.page.pings.borrow().len(), 1, "no ping behind the keys");

    // Nothing but a request lets it go: not the proxy's answers, not time.
    t.s.page.now.set(Duration::from_millis(65_000));
    t.s.page
        .proxy_answers(Duration::from_millis(64_000), Duration::from_millis(20));
    assert!(poll_once(&mut t.s.task).is_pending());
    assert!(!answer_sent(&t.s, t.before).1, "the chunk stays");
    assert!(t.s.page.sleeps.borrow().is_empty());

    // The paste's key, then the request the application's paste makes.
    let frames = t.s.server.sent().len();
    t.s.controller.key_down(0, 0x2F);
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(input_kinds(&t.s.server.sent()[frames..]), ["key"]);
    assert!(!answer_sent(&t.s, t.before).1, "the chunk still stays");

    let sends = t.s.server.sends();
    t.s.server.push(&request_for_text());
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(t.s.server.sends(), sends + 1, "the chunk alone");
    assert!(
        crossed(&t.s, t.before) == whole_answer(&t.text),
        "the text whole, and once"
    );
    // No second answer leaves, and the page hears nothing more.
    t.s.page.breaths.set(None);
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(t.s.server.sends(), sends + 1);
    assert_eq!(leaving_and_left(&t.s.page), (1, 1));

    // The watch is over: a late answer of the proxy's sends nothing.
    t.s.page
        .proxy_answers(Duration::from_millis(5_200), Duration::from_millis(20));
    t.s.page.slept.set(9);
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(t.s.server.sends(), sends + 1);
    assert!(t.s.page.sleeps.borrow().is_empty());
}

/// Late, the request having come behind a key: an application may wait on
/// it, as on a server that asks only when one pastes and waits longer than
/// gnome-remote-desktop does. The chunk goes 150 ms after the ping behind
/// the keys is answered, the server having asked nothing new.
#[test]
fn a_late_text_asked_for_behind_a_key_gets_its_last_chunk_after_the_settle() {
    let mut t = text_gone_behind_a_key();
    t.s.page.now.set(Duration::from_millis(5_200));
    t.s.page
        .proxy_answers(Duration::from_millis(1_100), Duration::from_millis(20));
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(leaving_and_left(&t.s.page), (1, 1));
    assert_eq!(
        t.s.page.pings.borrow().last(),
        Some(&Duration::from_millis(5_200)),
        "a ping behind the keys"
    );

    // The ping behind the keys is answered: the last call begins.
    t.s.page.now.set(Duration::from_millis(5_240));
    t.s.page
        .proxy_answers(Duration::from_millis(5_200), Duration::from_millis(20));
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(*t.s.page.sleeps.borrow(), [END_SETTLE]);
    assert_eq!(END_SETTLE, Duration::from_millis(150));
    assert!(
        !answer_sent(&t.s, t.before).1,
        "not before the settle is over"
    );

    t.s.page.slept.set(1);
    assert!(poll_once(&mut t.s.task).is_pending());
    assert!(
        crossed(&t.s, t.before) == whole_answer(&t.text),
        "the text whole"
    );
    assert_eq!(leaving_and_left(&t.s.page), (1, 1));

    // Sent late with no new request: gnome-remote-desktop may hold no copy,
    // though the remote clipboard is still ours. A paste of the same text
    // is a new offer, whose list has the server read it anew, where one
    // still offered would let the paste's keys overtake a text the server
    // has to ask for again (docs/design/2026-12-11-an-offer-sent-once.md).
    let after = t.s.server.sent().len();
    t.s.controller.share_clipboard_text_again(&t.text);
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(
        t.s.page.clipboard().last(),
        Some(&offered(ClipboardOffer::Sent, &t.text))
    );
    assert_eq!(text_lists(&t.s, after), 1);
}

// ---- an offer sent once (docs/design/2026-12-11-an-offer-sent-once.md) ----
// The text the remote clipboard holds offered again, by a paste after Sync
// automatically offered it as the page got the focus, or by a second paste
// there, sends nothing: gnome-remote-desktop drops what it fetched of a copy
// at every Format List a client sends (`grd-clipboard-rdp.c`, read in 51.0),
// so the second list had the text cross the network again, and the paste's
// keys wait for it. The page marks such a paste (`again`); a copy made here
// is always sent.

/// What `onClipboard` is told of a text offered again that the remote
/// clipboard holds already, with where its answer stands.
fn still_offered(text: &str, leaving: bool, answered: bool, asked: bool) -> ClipboardReport {
    ClipboardReport::Offer {
        outcome: ClipboardOffer::StillOffered,
        bytes: unicode_text_len(text),
        image: false,
        files: false,
        clear: false,
        held: Some(HeldOffer {
            leaving,
            answered,
            asked,
        }),
    }
}

/// How many Format Lists offering a text the client sent since `before`.
fn text_lists<F>(s: &Sharing<F>, before: usize) -> usize {
    cliprdr_sent(&s.server.sent()[before..])
        .into_iter()
        .filter(|(_, message)| message == &OFFER_LIST)
        .count()
}

/// The text offered again sends no second list, before the server's answer
/// to the first and after it, and the page hears `still-offered` with where
/// the answer stands; the server's request is answered with the text, once.
#[test]
fn the_text_offered_again_sends_nothing_and_says_where_its_answer_stands() {
    let mut s = sharing_session(shared_both_ways());
    let text = "pasted\nåäö";
    let before = s.server.sent().len();
    s.controller.share_clipboard_text(text);
    assert!(poll_once(&mut s.task).is_pending());
    s.controller.share_clipboard_text_again(text);
    assert!(poll_once(&mut s.task).is_pending());
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    assert!(poll_once(&mut s.task).is_pending());
    s.controller.share_clipboard_text_again(text);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(text_lists(&s, before), 1, "one list");
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            offered(ClipboardOffer::Sent, text),
            still_offered(text, false, false, false),
            ClipboardReport::OfferAnswered { ok: true },
            still_offered(text, false, true, false),
        ]
    );

    let answer_at = s.server.sent().len();
    s.server.push(&request_for_text());
    assert!(poll_once(&mut s.task).is_pending());
    assert!(
        crossed(&s, answer_at) == whole_answer(text),
        "the text, as before"
    );
    // Asked for now: a paste of it again has nothing to wait for.
    s.controller.share_clipboard_text_again(text);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        s.page.clipboard().last(),
        Some(&still_offered(text, false, true, true))
    );
    assert_eq!(text_lists(&s, before), 1, "still one list");

    // The same text copied here again is a new offer, whatever core holds:
    // the server may hold a copy of its own it never announced.
    s.controller.share_clipboard_text(text);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        s.page.clipboard().last(),
        Some(&offered(ClipboardOffer::Sent, text))
    );
    assert_eq!(text_lists(&s, before), 2, "a second list");
}

/// The text offered again while its answer still leaves a slice a breath:
/// nothing goes ahead of the slices, which an offer of another text sends
/// whole and at once before its list, and the page hears `still-offered`
/// with `leaving`, so that it holds the paste's keys until `left`. The
/// answer crosses once.
#[test]
fn the_text_offered_again_while_its_answer_leaves_is_said_leaving() {
    let mut s = sharing_session(shared_both_ways());
    s.page.breaths.set(Some(0));
    let text = lines_of(5 * CLIPBOARD_SLICE_BYTES);
    s.controller.share_clipboard_text(&text);
    assert!(poll_once(&mut s.task).is_pending());
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    assert!(poll_once(&mut s.task).is_pending());
    let before = s.server.sent().len();
    let sends = s.server.sends();
    s.server.push(&request_for_text());
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(leaving_and_left(&s.page), (1, 0));
    s.page.breaths.set(Some(1));
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(s.server.sends(), sends + 1, "one slice gone");

    s.controller.share_clipboard_text_again(&text);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        s.server.sends(),
        sends + 1,
        "nothing sent ahead of the slices"
    );
    assert_eq!(
        s.page.clipboard().last(),
        Some(&still_offered(&text, true, true, true))
    );

    s.page.breaths.set(None);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(leaving_and_left(&s.page), (1, 1));
    assert!(
        crossed(&s, before) == whole_answer(&text),
        "the text whole, and once"
    );
    assert_eq!(text_lists(&s, before), 0);
}

/// THE WORKAROUND FOR GNOME-REMOTE-DESKTOP'S FOUR SECONDS, with Sync
/// automatically: the text it offered as the page got the focus arrived
/// late, its last chunk kept for a request that came before any key. The
/// person's paste offers the same text again: nothing is sent, the kept
/// chunk stays, and the page hears `still-offered` with nothing leaving, so
/// the paste's keys go at once; the application's request then has the
/// chunk complete the answer, and the text crosses once. Offered again as a
/// new list, the kept chunk went ahead of it and the text was fetched and
/// crossed again.
#[test]
fn a_late_text_offered_again_lets_its_keys_go_and_the_paste_completes_it() {
    let mut t = text_gone();
    // gnome-remote-desktop answers the list as it asks for the text.
    t.s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    assert!(poll_once(&mut t.s.task).is_pending());
    t.s.page.now.set(Duration::from_millis(5_200));
    t.s.page
        .proxy_answers(Duration::from_millis(1_100), Duration::from_millis(20));
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(
        leaving_and_left(&t.s.page),
        (1, 1),
        "found late, its chunk kept"
    );

    let sends = t.s.server.sends();
    t.s.controller.share_clipboard_text_again(&t.text);
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(t.s.server.sends(), sends, "nothing sent");
    assert_eq!(
        t.s.page.clipboard().last(),
        Some(&still_offered(&t.text, false, true, true))
    );

    // The paste's key, then the application's request: the chunk alone.
    t.s.controller.key_down(0, 0x2F);
    assert!(poll_once(&mut t.s.task).is_pending());
    let sends = t.s.server.sends();
    t.s.server.push(&request_for_text());
    assert!(poll_once(&mut t.s.task).is_pending());
    assert_eq!(t.s.server.sends(), sends + 1, "the chunk alone");
    assert!(
        crossed(&t.s, t.before) == whole_answer(&t.text),
        "the text whole, and once"
    );
    assert_eq!(text_lists(&t.s, t.before), 0);
}

/// The loop tells the page's host the text core holds offered, which a
/// large text read in pieces is compared with as it is read (`paste.rs`),
/// and that none is once a copy on the remote desktop took it away, once an
/// image replaced it, at a redirect before the old session goes, and at the
/// session's end: the person's clipboard is held no longer than the session
/// holds it.
#[test]
fn the_loop_tells_the_host_the_text_core_holds_offered_and_forgets_it() {
    let (first, transport) = clipboard_leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    *page.link.borrow_mut() = Some(controller.link());
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        shared_both_ways().session_login().expect("no layout"),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    cliprdr_init(&first, &mut task);
    let held = || {
        page.offered
            .borrow()
            .as_ref()
            .map(ClipboardTextOffered::wire_len)
    };
    let linked = || controller.link().text_offered().map(|o| o.wire_len());
    let mine = Some(unicode_text_len("mine"));
    assert_eq!(held(), None);

    controller.share_clipboard_text("mine");
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(held(), mine);
    assert_eq!(linked(), mine, "handed to the controller's link");
    // A copy on the remote desktop takes the offer away, once the server
    // has answered the offer's list: one that crossed it would not.
    first.push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    first.push(&format_list(&[1, 13]));
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(held(), None);
    assert_eq!(linked(), None);
    controller.share_clipboard_text("mine");
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(held(), mine);
    // An image is no text.
    controller.share_clipboard_image(png(2, 2, b""), 2, 2, vec![0; 16], None, None, None);
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(held(), None);
    controller.share_clipboard_text("mine");
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(held(), mine);

    // A redirect: forgotten while the next login is still under way.
    let (second, next) = leg_waiting_for_fontmap(&Script::with_clipboard(true));
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(
        poll_once(&mut task).is_pending(),
        "the redirect's login waits"
    );
    assert_eq!(held(), None);
    assert_eq!(linked(), None);
    second.push(&fontmap_and(&[]));
    assert!(poll_once(&mut task).is_pending(), "logged in again");
    cliprdr_init(&second, &mut task);
    controller.share_clipboard_text("mine");
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(held(), mine);

    second.hang_up();
    assert!(poll_once(&mut task).is_ready(), "the session's end");
    assert_eq!(held(), None);
    assert_eq!(linked(), None);
}

/// A text held as the page holds one, read a range at a time.
struct Units(Vec<u16>);

impl PastedText for Units {
    fn units(&self) -> u32 {
        self.0.len() as u32
    }
    fn unit(&self, at: u32) -> u16 {
        self.0.get(at as usize).copied().unwrap_or(0)
    }
    fn text(&self, from: u32, to: u32) -> String {
        String::from_utf16_lossy(&self.0[from as usize..to as usize])
    }
}

/// A large text the page hands over is read a piece a task and compared, as
/// each piece is read, with the text core holds offered, which the
/// controller's link has from the loop: the same text is `still-offered`
/// with no pass over the whole when it is offered, and a text of the same
/// length that differs is sent. Pieces compared with an offer core no longer
/// holds are sent, even when it now holds the same text again, under an
/// offer of its own; and pieces never compared, a copy made here, are sent
/// whatever they hold.
#[test]
fn a_large_text_read_in_pieces_is_compared_with_the_text_offered() {
    let mut s = sharing_session(shared_both_ways());
    let text = lines_of(3 * PIECE_UNITS as usize * 2);
    assert!(text.encode_utf16().count() > 2 * PIECE_UNITS as usize);
    s.controller.share_clipboard_text(&text);
    assert!(poll_once(&mut s.task).is_pending());
    let before = s.server.sent().len();

    let held = Some(unicode_text_len(&text));
    let read = |text: &str, compared: Option<Option<ClipboardTextOffered>>| {
        let taken = s.controller.begin_pieces();
        assert_eq!(
            taken.offered().map(|o| o.wire_len()),
            held,
            "the text offered, from the link"
        );
        let units = Units(text.encode_utf16().collect());
        let pieces = block_on(prepare(
            &units,
            remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES,
            || std::future::ready(()),
            || taken.wanted(),
            || compared.unwrap_or_else(|| taken.offered()),
        ))
        .expect("wanted throughout");
        taken.queue(pieces);
    };
    read(&text, None);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        s.page.clipboard().last(),
        Some(&still_offered(&text, false, false, false))
    );
    assert_eq!(text_lists(&s, before), 0);

    let other = text.replacen("000000", "000001", 1);
    assert_eq!(unicode_text_len(&other), unicode_text_len(&text));
    read(&other, None);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        s.page.clipboard().last(),
        Some(&offered(ClipboardOffer::Sent, &other))
    );
    assert_eq!(text_lists(&s, before), 1);

    // The text copied here twice: core holds it under the second offer, and
    // pieces compared with the first are sent.
    s.controller.share_clipboard_text(&text);
    assert!(poll_once(&mut s.task).is_pending());
    let stale = s.controller.link().text_offered();
    assert_eq!(stale.as_ref().map(ClipboardTextOffered::wire_len), held);
    s.controller.share_clipboard_text(&text);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(text_lists(&s, before), 3);
    read(&text, Some(stale));
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        s.page.clipboard().last(),
        Some(&offered(ClipboardOffer::Sent, &text)),
        "compared with an offer no longer held"
    );
    assert_eq!(text_lists(&s, before), 4);
    // Compared with nothing, as the page reads a copy made here: sent.
    read(&text, Some(None));
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        s.page.clipboard().last(),
        Some(&offered(ClipboardOffer::Sent, &text))
    );
    assert_eq!(text_lists(&s, before), 5);
}

/// An image is held to the text's rule: the picture core holds, offered
/// again by the paste event in Chrome's automatic mode (`again`), is
/// `still-offered` and sends nothing; the same picture copied here again is
/// a new offer, and its list goes.
#[test]
fn an_image_offered_again_by_a_paste_sends_nothing_and_one_copied_again_is_sent() {
    let mut s = sharing_session(shared_both_ways());
    let picture = png(2, 1, b"pasted");
    let pixels = vec![1, 2, 3, 4, 5, 6, 7, 8];
    let share = |again| {
        s.controller.share_clipboard_image(
            picture.clone(),
            2,
            1,
            pixels.clone(),
            None,
            None,
            again,
        );
    };
    let before = s.server.sent().len();
    let report = |outcome, held| ClipboardReport::Offer {
        outcome,
        bytes: picture.len().max(124 + 8),
        image: true,
        files: false,
        clear: false,
        held,
    };
    share(None);
    assert!(poll_once(&mut s.task).is_pending());
    share(Some(true));
    assert!(poll_once(&mut s.task).is_pending());
    let image_lists = |s: &Sharing<_>| {
        cliprdr_sent(&s.server.sent()[before..])
            .into_iter()
            .filter(|(_, message)| message == &IMAGE_OFFER_LIST)
            .count()
    };
    assert_eq!(image_lists(&s), 1, "one list");
    assert_eq!(
        s.page.clipboard().last(),
        Some(&report(
            ClipboardOffer::StillOffered,
            Some(HeldOffer {
                leaving: false,
                answered: false,
                asked: false,
            })
        ))
    );
    share(Some(false));
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(image_lists(&s), 2, "copied again: a second list");
    assert_eq!(
        s.page.clipboard().last(),
        Some(&report(ClipboardOffer::Sent, None))
    );
}

/// Every login of a session that shares the clipboard asks core for slices,
/// a redirected one too, since the loop is what sends them.
#[test]
fn every_login_of_a_session_sharing_the_clipboard_sends_in_slices() {
    let (first, transport) = clipboard_leg(&[]);
    let page = Page::default();
    page.breaths.set(Some(0));
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        sharing(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    let (second, next) = clipboard_leg(&[]);
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(poll_once(&mut task).is_pending(), "logged in again");
    cliprdr_init(&second, &mut task);

    controller.share_clipboard_text(&lines_of(2 * CLIPBOARD_SLICE_BYTES));
    assert!(poll_once(&mut task).is_pending());
    let before = second.sent().len();
    second.push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_4_1));
    assert!(poll_once(&mut task).is_pending());
    assert!(
        cliprdr_sent(&second.sent()[before..]).is_empty(),
        "the redirected login's answer waits for a breath too"
    );
    page.breaths.set(None);
    assert!(poll_once(&mut task).is_pending());
    assert!(!cliprdr_sent(&second.sent()[before..]).is_empty());
    drop(controller);
}

/// An offer the session cannot send is reported, never an error: before
/// grd's Monitor Ready it is not ready, and nothing is kept; without the
/// clipboard the session has no channel for it.
#[test]
fn an_offer_the_session_cannot_send_is_reported_as_what_became_of_it() {
    let (server, transport) = clipboard_leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        sharing(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    controller.share_clipboard_text("too soon");
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    assert_eq!(cliprdr_sent(&server.sent()), []);

    let (_server, transport) = leg(&[]);
    let off = Page::default();
    let (no_channel, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task_off = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        off.clone(),
    ));
    assert!(poll_once(&mut task_off).is_pending(), "logged in and idle");
    no_channel.share_clipboard_text("nowhere");
    assert!(poll_once(&mut task_off).is_pending(), "the session goes on");

    assert_eq!(
        page.clipboard(),
        [open(), offered(ClipboardOffer::NotReady, "too soon")]
    );
    // A session that did not ask for the clipboard is told nothing of a
    // channel, only what became of the offer.
    assert_eq!(
        off.clipboard(),
        [offered(ClipboardOffer::NoChannel, "nowhere")]
    );
}

/// docs/design/2026-10-24-file-transfer-settings.md, 4: the page's clear
/// goes on the one input queue, so one queued before a key reaches the wire
/// before it, as a text offer's Format List, CF_UNICODETEXT alone. The page
/// is told it went, and grd's request for it gets the empty text, its
/// closing NUL alone (MS-RDPECLIP 2.2.5.2), so a paste on the remote desktop
/// inserts nothing; the server's answer to the list reaches the page as any
/// offer's does.
#[test]
fn a_clear_queued_before_a_key_goes_out_before_it_and_serves_the_empty_text() {
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    let before = s.server.sent().len();

    s.controller.clear_remote_clipboard();
    s.controller.key_down(0, 0x2F);
    assert!(poll_once(&mut s.task).is_pending());
    let sent = &s.server.sent()[before..];
    let list_at = cliprdr_sent(sent)
        .into_iter()
        .find(|(_, message)| message == &OFFER_LIST)
        .map(|(at, _)| at)
        .expect("the clear's Format List");
    let key_at = sent
        .iter()
        .position(|frame| input_kinds(std::slice::from_ref(frame)) == ["key"])
        .expect("the key");
    assert!(
        list_at < key_at,
        "the list at {list_at}, the key at {key_at}"
    );
    assert_eq!(
        s.page.clipboard(),
        [open(), started(), cleared(ClipboardOffer::Sent)]
    );

    let before = s.server.sent().len();
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_4_1));
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        cliprdr_sent(&s.server.sent()[before..])
            .into_iter()
            .map(|(_, message)| message)
            .collect::<Vec<_>>(),
        [cliprdr_pdu(0x0005, 0x0001, &[0x00, 0x00])],
        "grd's request is answered with the closing NUL alone"
    );
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            cleared(ClipboardOffer::Sent),
            ClipboardReport::OfferAnswered { ok: true },
        ]
    );
}

/// A clear the session cannot send is reported as what became of it, as an
/// offer is, and the session goes on: before grd's Monitor Ready it is not
/// ready, paused it is not shared, and without the clipboard the session
/// has no channel for it. None puts anything on the wire.
#[test]
fn a_clear_the_session_cannot_send_is_reported_as_what_became_of_it() {
    let (server, transport) = clipboard_leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        sharing(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    controller.clear_remote_clipboard();
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    assert_eq!(cliprdr_sent(&server.sent()), []);
    assert_eq!(
        page.clipboard(),
        [open(), cleared(ClipboardOffer::NotReady)]
    );

    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    let before = s.server.sent().len();
    s.controller
        .queue_clipboard_direction(ClipboardDirection::Paused);
    s.controller.clear_remote_clipboard();
    assert!(poll_once(&mut s.task).is_pending(), "the session goes on");
    assert_eq!(cliprdr_sent(&s.server.sent()[before..]), []);
    assert_eq!(
        s.page.clipboard(),
        [open(), started(), cleared(ClipboardOffer::NotShared)]
    );

    let (_server, transport) = leg(&[]);
    let off = Page::default();
    let (no_channel, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task_off = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        off.clone(),
    ));
    assert!(poll_once(&mut task_off).is_pending(), "logged in and idle");
    no_channel.clear_remote_clipboard();
    assert!(poll_once(&mut task_off).is_pending(), "the session goes on");
    assert_eq!(off.clipboard(), [cleared(ClipboardOffer::NoChannel)]);
}

/// "After a redirect nothing is replayed": the text offered to the first
/// session is not offered to the one a redirect opens, whose first Format
/// List is the empty one, as every session's is (the first list overwrites
/// the user's remote clipboard, measured).
#[test]
fn nothing_is_offered_after_a_redirect() {
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    s.controller.share_clipboard_text("offered once");
    assert!(poll_once(&mut s.task).is_pending());
    assert!(cliprdr_sent(&s.server.sent())
        .iter()
        .any(|(_, message)| message == &OFFER_LIST));

    let (second, next) = clipboard_leg(&[]);
    s.page.queue(next);
    s.server.push(&same_credentials_redirect());
    assert!(poll_once(&mut s.task).is_pending(), "logged in again");
    cliprdr_init(&second, &mut s.task);
    let lists: Vec<Vec<u8>> = cliprdr_sent(&second.sent())
        .into_iter()
        .map(|(_, message)| message)
        .filter(|message| message.first() == Some(&0x02))
        .collect();
    assert_eq!(lists, [EMPTY_LIST.to_vec()], "the empty list and no other");
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            offered(ClipboardOffer::Sent, "offered once"),
            open(),
            started()
        ],
        "the offer reported once, for the first session"
    );
}

/// A direction the page sets mid-session holds at once and is what the
/// redirected login carries: turned to this computer only, an offer is not
/// shared, on the first session and on the one a redirect opens, which
/// still names the channel.
#[test]
fn a_direction_set_mid_session_holds_and_is_what_a_redirected_login_carries() {
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    s.controller
        .queue_clipboard_direction(ClipboardDirection::ToLocal);
    s.controller.share_clipboard_text("first");
    assert!(poll_once(&mut s.task).is_pending());

    let (second, next) = clipboard_leg(&[]);
    s.page.queue(next);
    s.server.push(&same_credentials_redirect());
    assert!(poll_once(&mut s.task).is_pending(), "logged in again");
    assert!(contains(&connect_initial(&second.sent()), b"cliprdr\0"));
    cliprdr_init(&second, &mut s.task);
    s.controller.share_clipboard_text("second");
    assert!(poll_once(&mut s.task).is_pending());

    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            offered(ClipboardOffer::NotShared, "first"),
            open(),
            started(),
            offered(ClipboardOffer::NotShared, "second"),
        ]
    );
}

/// A direction set on a session that has no clipboard channel changes
/// nothing: it is a warning, never an error, and the next login names no
/// channel, since whether a session shares the clipboard is the page's
/// choice at connect, as audio is.
#[test]
fn a_direction_set_without_the_channel_is_a_warning_and_names_none_at_the_next_login() {
    captured_log::install();
    let (first, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        request(1280, 800, 0).session_login().expect("no layout"),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    controller.queue_clipboard_direction(ClipboardDirection::Both);
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    let records = captured_log::records();
    assert!(
        warned(&records, |line| {
            line == "clipboard direction not changed: the session has no clipboard channel"
        }),
        "{records:?}"
    );
    assert!(
        records.iter().all(|(level, _)| *level != log::Level::Error),
        "{records:?}"
    );

    let (second, next) = leg(&[]);
    second.hang_up();
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(poll_once(&mut task).is_ready(), "the second leg hung up");
    assert!(!contains(&connect_initial(&second.sent()), b"cliprdr"));
    drop(controller);
}

/// A text limit the page sets mid-session holds the next offer and is what
/// the redirected login holds one to: a session that connected with core's
/// 2 MiB refuses a text just past it, takes it once the limit is 8 MiB, and
/// takes it again after a redirect. The change is named at `info`, as the
/// mode's is.
#[test]
fn a_text_limit_set_mid_session_holds_the_next_offer_and_a_redirected_login() {
    captured_log::install();
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    let big = "a".repeat(remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES / 2);
    let bytes = remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES + 2;
    let outcomes = |page: &Page| -> Vec<ClipboardOffer> {
        page.clipboard()
            .into_iter()
            .filter_map(|report| match report {
                ClipboardReport::Offer { outcome, .. } => Some(outcome),
                _ => None,
            })
            .collect()
    };
    s.controller.share_clipboard_text(&big);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(outcomes(&s.page), [ClipboardOffer::TooLarge { bytes }]);

    s.controller.queue_clipboard_text_limit(8 << 20);
    s.controller.share_clipboard_text(&big);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        outcomes(&s.page),
        [ClipboardOffer::TooLarge { bytes }, ClipboardOffer::Sent]
    );

    let (second, next) = clipboard_leg(&[]);
    s.page.queue(next);
    s.server.push(&same_credentials_redirect());
    assert!(poll_once(&mut s.task).is_pending(), "logged in again");
    cliprdr_init(&second, &mut s.task);
    s.controller.share_clipboard_text(&big);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(outcomes(&s.page).last(), Some(&ClipboardOffer::Sent));
    assert_eq!(outcomes(&s.page).len(), 3);

    let records = captured_log::records();
    assert!(
        records
            .iter()
            .any(|(level, line)| *level == log::Level::Info
                && line == "clipboard text limit: 8388608 bytes"),
        "{records:?}"
    );
}

/// A control-character mode the page sets mid-session applies to the next
/// text delivered and is what the redirected login cleans under: a session
/// that connected with `strip`, turned to `keep`, delivers the server's
/// control characters whole, before the redirect and after it. The change
/// is named at `info`, since which characters reach the local clipboard is
/// the user's choice ("Logging").
#[test]
fn a_mode_set_mid_session_applies_to_the_next_text_and_a_redirected_login() {
    captured_log::install();
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);
    remote_copy(
        &s.server,
        &mut s.task,
        &s.controller,
        &text_response(CONTROLS),
    );
    s.controller
        .queue_clipboard_controls(ClipboardControls::Keep);
    remote_copy(
        &s.server,
        &mut s.task,
        &s.controller,
        &text_response(CONTROLS),
    );

    let (second, next) = clipboard_leg(&[]);
    s.page.queue(next);
    s.server.push(&same_credentials_redirect());
    assert!(poll_once(&mut s.task).is_pending(), "logged in again");
    cliprdr_init(&second, &mut s.task);
    remote_copy(
        &second,
        &mut s.task,
        &s.controller,
        &text_response(CONTROLS),
    );

    let stripped = "a[201~bc\td\ne\u{202e}f\u{2067}g";
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            listed_text(),
            remote_text(stripped),
            listed_text(),
            remote_text(CONTROLS),
            open(),
            started(),
            listed_text(),
            remote_text(CONTROLS)
        ]
    );
    let records = captured_log::records();
    assert!(
        records
            .iter()
            .any(|(level, line)| *level == log::Level::Info
                && line == "clipboard control characters: keep"),
        "{records:?}"
    );
}

/// The console names the clipboard's setting at connect, at `info`, since
/// which characters reach the local clipboard is something the user chose
/// ("Logging"): the direction and the mode for a session that shares the
/// clipboard, and no clipboard words at all for one that does not.
#[test]
fn the_connect_line_names_the_clipboards_setting_at_info() {
    captured_log::install();
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    r.clipboard_controls = ClipboardControls::Keep;
    let _sharing = sharing_session(r);
    let records = captured_log::records();
    let lines: Vec<_> = records
        .iter()
        .filter(|(_, line)| line.starts_with("clipboard: "))
        .collect();
    assert_eq!(
        lines,
        [&(
            log::Level::Info,
            "clipboard: both ways, control characters: keep".to_string()
        )],
        "{records:?}"
    );

    captured_log::install();
    let (server, transport) = leg(&[]);
    server.hang_up();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    block_on(run(
        transport,
        PROXY_URL.into(),
        request(1280, 800, 0).session_login().expect("no layout"),
        input_rx,
        login_tx,
        Page::default(),
    ));
    drop(controller);
    let records = captured_log::records();
    assert!(
        records
            .iter()
            .all(|(_, line)| !line.starts_with("clipboard")),
        "{records:?}"
    );
}

/// The line is logged once each login is done and names what that login
/// got, never only what it asked for: a login whose server gave `cliprdr` no
/// id login could take says it has none, where the setting would read as a
/// clipboard shared, and a redirected login that got the channel names the
/// setting then. Here the first login's server gives it the I/O channel's
/// id, which login takes as none.
#[test]
fn the_connect_line_names_what_each_login_got() {
    captured_log::install();
    let refused = Script {
        channels: vec![RDPSND_CHANNEL, DRDYNVC_CHANNEL, IO_CHANNEL],
        ..Script::with_clipboard(true)
    };
    let (first, transport) = Harness::new(&refused.complete());
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        sharing(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    let (second, next) = leg_waiting_for_fontmap(&Script::with_clipboard(true));
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(
        poll_once(&mut task).is_pending(),
        "the redirect's login waits"
    );
    second.push(&fontmap_and(&[]));
    assert!(poll_once(&mut task).is_pending(), "logged in again");

    let records = captured_log::records();
    let lines: Vec<_> = records
        .iter()
        .filter(|(_, line)| line.starts_with("clipboard: "))
        .collect();
    assert_eq!(
        lines,
        [
            &(
                log::Level::Info,
                "clipboard: none, the server gave no channel this session could use".to_string()
            ),
            &(
                log::Level::Info,
                "clipboard: both ways, control characters: strip".to_string()
            ),
        ],
        "{records:?}"
    );
    drop(controller);
}

/// A mode set on a session with no clipboard channel changes nothing: a
/// warning, as the direction's is, and no `info` line for a change that
/// did not happen.
#[test]
fn a_mode_set_without_the_channel_is_a_warning() {
    captured_log::install();
    let (_server, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        request(1280, 800, 0).session_login().expect("no layout"),
        input_rx,
        login_tx,
        page,
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");
    controller.queue_clipboard_controls(ClipboardControls::Keep);
    assert!(poll_once(&mut task).is_pending(), "the session goes on");
    let records = captured_log::records();
    assert!(
        warned(&records, |line| {
            line == "clipboard control characters not changed: the session has no clipboard channel"
        }),
        "{records:?}"
    );
    assert!(
        records
            .iter()
            .all(|(_, line)| line != "clipboard control characters: keep"),
        "{records:?}"
    );
    drop(controller);
}

/// CLIPRDR_HEADER (MS-RDPECLIP 2.2.1) and `body`.
fn cliprdr_pdu(msg_type: u16, msg_flags: u16, body: &[u8]) -> Vec<u8> {
    let mut p = msg_type.to_le_bytes().to_vec();
    p.extend_from_slice(&msg_flags.to_le_bytes());
    p.extend_from_slice(&(body.len() as u32).to_le_bytes());
    p.extend_from_slice(body);
    p
}

/// A server's long-name Format List (MS-RDPECLIP 2.2.3.1.2) of unnamed
/// formats, as grd sends one after a remote copy.
fn format_list(ids: &[u32]) -> Vec<u8> {
    let body: Vec<u8> = ids
        .iter()
        .flat_map(|id| [&id.to_le_bytes()[..], &[0, 0]].concat())
        .collect();
    static_channel(CLIPRDR_CHANNEL, &cliprdr_pdu(0x0002, 0, &body))
}

/// grd's clipboard init as the session's first cliprdr traffic: its
/// capabilities and Monitor Ready, which the client answers with its own
/// capabilities and the empty first list, and then grd's OK to that list,
/// after which a key or button the session sends counts as copy intent.
fn cliprdr_init<F: std::future::Future>(server: &Harness, task: &mut std::pin::Pin<Box<F>>) {
    server.push(&static_channel(CLIPRDR_CHANNEL, &GRD_CLIPRDR_CAPS));
    server.push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_2));
    assert!(poll_once(task).is_pending());
    server.push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    assert!(poll_once(task).is_pending());
}

/// How many Format Data Requests for CF_UNICODETEXT (MS-RDPECLIP 4.4.1) the
/// client sent on `cliprdr`: each goes as one chunk of its own.
fn text_requests(server: &Harness) -> usize {
    sent_on_channel(&server.sent(), CLIPRDR_CHANNEL)
        .iter()
        .filter(|chunk| chunk.data == RDPECLIP_4_4_1)
        .count()
}

/// grd's init, then a key the page sends, and a remote copy's list 3 s
/// later by the page's clock.
fn copied_3_s_after_a_key<F: std::future::Future>(
    server: &Harness,
    task: &mut std::pin::Pin<Box<F>>,
    controller: &RdpController,
    page: &Page,
) {
    cliprdr_init(server, task);
    controller.key_down(0, 0x2E);
    assert!(poll_once(task).is_pending());
    page.now.set(page.now.get() + Duration::from_secs(3));
    server.push(&format_list(&[1, 13]));
    assert!(poll_once(task).is_pending());
}

/// The clipboard's copy intent, its request timeout and its echo window
/// read the clock the frontend lends core (`LoginOptions::clock`), and core
/// adds none of its own, so the session task lends the host's to every
/// login of a session that shares the clipboard, the first and a
/// redirected one. Seen through copy intent: a server list 3 s after the
/// user's key, past `COPY_INTENT_WINDOW`'s 2 s by the page's clock, is not
/// fetched, where a session with no clock counts every key since grd's
/// answer as intent and fetches it.
#[test]
fn every_login_of_a_session_sharing_the_clipboard_reads_the_pages_clock() {
    let (first, transport) = clipboard_leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        sharing(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");

    copied_3_s_after_a_key(&first, &mut task, &controller, &page);
    assert_eq!(text_requests(&first), 0, "the first login's clock");

    let (second, next) = clipboard_leg(&[]);
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(poll_once(&mut task).is_pending(), "logged in again");
    assert_eq!(page.reconnects.get(), 1);
    copied_3_s_after_a_key(&second, &mut task, &controller, &page);
    assert_eq!(text_requests(&second), 0, "the redirected login's clock");

    // Within the window the same copy is fetched, so the two above were
    // not fetched for another reason.
    controller.key_down(0, 0x2E);
    assert!(poll_once(&mut task).is_pending());
    page.now.set(page.now.get() + Duration::from_secs(1));
    second.push(&format_list(&[1, 13]));
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(text_requests(&second), 1, "a copy 1 s after a key");
    drop(controller);
}

// ---- input queued during a login (decision 7) -------------------------------
//
// docs/design/2026-09-28-clipboard.md, "Input queued during a login": the
// page's input queue lives across a redirect's re-login, and what the page
// queued during the handover reached the new session straight after it. A
// key or button, press or release, belongs to a session that never saw its
// other half, lands wherever the new session's focus is, and replayed after
// grd's answer to the first Format List would count as the user's copy.

/// A connection whose login waits for the server's FontMap, the last PDU of
/// the connection sequence, which the test then pushes with
/// [`fontmap_and`], so that input can be queued while the login is under
/// way. `script` is a whole login's script, as `Script::complete` writes it.
fn leg_waiting_for_fontmap(script: &Script) -> (Harness, Scripted) {
    Harness::new(&script.until_demand_active())
}

/// The FontMap that ends a login [`leg_waiting_for_fontmap`] started, and
/// `after` it.
fn fontmap_and(after: &[u8]) -> Vec<u8> {
    let mut bytes = fontmap(Script::default().share_id);
    bytes.extend_from_slice(after);
    bytes
}

/// What each input frame in `frames` is, in order, and nothing of any other
/// frame: a slow-path Input PDU (MS-RDPBCGR 2.2.8.1.1.3), whose share data
/// header's pduType2, PDUTYPE2_INPUT (0x1C), is at offset 28 behind TPKT,
/// X.224, a Send Data Request with a one-byte length and the share control
/// header; then the one TS_INPUT_EVENT this client puts in each
/// (2.2.8.1.1.3.1.1), by its messageType and, for a mouse event, the action
/// its pointerFlags name.
fn input_kinds(frames: &[Vec<u8>]) -> Vec<&'static str> {
    frames
        .iter()
        .filter(|frame| frame.get(28) == Some(&0x1C))
        .map(|frame| {
            let event = &frame[frame.len() - 12..];
            let u16_at = |at: usize| u16::from_le_bytes([event[at], event[at + 1]]);
            match (u16_at(4), u16_at(6)) {
                (0x0004, _) => "key",
                (0x0000, _) => "sync",
                (0x8001, flags) if flags & 0x0800 != 0 => "move",
                (0x8001, flags) if flags & 0x0200 != 0 => "wheel",
                (0x8001, flags) if flags & 0x7000 != 0 => "button",
                _ => "other",
            }
        })
        .collect()
}

/// Keys and buttons, pressed or released, queued while a redirect's login
/// is under way never reach the new session; moves, lock states, the wheel
/// and everything else go on in order once it is up.
#[test]
fn keys_and_buttons_queued_during_a_redirects_login_are_dropped_and_the_rest_go_on() {
    captured_log::install();
    let (first, transport) = leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        no_layout(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");

    let (second, next) = leg_waiting_for_fontmap(&Script::with_nla());
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(
        poll_once(&mut task).is_pending(),
        "the redirect's login waits"
    );
    assert_eq!(page.reconnects.get(), 1);
    let sent_to_the_old_session = first.sent().len();

    controller.key_down(0, 0x1E);
    controller.mouse_move(10, 20);
    controller.mouse_button(1, true, 10, 20);
    controller.key_up(0, 0x1E);
    controller.sync(0x02);
    controller.mouse_button(1, false, 10, 20);
    controller.mouse_wheel(-120);
    let before = second.sent().len();
    second.push(&fontmap_and(&[]));
    assert!(poll_once(&mut task).is_pending(), "logged in again");

    assert_eq!(
        input_kinds(&second.sent()[before..]),
        ["move", "sync", "wheel"]
    );
    assert_eq!(
        first.sent().len(),
        sent_to_the_old_session,
        "nothing went to the old session"
    );

    // Once the session is up, a key and a button go as they always did.
    controller.key_down(0, 0x1E);
    controller.mouse_button(1, true, 10, 20);
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(
        input_kinds(&second.sent()[before..]),
        ["move", "sync", "wheel", "key", "button"]
    );
    let dropped: Vec<_> = captured_log::records()
        .into_iter()
        .filter(|(_, line)| line.contains("queued during the login"))
        .collect();
    assert_eq!(
        dropped,
        [(
            log::Level::Debug,
            "[wasm] dropped 4 key and button events queued during the login".to_string()
        )],
        "one line, counting them"
    );
    drop(controller);
}

/// Item 7's layout is not a key or a button: one the page asked for while a
/// redirect's login was under way is the session's layout, and goes out over
/// display control once the new connection's is ready, as any other does.
#[test]
fn a_layout_queued_during_a_redirects_login_still_goes_out() {
    let (first, transport) = leg_taking_monitor_data(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        laid_out(window_mode_login()),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");

    let mut script = Script::with_nla().until_demand_active();
    assert_eq!(script[11], 0x02, "RDP_NEG_RSP is where the script puts it");
    script[12] |= 0x01; // EXTENDED_CLIENT_DATA_SUPPORTED, as in leg_taking_monitor_data
    let (second, next) = Harness::new(&script);
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(
        poll_once(&mut task).is_pending(),
        "the redirect's login waits"
    );

    controller.key_down(0, 0x1E);
    controller.queue_monitor_layout(followed());
    second.push(&fontmap_and(&gfx_channel_open()));
    assert!(poll_once(&mut task).is_pending(), "logged in again");
    assert_eq!(layouts_in(&second.sent()), 0, "held for display control");

    second.push(&display_control_ready());
    second.push(&fastpath_bitmap());
    assert!(poll_once(&mut task).is_pending());
    assert_eq!(carrying(&second.sent(), &FOLLOWED_PDU), 1, "sent once");
    drop(controller);
}

/// Decision 7's near miss: a click the page queued while the redirect's
/// login was under way, replayed after grd's answer to the empty first
/// Format List, would count as the user's copy, and the remote clipboard as
/// it stood would be fetched and written here. Dropped, it cannot, however
/// the session task's `select!` happens to order the replay and the
/// server's PDUs: it polls its two branches in a pseudo-random order, and a
/// replay it put after grd's answer made the copy. So the handover runs
/// sixteen times, each at another point of that order.
#[test]
fn a_click_queued_during_a_redirects_login_is_not_taken_for_a_copy() {
    let copies: Vec<usize> = (0..16).map(|_| click_queued_during_a_redirect()).collect();
    assert_eq!(copies, [0; 16], "a copy was fetched");
}

/// One handover with a click queued during the redirect's login, then grd's
/// clipboard init and a server list; how many Format Data Requests the
/// client sent the new session.
fn click_queued_during_a_redirect() -> usize {
    let (first, transport) = clipboard_leg(&[]);
    let page = Page::default();
    let (controller, input_rx) = input_channel();
    let (login_tx, _login_rx) = futures_channel::oneshot::channel();
    let mut task = Box::pin(run(
        transport,
        PROXY_URL.into(),
        sharing(),
        input_rx,
        login_tx,
        page.clone(),
    ));
    assert!(poll_once(&mut task).is_pending(), "logged in and idle");

    let (second, next) = leg_waiting_for_fontmap(&Script::with_clipboard(true));
    page.queue(next);
    first.push(&same_credentials_redirect());
    assert!(
        poll_once(&mut task).is_pending(),
        "the redirect's login waits"
    );

    controller.mouse_button(1, true, 10, 20);
    controller.mouse_button(1, false, 10, 20);
    let mut init = static_channel(CLIPRDR_CHANNEL, &GRD_CLIPRDR_CAPS);
    init.extend(static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_2));
    init.extend(static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    second.push(&fontmap_and(&init));
    assert!(poll_once(&mut task).is_pending(), "logged in again");
    second.push(&format_list(&[1, 13]));
    assert!(poll_once(&mut task).is_pending());
    drop(controller);
    text_requests(&second)
}

// ---- clipboard contents are never logged ------------------------------------

/// No log record at any level carries the clipboard's text, either way,
/// through the session task: the page's offer, grd's request for it, a
/// server list after a key, the fetch and its answer, with a marker as the
/// text, and the page told of both (CLAUDE.md, "Clipboard contents are the
/// user's"). The lines the test expects are looked for first, core's
/// `[cliprdr]` and `[TPKT]` ones and the task's own, so a capture that is
/// not the installed logger fails it rather than passing it; then every
/// form in which a line could print the marker (`testing::marker_forms`) is
/// looked for in every record, and in the `{:?}` of what carries the text
/// here.
#[test]
fn no_log_record_carries_the_clipboards_text_either_way() {
    captured_log::install();
    let marker = "clipmarkerZ9åäö";
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    let mut s = sharing_session(r);

    s.controller.share_clipboard_text(marker);
    assert!(poll_once(&mut s.task).is_pending());
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_4_1));
    assert!(poll_once(&mut s.task).is_pending());
    remote_copy(
        &s.server,
        &mut s.task,
        &s.controller,
        &text_response(marker),
    );
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            offered(ClipboardOffer::Sent, marker),
            ClipboardReport::OfferAnswered { ok: true },
            listed_text(),
            remote_text(marker)
        ]
    );

    let records = captured_log::records();
    let channel = format!("channel={CLIPRDR_CHANNEL} user data");
    for (expected, prefix) in [
        (
            "the request",
            "[cliprdr] Format Data Request for CF_UNICODETEXT sent",
        ),
        (
            "the answer to grd",
            "[cliprdr] the server asked for format 13",
        ),
        ("a dump of what went out", "[TPKT] send"),
        ("a dump of what came in", "[TPKT] recv"),
        ("the connect line", "clipboard: both ways"),
    ] {
        assert!(
            records.iter().any(|(_, line)| line.starts_with(prefix)
                && (!prefix.starts_with("[TPKT]") || line.contains(&channel))),
            "{expected} not captured: {records:?}"
        );
    }
    let text = ClipboardText::from(marker.to_string());
    let queued = remo_core::ClipboardTextPieces::whole(marker, remo_core::MAX_CLIPBOARD_TEXT_BYTES);
    let printed = [
        format!("{:?}", InputEvent::ClipboardText { text: queued }),
        format!("{:?}", ClipboardReport::Text(text)),
        format!("{:?}", s.page.clipboard()),
    ];
    for form in marker_forms(marker) {
        assert!(
            records.iter().all(|(_, line)| !line.contains(&form)),
            "{form:?} logged"
        );
        for p in &printed {
            assert!(!p.contains(&form), "{form:?} in {p}");
        }
    }
}

// ---- images on the clipboard (docs/design/2026-10-17-clipboard-images.md) ---

/// A server's long-name Format List (MS-RDPECLIP 2.2.3.1.2) of `entries`,
/// each an id and a name, as grd lists an image (`0xD011 "image/png"`).
fn named_format_list(entries: &[(u32, &str)]) -> Vec<u8> {
    let body: Vec<u8> = entries
        .iter()
        .flat_map(|(id, name)| {
            let mut entry = id.to_le_bytes().to_vec();
            entry.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            entry
        })
        .collect();
    static_channel(CLIPRDR_CHANNEL, &cliprdr_pdu(0x0002, 0, &body))
}

/// A Format Data Request (MS-RDPECLIP 2.2.5.1) for `id`.
fn data_request(id: u32) -> Vec<u8> {
    cliprdr_pdu(0x0004, 0, &id.to_le_bytes())
}

/// A PNG as far as core reads one, its signature and an IHDR declaring `w
/// × h` (PNG 5.2, 11.2.1), then a `tEXt` chunk holding `payload`, which no
/// reader here looks at: the bytes a privacy test marks.
fn png(w: u32, h: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    p.extend_from_slice(&13u32.to_be_bytes());
    p.extend_from_slice(b"IHDR");
    p.extend_from_slice(&w.to_be_bytes());
    p.extend_from_slice(&h.to_be_bytes());
    p.extend_from_slice(&[8, 6, 0, 0, 0, 0xDE, 0xAD, 0xBE, 0xEF]);
    p.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    p.extend_from_slice(b"tEXt");
    p.extend_from_slice(payload);
    p.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
    p
}

/// A remote copy of an image as grd makes one after the user's key: the
/// key, `list`, the client's request for `id`, and `answer`.
fn remote_image_copy<F: std::future::Future>(
    s: &mut Sharing<F>,
    list: &[u8],
    id: u32,
    answer: &[u8],
) {
    s.controller.key_down(0, 0x2E);
    assert!(poll_once(&mut s.task).is_pending());
    let before = s.server.sent().len();
    s.server.push(list);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(
        cliprdr_sent(&s.server.sent()[before..])
            .into_iter()
            .map(|(_, message)| message)
            .filter(|message| message.starts_with(&[0x04, 0x00]))
            .collect::<Vec<_>>(),
        [data_request(id)],
        "fetched by the id the server listed, after the list's answer"
    );
    s.server.push(&static_channel(
        CLIPRDR_CHANNEL,
        &cliprdr_pdu(0x0005, 0x0001, answer),
    ));
    assert!(poll_once(&mut s.task).is_pending());
}

fn shared_both_ways() -> LoginRequest {
    let mut r = request(1280, 800, 0);
    r.clipboard = Some(ClipboardDirection::Both);
    r
}

/// A remote copy's image reaches `onClipboard` as core delivered it, over
/// the session the page's own options log in: grd's `image/png` passed
/// through with its IHDR's size, and a CF_DIB decoded to RGBA, the top row
/// first, its all-zero alpha made opaque (D2, D6).
#[test]
fn a_remote_image_reaches_on_clipboard_as_a_png_or_as_pixels() {
    let mut s = sharing_session(shared_both_ways());
    let picture = png(48, 32, b"pixels");
    remote_image_copy(
        &mut s,
        &named_format_list(&[(0xD011, "image/png"), (13, ""), (1, "")]),
        0xD011,
        &picture,
    );
    // 1 x 2, 32 bpp BI_RGB, bottom-up (MS-WMF 2.2.2.3): the bottom row first.
    let dib = [
        &[40, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 32, 0][..],
        &[0, 0, 0, 0, 8, 0, 0, 0][..],
        &[0; 16][..],
        &[0x13, 0x12, 0x11, 0, 0x23, 0x22, 0x21, 0][..],
    ]
    .concat();
    remote_image_copy(&mut s, &format_list(&[8, 13]), 8, &dib);
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            ClipboardReport::RemoteList {
                text: true,
                image: true,
                files: false,
                other: true,
                intent: true,
            },
            ClipboardReport::Image(ClipboardImage::Png {
                width: 48,
                height: 32,
                png: ClipboardBytes::from(picture),
            }),
            ClipboardReport::RemoteList {
                text: true,
                image: true,
                files: false,
                other: false,
                intent: true,
            },
            ClipboardReport::Image(ClipboardImage::Rgba {
                width: 1,
                height: 2,
                pixels: ClipboardBytes::from(vec![0x21, 0x22, 0x23, 0xFF, 0x11, 0x12, 0x13, 0xFF]),
            }),
        ]
    );
}

/// The Format List an image offer goes out with (MS-RDPECLIP 2.2.3.1.2.1,
/// the design's "The bytes this client sends"): `0xD011 "image/png"` for
/// grd, `0xD020 "PNG"` for Windows applications, then CF_DIBV5 and CF_DIB
/// unnamed (docs/design/2026-10-25-clipboard-image-formats.md, 1).
const IMAGE_OFFER_LIST: [u8; 56] = [
    0x02, 0x00, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00, // header, 48 bytes
    0x11, 0xd0, 0x00, 0x00, 0x69, 0x00, 0x6d, 0x00, 0x61, 0x00, 0x67, 0x00, 0x65, 0x00, 0x2f, 0x00,
    0x70, 0x00, 0x6e, 0x00, 0x67, 0x00, 0x00, 0x00, // 0xD011 "image/png"
    0x20, 0xd0, 0x00, 0x00, 0x50, 0x00, 0x4e, 0x00, 0x47, 0x00, 0x00, 0x00, // 0xD020 "PNG"
    0x11, 0x00, 0x00, 0x00, 0x00, 0x00, // CF_DIBV5
    0x08, 0x00, 0x00, 0x00, 0x00, 0x00, // CF_DIB
];

/// The page's image offer goes on the one input queue, ahead of the paste
/// chord's keys, as a text's does; the page is told it went, as an image,
/// with the size core holds it to; and grd's requests are answered, the PNG
/// for `0xD011` as the page gave it, and for CF_DIB the bitmap core builds
/// from the pixels (32 bpp, bottom-up, the fourth byte 0).
#[test]
fn an_image_offer_queued_before_a_key_goes_out_before_it_and_is_served() {
    let mut s = sharing_session(shared_both_ways());
    let before = s.server.sent().len();
    let picture = png(2, 1, b"pasted");
    s.controller.share_clipboard_image(
        picture.clone(),
        2,
        1,
        vec![1, 2, 3, 4, 5, 6, 7, 8],
        None,
        None,
        None,
    );
    s.controller.key_down(0, 0x2F);
    assert!(poll_once(&mut s.task).is_pending());
    let sent = &s.server.sent()[before..];
    let list_at = cliprdr_sent(sent)
        .into_iter()
        .find(|(_, message)| message == &IMAGE_OFFER_LIST)
        .map(|(at, _)| at)
        .expect("the offer's Format List");
    let key_at = sent
        .iter()
        .position(|frame| input_kinds(std::slice::from_ref(frame)) == ["key"])
        .expect("the key");
    assert!(
        list_at < key_at,
        "the list at {list_at}, the key at {key_at}"
    );
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            ClipboardReport::Offer {
                outcome: ClipboardOffer::Sent,
                bytes: picture.len().max(124 + 8),
                image: true,
                files: false,
                clear: false,
                held: None,
            }
        ]
    );

    let before = s.server.sent().len();
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &data_request(0xD011)));
    assert!(poll_once(&mut s.task).is_pending());
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &data_request(8)));
    assert!(poll_once(&mut s.task).is_pending());
    let dib = [
        &[40, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 1, 0, 32, 0][..],
        &[0, 0, 0, 0, 8, 0, 0, 0][..],
        &[0; 16][..],
        &[3, 2, 1, 0, 7, 6, 5, 0][..],
    ]
    .concat();
    assert_eq!(
        cliprdr_sent(&s.server.sent()[before..])
            .into_iter()
            .map(|(_, message)| message)
            .collect::<Vec<_>>(),
        [
            cliprdr_pdu(0x0005, 0x0001, &picture),
            cliprdr_pdu(0x0005, 0x0001, &dib)
        ],
        "grd's requests are answered with the PNG and the DIB"
    );
}

/// Pixels that are not `width × height × 4` bytes build no offer: the page
/// is told the offer was empty, as an image, and nothing goes out.
#[test]
fn an_image_offer_of_the_wrong_length_is_reported_empty_and_sends_nothing() {
    let mut s = sharing_session(shared_both_ways());
    let before = s.server.sent().len();
    s.controller
        .share_clipboard_image(png(2, 2, b""), 2, 2, vec![0; 15], None, None, None);
    assert!(poll_once(&mut s.task).is_pending());
    assert_eq!(cliprdr_sent(&s.server.sent()[before..]), []);
    assert_eq!(
        s.page.clipboard(),
        [
            open(),
            started(),
            ClipboardReport::Offer {
                outcome: ClipboardOffer::Empty,
                bytes: 0,
                image: true,
                files: false,
                clear: false,
                held: None,
            }
        ]
    );
}

/// No log record at any level carries an image's bytes, either way: the
/// page's offer, grd's requests for its PNG and its DIB, a remote copy of a
/// PNG and of a DIB, with a marker in the PNG and as the pixels. The lines
/// the test expects are looked for first, core's `[cliprdr]` ones and the
/// transport's dumps, so a capture that is not the installed logger fails
/// it; then every form of the marker (`testing::marker_forms`) in every
/// record, and in the `{:?}` of what carries the image here.
#[test]
fn no_log_record_carries_an_images_bytes_either_way() {
    captured_log::install();
    let marker = "clipmarkerZ9åäö!!";
    assert_eq!(marker.len(), 20, "five pixels");
    let picture = png(5, 1, marker.as_bytes());
    let pixels = marker.as_bytes().to_vec();
    let mut s = sharing_session(shared_both_ways());

    s.controller
        .share_clipboard_image(picture.clone(), 5, 1, pixels.clone(), None, None, None);
    assert!(poll_once(&mut s.task).is_pending());
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &RDPECLIP_4_1_6));
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &data_request(0xD011)));
    s.server
        .push(&static_channel(CLIPRDR_CHANNEL, &data_request(8)));
    assert!(poll_once(&mut s.task).is_pending());
    remote_image_copy(
        &mut s,
        &named_format_list(&[(0xD011, "image/png")]),
        0xD011,
        &picture,
    );
    let mut dib = vec![40, 0, 0, 0, 5, 0, 0, 0, 1, 0, 0, 0, 1, 0, 32, 0];
    dib.extend_from_slice(&[0, 0, 0, 0, 20, 0, 0, 0]);
    dib.extend_from_slice(&[0; 16]);
    dib.extend_from_slice(&pixels);
    remote_image_copy(&mut s, &format_list(&[8]), 8, &dib);
    let reports = s.page.clipboard();
    // The channel and the clipboard's start, the offer and grd's answer to
    // it, and each copy's list and image.
    assert_eq!(reports.len(), 8, "{reports:?}");

    let records = captured_log::records();
    let channel = format!("channel={CLIPRDR_CHANNEL} user data");
    for (expected, prefix) in [
        ("the PNG delivered", "[cliprdr] image/png 5x1 of"),
        ("the DIB delivered", "[cliprdr] DIB 5x1"),
        ("a dump of what went out", "[TPKT] send"),
        ("a dump of what came in", "[TPKT] recv"),
    ] {
        assert!(
            records.iter().any(|(_, line)| line.starts_with(prefix)
                && (!prefix.starts_with("[TPKT]") || line.contains(&channel))),
            "{expected} not captured: {records:?}"
        );
    }
    let printed = [
        format!(
            "{:?}",
            InputEvent::ClipboardImage {
                offer: remo_core::ClipboardImageOffer::new(picture, 5, 1, pixels),
            }
        ),
        format!("{reports:?}"),
    ];
    for form in marker_forms(marker) {
        assert!(
            records.iter().all(|(_, line)| !line.contains(&form)),
            "{form:?} logged"
        );
        for p in &printed {
            assert!(!p.contains(&form), "{form:?} in {p}");
        }
    }
}
