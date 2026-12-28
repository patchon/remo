//! The session task spawned by `connect`: logs in, pumps input and events
//! until the session ends, and follows server redirections through the same
//! proxy.
//!
//! The loop is written against [`SessionHost`] rather than against
//! `WsTransport` and the nine `js_sys::Function`s the page hands over. Both
//! are browser-only -- a `JsValue` call aborts the process off wasm32 -- so a
//! loop that named them could not be run by a test at all, and its first
//! statement is a login, which no test can get past without a peer that
//! answers one. [`BrowserHost`] is what `connect` passes and is the same
//! calls into JS the loop used to make directly;
//! `remo-wasm/tests/session_loop.rs` passes a host that records them and
//! a scripted RDP peer from `remo_core::testing`.

use crate::deliver::notify_closed;
use crate::deliver::{
    deliver_audio, deliver_bitmap, deliver_clipboard, deliver_h264, deliver_picture_read,
    deliver_picture_step, deliver_pointer, deliver_resize, notify_status,
};
use crate::devices::{DeviceReport, DriveAnswer};
use crate::events::EndStatus;
use crate::events::{
    audio_status, outgoing, program_status, redirect_route, resize_parts, ClipboardReport,
    HeldOffer, Outgoing, TaskEnd,
};
use crate::input::InputEvent;
use crate::late::{End, PathSeen, Step, END_SETTLE, GNOME_REMOTE_DESKTOP_WAIT};
use crate::link::Link;
use crate::login::{rdstls_allowed, SessionLogin};
use crate::pace::Pace;
use crate::socket::Traffic;
use crate::socket::WsClose;
use crate::transport::WsTransport;
use async_trait::async_trait;
use futures_channel::mpsc::{TryRecvError, UnboundedReceiver};
use futures_channel::oneshot;
use futures_util::future::Either;
use futures_util::{FutureExt, StreamExt};
use remo_core::bitmap::{Bitmap, Painted};
use remo_core::display::monitors::{picture_clip, DesktopPart, PictureClip};
use remo_core::protocol::autodetect::NetworkSeen;
use remo_core::protocol::rdpsnd::AudioFormat;
use remo_core::protocol::Transport;
use remo_core::{
    ClipboardOffer, ClipboardTextOffered, Clock, DisplayControl, FollowRedirect, H264NalEvent,
    LicenseNews, PictureStep, PointerEvent, RdpSession, Readback, RedirectBudget,
    ServerRedirection, Stage,
};
use remo_tls::PolicyKind;
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

/// The page's callbacks, the `on*` keys of `connect`'s options object.
///
/// Each is a plain JS function the page passed in; the wasm side holds them
/// for the life of the session task and calls them with `this` set to
/// null, so a method taken off an object has to be bound before it is
/// handed over. No return value is read and a call that throws is
/// discarded, because there is no session-level answer to "the page's
/// drawing code failed": a lost frame is a late repaint, not a dead
/// session.
pub struct Callbacks {
    /// `onBitmap(left, top, image)`: a rect to `putImageData`, converted
    /// to an `ImageData` on this side so the update's pixel depth never
    /// crosses (WASM-04). The image views the wasm heap rather than owning
    /// a copy, so the page must use it before the call returns.
    pub on_bitmap: js_sys::Function,
    /// `onH264({ x, y, isKey, data, frameId, surfaceId, visibleWidth,
    /// visibleHeight, part, clip })`: one frame for the page's
    /// `VideoDecoder`, since nothing here links a codec, as one object
    /// ([`deliver_h264`]). It carries the RDPGFX frame it belongs to, to hand
    /// back through `RdpController.frame_decoded`, the surface whose stream
    /// it continues, and where its picture is painted: the part it belongs
    /// to and what of it to paint, core's `picture_clip`. The bytes are
    /// AVCC, length-delimited: the rewrite from core's Annex B happens on
    /// this side, because AVCC is the only mode VideoToolbox decodes
    /// (WASM-07).
    pub on_h264: js_sys::Function,
    /// `onPicture(step)`: what to do with a picture the page keeps for core
    /// (`onH264`'s `kept`, docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md):
    /// `{ kind: 'show', ticket }`, draw it now, in its place among the
    /// `onBitmap` calls; `{ kind: 'release', ticket }`, let it go; or
    /// `{ kind: 'read', ticket, x, y, width, height }`, hand core the
    /// pixels of that rectangle of it with `RdpController.picture_pixels`,
    /// for which the graphics channel waits.
    pub on_picture: js_sys::Function,
    /// `onAudio(rate, channels, bits, data, codec)`: one block and the
    /// format it is in, which can change from block to block. `codec` is
    /// `"pcm"` (interleaved samples) or `"opus"` (one Opus packet to decode);
    /// it is last so a page whose `onAudio` takes four arguments still plays
    /// PCM.
    pub on_audio: js_sys::Function,
    /// `onPointerHide()`: the server hid the cursor.
    pub on_pointer_hide: js_sys::Function,
    /// `onPointerCached(index)`: use the shape already at this cache slot.
    /// The page keeps the cache; core only says which entry.
    pub on_pointer_cached: js_sys::Function,
    /// `onPointerUpdate(index, hotX, hotY, image)`: a new shape as an
    /// `ImageData`, to draw now and to keep at `index` for a later
    /// `onPointerCached`. The image views the wasm heap, so the page must
    /// use it before the call returns.
    pub on_pointer_update: js_sys::Function,
    /// `onResize(width, height, parts)`: the server changed the desktop
    /// size. Called before the first frame at the new size, so the page
    /// resizes the canvas and restarts its decoder first (WASM-08). `parts`
    /// is where each monitor is on that desktop, as `{ x, y, width, height }`
    /// ([`resize_parts`]). With no `monitors` given to `connect` they are the
    /// server's monitors, one each in the order it listed them, and never
    /// `null`. With `monitors` there is one per monitor asked for, in that
    /// order, and `null` for one the server gave no monitor.
    pub on_resize: js_sys::Function,
    /// `onStatus(state, detail)`: `("connected", "")`, `("redirecting",
    /// host)`, `("stage", name)`, `("audio", "agreed")` or `("audio",
    /// "none")` (whether an audio format is agreed with the server now,
    /// said when it changes, none at each login: [`audio_status`]),
    /// `("program", word)` (what became of the one program the session
    /// opened: [`program_status`]), or `("closed", reason, status)`, the last with the kind of end beside
    /// the text ([`notify_closed`]). The only callback that fires after the
    /// session has ended, and the page's cue to free the controller.
    pub on_status: js_sys::Function,
    /// `onClipboard(event)`: whether a login got the clipboard channel, what
    /// the remote's clipboard brought, or what became of a text the page
    /// offered, as one object (docs/design/2026-09-28-clipboard.md, "wasm";
    /// [`ClipboardReport`]). Required even with the clipboard off, as its
    /// other two keys are.
    pub on_clipboard: js_sys::Function,
    /// `onCamera(event)`: what the camera channels say, as one object
    /// (`crate::devices`); required when `connect`'s `camera` is true.
    pub on_camera: Option<js_sys::Function>,
    /// `onMicrophone(event)`: what the audio input channel says; required
    /// when `connect`'s `microphone` is true.
    pub on_microphone: Option<js_sys::Function>,
    /// `onUsb(event)`: what the USB channels say, a request to run on a
    /// device among them; required when `connect`'s `usb` is true.
    pub on_usb: Option<js_sys::Function>,
    /// `onPrinter(event)`: whether the server took the printer, and what is
    /// printed on it, part by part; required when `connect`'s `printer` is
    /// true.
    pub on_printer: Option<js_sys::Function>,
    /// `onDrive(event)`: whether the server took the shared folder, and what
    /// it asks of it; required when `connect`'s `drive` is true.
    pub on_drive: Option<js_sys::Function>,
    /// `onLicense(event)`: `{ kind: 'asked' }` when a server asks for a
    /// Remote Desktop licence, before it is told who this browser is, and
    /// `{ kind: 'issued', license }` with the licence it gave as a
    /// `Uint8Array`, for the page to keep; required with `connect`'s
    /// `license` (docs/design/2026-12-28-remote-desktop-licensing.md).
    pub on_license: Option<js_sys::Function>,
}

/// Everything [`run`] needs that is not the RDP protocol: where a session's
/// output goes, how long a login may take, what time it is, and how to open
/// the connection a server redirection asks for.
///
/// The loop opens more than one transport, so it cannot just be handed one:
/// a redirection closes the current socket and needs a fresh one to the same
/// proxy. That is [`SessionHost::reconnect`], and it answers with text rather
/// than a `JsValue` so nothing JS-shaped reaches the loop.
#[async_trait(?Send)]
pub trait SessionHost {
    /// The transport one connection of this session runs over.
    type Transport: Transport;

    /// Open the connection a redirected reconnect runs over, to `proxy_url`.
    ///
    /// That URL is the host's own unless a redirection named another machine,
    /// in which case its `?target=` points at that one instead — so the
    /// reconnect is told where to go rather than assuming it is the same
    /// place. The `Err` text is shown to the user as the reason the session
    /// ended, so it says what went wrong rather than naming a type.
    async fn reconnect(&self, proxy_url: &str) -> Result<Self::Transport, String>;

    /// A future that completes once a login has taken too long. Core reads
    /// time through the clock a frontend gives it
    /// ([`clock`](Self::clock), `LoginOptions::clock`) but sets no timer of
    /// its own, so the deadline is still the frontend's (WASM-14); one that
    /// never completes lets a login run unbounded.
    async fn login_deadline(&self);

    /// A future that completes once the host's other work has had its turn:
    /// in the browser, in a later task of the event loop
    /// ([`crate::timer::next_task`]). The loop takes one before each slice
    /// of a large clipboard message
    /// (docs/design/2026-11-23-a-paste-in-slices.md, 6), and none while
    /// nothing waits.
    async fn breath(&self);

    /// Ask the proxy for a round trip now, on the session's socket, unless
    /// a ping still waits for its answer (`Link::ping`).
    ///
    /// This and `path_answer` and `sleep` below are here for **the workaround for
    /// gnome-remote-desktop's four seconds** alone
    /// (docs/design/2026-11-24-a-text-that-arrives-late.md, `late.rs`): the
    /// loop reads off the proxy's answers when a pasted text has arrived,
    /// and so whether its last chunk, which core holds back, goes at once
    /// or behind the paste's keys.
    fn ask_path(&self);

    /// Ask the proxy for a round trip behind what was just sent, whether or
    /// not other pings wait (`Link::ping_behind`): how the loop knows how
    /// much of a shared folder's file is still on its way (`pace.rs`).
    fn ask_path_behind(&self);

    /// What has been heard of the path to the proxy: how many pings were
    /// answered, when the one last answered was sent, on
    /// [`clock`](Self::clock)'s time, and the latest round trip.
    fn path_seen(&self) -> PathSeen;

    /// A future that completes once the proxy has answered a ping after
    /// this call.
    async fn path_answer(&self);

    /// A future that completes `time` from now.
    async fn sleep(&self, time: Duration);

    /// The clock the session's logins are lent when the clipboard is on
    /// (`LoginOptions::clock`): the time since an origin the host chooses,
    /// on a clock that never goes back, which the clipboard's request
    /// timeout, copy intent and echo window read. Core adds no clock of its
    /// own for a session given none, so the host is what picks the time
    /// base, and a test's host can move it by hand
    /// (docs/design/2026-09-28-clipboard.md, "Public API").
    fn clock(&self) -> Clock;

    /// A connection state transition: `("connected", "")` or
    /// `("redirecting", host)`; a login's stage, `("stage", name)`; or
    /// whether an audio format is agreed with the server now, `("audio",
    /// "agreed")` or `("audio", "none")` ([`audio_status`]), said when it
    /// changes; or the one program's `("program", word)`
    /// ([`program_status`]). A session's or a login's end goes through
    /// [`closed`](Self::closed).
    fn status(&self, state: &str, detail: &str);

    /// The session has ended, or the login did, with `text` the reason the
    /// page shows (`TaskEnd::reason`, or the login error's text, empty for
    /// the page's own Disconnect) and `status` the kind of end and what lies
    /// behind it, for `onStatus('closed', text, status)` (D-7). The last
    /// call the host gets.
    fn closed(&self, text: &str, status: &EndStatus);

    /// What the session's current socket's Close event said, if it has
    /// closed: the code and reason the kind of its end is read from
    /// (`Link::last_close`).
    fn last_close(&self) -> Option<WsClose>;

    /// One bitmap update, ready to draw.
    fn bitmap(&self, bmp: &Bitmap);

    /// Pictures of bitmaps have ended, each already handed to
    /// [`bitmap`](Self::bitmap): how many, a frame of the graphics channel
    /// or a message of the legacy path each, and their codecs
    /// (`RdpEvent::Painted`). The page has no callback for it and reads the
    /// sums as `pictures_painted()` and `picture_codecs()`, as it reads the
    /// bytes, for Statistics' Pictures and Codec.
    fn painted(&self, painted: Painted);

    /// One H.264 frame, for the page's own decoder, and where its picture
    /// is painted: the part it belongs to and what of it to paint, `None`
    /// for nothing ([`run`] works it out, so that every host is handed the
    /// same answer).
    fn h264(&self, nal: H264NalEvent, clip: Option<PictureClip>);

    /// One step of the pictures the page keeps for core, in its place
    /// among the bitmaps (`RdpEvent::Pictures`).
    fn picture_step(&self, step: PictureStep);

    /// Core asks for the pixels of a kept picture (`RdpEvent::PictureRead`):
    /// the graphics channel waits for the page's `picture_pixels`.
    fn picture_read(&self, read: &Readback);

    /// One block of PCM audio and the format it is in.
    fn audio(&self, format: &AudioFormat, data: &[u8]);

    /// A pointer change: hidden, taken from the cache, or a new shape.
    fn pointer(&self, ptr: PointerEvent);

    /// The server changed the desktop size, before the frames drawn at it,
    /// and `parts` is each monitor's part of that desktop as `onResize`
    /// takes them: [`resize_parts`] of the monitors the page asked for and
    /// the ones the ResetGraphics listed (MS-RDPEGFX 2.2.2.14), which [`run`]
    /// matches so that every host is handed the same answer.
    fn resize(&self, width: u16, height: u16, parts: &[Option<DesktopPart>]);

    /// Whether a login got the clipboard channel, what the remote's
    /// clipboard brought, or what became of a text the page offered, for the
    /// page's `onClipboard`. After a redirect nothing is replayed: each
    /// session's reports are its own, the first of them whether it got the
    /// channel.
    fn clipboard(&self, report: ClipboardReport);

    /// What the devices' channels say, or a device core refused, for the
    /// page's `onCamera`, `onMicrophone`, `onUsb`, `onPrinter` and `onDrive`
    /// (docs/design/2026-12-03-camera-microphone-and-usb.md). A host with no
    /// devices hears nothing.
    fn device(&self, report: DeviceReport) {
        let _ = report;
    }

    /// The routing token the login about to run carries, `None` for none:
    /// [`run`] says it before every login, so the last said is the session's
    /// last login's, which the page reads as `rejoin_token()` when the
    /// session ends (docs/design/2026-10-21-rejoin-after-a-drop.md, D4).
    fn login_token(&self, token: Option<&[u8]>);

    /// That a server asks for a licence, or the licence it issued, for the
    /// page's `onLicense`. A host that keeps none hears nothing.
    fn license(&self, news: LicenseNews) {
        let _ = news;
    }

    /// The TLS policy the session's current connection checked the server
    /// under, `None` before its handshake: [`run`] reads it at a redirect,
    /// before the connection goes, and the redirected login signs in over
    /// RDSTLS only after a connection whose certificate was checked
    /// ([`rdstls_allowed`], D3 of
    /// docs/design/2026-10-21-rejoin-after-a-drop.md).
    fn tls_policy(&self) -> Option<PolicyKind>;

    /// What the session has heard of the network ([`NetworkSeen`]: the
    /// server's latest Network Characteristics Result, MS-RDPBCGR 2.2.14.1.5,
    /// how many the login has had, and how many RTT Measure Requests,
    /// 2.2.14.1.1), told by core as each is handled, whether or not an event
    /// follows, and as nothing heard at the start of every login, so a
    /// redirected login does not answer with the earlier server's numbers
    /// (R1-01 in docs/audit/2026-11-06-release-review/); the page reads them
    /// as `round_trip_ms()`, `round_trip_reports()` and
    /// `round_trip_requests()` for its Automatic typing and its Monitor
    /// (docs/design/2026-11-04-typing-modes.md,
    /// docs/design/2026-11-04-monitor.md).
    fn network(&self, seen: NetworkSeen);

    /// The text core holds offered to the remote desktop, or `None`:
    /// [`run`] says it after every turn of its loop, and `None` at a
    /// redirect, before the session goes, and at the session's end. The
    /// browser keeps it in the controller's [`Link`], where a large pasted
    /// text read in pieces is compared with it as it is read
    /// ([`paste::prepare`](crate::paste::prepare)), so that core finds a
    /// paste of the text it holds offered to be that offer and sends nothing
    /// (docs/design/2026-12-11-an-offer-sent-once.md). The person's
    /// clipboard: a host keeps it no longer than the next word.
    fn text_offered(&self, offered: Option<ClipboardTextOffered>) {
        let _ = offered;
    }
}

/// The [`SessionHost`] the browser runs: the page's callbacks, its
/// `setTimeout` for the login's deadline, its `performance.now()` for the
/// clipboard's clock, and a new WebSocket for every redirection.
pub struct BrowserHost {
    cb: Callbacks,
    /// The controller's inbound-depth gauge: every socket this task opens
    /// counts into it, so the page's reading survives a redirect (WASM-06).
    queue: Traffic,
    /// The controller's [`Link`], where each login's routing token goes.
    link: Link,
}

impl BrowserHost {
    /// The host holds no URL of its own: [`run`] owns the current one,
    /// because a redirection that names another machine changes it, and
    /// hands it to [`SessionHost::reconnect`] each time. `queue` is the
    /// controller's gauge, so the depth the page polls keeps counting across
    /// the sockets a redirect opens (WASM-06), and `link` the controller's,
    /// so the page reads the routing token after the task has ended.
    pub fn new(cb: Callbacks, queue: Traffic, link: Link) -> Self {
        BrowserHost { cb, queue, link }
    }
}

/// `ms`, what `performance.now()` answers, as a [`Duration`]: the time since
/// the page's time origin, the browser's clock for the clipboard's windows
/// ("Public API" in docs/design/2026-09-28-clipboard.md). A reading below
/// zero, one that is not a number, or one past what a `Duration` holds
/// reads as zero; `performance.now()` answers none of them.
pub(crate) fn since_the_time_origin(ms: f64) -> Duration {
    Duration::try_from_secs_f64(ms / 1000.0).unwrap_or(Duration::ZERO)
}

/// The page's `performance.now()` (HR-Time 3, 7.1), a monotonic clock, where
/// `Date.now()` (ECMAScript 21.4.3.1) is the wall clock and steps back with
/// the system's time, which core must not be lent (`LoginOptions::clock`).
/// It is also what core's own `web_time::Instant` reads in a browser.
///
/// Read through `Reflect` on the global, since web-sys's `Performance`
/// would be a feature for this one call (`tests/web_sys_features.rs`), and
/// looked up once. A global without it, which no browser has (HR-Time 3, 8)
/// and on which core's `web_time::Instant` panics in every login, gets a
/// clock that reads zero, which the clipboard takes as no time passing, and
/// a warning.
pub(crate) fn page_clock() -> Clock {
    use wasm_bindgen::{JsCast, JsValue};
    let performance = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("performance"))
        .ok()
        .filter(|p| p.is_object());
    let now = performance.as_ref().and_then(|p| {
        js_sys::Reflect::get(p, &JsValue::from_str("now"))
            .ok()?
            .dyn_into::<js_sys::Function>()
            .ok()
    });
    match (performance, now) {
        (Some(performance), Some(now)) => Rc::new(move || {
            let ms = now
                .call0(&performance)
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(f64::NAN);
            since_the_time_origin(ms)
        }),
        _ => {
            log::warn!(
                "this page has no performance.now(), so the clipboard's request timeout, copy \
                 intent and echo window are not timed"
            );
            Rc::new(|| Duration::ZERO)
        }
    }
}

#[async_trait(?Send)]
impl SessionHost for BrowserHost {
    type Transport = WsTransport;

    async fn reconnect(&self, proxy_url: &str) -> Result<WsTransport, String> {
        WsTransport::open(proxy_url, &self.queue, &self.link).await
    }

    async fn login_deadline(&self) {
        crate::timer::sleep(remo_core::CONNECT_TIMEOUT).await;
    }

    async fn breath(&self) {
        crate::timer::next_task().await;
    }

    fn ask_path(&self) {
        let now = page_clock()();
        self.link.ping(now.as_secs_f64() * 1000.0);
    }

    fn ask_path_behind(&self) {
        let now = page_clock()();
        self.link.ping_behind(now.as_secs_f64() * 1000.0);
    }

    fn path_seen(&self) -> PathSeen {
        self.link.path_seen()
    }

    async fn path_answer(&self) {
        self.link.path_answer().await;
    }

    async fn sleep(&self, time: Duration) {
        crate::timer::sleep(time).await;
    }

    fn clock(&self) -> Clock {
        page_clock()
    }

    fn status(&self, state: &str, detail: &str) {
        notify_status(&self.cb.on_status, state, detail);
    }

    fn closed(&self, text: &str, status: &EndStatus) {
        notify_closed(&self.cb.on_status, text, status);
    }

    fn last_close(&self) -> Option<WsClose> {
        self.link.last_close()
    }

    fn bitmap(&self, bmp: &Bitmap) {
        deliver_bitmap(&self.cb.on_bitmap, bmp);
    }

    fn painted(&self, painted: Painted) {
        self.link.painted(painted);
    }

    fn h264(&self, nal: H264NalEvent, clip: Option<PictureClip>) {
        deliver_h264(&self.cb.on_h264, nal, clip);
    }

    fn picture_step(&self, step: PictureStep) {
        deliver_picture_step(&self.cb.on_picture, step);
    }

    fn picture_read(&self, read: &Readback) {
        deliver_picture_read(&self.cb.on_picture, read);
    }

    fn audio(&self, format: &AudioFormat, data: &[u8]) {
        deliver_audio(&self.cb.on_audio, format, data);
    }

    fn pointer(&self, ptr: PointerEvent) {
        deliver_pointer(
            &self.cb.on_pointer_hide,
            &self.cb.on_pointer_cached,
            &self.cb.on_pointer_update,
            &ptr,
        );
    }

    fn resize(&self, width: u16, height: u16, parts: &[Option<DesktopPart>]) {
        deliver_resize(&self.cb.on_resize, width, height, parts);
    }

    fn clipboard(&self, report: ClipboardReport) {
        deliver_clipboard(&self.cb.on_clipboard, &report);
    }

    fn device(&self, report: DeviceReport) {
        let callbacks = crate::devices::DeviceCallbacks {
            camera: self.cb.on_camera.as_ref(),
            microphone: self.cb.on_microphone.as_ref(),
            usb: self.cb.on_usb.as_ref(),
            printer: self.cb.on_printer.as_ref(),
            drive: self.cb.on_drive.as_ref(),
        };
        crate::devices::deliver_device(&callbacks, &report);
    }

    fn login_token(&self, token: Option<&[u8]>) {
        self.link.set_rejoin_token(token);
    }

    fn license(&self, news: LicenseNews) {
        if let Some(callback) = &self.cb.on_license {
            crate::license::deliver_license(callback, &news);
        }
    }

    fn tls_policy(&self) -> Option<PolicyKind> {
        self.link.policy()
    }

    fn network(&self, seen: NetworkSeen) {
        self.link.set_network(seen);
    }

    fn text_offered(&self, offered: Option<ClipboardTextOffered>) {
        self.link.set_text_offered(offered);
    }
}

/// Run one connection from login to the end of the last session. `login_tx`
/// answers the JS promise: with the first login's error when it fails, and
/// once it has succeeded, `Ok` the first time the session waits, or the
/// end's text for a session that ended before it ever did
/// (`answered_once_waiting`).
///
/// `proxy_url` is where a reconnect goes, and a redirection that names
/// another machine rewrites its `?target=` — so it moves with the session,
/// and a second redirect is relative to where the first one landed. The
/// socket itself still comes from [`SessionHost::reconnect`], which is handed
/// the current URL.
///
/// `login` is the first login's options and the layout the page asked for,
/// which every resize, before a redirection or after it, is matched to here
/// rather than in the host, so the tests' host is handed what the page is.
/// A layout the page asks for mid-session replaces both
/// ([`SessionLogin::relayout`]), and so do a clipboard direction and mode
/// the page sets, for a session that shares the clipboard. Every login of
/// such a session is lent the host's clock ([`SessionLogin::lend_clock`]).
/// A desktop size the page asks for takes its scale from `login`, which
/// keeps the scale the desktop was last asked for
/// ([`SessionLogin::resize_scale`]), and is what every redirected login of a
/// one-desktop session asks for, sent or not ([`SessionLogin::resize`]), as
/// is a desktop the page keeps, which sends nothing. One that display control
/// cannot take yet is held until it can, as a layout is.
/// Each H.264 frame is handed on with where its picture is painted, from the
/// desktop and parts the last resize gave, or before a login's first resize
/// from that login's own size (`Shown`).
pub async fn run<H: SessionHost + 'static>(
    transport: H::Transport,
    mut proxy_url: String,
    mut login: SessionLogin,
    mut input_rx: UnboundedReceiver<InputEvent>,
    login_tx: oneshot::Sender<Result<(), String>>,
    host: H,
) {
    // Shared with the stage sink, which outlives any one borrow: every
    // login's stages, a redirected one's included, reach the page as
    // `onStatus('stage', name)` (docs/design/2026-10-30-connect-progress.md).
    let host = Rc::new(host);
    login.set_stage_sink(Rc::new({
        let host = host.clone();
        move |stage: Stage| host.status("stage", &stage.name())
    }));
    // What every login hears of the network, as core handles it: on a still
    // desktop no event comes for a reading to ride on, and the page's round
    // trip went stale (docs/design/2026-11-04-monitor.md).
    login.set_network_sink(Rc::new({
        let host = host.clone();
        move |seen: NetworkSeen| host.network(seen)
    }));
    // A server that asks for a licence, and the one it issues, for the page
    // to keep (docs/design/2026-12-28-remote-desktop-licensing.md).
    login.set_license_sink(Rc::new({
        let host = host.clone();
        move |news: LicenseNews| host.license(news)
    }));
    login.lend_clock(host.clock());
    // Read by the loop below for its watch of a pasted text's last chunk.
    let clock = host.clock();
    // The loop below sends a large clipboard message a slice a breath.
    login.send_clipboard_in_slices();
    // A first login with a routing token is a rejoin, the page's reconnect
    // after a lost session: the one place it is said, and never the token
    // (D6 of docs/design/2026-10-21-rejoin-after-a-drop.md).
    if login.options().routing_token.is_some() {
        let target = crate::query::proxy_target(&proxy_url).unwrap_or_default();
        log::info!(
            "{}",
            rejoin_line(&target, &login.options().credentials.user)
        );
    }
    host.login_token(login.options().routing_token.as_deref());
    // What the page queued while a login was raced against its Disconnect
    // (`unless_disconnected`), the first login's as a redirect's, for the
    // next login's first batch.
    let mut carried: Vec<InputEvent> = Vec::new();
    // Raced against the page closing the queue, which `connect` does when
    // the page aborts the attempt's signal (Cancel, or a newer Connect):
    // otherwise the task finished a login the person had withdrawn, with
    // their credential, holding the proxy's slot (COR-002,
    // docs/audit/2026-10-30-full-review/).
    let mut session = match unless_disconnected(
        RdpSession::login_with_deadline(transport, login.options(), host.login_deadline()),
        &mut input_rx,
        &mut carried,
    )
    .await
    {
        // The login is dropped with its transport, which closes the socket;
        // `login_tx` goes unanswered, which `connect` reads as the end it
        // asked for.
        None => {
            log::info!("RDP login cancelled by user");
            host.closed("", &EndStatus::user());
            return;
        }
        Some(Ok(s)) => s,
        Some(Err(e)) => {
            // Display, not Debug: the page shows this text as the reason.
            let msg = e.to_string();
            log::error!("RDP login failed: {msg}");
            host.closed(&msg, &EndStatus::of_error(&e, host.last_close().as_ref()));
            let _ = login_tx.send(Err(msg));
            return;
        }
    };

    // `login_tx` is answered the first time the session waits, not here
    // (`answered_once_waiting`).
    host.status("connected", "");
    report_channel(&session, &login, &*host);
    let mut shown = Shown::at_login(&login);

    // Consecutive redirections (WASM-10). The counting rule lives in core,
    // and so does what clears it:
    // `budget.observe` below, on every event, not this first login.
    let mut budget = RedirectBudget::new();

    // A layout the page asked for that has not been sent: `login`'s layout,
    // so a later request replaces an earlier one. It waits for display
    // control to be ready, since grd ends a session sent a layout before its
    // caps (`disp_monitor_layout`; MS-RDPEDISP 2.2.2.1 comes before 2.2.2.2)
    // and its system connection never opens display control at all. A
    // redirect drops it, since the redirected login's Client Monitor Data
    // carries it.
    let mut layout_pending = false;
    // A one-desktop size the page asked for that display control could not
    // take yet, held as a layout is and for the same reasons, which during
    // grd's handover are every resize at its greeter. The latest request
    // replaces it, and so does a desktop the page keeps; a redirect drops
    // it, since the redirected login's Client Core Data carries it.
    let mut size_pending: Option<SizeRequest> = None;

    // Outer loop: one iteration per session. The inner loop runs a session
    // until it ends (`Err(end)`) or the server asks us to reconnect (`Ok(r)`).
    //
    // The select! below builds a fresh `recv_event()` future every
    // iteration and drops it whenever input wins. That is deliberate and
    // safe: `recv_event` keeps all protocol state in the session (partial
    // PDUs in the TPKT buffer, frame acks, undelivered events, the
    // reactivation handshake), its only parking await is the cancel-safe
    // socket read, after which the transport feeds its TLS the chunk and
    // sends what it owes with no await between (`WsTransport::recv_exact`),
    // and WebSocket.send never blocks, so a dropped future loses no bytes,
    // no record and no handshake step. A long-lived pinned future would
    // hold `&mut session` and block the input branch from sending.
    let (end, unanswered) = answered_once_waiting(login_tx, async {
        loop {
            // Decision 7 of docs/design/2026-09-28-clipboard.md: what the page
            // queued while this session logged in, before its first select!.
            // The queue outlives a redirect's re-login, and a key or button
            // queued during it would reach the new session, whose focus and
            // clipboard have nothing to do with it; the rest goes on in order.
            let mut queued = std::mem::take(&mut carried);
            let disconnected = drain_queue(&mut input_rx, &mut queued);
            let (queued, dropped) = crate::input::after_login(queued);
            if dropped > 0 {
                log::debug!(
                    "[wasm] dropped {dropped} key and button events queued during the login"
                );
            }
            // Whether this login has said that its server takes no characters.
            let mut characters_refused = false;
            // A new session has no held last chunk to watch.
            send_inputs(
                &mut session,
                queued,
                &mut login,
                &mut layout_pending,
                &mut size_pending,
                &mut characters_refused,
                End::None,
                &*host,
            )
            .await;
            host.text_offered(session.clipboard_text_offered());
            if disconnected {
                break TaskEnd::Disconnected; // JS freed the controller
            }

            // The breath the next slice of a large clipboard message waits
            // for, while one waits: kept across the turns of the loop below,
            // so that the events and input handled meanwhile ask for no
            // second one.
            let mut breath: Option<std::pin::Pin<Box<dyn Future<Output = ()> + '_>>> = None;
            // Whether a large clipboard message was leaving when the loop
            // last came round: the page hears when one starts to and when
            // the last slice has gone, which is when the keys of a paste it
            // holds back may follow the text (the same design, 13).
            let mut leaving = false;
            // THE WORKAROUND FOR GNOME-REMOTE-DESKTOP'S FOUR SECONDS
            // (docs/design/2026-11-24-a-text-that-arrives-late.md; `late.rs`
            // says why and decides). gnome-remote-desktop drops a text's
            // answer that completes more than 4 s after its request and
            // asks again at the paste, so core holds the answer's last
            // chunk back and this loop lets it go: at once when the proxy's
            // echo says the text arrived in time, and behind the paste's
            // keys when it arrived late, to complete the answer to the
            // request the application then makes. `end` is where that
            // watch stands, and the two futures what it waits for: the
            // proxy's next answer, and the last call's sleep.
            let mut end = End::None;
            let mut path_answer: Option<std::pin::Pin<Box<dyn Future<Output = ()> + '_>>> = None;
            let mut last_call: Option<std::pin::Pin<Box<dyn Future<Output = ()> + '_>>> = None;
            // How many parts of a shared folder's files may be on their way
            // to the proxy, so that a key pressed during a copy does not
            // wait behind it (`pace.rs`).
            let mut pace = Pace::default();
            let redirect: Result<Box<ServerRedirection>, TaskEnd> = loop {
                // After every batch of input, so a layout asked for while display
                // control is ready goes out at once, and after every event: the
                // caps arrive through `recv_event` like any other PDU, and frames
                // follow them, so a held layout or size goes out soon after they
                // do.
                if (layout_pending || size_pending.is_some())
                    && matches!(session.display_control(), DisplayControl::Ready(_))
                {
                    if layout_pending {
                        layout_pending = false;
                        send_layout(&mut session, &login).await;
                    }
                    if let Some(size) = size_pending.take() {
                        send_desktop_size(&mut session, &mut login, size).await;
                    }
                }
                pace.heard(host.path_seen());
                let file_part_due = session.device_slices_waiting() > 0 && pace.may_send();
                if breath.is_none() && (session.clipboard_slices_waiting() > 0 || file_part_due) {
                    breath = Some(host.breath());
                }
                let mut breathed = false;
                let mut next_breath = match breath.as_mut() {
                    Some(breath) => Either::Left(breath.as_mut()),
                    None => Either::Right(std::future::pending()),
                }
                .fuse();
                // The held last chunk's two waits (the workaround above), the
                // first of which a file's next part waits for too.
                if path_answer.is_none() && (end.awaits_an_answer() || pace.on_the_way()) {
                    path_answer = Some(host.path_answer());
                }
                let (mut answered, mut slept) = (false, false);
                let mut next_answer = match path_answer.as_mut() {
                    Some(answer) => Either::Left(answer.as_mut()),
                    None => Either::Right(std::future::pending()),
                }
                .fuse();
                let mut next_call = match last_call.as_mut() {
                    Some(call) => Either::Left(call.as_mut()),
                    None => Either::Right(std::future::pending()),
                }
                .fuse();
                futures_util::select! {
                    // The host's other work has had its turn: the next
                    // slice goes, after the select, which holds the breath.
                    () = next_breath => breathed = true,

                    // The proxy answered a ping, or the last call is over:
                    // the held last chunk's watch moves on, after the
                    // select, which holds both.
                    () = next_answer => answered = true,
                    () = next_call => slept = true,

                    // Process the queued input; consecutive mouse moves collapse
                    // into the latest position so a burst never sends more than
                    // one move PDU per poll.
                    maybe_input = input_rx.next() => {
                        let Some(first) = maybe_input else {
                            break Err(TaskEnd::Disconnected); // JS freed the controller
                        };
                        let mut batch = vec![first];
                        let disconnected = drain_queue(&mut input_rx, &mut batch);
                        send_inputs(
                            &mut session,
                            batch,
                            &mut login,
                            &mut layout_pending,
                            &mut size_pending,
                            &mut characters_refused,
                            end,
                            &*host,
                        )
                        .await;
                        if disconnected {
                            break Err(TaskEnd::Disconnected); // JS freed the controller
                        }
                    }

                    result = session.recv_event().fuse() => {
                        // Before routing: a run of redirections ends where a
                        // session served the desktop, which is core's rule, not
                        // the page's (REDIRECT-CAP-REGRESSION).
                        if let Ok(event) = &result {
                            budget.observe(event);
                        }
                        match outgoing(result) {
                            Outgoing::Bitmaps(bitmaps) => {
                                for bmp in bitmaps {
                                    host.bitmap(&bmp);
                                }
                            }
                            Outgoing::Painted(painted) => host.painted(painted),
                            Outgoing::H264(nals) => {
                                for nal in nals {
                                    let clip = shown.clip(&nal);
                                    host.h264(nal, clip);
                                }
                            }
                            Outgoing::Pictures(steps) => {
                                for step in steps {
                                    host.picture_step(step);
                                }
                            }
                            Outgoing::PictureRead(read) => host.picture_read(&read),
                            Outgoing::Audio { format, data } => {
                                host.audio(&format, &data);
                            }
                            // Whether sound can play here, which the page
                            // draws the speaker from rather than from what
                            // Connect asked for (R3-11).
                            Outgoing::AudioAgreed(agreed) => {
                                let (state, detail) = audio_status(agreed);
                                host.status(state, detail);
                            }
                            Outgoing::Program(event) => {
                                if let Some((state, detail)) = program_status(event) {
                                    host.status(state, &detail);
                                }
                            }
                            Outgoing::Pointer(ptr) => {
                                host.pointer(ptr);
                            }
                            Outgoing::Clipboard(report) => {
                                host.clipboard(report);
                            }
                            Outgoing::Device(report) => host.device(report),
                            Outgoing::Resize {
                                width,
                                height,
                                monitors,
                            } => {
                                log::debug!(
                                    "[wasm] desktop resized to {width}x{height}, {} monitors",
                                    monitors.len()
                                );
                                let parts = resize_parts(login.requested.as_deref(), &monitors);
                                host.resize(width, height, &parts);
                                shown = Shown {
                                    desktop: (width, height),
                                    parts,
                                };
                            }
                            // Nothing to draw and nothing to count: the page has
                            // no callback for it and it does not clear the budget.
                            Outgoing::Ready => {}
                            Outgoing::Ignored => {}
                            Outgoing::Redirect(redirect) => break Ok(redirect),
                            Outgoing::End(end) => break Err(end),
                        }
                    }
                }
                // After the select, which borrowed the breath. A slice that
                // cannot be sent is logged, as input that cannot be is: the
                // session's own read says the end.
                drop(next_breath);
                drop(next_answer);
                drop(next_call);
                if breathed {
                    breath = None;
                    if let Err(e) = session.send_clipboard_slice().await {
                        log::warn!("a slice of the clipboard's message was not sent: {e}");
                    }
                    if file_part_due {
                        if let Err(e) = session.send_device_slice().await {
                            log::warn!("a part of a file was not sent: {e}");
                        }
                        pace.sent(clock());
                        host.ask_path_behind();
                    }
                }
                // The held last chunk's watch (the workaround above), after
                // the slice, which is what leaves one held.
                if answered {
                    path_answer = None;
                }
                if slept {
                    last_call = None;
                }
                let held = session.clipboard_end_held();
                let now = clock();
                let step = match (held, end) {
                    // None is held: core sent it itself, the channel having
                    // something else to send or the server having asked
                    // again, or there never was one.
                    (None, _) => {
                        end = End::None;
                        if !pace.on_the_way() {
                            path_answer = None;
                        }
                        last_call = None;
                        Step::Wait
                    }
                    (Some(_), End::None) => {
                        let (next, step) = End::held(now, host.path_seen());
                        end = next;
                        step
                    }
                    (Some(held), _) if answered && end.awaits_an_answer() => {
                        let (next, step) = end.answered(host.path_seen(), held, now);
                        end = next;
                        step
                    }
                    (Some(_), _) if slept => {
                        let (next, step) = end.slept();
                        end = next;
                        step
                    }
                    (Some(_), _) => Step::Wait,
                };
                if step != Step::Wait {
                    // The watch's steps, for a person reading why a paste
                    // went as it did: times and counts, nothing pasted.
                    let age = held
                        .and_then(|held| held.asked)
                        .map(|asked| now.saturating_sub(asked).as_millis());
                    log::debug!(
                        "[wasm] the pasted message's last part: {step:?}, now {end:?}; asked for {age:?} ms \
                         ago, {:?}",
                        host.path_seen()
                    );
                }
                match step {
                    Step::Wait => {}
                    Step::Ping => host.ask_path(),
                    Step::PingBehindTheKeys | Step::KeepForTheRequest => {
                        let age = held
                            .and_then(|held| held.asked)
                            .map_or(0, |asked| now.saturating_sub(asked).as_millis());
                        // In Logs for the person who pasted: a size of time
                        // and nothing of what was pasted.
                        log::info!(
                            "what was pasted took {age} ms to reach the proxy, longer than \
                             gnome-remote-desktop waits for it ({} ms): its last part waits \
                             for the paste",
                            GNOME_REMOTE_DESKTOP_WAIT.as_millis()
                        );
                        if step == Step::PingBehindTheKeys {
                            host.ask_path();
                        }
                    }
                    Step::Sleep => last_call = Some(host.sleep(END_SETTLE)),
                    Step::SendEnd | Step::SendEndLate => {
                        if let Err(e) = session.send_clipboard_end().await {
                            log::warn!(
                                "the last part of the clipboard's message was not sent: {e}"
                            );
                        }
                        // Late behind the keys, no new request having come:
                        // gnome-remote-desktop may hold no copy of the text
                        // though the remote clipboard is still ours, so a
                        // paste of it again is a new offer, whose list has
                        // the server read it anew
                        // (docs/design/2026-12-11-an-offer-sent-once.md).
                        if step == Step::SendEndLate {
                            session.clipboard_answer_late();
                        }
                    }
                }
                // Said here, off the session's own count, whichever arm
                // changed it: a request read, a slice sent, or an offer
                // that sent what waited ahead of its list. A text whose
                // last chunk is held has not left until the watch has sent
                // it or found it late (the workaround above): the page
                // lets a paste's keys go at `Left`.
                let waiting = clipboard_leaving(&session, end);
                if waiting != leaving {
                    leaving = waiting;
                    host.clipboard(if waiting {
                        ClipboardReport::Leaving
                    } else {
                        ClipboardReport::Left
                    });
                }
                // Whatever this turn did to it: an offer, a server's copy
                // that took it away, a restart of the server's clipboard.
                host.text_offered(session.clipboard_text_offered());
            };

            let redirect = match redirect {
                Ok(redirect) => redirect,
                Err(end) => break end,
            };

            match budget.follow() {
                FollowRedirect::Follow(n) => {
                    log::debug!("following server redirection {n} of {}", budget.max());
                }
                FollowRedirect::GiveUp => break TaskEnd::TooManyRedirects(budget.max()),
            }
            let route = redirect_route(&proxy_url, &redirect);
            login.follow(&redirect);
            // Never RDSTLS after a connection whose certificate was not checked:
            // it would hand the one-time password over in the clear inside TLS.
            if !rdstls_allowed(host.tls_policy()) && login.without_rdstls() {
                log::info!(
                    "the redirected login signs in without RDSTLS, since the server's certificate \
                 is not checked"
                );
            }
            // Before the reconnect, so a redirected login lost on the way still
            // leaves the token grd knows the session by.
            host.login_token(login.options().routing_token.as_deref());
            layout_pending = false;
            size_pending = None;
            log::info!("{}", redirect_line(&route.target));
            host.status("redirecting", &route.target);
            // A redirection that named another host changed the `?target=`, and
            // every later redirect is relative to where this one landed.
            proxy_url = route.url;

            // The old session's offer goes with it: the redirected login's
            // clipboard starts with none (`text_offered`).
            host.text_offered(None);
            // Close the old WebSocket (via WsTransport::drop) before opening the new one.
            drop(session);

            // Both raced against a Disconnect, which the page makes by freeing
            // the controller: otherwise the task finished a login the person had
            // ended, with their credential, before it saw the queue closed.
            let transport =
                match unless_disconnected(host.reconnect(&proxy_url), &mut input_rx, &mut carried)
                    .await
                {
                    None => break TaskEnd::Disconnected,
                    Some(Ok(transport)) => transport,
                    Some(Err(e)) => break TaskEnd::ReconnectFailed(e),
                };
            session = match unless_disconnected(
                RdpSession::login_with_deadline(transport, login.options(), host.login_deadline()),
                &mut input_rx,
                &mut carried,
            )
            .await
            {
                None => break TaskEnd::Disconnected,
                Some(Ok(s)) => s,
                Some(Err(e)) => break TaskEnd::RedirectedLoginFailed(e),
            };
            host.status("connected", "");
            report_channel(&session, &login, &*host);
            shown = Shown::at_login(&login);
        }
    })
    .await;
    // The session, and the offer core held in it, is gone.
    host.text_offered(None);

    match &end {
        TaskEnd::Disconnected => log::info!("RDP session closed by user"),
        TaskEnd::Deactivated => log::info!("RDP session deactivated"),
        _ => log::error!("{}", end.reason()),
    }
    let text = end.reason();
    host.closed(&text, &EndStatus::of_end(&end, host.last_close().as_ref()));
    // A session that ended before it ever waited was never live for the
    // page: its `connect()` rejects with the text the page has just heard,
    // as a failed login's does, so the page reads the end's kind from it.
    if let Some(login_tx) = unanswered {
        let _ = login_tx.send(Err(text));
    }
}

/// Run `session`, the loop from the first login's end to the session's,
/// answering the first login through `login_tx` the first time it waits:
/// `Ok`, since a session waiting on the server or the page is live. One that
/// ends before then is handed back with the sender unanswered, for [`run`]
/// to answer with the end's text once the page has heard it.
///
/// `connect()` reads the answer only after the task's poll has returned, so
/// it is `Ok` exactly when the session is still running then. Answered at the
/// login, as it was, a session whose end came in the same websocket message
/// as the login's last PDU ended in that same poll, before the page had its
/// controller, and the page then showed a dead session as live, with no
/// reconnect (R2-01, docs/audit/2026-11-06-release-review/).
async fn answered_once_waiting(
    login_tx: oneshot::Sender<Result<(), String>>,
    session: impl Future<Output = TaskEnd>,
) -> (TaskEnd, Option<oneshot::Sender<Result<(), String>>>) {
    let mut session = std::pin::pin!(session);
    let mut login_tx = Some(login_tx);
    let end = std::future::poll_fn(|cx| {
        let polled = session.as_mut().poll(cx);
        if polled.is_pending() {
            if let Some(login_tx) = login_tx.take() {
                let _ = login_tx.send(Ok(()));
            }
        }
        polled
    })
    .await;
    (end, login_tx)
}

/// What the session's pictures are painted on: the desktop and its parts as
/// the last resize handed them to `onResize`, or before a login's first
/// resize that login's own size and no parts, since a redirected login
/// starts a new session on the server whose monitors are not yet known (R11
/// of docs/design/2026-10-02-page-geometry-onto-core.md).
///
/// Each frame's clip is fixed when it arrives rather than worked out by the
/// page at each picture: core forgets every surface at every ResetGraphics
/// (MS-RDPEGFX 2.2.2.14), and every page path whose size changes drops its
/// decoders, so a frame is never painted on parts other than its own.
struct Shown {
    /// The desktop in device pixels, which a picture no part holds is cut to.
    desktop: (u16, u16),
    /// The parts `onResize` was handed, the same in C as `desk.set_parts`
    /// gets, so a frame's part names the same view there.
    parts: Vec<Option<DesktopPart>>,
}

impl Shown {
    /// What a login paints on before its first resize: the desktop its
    /// options asked for, the layout's union for a layout, and no parts.
    fn at_login(login: &SessionLogin) -> Self {
        let options = login.options();
        Self {
            desktop: (options.width, options.height),
            parts: Vec::new(),
        }
    }

    /// Where `nal`'s picture is painted: core's `picture_clip` of its
    /// surface's origin and visible size, which keeps a padded surface's
    /// rows and columns off the monitor beside or below it, and gives `None`
    /// for a picture none of which lies on its surface or the desktop.
    fn clip(&self, nal: &H264NalEvent) -> Option<PictureClip> {
        picture_clip(
            &self.parts,
            self.desktop,
            (nal.dest_left, nal.dest_top),
            (nal.visible_width, nal.visible_height),
        )
    }
}

/// Tell the page, and the console, whether the login just finished has the
/// clipboard channel, when it asked for one: a server may give `cliprdr` no
/// id, or one login refuses as another channel's, and the session then runs
/// without a clipboard (`RdpSession::has_clipboard`), which the page must
/// show rather than what it asked for. Called straight after each login,
/// before the loop reads the queue or the server, so no other clipboard
/// report of that login comes before it.
///
/// The console names the setting at `info`, since which characters reach
/// the local clipboard is the user's choice and one they may want to see
/// ("Logging"); a change later is its own line. Logged once a login is
/// done, it reads as what the session has, so a login that got no channel
/// says so instead, where core's warning has named why.
fn report_channel<H: SessionHost>(
    session: &RdpSession<H::Transport>,
    login: &SessionLogin,
    host: &H,
) {
    let Some(line) = crate::login::clipboard_line(login.options()) else {
        return;
    };
    let open = session.has_clipboard();
    if open {
        log::info!("{line}");
    } else {
        log::info!("clipboard: none, the server gave no channel this session could use");
    }
    host.clipboard(ClipboardReport::Channel { open });
}

/// `step`, a login (the first, or a redirect's) or a redirect's reconnect,
/// raced against the page closing the input queue, which it does by freeing
/// the controller (Disconnect), or, before the first login has answered, by
/// aborting the attempt's signal (Cancel, `crate::cancel`):
/// what `step` came to, or `None` once the queue is closed, `step` dropped,
/// which closes its socket. What the page queues meanwhile goes onto
/// `carried`, for the next login's first batch. `step` is polled first, so
/// a result ready in the same poll is kept, as `login_with_deadline` keeps
/// one over its deadline.
async fn unless_disconnected<F: std::future::Future>(
    step: F,
    input_rx: &mut UnboundedReceiver<InputEvent>,
    carried: &mut Vec<InputEvent>,
) -> Option<F::Output> {
    let step = step.fuse();
    futures_util::pin_mut!(step);
    loop {
        futures_util::select_biased! {
            out = step => return Some(out),
            event = input_rx.next() => match event {
                Some(event) => carried.push(event),
                None => return None,
            },
        }
    }
}

/// Take everything queued on `input_rx` without waiting, in order, onto
/// `batch`, and answer whether the queue is closed: the page freed the
/// controller, the user's disconnect.
///
/// Draining the queue is also how the disconnect is found. `try_recv`
/// answers an empty *and closed* queue by ending the stream, and `select!`
/// never polls a stream that has ended, so the `next()` that would have
/// said `None` cannot say it after this: a controller freed while input
/// was still queued would otherwise leave the task waiting on a server
/// that has nothing more to say.
fn drain_queue(input_rx: &mut UnboundedReceiver<InputEvent>, batch: &mut Vec<InputEvent>) -> bool {
    loop {
        match input_rx.try_recv() {
            Ok(event) => batch.push(event),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Closed) => return true,
        }
    }
}

/// Send `batch`, input the page queued, in order: each event as the
/// `RdpSession` call of the same name, with consecutive mouse moves
/// collapsed into the latest position, so a burst never sends more than one
/// move PDU. A layout goes into `login` and, until display control can take
/// it, `layout_pending`; a desktop size goes into `login` for the next
/// login and, until display control can take it, `size_pending`, and once
/// sent ([`send_desktop_size`]) records its scale there; a desktop kept goes
/// into `login` and empties `size_pending`; what became of an offer goes to
/// `host`, with where the answer stands for one core holds offered already,
/// `end` being where the loop's watch of a held last chunk stands
/// ([`held_offer`]). A character the server takes none of is said once a login
/// (`characters_refused`). A send that fails is logged and the rest go on: ending the
/// session on a keystroke that could not be sent would throw away a
/// connection the server may still be using.
#[expect(
    clippy::too_many_arguments,
    reason = "the loop's own state, each a borrow of a local of `run`'s that the batch may change"
)]
async fn send_inputs<H: SessionHost>(
    session: &mut RdpSession<H::Transport>,
    batch: Vec<InputEvent>,
    login: &mut SessionLogin,
    layout_pending: &mut bool,
    size_pending: &mut Option<SizeRequest>,
    characters_refused: &mut bool,
    end: End,
    host: &H,
) {
    for event in crate::input::coalesce_mouse_moves(batch) {
        let result = match event {
            InputEvent::KeyDown { flags, scancode } => session.send_key_down(flags, scancode).await,
            InputEvent::KeyUp { flags, scancode } => session.send_key_up(flags, scancode).await,
            InputEvent::KeyTap { flags, scancode } => session.send_key_tap(flags, scancode).await,
            InputEvent::UnicodeTap { code } => session.send_unicode_tap(code).await.map(|sent| {
                if !sent && !*characters_refused {
                    *characters_refused = true;
                    log::warn!(
                        "the server takes no typed characters (no INPUT_FLAG_UNICODE): \
                             the on-screen keyboard's characters are not sent"
                    );
                }
            }),
            InputEvent::Sync { flags } => session.send_sync(flags).await,
            InputEvent::MouseMove { x, y } => session.send_mouse_move(x, y).await,
            InputEvent::MouseButton { button, down, x, y } => {
                session.send_mouse_button(button, down, x, y).await
            }
            InputEvent::MouseWheel { delta } => session.send_mouse_wheel(delta).await,
            InputEvent::MouseHWheel { delta } => session.send_mouse_hwheel(delta).await,
            InputEvent::ForceRefresh => session.request_keyframe().await,
            InputEvent::FrameDecoded { frame_id } => {
                session.frame_decoded(frame_id);
                Ok(())
            }
            InputEvent::PicturePixels { ticket, pixels } => {
                session.picture_pixels(ticket, pixels.as_ref().map(|p| p.0.as_slice()));
                Ok(())
            }
            InputEvent::DesktopSize {
                width,
                height,
                scale: percent,
            } => {
                // The next login asks for it whatever core does with it
                // now: grd's greeter never opens display control, so a
                // request there is held and never sent, and the redirect
                // into the account's session is what carries it.
                let kept = login.resize(width, height, percent);
                if let Err(warning) = &kept {
                    log::warn!("{warning}");
                }
                let asked = SizeRequest {
                    width,
                    height,
                    percent,
                };
                match session.display_control() {
                    // A session of several monitors keeps its layout: core
                    // would send one desktop as a one-monitor layout and
                    // fold the monitors into one, while every redirected
                    // login asked for the layout. The page asks it for no
                    // size (`sizeLocked`); nor is one sent from here (audit
                    // 2026-10-22, TST-011).
                    _ if kept.is_err() => {
                        *size_pending = None;
                        log::warn!(
                            "desktop size request for {width}x{height} not sent: a session of \
                             several monitors keeps its layout"
                        );
                    }
                    // Held only where the next login asks for it too, so
                    // that the two never part.
                    DisplayControl::NotOpened | DisplayControl::CapsPending => {
                        *size_pending = Some(asked);
                        log::debug!(
                            "[wasm] desktop size request for {width}x{height} held until display \
                             control is ready"
                        );
                    }
                    // Display control ready or never to come: core sends it
                    // or says why not, and a request held before this one,
                    // which it replaces, goes nowhere.
                    _ => {
                        *size_pending = None;
                        send_desktop_size(session, login, asked).await;
                    }
                }
                Ok(())
            }
            // The page found the desktop it wants already running, so the
            // server is asked for nothing; but a size asked before it and
            // held, at grd's greeter, never sent, would otherwise be what
            // the redirect into the account's session logs in at.
            InputEvent::KeepDesktopSize {
                width,
                height,
                scale: percent,
            } => {
                match login.resize(width, height, percent) {
                    Ok(()) => log::debug!(
                        "[wasm] desktop size {width}x{height} kept for a redirected login, \
                         nothing sent"
                    ),
                    Err(warning) => log::warn!("{warning}"),
                }
                // The page is back at the running desktop, so a request it
                // made on the way, held for display control, is not sent.
                *size_pending = None;
                Ok(())
            }
            InputEvent::MonitorLayout { monitors } => {
                // Warnings, not errors, like the desktop
                // size's: the session goes on, and the page
                // learns whether a layout landed only by
                // whether a resize comes back.
                match login.relayout(&monitors) {
                    Err(warning) => log::warn!("{warning}"),
                    Ok(()) => match session.display_control() {
                        // Sent at the top of the loop, straight
                        // after this batch.
                        DisplayControl::Ready(_) => *layout_pending = true,
                        DisplayControl::NotOpened | DisplayControl::CapsPending => {
                            *layout_pending = true;
                            log::debug!(
                                "[wasm] monitor layout request for {} held until \
                                     display control is ready",
                                union(login)
                            );
                        }
                        DisplayControl::NoDynamicChannels => log::warn!(
                            "monitor layout request for {} not sent: this \
                                 session has no dynamic channels",
                            union(login)
                        ),
                    },
                }
                Ok(())
            }
            // A refusal is an outcome, never an error, so it cannot end the
            // session; `Err` is the transport's, from the Format List's send.
            InputEvent::ClipboardText { text } => {
                let bytes = text.wire_len();
                let outcome = session.share_clipboard_pieces(text).await;
                outcome.map(|outcome| {
                    host.clipboard(ClipboardReport::Offer {
                        held: held_offer(session, &outcome, end),
                        outcome,
                        bytes,
                        image: false,
                        files: false,
                        clear: false,
                    });
                })
            }
            // Said in its place among the offers, ahead of the one that
            // replaced it.
            InputEvent::ClipboardTextGivenUp => {
                host.clipboard(ClipboardReport::OfferGivenUp);
                Ok(())
            }
            // A clear is an offer of the empty text, reported as an offer is,
            // with no bytes: nothing of the person's crosses.
            InputEvent::ClipboardClear => session.clear_clipboard().await.map(|outcome| {
                host.clipboard(ClipboardReport::Offer {
                    outcome,
                    bytes: 0,
                    image: false,
                    files: false,
                    clear: true,
                    held: None,
                });
            }),
            // Pixels that built no offer are an empty offer, reported in
            // their place, as core reports an empty PNG.
            InputEvent::ClipboardImage { offer: None } => {
                host.clipboard(ClipboardReport::Offer {
                    outcome: ClipboardOffer::Empty,
                    bytes: 0,
                    image: true,
                    files: false,
                    clear: false,
                    held: None,
                });
                Ok(())
            }
            InputEvent::ClipboardImage { offer: Some(offer) } => {
                let bytes = offer.bytes();
                let outcome = session.share_clipboard_image(offer).await;
                outcome.map(|outcome| {
                    host.clipboard(ClipboardReport::Offer {
                        held: held_offer(session, &outcome, end),
                        outcome,
                        bytes,
                        image: true,
                        files: false,
                        clear: false,
                    });
                })
            }
            // A list that built no offer is an empty offer, as an image's
            // bad pixels are.
            InputEvent::ClipboardFiles { offer: None } => {
                host.clipboard(ClipboardReport::Offer {
                    outcome: ClipboardOffer::Empty,
                    bytes: 0,
                    image: false,
                    files: true,
                    clear: false,
                    held: None,
                });
                Ok(())
            }
            InputEvent::ClipboardFiles { offer: Some(offer) } => {
                let bytes = usize::try_from(offer.total_bytes()).unwrap_or(usize::MAX);
                session.share_clipboard_files(offer).await.map(|outcome| {
                    host.clipboard(ClipboardReport::Offer {
                        outcome,
                        bytes,
                        image: false,
                        files: true,
                        clear: false,
                        held: None,
                    });
                })
            }
            // A fetch's outcome is reported as an offer's is; its answer
            // comes through recv_event.
            InputEvent::FetchFile { index, offset, len } => {
                let fetched = match len {
                    Some(len) => session.fetch_file_range(index, offset, len).await,
                    None => session.fetch_file_size(index).await,
                };
                fetched.map(|outcome| {
                    host.clipboard(ClipboardReport::Fetch {
                        outcome,
                        index,
                        offset,
                        len,
                    });
                })
            }
            InputEvent::FileRange {
                stream_id,
                bytes: Some(bytes),
            } => session.file_range(stream_id, bytes).await,
            InputEvent::FileRange {
                stream_id,
                bytes: None,
            } => session.file_range_failed(stream_id).await,
            // A device core refuses (the server has not opened its channel, an
            // id shared twice, descriptors it cannot read) is the page's to
            // say, not a send that failed: the session goes on
            // (docs/design/2026-12-03-camera-microphone-and-usb.md).
            InputEvent::AddCamera {
                camera,
                name,
                media_types,
            } => match session.add_camera(camera, &name, &media_types).await {
                Err(remo_core::RdpError::Protocol(reason)) => {
                    host.device(DeviceReport::CameraRefused { camera, reason });
                    Ok(())
                }
                other => other,
            },
            InputEvent::RemoveCamera { camera } => session.remove_camera(camera).await,
            InputEvent::CameraSample {
                camera,
                stream,
                bytes: Some(bytes),
            } => session.camera_sample(camera, stream, &bytes.0).await,
            InputEvent::CameraSample {
                camera,
                stream,
                bytes: None,
            } => session.camera_sample_failed(camera, stream).await,
            InputEvent::MicrophoneData { bytes } => session.microphone_data(&bytes.0).await,
            InputEvent::UsbAdd { device, info } => match session.usb_add(device, &info.0).await {
                Err(remo_core::RdpError::Protocol(reason)) => {
                    host.device(DeviceReport::UsbRefused { device, reason });
                    Ok(())
                }
                other => other,
            },
            InputEvent::UsbRemove { device } => session.usb_remove(device).await,
            // One printer at a time, the latest shared: one before it goes
            // first, so a share that crossed a login leaves nothing in the
            // way of the page's own at that login's end.
            InputEvent::SharePrinter { printer, name } => {
                let shared = match session.unshare_printer().await {
                    Ok(()) => session.share_printer(printer, &name).await,
                    gone => gone,
                };
                match shared {
                    Err(remo_core::RdpError::Protocol(reason)) => {
                        host.device(DeviceReport::PrinterRefused { reason });
                        Ok(())
                    }
                    other => other,
                }
            }
            InputEvent::UnsharePrinter => session.unshare_printer().await,
            // A page that asks in a session with no program is told nothing:
            // it offers the button in no other.
            InputEvent::StartProgram => match session.start_program().await {
                Err(remo_core::RdpError::Protocol(reason)) => {
                    log::debug!("the program is not started: {reason}");
                    Ok(())
                }
                other => other,
            },
            // One folder at a time too, and an answer names the one it is
            // of (docs/design/2026-12-28-a-folder-of-this-computers.md).
            InputEvent::ShareDrive { drive, name } => {
                let unshared = match session.shared_drive() {
                    Some(before) => session.unshare_drive(before).await,
                    None => Ok(()),
                };
                let shared = match unshared {
                    Ok(()) => session.share_drive(drive, &name).await,
                    failed => failed,
                };
                match shared {
                    Err(remo_core::RdpError::Protocol(reason)) => {
                        host.device(DeviceReport::DriveRefused { drive, reason });
                        Ok(())
                    }
                    other => other,
                }
            }
            InputEvent::UnshareDrive { drive } => session.unshare_drive(drive).await,
            InputEvent::DriveAnswer { drive, ask, answer } => match answer {
                DriveAnswer::Found(entry) => session.drive_found(drive, ask, entry).await,
                DriveAnswer::Listed(entries) => session.drive_listed(drive, ask, entries).await,
                DriveAnswer::Read(bytes) => session.drive_read(drive, ask, &bytes.0).await,
                DriveAnswer::Failed(why) => session.drive_failed(drive, ask, why).await,
            },
            InputEvent::UsbComplete {
                device,
                request,
                completion,
            } => session.usb_complete(device, request, &completion).await,
            // A warning and not the input error line: nothing failed to
            // send, and the session goes on. The redirected login's options
            // keep it only for a session that asked for the clipboard.
            InputEvent::ClipboardDirection { direction } => {
                if !session.set_clipboard_direction(direction) {
                    log::warn!(
                        "clipboard direction not changed: the session has no clipboard channel"
                    );
                }
                login.set_clipboard_direction(direction);
                Ok(())
            }
            // Named at `info` when it takes: which characters reach the
            // local clipboard is the user's choice, and one they may want
            // to see ("Logging").
            InputEvent::ClipboardControls { controls } => {
                if session.set_clipboard_controls(controls) {
                    log::info!("clipboard control characters: {controls}");
                } else {
                    log::warn!(
                        "clipboard control characters not changed: the session has no \
                         clipboard channel"
                    );
                }
                login.set_clipboard_controls(controls);
                Ok(())
            }
            // Named at `info` when it takes, as the mode is: how much may
            // cross is the person's choice.
            InputEvent::ClipboardTextLimit { bytes } => {
                if session.set_clipboard_text_limit(bytes) {
                    log::info!("clipboard text limit: {bytes} bytes");
                } else {
                    log::warn!(
                        "clipboard text limit not changed: the session has no clipboard channel"
                    );
                }
                login.set_clipboard_text_limit(bytes);
                Ok(())
            }
        };
        // The input is dropped and the session goes on, which is a `warn`;
        // `error` is for what ends a session ("Logging conventions").
        if let Err(e) = result {
            log::warn!("input not sent: {e}");
        }
    }
}

/// Whether a clipboard message is leaving as the page hears it, between its
/// `leaving` and its `left`: slices of it wait, or its last chunk is held
/// and the watch, at `end`, has not yet sent it or found it late (the
/// workaround for gnome-remote-desktop's four seconds,
/// docs/design/2026-11-24-a-text-that-arrives-late.md). The one rule the
/// loop says `leaving` and `left` by and an offer held already reports.
fn clipboard_leaving<T: Transport>(session: &RdpSession<T>, end: End) -> bool {
    session.clipboard_slices_waiting() > 0
        || (session.clipboard_end_held().is_some() && end.keeps_the_keys())
}

/// Where the answer to the offer core holds stands, for an offer core found
/// to be that very one (`ClipboardOffer::StillOffered`), and `None` for any
/// other outcome (docs/design/2026-12-11-an-offer-sent-once.md). Nothing
/// was sent, so the page lets a paste's keys go by this alone: at once when
/// nothing leaves, the server has answered the offer's list and has asked
/// for its data; at `left` while something leaves; with the list answered
/// and nothing asked, as after an offer sent's answer, for
/// gnome-remote-desktop asks within milliseconds of its answer, and keys
/// that went in between went ahead of the text; and as after an offer sent
/// while the list waits for its answer.
fn held_offer<T: Transport>(
    session: &RdpSession<T>,
    outcome: &ClipboardOffer,
    end: End,
) -> Option<HeldOffer> {
    matches!(outcome, ClipboardOffer::StillOffered).then(|| HeldOffer {
        leaving: clipboard_leaving(session, end),
        answered: !session.clipboard_offer_awaits_answer(),
        asked: session.clipboard_offer_asked(),
    })
}

/// A one-desktop size the page asked for (`InputEvent::DesktopSize`), as it
/// asked: the percent rather than the scale, which is worked out from it
/// when the request is sent, from the scale the desktop was last asked for.
#[derive(Clone, Copy)]
struct SizeRequest {
    width: u16,
    height: u16,
    percent: u32,
}

/// Ask core for `asked` over display control (MS-RDPEDISP 2.2.2.2), at
/// core's `PixelRatio::scale_to_ask` of the scale the desktop was last asked
/// for, which `login` keeps: an ordinary display asks for no scale unless
/// the desktop had one over 100%, and 0 still says nothing (D3 and R13,
/// docs/design/2026-10-02-page-geometry-onto-core.md). The scale is
/// recorded in `login` only once sent, so a request held, or refused, has
/// asked the server for nothing.
///
/// A refusal from core, a size MS-RDPEDISP or the server's caps forbid, a
/// session with no dynamic channels or a socket that failed under it, is a
/// warning naming the request, not an error: the session goes on, and the
/// page learns whether a request landed only by whether a resize comes back.
async fn send_desktop_size<T: Transport>(
    session: &mut RdpSession<T>,
    login: &mut SessionLogin,
    asked: SizeRequest,
) {
    let SizeRequest {
        width,
        height,
        percent,
    } = asked;
    let scale = login.resize_scale(percent);
    match session.request_desktop_size(width, height, scale).await {
        Ok(()) => login.resize_sent(scale),
        Err(e) => log::warn!("desktop size request for {width}x{height} not sent: {e}"),
    }
}

/// Send `login`'s layout over display control (MS-RDPEDISP 2.2.2.2). A
/// refusal from core, a layout over the server's caps or a socket that failed
/// under it, is a warning naming the request, and the session goes on: the
/// layout is still what every redirected login asks for.
async fn send_layout<T: Transport>(session: &mut RdpSession<T>, login: &SessionLogin) {
    let Some(monitors) = login.requested.as_deref() else {
        return;
    };
    if let Err(e) = session.request_monitor_layout(monitors).await {
        log::warn!("monitor layout request for {} not sent: {e}", union(login));
    }
}

/// How a line names `login`'s layout: its union, `WxH`, which is the desktop
/// its options ask for.
fn union(login: &SessionLogin) -> String {
    let options = login.options();
    format!("{}x{}", options.width, options.height)
}

/// The line a rejoin opens with, at `info`: the target and the user the
/// person typed, as a session's opening line names them, and not the token
/// that routes it.
fn rejoin_line(target: &str, user: &str) -> String {
    format!("rejoining the session at {target} as {user}")
}

/// The line a redirected login opens with, at `info`: its target alone,
/// since after grd's handover the redirect's user is a name grd generated
/// for that one login, half of a one-time credential (MS-RDPBCGR 2.2.13.1).
fn redirect_line(target: &str) -> String {
    format!("following server redirection to {target}")
}

#[cfg(test)]
mod tests {
    use super::{redirect_line, rejoin_line, since_the_time_origin};
    use std::time::Duration;

    /// The browser's clock is `performance.now()`, milliseconds since the
    /// page's time origin as a float, and no reading may panic the session.
    #[test]
    fn performance_now_reads_as_the_time_since_the_origin_and_nonsense_as_zero() {
        assert_eq!(since_the_time_origin(1_500.0), Duration::from_millis(1_500));
        // A page open for a week.
        assert_eq!(
            since_the_time_origin(604_800_000.0),
            Duration::from_secs(604_800)
        );
        for nonsense in [
            0.0,
            -1.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
        ] {
            assert_eq!(
                since_the_time_origin(nonsense),
                Duration::ZERO,
                "{nonsense}"
            );
        }
    }

    /// A redirected login's line names its target alone, never the user the
    /// redirect carries: after grd's handover that is a name grd generated
    /// for that one login, half of a one-time credential (MS-RDPBCGR
    /// 2.2.13.1; CLAUDE.md, Logging conventions).
    #[test]
    fn a_rejoin_is_logged_with_the_persons_user_and_without_its_token() {
        assert_eq!(
            rejoin_line("testhost:3389", "user"),
            "rejoining the session at testhost:3389 as user"
        );
    }

    #[test]
    fn a_redirected_login_is_logged_without_its_user() {
        assert_eq!(
            redirect_line("0.0.0.0:3389"),
            "following server redirection to 0.0.0.0:3389"
        );
    }
}
