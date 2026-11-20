//! The plain-Rust half of `WsTransport`: what the socket's first event means,
//! the one send and when a socket may be sent to, the inbound byte queue the
//! `onmessage` handler feeds, and what a read past the end of the stream
//! reports. Nothing here touches JS, so it is tested natively. The proxy's
//! policy frame, its first message, never enters the queue: `WsTransport`
//! keeps it aside for `start_tls`. From TLS on, the queue also carries the
//! browser's openings of the server's records (`ahead.rs`): its sender cuts
//! each message as it is queued, and its receiver hands the tunnel's read
//! each chunk with what the browser opened of it.

use crate::ahead::{Ahead, NoBrowser, Opener};
use futures_channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures_channel::oneshot;
use futures_util::StreamExt;
use remo_core::RdpError;
use remo_tls::web::{Opened, Position, ReadKey};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// The first thing a new WebSocket does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WsOpenEvent {
    /// `onopen`: the upgrade succeeded and the socket can carry frames.
    Open,
    /// `onclose` before any open. The proxy answered the HTTP request and
    /// then hung up, which is how a refused upgrade reaches the page: the
    /// browser does not hand the status code to script.
    Close,
    /// `onerror` before any open: nothing to connect to, TLS the browser
    /// would not accept, or a mixed-content block. The event carries no
    /// detail by design, so the reason never gets past here.
    Error,
}

/// What `WsTransport::connect` resolves with for the first event its socket
/// fires. Close and error must resolve it too: a socket that never opens (the
/// proxy is down, the tunnel dropped during a redirect) would otherwise leave
/// `connect` parked forever, with no error for the page and an input channel
/// nobody reads.
pub fn open_outcome(first: WsOpenEvent) -> Result<(), String> {
    match first {
        WsOpenEvent::Open => Ok(()),
        WsOpenEvent::Close => Err(CLOSED_BEFORE_OPEN.into()),
        WsOpenEvent::Error => Err(ERROR_BEFORE_OPEN.into()),
    }
}

/// The texts a socket that never opened fails with ([`open_outcome`]), which
/// the page and [`EndStatus`](crate::events::EndStatus) read as a connection
/// lost on the way: a reconnect made before the proxy or the network is back.
pub const CLOSED_BEFORE_OPEN: &str = "websocket closed before open";
/// See [`CLOSED_BEFORE_OPEN`].
pub const ERROR_BEFORE_OPEN: &str = "websocket error before open";

/// A socket whose event handler slots can be cleared. `web_sys::WebSocket`
/// is the real one; the tests use a recording stand-in.
pub trait DetachHandlers {
    /// Clear every handler slot on the socket. Must be safe to call more
    /// than once and on a socket that is already closed, since `Attached`
    /// calls it from `Drop` without knowing either.
    fn detach_handlers(&self);
}

/// A socket together with the handlers set on it. Owning both in one value
/// is what makes the detach unconditional: whichever way the owner goes
/// away, an early `?` in `connect` included, `Drop` clears the slots on the
/// socket before the handlers are freed. A handler freed while still
/// attached is the "closure invoked recursively or after being dropped"
/// throw when the browser's queued `close` event lands (WASM-02).
pub struct Attached<S: DetachHandlers, H> {
    socket: S,
    // Held only to be freed here. Declared after `socket` on purpose: fields
    // drop in declaration order, and `Drop::drop` runs before either, so the
    // detach always comes first.
    _handlers: H,
}

impl<S: DetachHandlers, H> Attached<S, H> {
    /// Take ownership of a socket and the handlers already set on it.
    /// Call this as soon as the handlers are set and before anything that
    /// can fail: the pairing is what guarantees the detach, so a `?`
    /// between setting a handler and getting here is the leak this type
    /// exists to prevent (WASM-02).
    pub fn new(socket: S, handlers: H) -> Self {
        Attached {
            socket,
            _handlers: handlers,
        }
    }

    /// The socket, to send on or close. Borrowed and never handed out by
    /// value: a socket that outlived this wrapper would keep its handlers
    /// attached after they were freed.
    pub fn socket(&self) -> &S {
        &self.socket
    }
}

impl<S: DetachHandlers, H> Drop for Attached<S, H> {
    fn drop(&mut self) {
        self.socket.detach_handlers();
    }
}

/// A socket that can be told to close. `web_sys::WebSocket` is the real one;
/// the tests use a recording stand-in, as they do for [`DetachHandlers`].
pub trait CloseSocket {
    /// Start closing the socket. Must be safe on a socket in any state: the
    /// WebSockets standard makes `close()` on a CONNECTING socket fail the
    /// connection, and on a CLOSING or CLOSED one do nothing.
    fn close_socket(&self);
}

/// An [`Attached`] socket whose open is still awaited. Dropped while it still
/// holds the socket, it closes it before the handlers come off: the only way
/// that happens is the wait being abandoned (`with_timeout` dropping a
/// connect to a stalled proxy, WASM-14), and a socket left CONNECTING would
/// finish its upgrade later with nobody holding it, taking a proxy session
/// slot and a dial to the target until the proxy's idle timeout (BR-2). The
/// browser closes an unreferenced socket only when it collects it
/// (WebSockets standard, "Garbage collection"), which is no deadline.
struct PendingOpen<S: DetachHandlers + CloseSocket, H>(Option<Attached<S, H>>);

impl<S: DetachHandlers + CloseSocket, H> Drop for PendingOpen<S, H> {
    fn drop(&mut self) {
        if let Some(attached) = self.0.take() {
            // `close` only queues the close event; `attached` detaches the
            // handlers as it drops right after, as `WsTransport`'s does.
            attached.socket().close_socket();
        }
    }
}

/// Wait for the socket's first event (see [`open_outcome`]) and hand the
/// attached socket back only when it opened. On close, error, or a sender
/// dropped without answering, `attached` is consumed here, so the handlers
/// come off the socket before the caller sees the error. A wait dropped
/// before it is answered, polled or not, closes the socket as well
/// (`PendingOpen`), which is why this is not an `async fn`: the guard has
/// to exist before the first poll.
///
/// # Errors
///
/// [`open_outcome`]'s text for a close or an error before the open, and
/// `Canceled`'s text when the sender was dropped without firing, which is
/// the handlers going away under an open that never resolved. Every one of
/// them is shown to the user as the reason the connection failed.
pub fn wait_open<S: DetachHandlers + CloseSocket, H>(
    attached: Attached<S, H>,
    open_rx: oneshot::Receiver<Result<(), String>>,
) -> impl std::future::Future<Output = Result<Attached<S, H>, String>> {
    let mut pending = PendingOpen(Some(attached));
    async move {
        let answer = open_rx.await;
        // Answered, whatever the answer: nothing is left to abandon.
        let attached = pending.0.take();
        match (answer, attached) {
            (Ok(Ok(())), Some(attached)) => Ok(attached),
            (Ok(Ok(())), None) => Err("websocket open answered twice".into()),
            (Ok(Err(reason)), _) => Err(reason),
            (Err(canceled), _) => Err(canceled.to_string()),
        }
    }
}

/// Every socket held while its handlers are on it, opening or open: what
/// the panic hook closes (`panic_hook`; R1-56 in
/// docs/audit/2026-11-06-release-review/). On wasm32 a panic aborts and no
/// destructor runs after it, so neither [`Attached`] nor `PendingOpen` nor
/// `WsTransport`'s `Drop` closes its socket: the proxy keeps the session's
/// slot until its idle timeout, and every message still arriving calls into
/// a wasm that can only trap again.
pub struct Held<S> {
    /// The number the last socket held got.
    last: u64,
    sockets: Vec<(u64, S)>,
}

impl<S> Default for Held<S> {
    fn default() -> Self {
        Held {
            last: 0,
            sockets: Vec::new(),
        }
    }
}

impl<S: DetachHandlers + CloseSocket> Held<S> {
    /// Hold `socket`, whose handlers are on it. The answer is its number,
    /// which [`release`](Self::release) takes.
    pub fn hold(&mut self, socket: S) -> u64 {
        self.last = self.last.wrapping_add(1);
        self.sockets.push((self.last, socket));
        self.last
    }

    /// The handlers came off the socket numbered `number`: it is closed or
    /// closing, and nothing is left for the hook to do. A number held by no
    /// socket changes nothing.
    pub fn release(&mut self, number: u64) {
        self.sockets.retain(|(held, _)| *held != number);
    }

    /// Take every socket's handlers off and then close it, and hold none:
    /// the handlers first, so the close event the socket queues calls
    /// nothing of the wasm. The answer is how many there were.
    pub fn abandon_all(&mut self) -> usize {
        let sockets = std::mem::take(&mut self.sockets);
        for (_, socket) in &sockets {
            socket.detach_handlers();
            socket.close_socket();
        }
        sockets.len()
    }
}

/// A socket that bytes can be handed to, one message a call.
/// `web_sys::WebSocket` is the real one (`transport.rs`); the tests use a
/// recording stand-in, as they do for [`DetachHandlers`].
pub trait Outbound {
    /// Whether the socket is OPEN, the WebSockets standard's `readyState`
    /// in which bytes handed to it can leave.
    fn is_open(&self) -> bool;

    /// Hand `bytes` to the socket as one message. Call it only through
    /// [`send_raw`], which checks the socket is open and counts what it
    /// sends: called directly it does neither, so the bytes reach a closing
    /// socket that discards them, or leave uncounted.
    /// `tests/wasm_one_verifier.rs` fails the build if anything else in
    /// `src/` calls it.
    ///
    /// # Errors
    ///
    /// What the socket threw, as `RdpError::Io`.
    fn send_message(&self, bytes: &[u8]) -> Result<(), RdpError>;
}

/// The one place bytes leave this crate for the wire, and the one place
/// they are counted as sent: the X.224 exchange in clear, and from
/// `start_tls` on the tunnel's records. It takes the socket and the meter
/// rather than the transport, so that the sink `tls_io`'s loops send
/// through can be made of it while they hold the queue and the tunnel.
///
/// A socket that is not open is handed nothing, nothing is counted, and
/// that is `Ok`, whatever its state. The WebSockets standard's `send()`
/// throws while the socket is CONNECTING, and once it is CLOSING or CLOSED
/// discards the bytes and grows `bufferedAmount` by them, which Chrome
/// reports as a console error. The second is the common case at a session's
/// end, where the server has closed and `Drop` sends its best-effort
/// close_notify, and counted, those bytes are ones the debug overlay says
/// left that never did (BT-W1). It is no error: a session that is ending
/// learns so from its next read. CONNECTING is never met here, since
/// `WsTransport::connect` hands back a socket only once it is open; were it
/// met, the bytes would be lost without a word, where `send()` would have
/// thrown.
///
/// # Errors
///
/// What an open socket threw, as `RdpError::Io`, which the standard has it
/// throw for nothing; the bytes never left, so nothing is counted either.
pub fn send_raw<S: Outbound>(socket: &S, traffic: &Traffic, bytes: &[u8]) -> Result<(), RdpError> {
    if !socket.is_open() {
        return Ok(());
    }
    socket.send_message(bytes)?;
    traffic.sent(bytes.len());
    Ok(())
}

/// The most bytes of a note's text the proxy logs, and so the most the
/// page sends: `NOTE_MAX_BYTES` of docs/design/2026-10-21-end-reports.md.
pub const NOTE_MAX_BYTES: usize = 300;

/// What a note's websocket Text message starts with, by which the proxy
/// tells it from any other Text message.
pub const NOTE_PREFIX: &str = "NOTE: ";

/// What one of the page's debug lines starts with, which a proxy started
/// with `--log-browser-debug` writes to its log
/// (docs/design/2026-10-28-debug-lines-to-the-proxy.md).
pub const DEBUG_PREFIX: &str = "DEBUG: ";

/// What the page's ping to the proxy starts with, `PING: <n>`: the page's
/// own round trip, to the proxy and back
/// (docs/design/2026-11-17-a-round-trip-of-our-own.md).
pub const PING_PREFIX: &str = "PING: ";
/// What the proxy's answer to a ping starts with, `PONG: <n>`.
pub const PONG_PREFIX: &str = "PONG: ";

/// Which of the page's words to the proxy a Text message is, which its
/// prefix says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// How the page's last connection ended
    /// (docs/design/2026-10-21-end-reports.md), [`NOTE_PREFIX`].
    End,
    /// One of the page's layout lines, [`DEBUG_PREFIX`].
    Debug,
    /// A ping for the proxy to answer, its text the ping's number,
    /// [`PING_PREFIX`].
    Ping,
}

impl NoteKind {
    const fn prefix(self) -> &'static str {
        match self {
            Self::End => NOTE_PREFIX,
            Self::Debug => DEBUG_PREFIX,
            Self::Ping => PING_PREFIX,
        }
    }
}

/// `text` cut to at most [`NOTE_MAX_BYTES`] bytes at a UTF-8 character
/// boundary, so a character is never split.
#[must_use]
pub fn note_text(text: &str) -> &str {
    &text[..text.floor_char_boundary(NOTE_MAX_BYTES)]
}

/// The Text message a note of `kind` goes as: its prefix and
/// [`note_text`].
#[must_use]
pub fn note_message(kind: NoteKind, text: &str) -> String {
    format!("{}{}", kind.prefix(), note_text(text))
}

/// A socket a websocket Text message can be handed to, for the page's notes
/// to the proxy (docs/design/2026-10-21-end-reports.md). Text only: a note
/// is never RDP, so there is no way here to send bytes, and nothing it
/// sends is counted as traffic. `WebSocket` is the real one
/// (`transport.rs`), whose `send_text` is the browser's `send_with_str`.
pub trait NoteOutbound: Outbound {
    /// Hand `text` to the socket as one Text message. Call it only through
    /// [`send_note`], which checks the socket is open and shapes the note;
    /// `tests/wasm_one_verifier.rs` fails the build if anything else in
    /// `src/` calls it.
    ///
    /// # Errors
    ///
    /// What the socket threw, as `RdpError::Io`.
    fn send_text(&self, text: &str) -> Result<(), RdpError>;
}

/// The one place a note leaves this crate, of either kind: `text` as
/// [`note_message`] makes it, to a socket that is open, and nothing to one that is not, as
/// [`send_raw`] hands nothing to one. Not counted in the [`Traffic`] meter,
/// which counts the session's stream: a note is the page's word to the
/// proxy, which reads it and relays nothing of it.
///
/// # Errors
///
/// What an open socket threw.
pub fn send_note<S: NoteOutbound + ?Sized>(
    socket: &S,
    kind: NoteKind,
    text: &str,
) -> Result<(), RdpError> {
    if !socket.is_open() {
        return Ok(());
    }
    socket.send_text(&note_message(kind, text))
}

/// The end of a transport's socket, in the order `WsTransport`'s `Drop`
/// needs: `owed`, the close_notify or fatal alert the tunnel hands back
/// (`None` with no tunnel, empty once said), best effort through
/// [`send_raw`], then the close. The caller's [`Attached`] drops after
/// this and detaches the handlers, which is safe because `close` only
/// queues the close event (WASM-02). Nothing to report: a session that is
/// ending has nobody to tell.
pub fn end_socket<S: Outbound + CloseSocket>(socket: &S, traffic: &Traffic, owed: Option<Vec<u8>>) {
    if let Some(alert) = owed.filter(|alert| !alert.is_empty()) {
        let _ = send_raw(socket, traffic, &alert);
    }
    socket.close_socket();
}

/// A WebSocket close as the browser's `CloseEvent` reports it: the status
/// code and reason of the peer's Close frame (RFC 6455 section 7.4), or a
/// code the browser made up when there was none (1005, 1006).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WsClose {
    /// The peer's status code, or one of the browser's own: 1005 for a
    /// Close frame that carried no code, 1006 for a socket that died
    /// without one. Neither of those two is ever sent on the wire, so
    /// seeing them means the proxy said nothing about why.
    pub code: u16,
    /// The Close frame's reason, empty when it carried none and always
    /// empty for 1005 and 1006. The proxy's reasons are a fixed set that
    /// names its own side of the failure and never the target's, so this
    /// is safe to show the user.
    pub reason: String,
}

/// The names RFC 6455 section 7.4.1 gives the pre-defined status codes, so
/// a bare code still says something to the user.
fn close_code_name(code: u16) -> Option<&'static str> {
    Some(match code {
        1000 => "normal closure",
        1001 => "going away",
        1002 => "protocol error",
        1003 => "unsupported data",
        1005 => "no status received",
        1006 => "abnormal closure",
        1007 => "invalid frame payload data",
        1008 => "policy violation",
        1009 => "message too big",
        1010 => "mandatory extension",
        1011 => "internal error",
        1015 => "TLS handshake",
        _ => return None,
    })
}

/// The reason out of an `ERROR: <reason>` text frame.
///
/// This is how a proxy from before PRX-18 said why it was hanging up: a
/// text frame, then a dropped socket, which the browser reports as 1006
/// with no reason. The current proxy sends a Close frame with a code and a
/// reason instead and never sends this, so what it is for is a page served
/// by an older one -- the page and the proxy are built together, but a
/// browser holds the page it loaded until it is reloaded.
///
/// `None` for any other text, and for a blank reason, which says no more
/// than the close itself. The reason is held to the rule every proxy text
/// is (`proxy_line`: 200 characters, control characters escaped), since it
/// becomes the end's text on the console and the page's status line
/// (audit 2026-10-22; it was taken as it came).
pub fn proxy_error_text(text: &str) -> Option<String> {
    text.strip_prefix("ERROR:")
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(proxy_line)
}

/// The most characters of a proxy text that reach a log line. The proxy
/// sends its step lines at 200 bytes at most; this holds a proxy that does
/// not to the same, since the text comes from the network and the card's
/// Details shows it.
pub const MAX_STEP_CHARS: usize = 200;

/// What the socket's `onmessage` does with a Text message.
#[derive(Debug, PartialEq, Eq)]
pub enum TextRoute {
    /// One of the proxy's step lines, `STEP: <text>`, sent before its
    /// policy frame (`docs/design/2026-10-19-connect-details.md`): the text
    /// after the prefix, trimmed, cut to [`MAX_STEP_CHARS`] and its control
    /// characters but TAB escaped. Logged at `info` under
    /// `logger::PROXY_TARGET` as it arrives, and never queued, so it is
    /// never read as an `ERROR:` reason.
    Step(String),
    /// The proxy's answer to the page's ping, `PONG: <n>`, as its number:
    /// timed as it arrives and never queued (`Link::pong`).
    Pong(u32),
    /// A step line with no text, or an answer with no number a ping could
    /// have carried, which says nothing and goes nowhere.
    Blank,
    /// Any other text, queued as it always was ([`WsMessage::Text`]).
    Queue(String),
}

/// Where a Text message from the proxy goes ([`TextRoute`]).
pub fn route_text(text: String) -> TextRoute {
    if let Some(number) = text.strip_prefix(PONG_PREFIX) {
        // A ping's number is a `u32` in decimal digits and nothing else.
        let digits = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        return match number.parse() {
            Ok(number) if digits => TextRoute::Pong(number),
            _ => TextRoute::Blank,
        };
    }
    let Some(step) = text.strip_prefix("STEP:") else {
        return TextRoute::Queue(text);
    };
    let step = step.trim();
    if step.is_empty() {
        TextRoute::Blank
    } else {
        TextRoute::Step(proxy_line(step))
    }
}

/// A proxy's text as a log line shows it: its first [`MAX_STEP_CHARS`]
/// characters, cut before escaping so an escape is never cut in half, with
/// every control character but TAB escaped as `char::escape_default` spells
/// it, so the network cannot drive whatever shows the line (PX-51).
fn proxy_line(text: &str) -> String {
    let capped: String = text.chars().take(MAX_STEP_CHARS).collect();
    crate::logger::escape_controls(&capped, &['\t'])
}

/// `websocket closed with code N (name): reason`, the name per RFC 6455
/// section 7.4.1 when the code has one, the reason when there is one.
pub fn describe_close(close: &WsClose) -> String {
    let name = close_code_name(close.code)
        .map(|name| format!(" ({name})"))
        .unwrap_or_default();
    let reason = if close.reason.is_empty() {
        String::new()
    } else {
        format!(": {}", close.reason)
    };
    format!("websocket closed with code {}{name}{reason}", close.code)
}

/// The error a read past the end of the stream reports. The proxy says why
/// it hung up in one of two ways: as the code and reason of a Close frame,
/// which is what it does since PRX-18, or, from a version before that, as
/// a text frame `ERROR: <reason>` followed by a dropped socket, which the
/// browser reports as 1006 with no reason. A reason on the Close frame is
/// the newer word and wins; without one the last proxy error text stands
/// in, on any code, because the browser's own 1006 "abnormal closure"
/// would read as a network fault. `RdpError::Closed` is kept for the closes that say
/// nothing: a normal closure (1000) or none at all (1005) without a reason,
/// and a sender dropped without any close event, which is the transport
/// itself going away (WASM-09).
pub fn close_error(close: Option<&WsClose>, error_text: Option<&str>) -> RdpError {
    if let Some(close) = close.filter(|close| !close.reason.is_empty()) {
        return RdpError::Io(describe_close(close));
    }
    if let Some(text) = error_text {
        return RdpError::Io(format!("proxy error: {text}"));
    }
    match close {
        Some(close) if !matches!(close.code, 1000 | 1005) => RdpError::Io(describe_close(close)),
        _ => RdpError::Closed,
    }
}

/// What the socket's handlers queue for the protocol task: a binary message,
/// a text one, the page's own refusal of the stream, or the close event.
/// The end of the stream is queued rather than kept aside so it is seen
/// only after every byte that came before it, in dispatch order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WsMessage {
    /// A binary frame: an arbitrary slice of the byte stream, the X.224
    /// exchange and then the browser's TLS records, cut where the proxy's
    /// read happened to end and not at a PDU or a record boundary.
    Data(Vec<u8>),
    /// A text frame that is not a step line ([`route_text`]), which only a
    /// proxy from before PRX-18 sends: it has closed with a code and a
    /// reason since. It is still read so that a page served by an older
    /// proxy gets its `ERROR:` reason rather than a bare 1006 (see
    /// [`proxy_error_text`]), and it is read as the proxy's words. The
    /// page's own refusal is [`WsMessage::Refused`], never this.
    Text(String),
    /// The page's own refusal of the stream: the proxy's first message was
    /// no policy frame. Every read past what came before it reports the
    /// reason as it is, since the diagnosis is the page's and not something
    /// the proxy said (BT-W6). Queued last, by [`InboundTx::refuse`].
    Refused(String),
    /// The socket closed. Queued like the rest rather than kept aside, so
    /// the task sees it after every byte that arrived before it.
    Close(WsClose),
}

/// How deep the inbound queue may get before it is worth a line in the
/// console. The queue is unbounded on purpose (a websocket message is an
/// arbitrary slice of the byte stream, so dropping one desyncs the session
/// for good), and only the RDPGFX ack window bounds the server; fast-path
/// bitmaps and rdpsnd are not covered by it. So the page cannot push back,
/// it can only report that it has fallen behind. Four megabytes is well
/// past any single frame and only a page that is not draining per event
/// loop turn (software decode, a big surface, a background tab) reaches it.
const QUEUE_WARN_BYTES: usize = 4 * 1024 * 1024;

/// Whether a queue holding `bytes` counts as too deep, given whether it
/// already did. It is flagged when it grows past [`QUEUE_WARN_BYTES`] and
/// stays flagged until it has drained to half of that, so a queue hovering
/// at the threshold reports once per episode and not once per message.
fn queue_flagged(bytes: usize, flagged: bool) -> bool {
    let limit = if flagged {
        QUEUE_WARN_BYTES / 2
    } else {
        QUEUE_WARN_BYTES
    };
    bytes > limit
}

/// What a session has carried, and what of it is still waiting.
///
/// Two different measures, on one value because one session has one of
/// each and the page reads both through the same `RdpController`:
///
/// - **queued**: the bytes the socket's handlers have handed over that the
///   protocol task has not read yet, the chunks still in the channel plus
///   the ones already in [`Inbound`]'s buffer. The queue is unbounded, so
///   this is the page's only measure of falling behind the proxy (WASM-06),
///   and it belongs to the socket: [`inbound_channel`] starts it over,
///   because what a dead socket left unread is nobody's.
/// - **totals**: every stream byte this session has received and sent, for
///   the life of the controller. These do *not* start over, because a
///   server redirection is a second socket inside one session and the
///   page's debug panel counts the session.
///
/// Both halves of the queue live on the same thread (the wasm main thread,
/// where `onmessage` and the task take turns), so `Cell`s behind an `Rc`
/// are all this needs, and every holder of a clone reads the same numbers.
#[derive(Clone, Default)]
pub struct Traffic(Rc<TrafficState>);

#[derive(Default)]
struct TrafficState {
    bytes: Cell<usize>,
    flagged: Cell<bool>,
    // u64 rather than usize: wasm32's usize is 32 bits, and 4 GiB of a
    // desktop stream is under an hour of video.
    total_in: Cell<u64>,
    total_out: Cell<u64>,
}

impl Traffic {
    /// Everything the socket has handed over and the protocol task has not
    /// read yet.
    pub fn queued_bytes(&self) -> usize {
        self.0.bytes.get()
    }

    /// Every stream byte this session has received, across redirects.
    pub fn bytes_in(&self) -> u64 {
        self.0.total_in.get()
    }

    /// Every byte this session has handed to a socket, across redirects.
    pub fn bytes_out(&self) -> u64 {
        self.0.total_out.get()
    }

    /// Account for bytes written to the socket. Called by `WsTransport`,
    /// which is the one place anything leaves this crate for the wire.
    pub(crate) fn sent(&self, n: usize) {
        let total = self.0.total_out.get().saturating_add(n as u64);
        self.0.total_out.set(total);
    }

    /// Forget the queue this gauge was measuring: its bytes are gone with
    /// its socket and nothing will read them. The session totals are not
    /// touched -- they are what the session carried, not what it holds.
    fn reset(&self) {
        self.0.bytes.set(0);
        self.0.flagged.set(false);
    }

    /// Account for a chunk handed to the channel, reporting a queue that
    /// has just grown too deep.
    fn pushed(&self, n: usize) {
        let bytes = self.0.bytes.get().saturating_add(n);
        self.0.bytes.set(bytes);
        self.0
            .total_in
            .set(self.0.total_in.get().saturating_add(n as u64));
        let was = self.0.flagged.get();
        let flagged = queue_flagged(bytes, was);
        if flagged && !was {
            log::warn!("inbound queue holds {bytes} bytes, the page is reading slower than the proxy delivers");
        }
        self.0.flagged.set(flagged);
    }

    /// Account for bytes the protocol task has read out of the queue.
    fn read(&self, n: usize) {
        let bytes = self.0.bytes.get().saturating_sub(n);
        self.0.bytes.set(bytes);
        self.0
            .flagged
            .set(queue_flagged(bytes, self.0.flagged.get()));
    }
}

/// The sender half of the inbound queue, held by the socket's `onmessage`
/// and `onclose` handlers. Every message goes through here so the queued
/// bytes are counted in exactly one place.
pub struct InboundTx {
    tx: UnboundedSender<WsMessage>,
    traffic: Traffic,
    /// The browser's openings of the server's records, shared with the
    /// receiver: each message is cut here as it is queued.
    ahead: Rc<RefCell<Ahead>>,
}

impl InboundTx {
    /// Queue one message for the protocol task. A binary one is cut into
    /// the records it completes first, once TLS has started, so the
    /// browser opens each as it arrives rather than when the read gets to
    /// it.
    pub fn send(&self, msg: WsMessage) {
        let bytes = match &msg {
            WsMessage::Data(chunk) => {
                self.ahead.borrow_mut().arrived(chunk);
                chunk.len()
            }
            // None carries stream bytes: the text is the proxy's error, and
            // the refusal and the close are the end of the queue.
            WsMessage::Text(_) | WsMessage::Refused(_) | WsMessage::Close(_) => 0,
        };
        // Fails only once the receiver is gone (the session ended); then
        // the message never entered the queue, so it is not counted.
        if self.tx.unbounded_send(msg).is_ok() {
            self.traffic.pushed(bytes);
        }
    }

    /// End the stream with the page's own refusal, `why`: queued last, and
    /// the sender gone with it, so every read past what came before reports
    /// it. This is what `onmessage` does with a first message that is no
    /// policy frame (`policy::Route::Refuse`).
    pub fn refuse(self, why: String) {
        self.send(WsMessage::Refused(why));
    }
}

/// The two halves of the inbound queue, counting into `traffic`, which starts
/// over here: a caller that keeps one gauge across sockets (the page does,
/// through its `RdpController`) is not owed what the socket before this one
/// left unread.
pub fn inbound_channel(traffic: &Traffic) -> (InboundTx, Inbound) {
    inbound_channel_opening(traffic, Box::new(NoBrowser))
}

/// [`inbound_channel`], with `opener` opening the server's records once TLS
/// has started ([`Inbound::start_opening`]): the page's Web Cryptography API
/// (`WsTransport::connect`), or a test's stand-in.
pub fn inbound_channel_opening(traffic: &Traffic, opener: Box<dyn Opener>) -> (InboundTx, Inbound) {
    let (tx, rx) = mpsc::unbounded();
    traffic.reset();
    let ahead = Rc::new(RefCell::new(Ahead::new(opener)));
    let sender = InboundTx {
        tx,
        traffic: traffic.clone(),
        ahead: Rc::clone(&ahead),
    };
    (sender, Inbound::new(rx, traffic.clone(), ahead))
}

/// What the tunnel's read feeds the client next: a chunk of the server's
/// stream, and the browser's openings of the records it completes, to be
/// offered first. No `Debug`: the openings hold the session's plaintext.
pub struct Chunk {
    /// The bytes, as the socket's messages carried them.
    pub bytes: Vec<u8>,
    /// What the browser opened of the records they complete.
    pub opened: Vec<Opened>,
}

/// The inbound byte stream: WebSocket messages are arbitrary slices of the
/// byte stream, so they are queued as chunks and read back by exact byte
/// counts before TLS starts and by whatever has arrived after it, when the
/// tunnel reads the exact counts. Once the close event or the page's own
/// refusal is queued, or the sender is dropped, every read that runs out of
/// bytes fails: with the refusal's reason as it is, or else with
/// [`close_error`].
pub struct Inbound {
    rx: UnboundedReceiver<WsMessage>,
    /// The messages pulled from the channel and not fully read, oldest
    /// first. Whole buffers, not bytes: a message is queued as it arrived
    /// and read out of in place, so a byte is copied twice on this path,
    /// out of the JS `ArrayBuffer` and into the buffer one read returns,
    /// instead of once per byte into a `VecDeque<u8>` and once out of it
    /// again (WASM-05).
    chunks: VecDeque<Vec<u8>>,
    /// How much of `chunks.front()` has already been read out. The front
    /// chunk is dropped as soon as this reaches its length; a zero-length
    /// message is queued as an empty chunk, which a read drops on reaching
    /// it, so `buffered`, not the queue's length, says what is left.
    head: usize,
    /// The bytes in `chunks` past `head`, kept as a count so `buffered` and
    /// `fill_to` do not walk the queue.
    buffered: usize,
    /// The close event, once seen: every later read reports the same error.
    closed: Option<WsClose>,
    /// The last `ERROR:` text the proxy sent, the reason of a close that
    /// carries none (see [`proxy_error_text`]).
    error_text: Option<String>,
    /// The page's own refusal of the stream, once seen: every later read
    /// reports it as it is ([`WsMessage::Refused`]).
    refused: Option<String>,
    /// Shared with the sender and with the page's gauge: reads are taken
    /// off it here (see [`Traffic`]).
    traffic: Traffic,
    /// The browser's openings of the server's records, shared with the
    /// sender, which cuts them.
    ahead: Rc<RefCell<Ahead>>,
}

impl Inbound {
    fn new(rx: UnboundedReceiver<WsMessage>, traffic: Traffic, ahead: Rc<RefCell<Ahead>>) -> Self {
        Inbound {
            rx,
            chunks: VecDeque::new(),
            head: 0,
            buffered: 0,
            closed: None,
            error_text: None,
            refused: None,
            traffic,
            ahead,
        }
    }

    /// Hand back `n` buffered bytes and take them off the queue count.
    /// Only called behind a `fill_to(n)` that has buffered them.
    fn take(&mut self, n: usize) -> Vec<u8> {
        self.buffered = self.buffered.saturating_sub(n);
        self.traffic.read(n);
        // One copy, into one buffer of the right size: a read starts inside
        // the front message or spans several, because a message is a slice
        // of the stream the proxy's read size cut, not a PDU. WASM-05 asks
        // for the front message itself when it is exactly `n` bytes; that
        // branch is deliberately not here. It needs `head == 0` and a
        // message exactly one read long, and `Tpkt::recv`'s one-byte first
        // read leaves `head == 1` for every later read of a message, which
        // makes the case rare rather than impossible. benches/transport.rs
        // cannot reach it at all (no message length there equals a read
        // length), so no measurement weighs the branch against this copy.
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            let Some(front) = self.chunks.front() else {
                break;
            };
            let take = (front.len() - self.head).min(n - out.len());
            out.extend_from_slice(&front[self.head..self.head + take]);
            self.head += take;
            if self.head == front.len() {
                self.chunks.pop_front();
                self.head = 0;
            }
        }
        out
    }

    /// The error every read past the end of the stream reports: the page's
    /// own refusal as it is, which nothing can follow since the sender went
    /// with it, or else what the proxy said ([`close_error`]).
    fn end_error(&self) -> RdpError {
        if let Some(why) = &self.refused {
            return RdpError::Io(why.clone());
        }
        close_error(self.closed.as_ref(), self.error_text.as_deref())
    }

    /// Bytes already pulled from the channel and not yet read.
    pub fn buffered(&self) -> usize {
        self.buffered
    }

    /// Pull chunks until `n` bytes are buffered. The only await is the
    /// channel read, and a chunk is appended synchronously after it, so a
    /// caller that drops this future between polls loses nothing.
    ///
    /// # Errors
    ///
    /// Only at the end of the stream: the page's own refusal or the close
    /// event has been seen, or the sender is gone, and fewer than `n` bytes
    /// are left. The refusal's reason comes first, as it is, and otherwise
    /// [`close_error`]. No bytes are consumed on that path, so a later call
    /// reports the same error rather than a short read.
    pub async fn fill_to(&mut self, n: usize) -> Result<(), RdpError> {
        while self.buffered < n {
            if self.closed.is_some() || self.refused.is_some() {
                return Err(self.end_error());
            }
            match self.rx.next().await {
                Some(WsMessage::Data(chunk)) => {
                    self.buffered += chunk.len();
                    self.chunks.push_back(chunk);
                }
                Some(WsMessage::Text(text)) => match proxy_error_text(&text) {
                    Some(reason) => self.error_text = Some(reason),
                    None => log::debug!("ignoring text frame from proxy: {}", proxy_line(&text)),
                },
                Some(WsMessage::Refused(why)) => self.refused = Some(why),
                Some(WsMessage::Close(close)) => self.closed = Some(close),
                None => return Err(self.end_error()),
            }
        }
        Ok(())
    }

    /// Read exactly `n` bytes, waiting for as many messages as it takes.
    /// This is `Transport::recv_exact`, so core's parsers can ask for a
    /// header and then a body without caring where the proxy cut its
    /// frames. `n == 0` returns an empty vector without waiting.
    ///
    /// Cancel-safe in the sense the session loop needs: the only await is
    /// the channel read, and nothing is taken off the queue until all `n`
    /// bytes are buffered, so a future dropped mid-read loses no bytes.
    ///
    /// # Errors
    ///
    /// Only at the end of the stream: the queue ran out and the socket is
    /// closed, the page refused the stream, or the sender was dropped. What
    /// it reports then is the refusal's reason as it is, or [`close_error`]
    /// -- the close frame's reason when there is one, an older proxy's
    /// `ERROR:` text otherwise, and `RdpError::Closed` for a close that said
    /// nothing.
    pub async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        self.fill_to(n).await?;
        Ok(self.take(n))
    }

    /// Read whatever has arrived: what is buffered, or else the next message
    /// that holds a byte. This is what the tunnel's read loop feeds its TLS
    /// client, which takes a chunk of any size, since the records a message
    /// carries need not end where the message does and half a record
    /// decrypts to nothing until the next chunk completes it.
    ///
    /// Cancel-safe as [`Inbound::recv_exact`] is: the only await is the
    /// channel read, so a future dropped mid-wait leaves every byte buffered
    /// for the read that follows.
    ///
    /// # Errors
    ///
    /// At the end of the stream, as for `recv_exact`: the page's refusal's
    /// reason as it is, or else [`close_error`].
    pub async fn recv_some(&mut self) -> Result<Vec<u8>, RdpError> {
        self.fill_to(1).await?;
        Ok(self.take(self.buffered))
    }

    /// The server's TLS stream starts with the next byte the socket hands
    /// over: from here on its records are cut and opened by the browser as
    /// they arrive. Only where nothing of the stream is queued yet, which
    /// is always, since a server speaks TLS only after the client's hello;
    /// otherwise the records' places in the stream are not known, nothing
    /// is opened for this socket, and `false` says so.
    pub fn start_opening(&mut self) -> bool {
        if self.buffered > 0 || self.traffic.queued_bytes() > 0 {
            return false;
        }
        self.ahead.borrow_mut().start();
        true
    }

    /// Whatever has arrived, as [`Inbound::recv_some`], once the browser has
    /// opened or refused every record it completes, with what it opened.
    ///
    /// Cancel-safe as `recv_some` is: the two awaits, the channel's and the
    /// openings', take nothing, and the chunk and its openings leave the
    /// queue together after the last of them, so a future dropped on the
    /// way leaves every byte and every opening for the read that follows.
    ///
    /// # Errors
    ///
    /// At the end of the stream, as for `recv_some`.
    pub async fn recv_opened(&mut self) -> Result<Chunk, RdpError> {
        self.fill_to(1).await?;
        let len = self.buffered;
        let ahead = Rc::clone(&self.ahead);
        std::future::poll_fn(|cx| ahead.borrow_mut().poll_opened(cx, len)).await;
        let opened = self.ahead.borrow_mut().take_opened(len);
        Ok(Chunk {
            bytes: self.take(len),
            opened,
        })
    }

    /// After the tunnel took a chunk of `len` bytes from
    /// [`Inbound::recv_opened`]: the keys rustls installed and where it
    /// reads, so the records still to come are cut and opened under them.
    pub fn fed(&mut self, len: usize, keys: Vec<ReadKey>, position: Option<Position>) {
        self.ahead.borrow_mut().fed(len, keys, position);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        close_error, describe_close, end_socket, inbound_channel, open_outcome, proxy_error_text,
        queue_flagged, route_text, send_raw, wait_open, Attached, CloseSocket, DetachHandlers,
        Held, Inbound, InboundTx, Outbound, TextRoute, Traffic, WsClose, WsMessage, WsOpenEvent,
        MAX_STEP_CHARS, QUEUE_WARN_BYTES,
    };
    use futures_channel::oneshot;
    use futures_util::FutureExt;
    use remo_core::RdpError;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::{Mutex, Once};

    /// What happened to a stand-in socket and its handlers, in order.
    type Trace = Rc<RefCell<Vec<&'static str>>>;

    /// The page reads a lost connection back out of a session's end text
    /// (`closeCodeIn`, `connectionLost` in `static/input.mjs`,
    /// docs/design/2026-10-19-reconnect.md): the code as `describe_close`
    /// writes it, and the open timeout's step as the transport names it. A
    /// change of either wording here is a change there, which this holds
    /// together, so the page cannot quietly stop reconnecting.
    #[test]
    fn the_page_reads_a_lost_connection_as_this_crate_writes_it() {
        let page = include_str!("../../static/input.mjs");
        let lost = WsClose {
            code: 1006,
            reason: String::new(),
        };
        assert_eq!(
            describe_close(&lost),
            "websocket closed with code 1006 (abnormal closure)"
        );
        assert!(
            page.contains(r"/websocket closed with code (\d+)/"),
            "closeCodeIn reads the code with the text describe_close writes"
        );
        let step = "waiting for the proxy to open the connection";
        assert!(
            include_str!("transport.rs").contains(&format!("\"{step}\"")),
            "the transport names the open timeout's step"
        );
        assert!(page.contains(step), "connectionLost knows the open timeout");
        for first in [WsOpenEvent::Close, WsOpenEvent::Error] {
            let text = open_outcome(first).unwrap_err();
            assert!(
                page.contains(&format!("'{text}'")),
                "connectionLost knows {text:?}, a reconnect's socket that never opened"
            );
        }
    }

    struct Socket(Trace);

    impl DetachHandlers for Socket {
        fn detach_handlers(&self) {
            self.0.borrow_mut().push("handlers detached");
        }
    }

    impl CloseSocket for Socket {
        fn close_socket(&self) {
            self.0.borrow_mut().push("socket closed");
        }
    }

    impl Outbound for Socket {
        fn is_open(&self) -> bool {
            true
        }

        fn send_message(&self, _bytes: &[u8]) -> Result<(), RdpError> {
            self.0.borrow_mut().push("alert sent");
            Ok(())
        }
    }

    /// Plays the `Closure`s: freeing them while still attached is the bug.
    struct Handlers(Trace);

    impl Drop for Handlers {
        fn drop(&mut self) {
            self.0.borrow_mut().push("handlers freed");
        }
    }

    fn attached() -> (Trace, Attached<Socket, Handlers>) {
        let trace: Trace = Rc::default();
        let guard = Attached::new(Socket(trace.clone()), Handlers(trace.clone()));
        (trace, guard)
    }

    /// An `Inbound`, the sender that plays the `onmessage` handler, and the
    /// gauge the page reads the queue's traffic through.
    fn pair() -> (Traffic, InboundTx, Inbound) {
        let traffic = Traffic::default();
        let (tx, inbound) = inbound_channel(&traffic);
        (traffic, tx, inbound)
    }

    fn push(tx: &InboundTx, chunk: &[u8]) {
        tx.send(WsMessage::Data(chunk.to_vec()));
    }

    /// The queue-traffic warnings the page would see in its console. The
    /// once-per-episode rule is what the console shows, so it is asserted
    /// there and not on the flag behind it.
    static QUEUE_WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// The only line this logger keeps; anything else (another test's
    /// warning) must not be counted as a queue-traffic report.
    const QUEUE_WARNING_PREFIX: &str = "inbound queue holds";

    struct WarnCapture;

    impl log::Log for WarnCapture {
        fn enabled(&self, metadata: &log::Metadata) -> bool {
            metadata.level() <= log::Level::Debug
        }

        fn log(&self, record: &log::Record) {
            if !self.enabled(record.metadata()) {
                return;
            }
            let line = record.args().to_string();
            if record.level() <= log::Level::Warn && line.starts_with(QUEUE_WARNING_PREFIX) {
                QUEUE_WARNINGS.lock().unwrap().push(line);
            }
        }

        fn flush(&self) {}
    }

    /// Install the capturing logger, once per test binary as `log` requires.
    /// The level filter has to pass `debug` so a test can tell a line that
    /// is logged at `debug` from one that is missing altogether.
    fn install_capture() {
        static INSTALL: Once = Once::new();
        INSTALL.call_once(|| {
            if log::set_logger(&WarnCapture).is_ok() {
                log::set_max_level(log::LevelFilter::Debug);
            }
        });
    }

    /// Install the capturing logger and forget any queue line captured
    /// before now.
    fn capture_queue_warnings() {
        install_capture();
        QUEUE_WARNINGS.lock().unwrap().clear();
    }

    fn queue_warnings() -> Vec<String> {
        QUEUE_WARNINGS.lock().unwrap().clone()
    }

    /// Plays the browser's socket for `send_raw`: open or not, whether its
    /// `send()` throws, and every message it was handed.
    struct Wire {
        open: bool,
        throws: bool,
        handed: RefCell<Vec<Vec<u8>>>,
    }

    impl Wire {
        fn new(open: bool) -> Self {
            Wire {
                open,
                throws: false,
                handed: RefCell::default(),
            }
        }
    }

    impl Outbound for Wire {
        fn is_open(&self) -> bool {
            self.open
        }

        fn send_message(&self, bytes: &[u8]) -> Result<(), RdpError> {
            if self.throws {
                return Err(RdpError::Io("InvalidStateError".into()));
            }
            self.handed.borrow_mut().push(bytes.to_vec());
            Ok(())
        }
    }

    /// `WsTransport`'s `Drop` (BR-50): the alert the tunnel owes goes out
    /// first, then the socket is closed, and only then, as the `Attached`
    /// drops, are the handlers taken off and freed.
    #[test]
    fn a_transports_end_sends_the_alert_then_closes_then_detaches() {
        let (trace, guard) = attached();
        let traffic = Traffic::default();
        end_socket(guard.socket(), &traffic, Some(vec![0x15; 31]));
        drop(guard);
        assert_eq!(
            *trace.borrow(),
            [
                "alert sent",
                "socket closed",
                "handlers detached",
                "handlers freed"
            ]
        );
        assert_eq!(traffic.bytes_out(), 31);
    }

    /// No tunnel, or one that already said its close_notify, owes nothing:
    /// the socket is closed and nothing is sent.
    #[test]
    fn a_transports_end_with_nothing_owed_only_closes() {
        for owed in [None, Some(Vec::new())] {
            let (trace, guard) = attached();
            let traffic = Traffic::default();
            end_socket(guard.socket(), &traffic, owed);
            assert_eq!(*trace.borrow(), ["socket closed"]);
            assert_eq!(traffic.bytes_out(), 0);
        }
    }

    #[test]
    fn an_open_socket_is_handed_the_bytes_and_they_are_counted() {
        let (wire, traffic) = (Wire::new(true), Traffic::default());
        send_raw(&wire, &traffic, &[3, 0, 0, 19]).expect("an open socket takes bytes");
        send_raw(&wire, &traffic, &[0x17; 30]).expect("an open socket takes bytes");
        assert_eq!(*wire.handed.borrow(), [vec![3, 0, 0, 19], vec![0x17; 30]]);
        assert_eq!(traffic.bytes_out(), 34);
    }

    #[test]
    fn a_socket_that_throws_reports_it_and_nothing_is_counted() {
        let wire = Wire {
            throws: true,
            ..Wire::new(true)
        };
        let traffic = Traffic::default();
        assert!(matches!(
            send_raw(&wire, &traffic, &[1, 2, 3]),
            Err(RdpError::Io(_))
        ));
        assert_eq!(traffic.bytes_out(), 0);
    }

    #[test]
    fn a_socket_no_longer_open_is_handed_nothing_and_nothing_is_counted() {
        // The common case at a session's end: the server has closed, the
        // socket is CLOSING or CLOSED, and `Drop` sends its close_notify.
        // Such a socket would discard the bytes and grow `bufferedAmount`
        // by them (WebSockets standard, `send()`), and Chrome logs a
        // console error for each; counted, they are bytes the debug
        // overlay says left that never did (BT-W1). Not an error: a session
        // that is ending learns so from its next read.
        let (wire, traffic) = (Wire::new(false), Traffic::default());
        let close_notify = [0x15, 0x03, 0x03, 0x00, 0x13, 0xaa];
        send_raw(&wire, &traffic, &close_notify).expect("no error at the end of a session");
        assert!(
            wire.handed.borrow().is_empty(),
            "{:?}",
            wire.handed.borrow()
        );
        assert_eq!(traffic.bytes_out(), 0);
    }

    #[test]
    fn a_socket_that_closes_or_errors_before_opening_fails_the_connect() {
        assert_eq!(open_outcome(WsOpenEvent::Open), Ok(()));
        assert!(open_outcome(WsOpenEvent::Close).is_err());
        assert!(open_outcome(WsOpenEvent::Error).is_err());
    }

    #[test]
    fn open_failures_name_which_event_came_first() {
        assert_eq!(
            open_outcome(WsOpenEvent::Close).unwrap_err(),
            "websocket closed before open"
        );
        assert_eq!(
            open_outcome(WsOpenEvent::Error).unwrap_err(),
            "websocket error before open"
        );
    }

    #[test]
    fn ws_transport_open_failure_detaches_handlers() {
        for first in [WsOpenEvent::Close, WsOpenEvent::Error] {
            let (trace, guard) = attached();
            let (open_tx, open_rx) = oneshot::channel();
            open_tx.send(open_outcome(first)).expect("receiver alive");

            let outcome = wait_open(guard, open_rx).now_or_never().expect("ready");

            assert!(outcome.is_err(), "{first:?} must fail the connect");
            assert_eq!(
                *trace.borrow(),
                ["handlers detached", "handlers freed"],
                "{first:?}: the socket must be detached before its handlers are freed"
            );
        }
    }

    #[test]
    fn ws_transport_open_failure_detaches_handlers_when_nothing_answers() {
        let (trace, guard) = attached();
        let (open_tx, open_rx) = oneshot::channel::<Result<(), String>>();
        drop(open_tx);

        let outcome = wait_open(guard, open_rx).now_or_never().expect("ready");

        assert!(outcome.is_err());
        assert_eq!(*trace.borrow(), ["handlers detached", "handlers freed"]);
    }

    #[test]
    fn an_open_abandoned_while_pending_closes_the_socket_before_detaching() {
        // `with_timeout` drops the connect when the proxy stalls (WASM-14);
        // a socket left CONNECTING would finish its upgrade later and hold
        // a proxy slot and a dial until the idle timeout (BR-2).
        let (trace, guard) = attached();
        let (_open_tx, open_rx) = oneshot::channel::<Result<(), String>>();
        let mut waiting = Box::pin(wait_open(guard, open_rx));
        assert!(
            (&mut waiting).now_or_never().is_none(),
            "nothing answered yet"
        );

        drop(waiting);
        assert_eq!(
            *trace.borrow(),
            ["socket closed", "handlers detached", "handlers freed"]
        );
    }

    #[test]
    fn an_open_abandoned_before_its_first_poll_closes_the_socket_too() {
        let (trace, guard) = attached();
        let (_open_tx, open_rx) = oneshot::channel::<Result<(), String>>();
        drop(wait_open(guard, open_rx));
        assert_eq!(
            *trace.borrow(),
            ["socket closed", "handlers detached", "handlers freed"]
        );
    }

    /// R1-56 (docs/audit/2026-11-06-release-review/): after a panic no
    /// `Drop` runs, so the panic hook is what closes a session's socket. It
    /// is handed every socket still held, opening or open, and takes each
    /// one's handlers off before closing it, so its close event calls
    /// nothing of the wasm.
    #[test]
    fn a_panic_abandons_every_held_socket_its_handlers_off_before_it_closes() {
        let (opening, open, gone): (Trace, Trace, Trace) = Default::default();
        let mut held = Held::default();
        held.hold(Socket(opening.clone()));
        let released = held.hold(Socket(gone.clone()));
        held.hold(Socket(open.clone()));
        // Its handlers came off the ordinary way, with its transport.
        held.release(released);
        held.release(u64::MAX);

        assert_eq!(held.abandon_all(), 2, "the two still held");
        for trace in [&opening, &open] {
            assert_eq!(*trace.borrow(), ["handlers detached", "socket closed"]);
        }
        assert!(
            gone.borrow().is_empty(),
            "a socket released is the hook's no more"
        );
        assert_eq!(held.abandon_all(), 0, "nothing is abandoned twice");
    }

    #[test]
    fn ws_transport_open_keeps_handlers_attached_until_dropped() {
        let (trace, guard) = attached();
        let (open_tx, open_rx) = oneshot::channel();
        open_tx
            .send(open_outcome(WsOpenEvent::Open))
            .expect("receiver alive");

        let guard = wait_open(guard, open_rx)
            .now_or_never()
            .expect("ready")
            .expect("an open socket connects");
        assert!(
            trace.borrow().is_empty(),
            "a live session keeps its handlers"
        );

        drop(guard);
        assert_eq!(*trace.borrow(), ["handlers detached", "handlers freed"]);
    }

    #[test]
    fn the_attached_socket_can_be_used_without_detaching_it() {
        // `WsTransport` reaches through `socket()` for every send and for
        // the close in its `Drop`, so lending the socket out must leave the
        // handlers on it; only dropping the guard takes them off.
        let (trace, guard) = attached();

        for _ in 0..3 {
            guard.socket().0.borrow_mut().push("sent");
        }
        assert_eq!(
            *trace.borrow(),
            ["sent", "sent", "sent"],
            "borrowing the socket must not detach the handlers"
        );

        drop(guard);
        assert_eq!(
            *trace.borrow(),
            [
                "sent",
                "sent",
                "sent",
                "handlers detached",
                "handlers freed"
            ]
        );
    }

    #[test]
    fn chunk_queue_recv_exact_spans_chunks() {
        let (_depth, tx, mut inbound) = pair();
        push(&tx, &[1, 2]);
        push(&tx, &[3, 4, 5]);
        let got = inbound.recv_exact(4).now_or_never().unwrap().unwrap();
        assert_eq!(got, [1, 2, 3, 4]);
        assert_eq!(inbound.buffered(), 1);
    }

    #[test]
    fn chunk_queue_recv_exact_cuts_a_pdu_out_of_one_message() {
        let (_depth, tx, mut inbound) = pair();
        // How core reads: `Tpkt::recv` asks for one byte, then three, then
        // the payload (remo-core/src/protocol/tpkt.rs), while a message
        // is whatever one read of the proxy's buffer held. So a read starts
        // inside the message that is at the front and the bytes it wants are
        // cut out of it; the message before this one is dropped as soon as
        // its last byte has been read.
        let mut chunk = Vec::with_capacity(4096);
        chunk.extend_from_slice(&[0x03, 0x00, 0x00, 0x08, 5, 6, 7, 8]);
        tx.send(WsMessage::Data(chunk));
        assert_eq!(inbound.recv_exact(1).now_or_never().unwrap().unwrap(), [3]);
        let header = inbound.recv_exact(3).now_or_never().unwrap().unwrap();
        assert_eq!(header, [0x00, 0x00, 0x08]);
        let payload = inbound.recv_exact(4).now_or_never().unwrap().unwrap();
        assert_eq!(payload, [5, 6, 7, 8]);
        assert_eq!(inbound.buffered(), 0);

        // Even a read that happens to be a whole message gets a buffer of
        // exactly the bytes it asked for, not the one the message arrived
        // in with whatever capacity the handler gave it: the reader owns no
        // more than it read (WASM-05).
        let mut whole = Vec::with_capacity(4096);
        whole.extend_from_slice(&[1, 2, 3, 4]);
        tx.send(WsMessage::Data(whole));
        let got = inbound.recv_exact(4).now_or_never().unwrap().unwrap();
        assert_eq!(got, [1, 2, 3, 4]);
        assert_eq!(got.capacity(), 4);
    }

    #[test]
    fn chunk_queue_keeps_partial_bytes_across_cancel() {
        let (_depth, tx, mut inbound) = pair();
        push(&tx, &[1, 2]);
        // Not enough yet: the future parks and is dropped, like the session
        // task does whenever input wins the select.
        assert!(inbound.recv_exact(4).now_or_never().is_none());
        assert_eq!(inbound.buffered(), 2);
        push(&tx, &[3, 4]);
        let got = inbound.recv_exact(4).now_or_never().unwrap().unwrap();
        assert_eq!(got, [1, 2, 3, 4]);
    }

    #[test]
    fn recv_some_hands_over_whatever_has_arrived_and_parks_on_nothing() {
        // What the tunnel's read loop pulls: a chunk of TLS records of any
        // size, since half a record decrypts to nothing and the next chunk
        // may complete it. One message when the buffer is empty, and
        // whatever is buffered when it is not, so a byte a smaller read
        // left behind goes to the tunnel with the next message.
        let (_depth, tx, mut inbound) = pair();
        assert!(
            inbound.recv_some().now_or_never().is_none(),
            "parks on nothing"
        );
        push(&tx, &[1, 2]);
        push(&tx, &[3, 4, 5]);
        assert_eq!(inbound.recv_some().now_or_never().unwrap().unwrap(), [1, 2]);
        assert_eq!(
            inbound.recv_some().now_or_never().unwrap().unwrap(),
            [3, 4, 5]
        );
        assert!(inbound.recv_some().now_or_never().is_none());
        push(&tx, &[6, 7, 8]);
        assert_eq!(inbound.recv_exact(1).now_or_never().unwrap().unwrap(), [6]);
        assert_eq!(inbound.recv_some().now_or_never().unwrap().unwrap(), [7, 8]);
        assert_eq!(inbound.buffered(), 0);
        // An empty message holds nothing to hand over, so the read goes on
        // to the next one rather than return nothing.
        push(&tx, &[]);
        push(&tx, &[9]);
        assert_eq!(inbound.recv_some().now_or_never().unwrap().unwrap(), [9]);
        drop(tx);
        assert!(matches!(
            inbound.recv_some().now_or_never().unwrap(),
            Err(RdpError::Closed)
        ));
    }

    #[test]
    fn buffered_counts_only_what_left_the_channel() {
        let (_depth, tx, mut inbound) = pair();
        push(&tx, &[1, 2]);
        push(&tx, &[3, 4, 5]);
        push(&tx, &[6]);
        assert_eq!(inbound.buffered(), 0);
        inbound.recv_exact(4).now_or_never().unwrap().unwrap();
        assert_eq!(inbound.buffered(), 1);
    }

    #[test]
    fn chunk_queue_reports_queued_bytes() {
        let (traffic, tx, mut inbound) = pair();
        push(&tx, &[1, 2]);
        push(&tx, &[3, 4, 5]);
        push(&tx, &[6]);
        inbound.recv_exact(4).now_or_never().unwrap().unwrap();
        assert_eq!(
            traffic.queued_bytes(),
            2,
            "one byte still buffered, one still in the channel"
        );
    }

    #[test]
    fn queued_bytes_counts_stream_bytes_only_and_returns_to_zero() {
        let (traffic, tx, mut inbound) = pair();
        tx.send(WsMessage::Text("ERROR: nope".into()));
        assert_eq!(
            traffic.queued_bytes(),
            0,
            "a text frame is not stream bytes"
        );
        push(&tx, &[1, 2, 3, 4]);
        assert_eq!(traffic.queued_bytes(), 4);
        inbound.recv_exact(4).now_or_never().unwrap().unwrap();
        assert_eq!(traffic.queued_bytes(), 0, "a drained queue owes nothing");
    }

    #[test]
    fn a_new_socket_starts_the_gauge_over() {
        let traffic = Traffic::default();
        let (tx, inbound) = inbound_channel(&traffic);
        tx.send(WsMessage::Data(vec![0; 9]));
        assert_eq!(traffic.queued_bytes(), 9);
        // What a redirect does: the old socket is dropped mid-stream and a
        // new one is opened against the same gauge. Nobody will ever read
        // what the dead queue held, so the page is not shown it.
        drop((tx, inbound));
        let (_tx, _inbound) = inbound_channel(&traffic);
        assert_eq!(traffic.queued_bytes(), 0);
    }

    #[test]
    fn the_session_total_counts_every_stream_byte_delivered() {
        let (traffic, tx, mut inbound) = pair();
        assert_eq!(traffic.bytes_in(), 0);
        push(&tx, &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        push(&tx, &[1, 2, 3, 4, 5]);
        assert_eq!(traffic.bytes_in(), 14);
        // Reading drains the queue; what the session has carried is a total
        // and does not come back down.
        inbound.recv_exact(14).now_or_never().unwrap().unwrap();
        assert_eq!(traffic.queued_bytes(), 0);
        assert_eq!(traffic.bytes_in(), 14);
    }

    #[test]
    fn a_frame_carrying_no_stream_bytes_is_not_counted_either_way() {
        // The same rule as the traffic gauge: the proxy's error text and the
        // close are not bytes of the TPKT stream.
        let (traffic, tx, _inbound) = pair();
        tx.send(WsMessage::Text("ERROR: nope".into()));
        tx.send(WsMessage::Close(WsClose {
            code: 1006,
            reason: String::new(),
        }));
        assert_eq!(traffic.bytes_in(), 0);
        assert_eq!(traffic.queued_bytes(), 0);
    }

    #[test]
    fn what_the_session_sends_adds_up() {
        let traffic = Traffic::default();
        assert_eq!(traffic.bytes_out(), 0);
        traffic.sent(19);
        traffic.sent(4);
        assert_eq!(traffic.bytes_out(), 23);
    }

    #[test]
    fn a_new_socket_starts_the_queue_over_but_not_the_session_totals() {
        // A redirect is a second socket inside one session. The queue the
        // dead socket left is nobody's, but the bytes it carried are still
        // what this session has carried, and the page's debug panel counts
        // the session.
        let traffic = Traffic::default();
        let (tx, inbound) = inbound_channel(&traffic);
        tx.send(WsMessage::Data(vec![0; 40]));
        traffic.sent(7);
        drop((tx, inbound));

        let (_tx, _inbound) = inbound_channel(&traffic);
        assert_eq!(traffic.queued_bytes(), 0, "the new socket owes nothing");
        assert_eq!(traffic.bytes_in(), 40, "the session still carried them");
        assert_eq!(traffic.bytes_out(), 7);
    }

    #[test]
    fn a_deep_queue_is_flagged_once_and_re_armed_only_once_it_drains() {
        assert!(!queue_flagged(QUEUE_WARN_BYTES, false));
        assert!(queue_flagged(QUEUE_WARN_BYTES + 1, false));
        // It stays flagged while it hovers, so an episode is reported once
        // and not once per message that arrives.
        assert!(queue_flagged(QUEUE_WARN_BYTES, true));
        assert!(queue_flagged(QUEUE_WARN_BYTES / 2 + 1, true));
        assert!(!queue_flagged(QUEUE_WARN_BYTES / 2, true));
    }

    #[test]
    fn a_deep_queue_reports_one_line_per_episode() {
        capture_queue_warnings();
        let (traffic, tx, mut inbound) = pair();
        push(&tx, &vec![0; QUEUE_WARN_BYTES + 1]);
        assert_eq!(
            queue_warnings().len(),
            1,
            "growing past the threshold is reported"
        );
        assert!(queue_warnings()[0].contains(&(QUEUE_WARN_BYTES + 1).to_string()));

        // Still deep: the page is told once, however many messages follow.
        push(&tx, &[1, 2, 3]);
        push(&tx, &[4, 5, 6]);
        assert_eq!(queue_warnings().len(), 1, "an episode is one line");

        // Down to half the threshold, which re-arms but says nothing: the
        // page has caught up, and that is not news.
        let drained = QUEUE_WARN_BYTES / 2 + 7;
        inbound.recv_exact(drained).now_or_never().unwrap().unwrap();
        assert_eq!(traffic.queued_bytes(), QUEUE_WARN_BYTES / 2);
        assert_eq!(queue_warnings().len(), 1, "draining is not reported");

        // A second episode is a second line; without the re-arm above the
        // page would hear about the first one only.
        push(&tx, &vec![0; QUEUE_WARN_BYTES / 2 + 1]);
        assert_eq!(
            queue_warnings().len(),
            2,
            "falling behind again is reported again"
        );
    }

    #[test]
    fn a_closed_sender_turns_every_read_into_closed() {
        let (_depth, tx, mut inbound) = pair();
        push(&tx, &[1]);
        drop(tx);
        assert!(matches!(
            inbound.recv_exact(2).now_or_never().unwrap(),
            Err(RdpError::Closed)
        ));
        // The byte that did arrive stays readable on its own.
        assert_eq!(inbound.buffered(), 1);
        assert_eq!(inbound.recv_exact(1).now_or_never().unwrap().unwrap(), [1]);
        assert!(matches!(
            inbound.recv_exact(1).now_or_never().unwrap(),
            Err(RdpError::Closed)
        ));
    }

    #[test]
    fn close_error_prefers_proxy_error_text() {
        // Today the proxy refuses a missing or unreachable target with a
        // text frame `ERROR: <reason>` and then drops the socket, which the
        // browser reports as 1006 with no reason. The user must see that
        // text, not a bare `Closed` and not the browser's "abnormal
        // closure", which would read as a network fault.
        let dropped = WsClose {
            code: 1006,
            reason: String::new(),
        };
        match close_error(Some(&dropped), Some("missing ?target=host:port")) {
            RdpError::Io(msg) => assert_eq!(msg, "proxy error: missing ?target=host:port"),
            other => panic!("proxy reason lost: {other:?}"),
        }
        // A proxy that sends a Close frame instead (PRX-18) puts the reason
        // there, whatever code it picks: that reason wins over any text.
        let refused = WsClose {
            code: 1008,
            reason: "missing ?target=host:port".into(),
        };
        match close_error(Some(&refused), None) {
            RdpError::Io(msg) => assert_eq!(
                msg,
                "websocket closed with code 1008 (policy violation): missing ?target=host:port"
            ),
            other => panic!("proxy reason lost: {other:?}"),
        }
        let upstream = WsClose {
            code: 4502,
            reason: "target refused".into(),
        };
        match close_error(Some(&upstream), Some("stale text")) {
            RdpError::Io(msg) => {
                assert_eq!(msg, "websocket closed with code 4502: target refused")
            }
            other => panic!("proxy reason lost: {other:?}"),
        }
    }

    #[test]
    fn proxy_error_text_is_the_reason_behind_the_prefix() {
        assert_eq!(
            proxy_error_text("ERROR: missing ?target=host:port").as_deref(),
            Some("missing ?target=host:port")
        );
        assert_eq!(
            proxy_error_text("ERROR:no space").as_deref(),
            Some("no space")
        );
        assert_eq!(
            proxy_error_text("ERROR: padded \n").as_deref(),
            Some("padded")
        );
        // The proxy never sends any other text; nothing else is a reason,
        // and neither is a blank one.
        assert_eq!(proxy_error_text("hello").as_deref(), None);
        assert_eq!(proxy_error_text("").as_deref(), None);
        assert_eq!(proxy_error_text("error: lowercase").as_deref(), None);
        assert_eq!(proxy_error_text("ERROR:").as_deref(), None);
        assert_eq!(proxy_error_text("ERROR:   ").as_deref(), None);
    }

    /// The proxy's step lines (`docs/design/2026-10-19-connect-details.md`):
    /// `STEP: <text>` is logged as the text after the prefix, trimmed, and
    /// never queued, so it can never be read as an `ERROR:` reason; every
    /// other text is queued as before.
    #[test]
    fn a_step_line_is_logged_and_every_other_text_is_queued() {
        assert_eq!(
            route_text("STEP: connected to 192.0.2.1:3389 in 3 ms".into()),
            TextRoute::Step("connected to 192.0.2.1:3389 in 3 ms".into())
        );
        assert_eq!(
            route_text("STEP:resolving rdp.example".into()),
            TextRoute::Step("resolving rdp.example".into())
        );
        assert_eq!(
            route_text("STEP:  padded \n".into()),
            TextRoute::Step("padded".into())
        );
        assert_eq!(
            route_text("STEP: ERROR: target refused".into()),
            TextRoute::Step("ERROR: target refused".into()),
            "a step that reads like an error is still a step"
        );
        // The proxy's answer to a ping is its number, and one with no
        // number a ping carries goes nowhere, never to the queue.
        assert_eq!(route_text("PONG: 7".into()), TextRoute::Pong(7));
        assert_eq!(
            route_text("PONG: 4294967295".into()),
            TextRoute::Pong(u32::MAX)
        );
        for none in [
            "PONG: ",
            "PONG: 4294967296",
            "PONG: +1",
            "PONG: 1 ",
            "PONG: x",
        ] {
            assert_eq!(route_text(none.into()), TextRoute::Blank, "{none}");
        }
        assert_eq!(
            route_text("PONG:1".into()),
            TextRoute::Queue("PONG:1".into())
        );
        assert_eq!(route_text("STEP:".into()), TextRoute::Blank);
        assert_eq!(route_text("STEP: \t ".into()), TextRoute::Blank);
        for other in [
            "ERROR: target refused",
            "step: lower case",
            "hello",
            "",
            " STEP: x",
        ] {
            assert_eq!(
                route_text(other.into()),
                TextRoute::Queue(other.into()),
                "{other:?}"
            );
        }
    }

    /// The text comes from the network, so it is held to 200 characters
    /// and its control characters but TAB are escaped as
    /// `char::escape_default` spells them before it reaches a log line.
    #[test]
    fn a_step_line_is_capped_and_its_control_characters_escaped() {
        assert_eq!(
            route_text("STEP: a\u{1b}[2Jb\tc\r\nd\u{85}é".into()),
            TextRoute::Step("a\\u{1b}[2Jb\tc\\r\\nd\\u{85}é".into())
        );
        let long = format!("STEP: {}", "é".repeat(300));
        assert_eq!(
            route_text(long),
            TextRoute::Step("é".repeat(MAX_STEP_CHARS))
        );
        // Capped before it is escaped: what the proxy sent decides the
        // length, and an escape is never cut in half.
        let controls = format!("STEP: {}", "\u{7}".repeat(300));
        assert_eq!(
            route_text(controls),
            TextRoute::Step("\\u{7}".repeat(MAX_STEP_CHARS))
        );
    }

    #[test]
    fn close_error_names_the_code_when_the_reason_is_empty() {
        // 1006 is what the browser reports when the connection drops
        // without a Close frame at all (RFC 6455 section 7.4.1): still
        // worth telling apart from an orderly close.
        let lost = WsClose {
            code: 1006,
            reason: String::new(),
        };
        match close_error(Some(&lost), None) {
            RdpError::Io(msg) => {
                assert_eq!(msg, "websocket closed with code 1006 (abnormal closure)")
            }
            other => panic!("close code lost: {other:?}"),
        }
        let unknown = WsClose {
            code: 4000,
            reason: String::new(),
        };
        match close_error(Some(&unknown), None) {
            RdpError::Io(msg) => assert_eq!(msg, "websocket closed with code 4000"),
            other => panic!("close code lost: {other:?}"),
        }
    }

    #[test]
    fn close_error_is_plain_closed_for_an_orderly_close_without_a_reason() {
        // 1000 is a normal closure and 1005 the browser's "no status code
        // was present": neither says anything the user does not already
        // know from "closed".
        for code in [1000, 1005] {
            let close = WsClose {
                code,
                reason: String::new(),
            };
            assert!(
                matches!(close_error(Some(&close), None), RdpError::Closed),
                "code {code} must stay a plain close"
            );
        }
        assert!(matches!(close_error(None, None), RdpError::Closed));
    }

    #[test]
    fn close_error_keeps_a_reason_sent_with_a_normal_close() {
        let close = WsClose {
            code: 1000,
            reason: "session ended by administrator".into(),
        };
        match close_error(Some(&close), None) {
            RdpError::Io(msg) => assert_eq!(
                msg,
                "websocket closed with code 1000 (normal closure): session ended by administrator"
            ),
            other => panic!("reason lost: {other:?}"),
        }
        // The proxy's text stands in for a missing reason on any code, an
        // orderly one included.
        let silent = WsClose {
            code: 1000,
            reason: String::new(),
        };
        match close_error(Some(&silent), Some("connect to 10.0.0.5:3389 failed")) {
            RdpError::Io(msg) => {
                assert_eq!(msg, "proxy error: connect to 10.0.0.5:3389 failed")
            }
            other => panic!("proxy reason lost: {other:?}"),
        }
        // And for a sender dropped without any close event.
        match close_error(None, Some("upstream gone")) {
            RdpError::Io(msg) => assert_eq!(msg, "proxy error: upstream gone"),
            other => panic!("proxy reason lost: {other:?}"),
        }
    }

    #[test]
    fn describe_close_names_known_codes_and_keeps_the_reason() {
        let close = WsClose {
            code: 1011,
            reason: "upstream gone".into(),
        };
        assert_eq!(
            describe_close(&close),
            "websocket closed with code 1011 (internal error): upstream gone"
        );
        let bare = WsClose {
            code: 4400,
            reason: String::new(),
        };
        assert_eq!(describe_close(&bare), "websocket closed with code 4400");
    }

    #[test]
    fn describe_close_names_every_code_rfc_6455_defines() {
        // Each pre-defined status code of RFC 6455 section 7.4.1, with the
        // name the user is meant to read; a code the RFC leaves reserved
        // (1004, 1012) has no name to give, so it stays bare.
        let named = [
            (1000, "normal closure"),
            (1001, "going away"),
            (1002, "protocol error"),
            (1003, "unsupported data"),
            (1005, "no status received"),
            (1006, "abnormal closure"),
            (1007, "invalid frame payload data"),
            (1008, "policy violation"),
            (1009, "message too big"),
            (1010, "mandatory extension"),
            (1011, "internal error"),
            (1015, "TLS handshake"),
        ];
        for (code, name) in named {
            let close = WsClose {
                code,
                reason: String::new(),
            };
            assert_eq!(
                describe_close(&close),
                format!("websocket closed with code {code} ({name})"),
                "code {code} must read as its RFC 6455 name"
            );
        }
        // Two codes sharing a name would make the line ambiguous.
        let mut names: Vec<&str> = named.iter().map(|(_, name)| *name).collect();
        names.sort_unstable();
        let unique = names.len();
        names.dedup();
        assert_eq!(names.len(), unique, "two close codes share a name");

        for code in [1004, 1012, 1013, 1014] {
            let close = WsClose {
                code,
                reason: "gone".into(),
            };
            assert_eq!(
                describe_close(&close),
                format!("websocket closed with code {code}: gone"),
                "a code RFC 6455 reserves must not be given a name"
            );
        }
    }

    #[test]
    fn an_older_proxys_error_text_is_capped_and_escaped_as_a_step_is() {
        // Every other proxy text is held to proxy_line; an older proxy's
        // `ERROR:` reason went to the console and the status line as it
        // came, of any length and with any control character (audit
        // 2026-10-22, PX-51's rule).
        let (_depth, tx, mut inbound) = pair();
        let long = format!("ERROR: \u{1b}[2J{}", "x".repeat(1000));
        tx.send(WsMessage::Text(long));
        tx.send(WsMessage::Close(WsClose {
            code: 1006,
            reason: String::new(),
        }));
        drop(tx);
        match inbound.recv_exact(1).now_or_never().unwrap() {
            Err(RdpError::Io(msg)) => {
                assert!(msg.starts_with("proxy error: \\u{1b}[2J"), "{msg}");
                assert!(msg.len() < 260, "{} bytes", msg.len());
            }
            other => panic!("proxy reason lost: {other:?}"),
        }
    }

    #[test]
    fn a_proxy_error_text_frame_is_the_reason_of_a_reasonless_close() {
        // The order the browser dispatches them in against today's proxy:
        // the bytes so far, the `ERROR:` text, then a 1006 close with no
        // reason once the proxy has dropped the socket.
        let (_depth, tx, mut inbound) = pair();
        push(&tx, &[1]);
        tx.send(WsMessage::Text("ERROR: missing ?target=host:port".into()));
        tx.send(WsMessage::Close(WsClose {
            code: 1006,
            reason: String::new(),
        }));
        drop(tx);
        assert_eq!(inbound.recv_exact(1).now_or_never().unwrap().unwrap(), [1]);
        for _ in 0..2 {
            match inbound.recv_exact(1).now_or_never().unwrap() {
                Err(RdpError::Io(msg)) => {
                    assert_eq!(msg, "proxy error: missing ?target=host:port");
                }
                other => panic!("proxy reason lost: {other:?}"),
            }
        }
    }

    #[test]
    fn the_pages_own_refusal_ends_the_stream_in_its_own_words() {
        // The bytes before it stay readable; the read that runs out reports
        // the reason as it is, not as a proxy's error, and so does every
        // read after it. The refusal carries no stream bytes.
        let (traffic, tx, mut inbound) = pair();
        push(&tx, &[1, 2]);
        tx.refuse("not a policy frame".into());
        assert_eq!(traffic.bytes_in(), 2);
        assert_eq!(
            inbound.recv_exact(2).now_or_never().unwrap().unwrap(),
            [1, 2]
        );
        for _ in 0..2 {
            match inbound.recv_exact(1).now_or_never().unwrap() {
                Err(RdpError::Io(msg)) => assert_eq!(msg, "not a policy frame"),
                other => panic!("the refusal lost: {other:?}"),
            }
        }
        assert!(matches!(
            inbound.recv_some().now_or_never().unwrap(),
            Err(RdpError::Io(_))
        ));
    }

    #[test]
    fn a_text_frame_that_is_no_proxy_error_changes_nothing() {
        let (_depth, tx, mut inbound) = pair();
        tx.send(WsMessage::Text("hello".into()));
        push(&tx, &[7]);
        tx.send(WsMessage::Close(WsClose {
            code: 1005,
            reason: String::new(),
        }));
        assert_eq!(inbound.recv_exact(1).now_or_never().unwrap().unwrap(), [7]);
        assert!(matches!(
            inbound.recv_exact(1).now_or_never().unwrap(),
            Err(RdpError::Closed)
        ));
    }

    #[test]
    fn a_close_frame_turns_every_later_read_into_its_reason() {
        // The close event arrives after the last data message and before
        // the sender is dropped, the order the browser dispatches them in.
        // Bytes that arrived before it stay readable; the read that runs
        // out reports the proxy's reason, and so does every read after it.
        let (_depth, tx, mut inbound) = pair();
        push(&tx, &[1]);
        tx.send(WsMessage::Close(WsClose {
            code: 1011,
            reason: "upstream gone".into(),
        }));
        drop(tx);
        assert_eq!(inbound.recv_exact(1).now_or_never().unwrap().unwrap(), [1]);
        for _ in 0..2 {
            match inbound.recv_exact(1).now_or_never().unwrap() {
                Err(RdpError::Io(msg)) => {
                    assert_eq!(
                        msg,
                        "websocket closed with code 1011 (internal error): upstream gone"
                    );
                }
                other => panic!("proxy reason lost: {other:?}"),
            }
        }
    }

    #[test]
    fn a_zero_length_read_never_touches_the_channel() {
        let (_depth, _tx, mut inbound) = pair();
        let got = inbound.recv_exact(0).now_or_never().unwrap().unwrap();
        assert!(got.is_empty());
        let (_depth, tx, mut inbound) = pair();
        drop(tx);
        assert!(inbound.recv_exact(0).now_or_never().unwrap().is_ok());
    }

    #[test]
    fn empty_chunks_are_harmless() {
        let (_depth, tx, mut inbound) = pair();
        push(&tx, &[]);
        push(&tx, &[]);
        push(&tx, &[7]);
        assert_eq!(inbound.recv_exact(1).now_or_never().unwrap().unwrap(), [7]);
    }
}

#[cfg(test)]
mod notes {
    use super::{
        note_message, note_text, send_note, NoteKind, NoteOutbound, Outbound, Traffic,
        NOTE_MAX_BYTES,
    };
    use remo_core::RdpError;
    use std::cell::RefCell;

    /// A socket that records the Text messages it is handed.
    #[derive(Default)]
    pub(super) struct Notes {
        pub(super) closed: bool,
        pub(super) throws: bool,
        pub(super) sent: RefCell<Vec<String>>,
    }

    impl Outbound for Notes {
        fn is_open(&self) -> bool {
            !self.closed
        }

        fn send_message(&self, _bytes: &[u8]) -> Result<(), RdpError> {
            panic!("a note is never bytes");
        }
    }

    impl NoteOutbound for Notes {
        fn send_text(&self, text: &str) -> Result<(), RdpError> {
            if self.throws {
                return Err(RdpError::Io("InvalidStateError".into()));
            }
            self.sent.borrow_mut().push(text.to_owned());
            Ok(())
        }
    }

    #[test]
    fn a_note_goes_as_one_text_message_with_its_prefix() {
        let socket = Notes::default();
        send_note(
            &socket,
            NoteKind::End,
            "the connection before ended after 25.9 min",
        )
        .unwrap();
        assert_eq!(
            *socket.sent.borrow(),
            ["NOTE: the connection before ended after 25.9 min"]
        );
    }

    #[test]
    fn a_debug_line_goes_with_its_own_prefix_cut_as_a_note_is() {
        let socket = Notes::default();
        send_note(
            &socket,
            NoteKind::Debug,
            "window 844 × 290 at 2.625x, visual 844 × 290 at 0,0 scale 1",
        )
        .unwrap();
        assert_eq!(
            *socket.sent.borrow(),
            ["DEBUG: window 844 × 290 at 2.625x, visual 844 × 290 at 0,0 scale 1"]
        );
        assert_eq!(note_message(NoteKind::Ping, "42"), "PING: 42");
        let ragged = format!("{}€", "a".repeat(298));
        assert_eq!(
            note_message(NoteKind::Debug, &ragged),
            format!("DEBUG: {}", "a".repeat(298))
        );
    }

    #[test]
    fn a_long_note_is_cut_to_300_bytes_at_a_character_boundary() {
        assert_eq!(NOTE_MAX_BYTES, 300);
        let ascii = "a".repeat(400);
        assert_eq!(note_text(&ascii).len(), 300);
        // 'é' is two bytes, so 150 of them fill 300 exactly and 151 go
        // past; '€' is three, and 100 fill it.
        assert_eq!(note_text(&"é".repeat(151)), "é".repeat(150));
        assert_eq!(note_text(&"€".repeat(101)), "€".repeat(100));
        // One byte short of a whole character: the character goes.
        let ragged = format!("{}€", "a".repeat(298));
        assert_eq!(note_text(&ragged), "a".repeat(298));
        assert_eq!(
            note_message(NoteKind::End, &ragged),
            format!("NOTE: {}", "a".repeat(298))
        );
        assert_eq!(note_text("short"), "short");
    }

    #[test]
    fn a_socket_that_is_not_open_is_sent_no_note_and_nothing_is_counted() {
        let socket = Notes {
            closed: true,
            ..Notes::default()
        };
        let traffic = Traffic::default();
        send_note(&socket, NoteKind::End, "x").expect("no error to a socket that is going");
        assert!(socket.sent.borrow().is_empty());
        assert_eq!(traffic.bytes_out(), 0);
        let open = Notes::default();
        send_note(&open, NoteKind::Debug, "x").unwrap();
        assert_eq!(traffic.bytes_out(), 0, "a note is not traffic");
    }

    #[test]
    fn what_the_socket_threw_comes_back() {
        let socket = Notes {
            throws: true,
            ..Notes::default()
        };
        assert!(matches!(
            send_note(&socket, NoteKind::End, "x"),
            Err(RdpError::Io(_))
        ));
    }
}

// Native only: proptest is a native dev-dependency (it pulls `wait-timeout`,
// which has no wasm32 backend).
#[cfg(all(test, not(target_arch = "wasm32")))]
mod props {
    use super::{
        note_message, note_text, route_text, NoteKind, TextRoute, MAX_STEP_CHARS, NOTE_MAX_BYTES,
    };
    use proptest::prelude::*;

    proptest! {
        /// Whatever the page writes, the note is its longest prefix within
        /// 300 bytes that ends on a character, behind the prefix.
        #[test]
        fn any_note_is_its_text_cut_at_a_character_within_300_bytes(text in any::<String>()) {
            let cut = note_text(&text);
            prop_assert!(cut.len() <= NOTE_MAX_BYTES);
            prop_assert!(text.starts_with(cut));
            if cut.len() < text.len() {
                let next = text[cut.len()..].chars().next().unwrap();
                prop_assert!(cut.len() + next.len_utf8() > NOTE_MAX_BYTES);
            }
            prop_assert_eq!(note_message(NoteKind::End, &text), format!("NOTE: {cut}"));
            prop_assert_eq!(note_message(NoteKind::Debug, &text), format!("DEBUG: {cut}"));
        }

        /// Whatever the proxy sends, a step line is at most 200 characters
        /// before escaping (so at most six times that after, `\u{9f}` being
        /// the longest escape of a control character), and carries no
        /// control character but TAB; anything else is queued unchanged.
        #[test]
        fn any_text_routes_without_panic_and_a_step_is_bounded_and_clean(
            text in any::<String>(),
            step in any::<bool>(),
        ) {
            let text = if step { format!("STEP:{text}") } else { text };
            match route_text(text.clone()) {
                TextRoute::Pong(number) => {
                    let digits = text.strip_prefix("PONG: ");
                    prop_assert_eq!(digits.and_then(|d| d.parse().ok()), Some(number));
                }
                TextRoute::Step(line) => {
                    prop_assert!(text.starts_with("STEP:"));
                    prop_assert!(!line.is_empty());
                    prop_assert!(line.chars().count() <= MAX_STEP_CHARS * 6);
                    prop_assert!(line.chars().all(|c| c == '\t' || !c.is_control()));
                }
                TextRoute::Blank => {
                    prop_assert!(text.starts_with("STEP:") || text.starts_with("PONG: "));
                }
                TextRoute::Queue(queued) => {
                    prop_assert!(!text.starts_with("STEP:"));
                    prop_assert_eq!(queued, text);
                }
            }
        }
    }
}
