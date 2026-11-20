//! `WsTransport`: core's `Transport` over a browser WebSocket, with the
//! browser's own TLS to the RDP server inside it
//! (`docs/design/2026-10-09-browser-tls.md`). The JS glue (handlers, send,
//! close) lives here; the byte queue and the one send are `socket`'s, the
//! TLS is `tunnel::Tunnel`, `start_tls` and the loops that run it over the
//! socket are `tls_io`'s, and where each message the proxy sends goes, its
//! policy frame first, is `policy::FirstMessage`'s.

use crate::link::Link;
use crate::logger::PROXY_TARGET;
use crate::policy::{FirstMessage, Route, NO_POLICY_FRAME};
use crate::query::with_policy_marker;
use crate::socket::{
    describe_close, end_socket, inbound_channel_opening, open_outcome, route_text, send_raw,
    wait_open, Attached, CloseSocket, DetachHandlers, Held, Inbound, InboundTx, NoteOutbound,
    Outbound, TextRoute, Traffic, WsClose, WsMessage, WsOpenEvent,
};
use crate::timer;
use crate::tls_io;
use crate::tunnel::Tunnel;
use crate::webcrypto::WebCrypto;
use async_trait::async_trait;
use futures_channel::oneshot;
use js_sys::{ArrayBuffer, Uint8Array};
use remo_core::protocol::Transport;
use remo_core::RdpError;
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;
use wasm_bindgen::prelude::*;
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};

/// The one-shot that resolves `WsTransport::connect`, shared by the socket's
/// open, close and error handlers so whichever fires first takes it.
type OpenSender = Rc<Cell<Option<oneshot::Sender<Result<(), String>>>>>;

/// The proxy's first message and what became of it: the socket's
/// `onmessage` routes every binary message through it, and `start_tls`
/// takes the policy frame from it. Shared with the handler the way the
/// sender is, since the handler outlives every call into it.
type FirstSlot = Rc<RefCell<FirstMessage>>;

/// The `Closure`s the socket calls into. They are owned by an `Attached`
/// (never loose) so the JS side is always detached before they are freed.
/// The open and error handlers are kept here too, although the socket only
/// ever calls them before it opens: forgetting them instead leaked one
/// closure per connection attempt, and the error handler's `WebSocket`
/// clone kept the dead socket alive with it (WASM-12).
struct WsHandlers {
    _onopen: Closure<dyn FnMut(JsValue)>,
    _onerror: Closure<dyn FnMut(JsValue)>,
    _onmessage: Closure<dyn FnMut(MessageEvent)>,
    _onclose: Closure<dyn FnMut(CloseEvent)>,
    /// The socket's place among those the panic hook closes, given back
    /// with the handlers, after the detach, whichever way they go.
    _held: HeldSocket,
}

thread_local! {
    /// Every socket a `WsTransport` holds while its handlers are on it,
    /// opening or open: what [`abandon_sockets`] closes after a panic. The
    /// wasm is single-threaded, so a thread-local is the one place it lives.
    static HELD: RefCell<Held<WebSocket>> = RefCell::new(Held::default());
}

/// A socket's place in [`HELD`], kept by its [`WsHandlers`].
struct HeldSocket(u64);

impl HeldSocket {
    fn hold(ws: &WebSocket) -> Self {
        HeldSocket(HELD.with(|held| held.borrow_mut().hold(ws.clone())))
    }
}

impl Drop for HeldSocket {
    fn drop(&mut self) {
        // Never a panic in a destructor: with the registry borrowed, or the
        // thread going away, the entry stays, naming a socket already closed
        // with its handlers off, which an abandon would close again for
        // nothing.
        let _ = HELD.try_with(|held| {
            if let Ok(mut held) = held.try_borrow_mut() {
                held.release(self.0);
            }
        });
    }
}

/// Take the handlers off every socket a `WsTransport` holds and close it:
/// the panic hook's, which runs once before a panic aborts the wasm, and no
/// `Drop` after it (`panic_hook`, R1-56). The proxy gets each session's slot
/// back at once, and no message reaches the wasm again. The answer is how
/// many it closed. A registry the panic came in the middle of changing is
/// left as it is, since a second panic inside the hook would abort the
/// hook there.
pub fn abandon_sockets() -> usize {
    HELD.try_with(|held| {
        held.try_borrow_mut()
            .map_or(0, |mut held| held.abandon_all())
    })
    .unwrap_or(0)
}

impl DetachHandlers for WebSocket {
    fn detach_handlers(&self) {
        self.set_onopen(None);
        self.set_onerror(None);
        self.set_onmessage(None);
        self.set_onclose(None);
    }
}

/// The text of a JS error for the page and the logs: a string as is, an
/// `Error` (a `DOMException` included, whose prototype is `Error`'s, WebIDL
/// 3.14.1) as `name: message`, and anything else as its `toString()`. Never
/// the Debug form, `JsValue(SyntaxError: ...)`, which reads as this crate's
/// internals rather than as the browser's reason (WASM-09, BR-22).
pub fn js_error_text(e: &JsValue) -> String {
    if let Some(text) = e.as_string() {
        return text;
    }
    if let Some(error) = e.dyn_ref::<js_sys::Error>() {
        return format!(
            "{}: {}",
            String::from(error.name()),
            String::from(error.message())
        );
    }
    js_sys::Object::from(e.clone())
        .to_string()
        .as_string()
        .unwrap_or_else(|| "an error the browser did not describe".into())
}

/// `opening`'s socket, or the text the page shows when it failed or `delay`
/// passed first; the loser is dropped, which closes a socket still
/// CONNECTING (BR-2).
///
/// # Errors
///
/// What `opening` failed with, as [`js_error_text`] reads it, or the
/// timer's `timed out after ... waiting for the proxy to open the
/// connection`.
pub async fn opened_within<T>(
    delay: Duration,
    opening: impl Future<Output = Result<T, JsValue>>,
) -> Result<T, String> {
    match timer::with_timeout(delay, opening).await {
        Some(Ok(opened)) => Ok(opened),
        Some(Err(e)) => Err(js_error_text(&e)),
        None => Err(timer::timed_out(OPEN_STEP, delay)),
    }
}

/// The step the open timeout names, which the page and
/// [`EndStatus`](crate::events::EndStatus) read as a connection lost on the
/// way.
pub const OPEN_STEP: &str = "waiting for the proxy to open the connection";

impl CloseSocket for WebSocket {
    fn close_socket(&self) {
        let _ = self.close();
    }
}

impl Outbound for WebSocket {
    fn is_open(&self) -> bool {
        self.ready_state() == WebSocket::OPEN
    }

    fn send_message(&self, bytes: &[u8]) -> Result<(), RdpError> {
        let arr = Uint8Array::from(bytes);
        self.send_with_array_buffer(&arr.buffer())
            .map_err(|e| RdpError::Io(js_error_text(&e)))
    }
}

// Text alone, through the browser's `send_with_str`: a note can never be
// bytes (docs/design/2026-10-21-end-reports.md).
impl NoteOutbound for WebSocket {
    fn send_text(&self, text: &str) -> Result<(), RdpError> {
        self.send_with_str(text)
            .map_err(|e| RdpError::Io(js_error_text(&e)))
    }
}

/// One connection of a session: a browser `WebSocket` to the proxy, its
/// four handlers, the queue they feed, and, from `start_tls` on, the TLS
/// to the RDP server that the proxy relays without reading.
///
/// Core drives it through `Transport`. `send` is synchronous underneath --
/// `WebSocket.send` hands the bytes to the browser and returns -- which is
/// the trait's "commit in the first poll and never park" contract, and what
/// lets the session loop drop a `recv_event` future for input without
/// losing a write. With the tunnel in place a `send` encrypts first, and a
/// `recv_exact` is `tls_io::read_exact`, which feeds the tunnel each chunk
/// it awaits and sends what the tunnel owes after that one await with no
/// await between, so a dropped future loses no byte.
///
/// `Drop` sends the server a close_notify, or the fatal alert a refused
/// record left queued, best effort, then closes the socket, and the
/// `Attached` inside then takes the handlers off it. That order is the
/// point of the type: a handler freed while still attached is the "closure
/// invoked recursively or after being dropped" throw the browser raises
/// when the queued `close` event lands (WASM-02). The page's
/// `controller.free()` is what starts that chain.
///
/// A session can hold more than one of these one after another: a server
/// redirection drops this one and opens the next to the same proxy URL,
/// which gets the proxy's frame for that connection and does a full
/// handshake of its own.
pub struct WsTransport {
    attached: Attached<WebSocket, WsHandlers>,
    inbound: Inbound,
    /// The router `onmessage` sends every binary message through, shared
    /// with it: it holds whether the first message has come and whether it
    /// was refused, and the proxy's policy frame until `start_tls` takes
    /// it. The frame is kept out of the byte queue because core reads the
    /// Connection Confirm before it starts TLS, and the frame is not part
    /// of that stream.
    first: FirstSlot,
    /// The browser's TLS to the RDP server, from `start_tls` on. Before it
    /// the X.224 exchange crosses the socket in clear, as the proxy relays
    /// it; after it every byte either way is a TLS record.
    tunnel: Option<Tunnel>,
    /// The session's meter, shared with the controller the page holds.
    /// Inbound bytes are counted where they are queued (`InboundTx`);
    /// [`send_raw`] is the matching single place for outbound ones.
    traffic: Traffic,
    /// The session's link, shared with the controller: told when this
    /// socket opens and which policy its handshake ran under, which a
    /// redirect's login reads (D3 of
    /// docs/design/2026-10-21-rejoin-after-a-drop.md), and the page's notes
    /// go on this socket while it is the session's.
    link: Link,
    /// The number `link` gave this socket, which its end hands back.
    socket_number: u64,
    /// Whether the line saying who decrypted the server's records was
    /// written: the end runs from `close` and again from `Drop`.
    counted: bool,
}

impl Drop for WsTransport {
    fn drop(&mut self) {
        // `attached` detaches the handlers when it drops right after this
        // (`end_socket`, whose order the socket tests hold).
        self.end();
    }
}

impl WsTransport {
    fn ws(&self) -> &WebSocket {
        self.attached.socket()
    }

    /// [`WsTransport::connect`] under core's `CONNECT_TIMEOUT`: how every
    /// socket of a session is opened, the first login's and every
    /// redirect's, so that a proxy that accepts the TCP connection and then
    /// stalls does not leave the page connecting for ever (WASM-14).
    /// `tests/wasm_one_verifier.rs` fails if a socket is opened any other way.
    ///
    /// # Errors
    ///
    /// The text the page shows: why the socket did not open, or that the
    /// deadline passed first ([`opened_within`]).
    /// How long the open took is logged at `debug` for the card's Details,
    /// by the page's monotonic clock. The URL is not: the page says it.
    pub async fn open(url: &str, traffic: &Traffic, link: &Link) -> Result<Self, String> {
        let clock = crate::session::page_clock();
        let started = clock();
        let opened = opened_within(
            remo_core::CONNECT_TIMEOUT,
            Self::connect(url, traffic, link),
        )
        .await?;
        let took = clock().saturating_sub(started);
        log::debug!("websocket to the proxy open in {} ms", took.as_millis());
        Ok(opened)
    }

    /// Open a WebSocket to `url` and wait until it's open, counting what it
    /// queues into `traffic`, the gauge the page reads (see [`Traffic`]),
    /// and telling `link` of it and of its handshake.
    ///
    /// `url` is the page's `ws://`/`wss://` proxy URL with its
    /// `?target=host:port`; the scheme has to match the page's own origin,
    /// which `wsUrlFor` in `static/input.mjs` decides before anything gets
    /// here. The page's version marker goes on here, the one place every
    /// socket of a session is opened, a redirect's included, so that the
    /// proxy can refuse a page from an older build in words it shows
    /// ([`with_policy_marker`], BT-W3). There is no deadline inside: a
    /// proxy that accepts the TCP connection and then says nothing waits
    /// forever, so every socket of a session is opened through
    /// [`WsTransport::open`], which puts core's deadline on it (WASM-14).
    ///
    /// # Errors
    ///
    /// The `DOMException` from `new WebSocket` for a URL the browser will
    /// not take -- a bad scheme, or a `ws://` one from an `https://` page,
    /// which is a mixed-content block. Otherwise a string `JsValue`
    /// carrying [`wait_open`]'s reason: the socket closed or errored
    /// before it opened. The browser tells script nothing about why an
    /// upgrade was refused, so a 403 from the origin check and a 503 from
    /// the session ceiling arrive here as the same "closed before open".
    pub async fn connect(url: &str, traffic: &Traffic, link: &Link) -> Result<Self, JsValue> {
        let ws = WebSocket::new(&with_policy_marker(url))?;
        ws.set_binary_type(BinaryType::Arraybuffer);

        // Unbounded on purpose: a websocket message is an arbitrary slice of
        // the byte stream (the X.224 exchange, then the TLS records), so
        // dropping one on overflow would desync the session for good, and
        // the browser already buffers the socket without limit, so a bounded
        // channel here gives no backpressure to the proxy. What the queue
        // holds is counted instead, reported once it says the page has
        // fallen behind, and readable by the page through
        // `RdpController::queued_bytes` (WASM-06). Once TLS has started, the
        // queue's sender also cuts each message into the server's records
        // and has the browser's own AES-GCM open them as they arrive
        // (docs/design/2026-11-20-records-decrypted-by-the-browser.md).
        let (raw_tx, inbound) = inbound_channel_opening(traffic, Box::new(WebCrypto::new()));
        // Wrap in Rc<RefCell<Option>> so onclose can drop the sender,
        // which causes rx.next() to return None and unblock recv().
        let tx: Rc<RefCell<Option<InboundTx>>> = Rc::new(RefCell::new(Some(raw_tx)));
        let first: FirstSlot = Rc::default();

        // The open/close/error handlers share one sender so whichever fires
        // first resolves `connect` (see `open_outcome`).
        let (open_tx, open_rx) = oneshot::channel::<Result<(), String>>();
        let open_tx: OpenSender = Rc::new(Cell::new(Some(open_tx)));
        let resolve_open = |cell: &OpenSender, event: WsOpenEvent| {
            if let Some(tx) = cell.take() {
                let _ = tx.send(open_outcome(event));
            }
        };

        // onopen
        let open_tx_open = open_tx.clone();
        let onopen = Closure::once(move |_: JsValue| {
            resolve_open(&open_tx_open, WsOpenEvent::Open);
        });
        ws.set_onopen(Some(onopen.as_ref().unchecked_ref()));

        // onerror
        let ws2 = ws.clone();
        let open_tx_error = open_tx.clone();
        let onerror = Closure::wrap(Box::new(move |_: JsValue| {
            log::error!("WebSocket error");
            resolve_open(&open_tx_error, WsOpenEvent::Error);
            let _ = ws2.close();
        }) as Box<dyn FnMut(JsValue)>);
        ws.set_onerror(Some(onerror.as_ref().unchecked_ref()));

        // onmessage — every binary message goes where `FirstMessage` says:
        // the first, the proxy's policy frame, to the slot, and every later
        // one to the queue for the protocol task. The frame is checked here
        // and not at `start_tls` because core reads the Connection Confirm
        // first: a proxy from an older build sends the CC as its first
        // message, and it ends the stream here, with the error naming the
        // frame, rather than one PDU later with an X.224 error about its old
        // control frame. The refusal is queued last and the sender dropped
        // with it (`InboundTx::refuse`), so every later read fails with it,
        // in the page's own words. A text frame `STEP: <text>` is one of the
        // proxy's step lines, logged here for the card's Details and never
        // queued (`route_text`). Any other is a pre-PRX-18 proxy's
        // `ERROR: <reason>`, sent before it drops the socket (WASM-09); it
        // is queued so `Inbound` can hand the reason to the read that runs
        // out of bytes, as the proxy's.
        let tx_msg = tx.clone();
        let first_slot = first.clone();
        let link_pong = link.clone();
        let onmessage = Closure::wrap(Box::new(move |e: MessageEvent| {
            let msg = match e.data().dyn_into::<ArrayBuffer>() {
                Ok(ab) => match first_slot.borrow_mut().route(Uint8Array::new(&ab).to_vec()) {
                    Route::Stream(data) => WsMessage::Data(data),
                    Route::Refuse(why) => {
                        if let Some(sender) = tx_msg.borrow_mut().take() {
                            sender.refuse(why);
                        }
                        return;
                    }
                    Route::Frame | Route::Drop => return,
                },
                Err(other) => match other.as_string().map(route_text) {
                    // As it arrives, not when core next reads: the proxy
                    // sends its steps before the frame, while the page is
                    // still waiting for the socket to say anything.
                    Some(TextRoute::Step(line)) => {
                        log::info!(target: PROXY_TARGET, "{line}");
                        return;
                    }
                    // The proxy's answer to the page's ping, timed by the
                    // event's own time stamp, which is on the clock the
                    // ping was sent by (`performance.now()`, HR-Time 3).
                    Some(TextRoute::Pong(number)) => {
                        link_pong.pong(number, e.time_stamp());
                        return;
                    }
                    Some(TextRoute::Queue(text)) => WsMessage::Text(text),
                    Some(TextRoute::Blank) | None => return,
                },
            };
            if let Some(ref sender) = *tx_msg.borrow() {
                sender.send(msg);
            }
        }) as Box<dyn FnMut(MessageEvent)>);
        ws.set_onmessage(Some(onmessage.as_ref().unchecked_ref()));

        // onclose — queue the close code and reason behind the data that
        // came before it, then drop the sender so rx.next().await returns
        // None. What the close means for the session is decided where it
        // is read (`close_error`), which also knows the proxy's error text;
        // here it is only logged (WASM-09).
        let tx_close = tx.clone();
        let open_tx_close = open_tx.clone();
        // The link records the close of the session's current socket, for
        // the kind of end the page is told (`EndStatus`, D-7); this socket's
        // number is known once `socket_opened` has given it, below.
        let link_close = link.clone();
        let number_cell = Rc::new(Cell::new(0u64));
        let number_close = number_cell.clone();
        let onclose = Closure::wrap(Box::new(move |e: CloseEvent| {
            let close = WsClose {
                code: e.code(),
                reason: e.reason(),
            };
            log::debug!("{}", describe_close(&close));
            link_close.peer_closed(number_close.get(), &close);
            resolve_open(&open_tx_close, WsOpenEvent::Close);
            if let Some(sender) = tx_close.borrow_mut().take() {
                sender.send(WsMessage::Close(close));
            }
        }) as Box<dyn FnMut(CloseEvent)>);
        ws.set_onclose(Some(onclose.as_ref().unchecked_ref()));

        // From here on the closures live in the guard, so a close or error
        // before open (proxy down, tunnel gone during a redirect) detaches
        // them on the way out instead of leaving the queued `close` event a
        // freed closure to call. The socket is held for the panic hook as
        // long as they are on it.
        let held = HeldSocket::hold(&ws);
        let attached = Attached::new(
            ws,
            WsHandlers {
                _onopen: onopen,
                _onerror: onerror,
                _onmessage: onmessage,
                _onclose: onclose,
                _held: held,
            },
        );
        let attached = wait_open(attached, open_rx)
            .await
            .map_err(|e| JsValue::from_str(&e))?;
        let socket_number = link.socket_opened(Box::new(attached.socket().clone()));
        number_cell.set(socket_number);

        Ok(WsTransport {
            attached,
            inbound,
            first,
            tunnel: None,
            traffic: traffic.clone(),
            link: link.clone(),
            socket_number,
            counted: false,
        })
    }

    /// Send the server a close_notify, or the fatal alert a refused record
    /// left queued, best effort, once (the tunnel hands back nothing after
    /// the first time), then close the socket ([`end_socket`]).
    fn end(&mut self) {
        self.link.socket_closed(self.socket_number);
        if let (false, Some(tunnel)) = (self.counted, &self.tunnel) {
            self.counted = true;
            let decrypted = tunnel.decrypted();
            if decrypted.by_browser > 0 || decrypted.by_ring > 0 {
                log::debug!(
                    "{} of the server's AES-GCM records decrypted by the browser, {} by ring",
                    decrypted.by_browser,
                    decrypted.by_ring
                );
            }
        }
        let owed = self.tunnel.as_mut().map(Tunnel::close);
        end_socket(self.attached.socket(), &self.traffic, owed);
    }
}

#[async_trait(?Send)]
impl Transport for WsTransport {
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        if let Some(tunnel) = self.tunnel.as_mut() {
            let records = tunnel.write(data)?;
            return send_raw(self.ws(), &self.traffic, &records);
        }
        send_raw(self.ws(), &self.traffic, data)
    }

    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        let Some(tunnel) = self.tunnel.as_mut() else {
            return self.inbound.recv_exact(n).await;
        };
        // The fields one by one, so the sink can hold the socket and the
        // meter while the loop holds the queue and the tunnel.
        let (ws, traffic) = (self.attached.socket(), &self.traffic);
        tls_io::read_exact(&mut self.inbound, tunnel, n, &mut |bytes| {
            send_raw(ws, traffic, bytes)
        })
        .await
    }

    async fn close(&mut self) {
        self.end();
    }

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        // Core has read the Connection Confirm by now, so a binary message
        // has arrived, and the first one went to the slot or ended the
        // stream; an empty slot can only be a second call, and is told
        // what the first message was not.
        let Some(frame) = self.first.borrow_mut().take_frame() else {
            return Err(RdpError::Io(NO_POLICY_FRAME.into()));
        };
        let (ws, traffic) = (self.attached.socket(), &self.traffic);
        let (tunnel, key) = tls_io::start_tls(&mut self.inbound, &frame, &mut |bytes| {
            send_raw(ws, traffic, bytes)
        })
        .await?;
        self.link.handshake_done(tunnel.kind());
        self.tunnel = Some(tunnel);
        Ok(key)
    }
}
