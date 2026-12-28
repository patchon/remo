//! Browser frontend for remo: a `cdylib` loaded by `static/index.html`
//! that exposes `connect()` and `RdpController` to JS.
//!
//! The crate is split into plain-Rust modules, tested natively with
//! `cargo test -p remo-wasm`, and wasm-bindgen glue that only runs in the
//! browser:
//!
//! - pure: [`query`] (URL parameters), [`socket`] (the inbound byte queue),
//!   [`logger`] (which record goes to the console and which to the page's
//!   step sink),
//!   [`policy`] (where each message the proxy sends goes: its policy frame
//!   first, or the refusal of a first message that is none),
//!   [`tunnel`] (the browser's TLS to the RDP server, `remo_tls`'s
//!   `web::Client` with the plaintext buffer core reads by exact counts),
//!   [`tls_io`] (`start_tls` from the frame to the verified key, and the
//!   handshake and the read loop the transport runs that TLS with, over the
//!   socket's queue and a sink for its records),
//!   [`input`] (the controller and its events), [`link`] (what the
//!   controller shares with the session task and its sockets besides the
//!   meter: the routing token a rejoin carries, the TLS policy a redirect's
//!   RDSTLS depends on, and the socket the page's notes go on),
//!   [`events`] (event routing, redirect budget, task end reasons), [`avc`]
//!   (Annex B to AVCC), [`login`] (the page's request as core's login
//!   options), [`desk`] ("Use all screens": the windows on the desk as
//!   core's display geometry), [`canvas`] (one monitor and A: the one
//!   canvas's desktop as core's display geometry), [`cursors`] (the server's
//!   pointer images as CSS cursors, which the `Desk` makes through it),
//!   [`probe`] (the page's own round trip to the proxy), [`pace`] (how fast a
//!   shared folder's files leave), [`paste`] (a large pasted text, a piece a
//!   task), [`late`] (when a pasted text's last chunk goes), [`ahead`] (the
//!   server's records opened by the browser as they arrive);
//! - glue: [`options`] (the one object `connect()` takes, read off a JS
//!   value, with its pure rules such as the scale tested natively),
//!   [`transport`] (`WsTransport`), [`deliver`] (callbacks into JS),
//!   [`devices`] (a camera, a microphone, USB devices, a printer and a
//!   folder, between core and the page), [`webcrypto`] (the browser's own
//!   AES-GCM), [`cancel`] (the page's cancel of an attempt), [`panic_hook`]
//!   (what a panic does in the browser),
//!   [`timer`] (the browser's clock as a future), [`session`] (the spawned
//!   task), and [`connect`], [`desktop_pixels`], [`desktop_density`],
//!   [`layout_desktop`],
//!   [`clipboard_text_bytes`], [`max_clipboard_text_bytes`],
//!   [`max_clipboard_image_bytes`],
//!   [`console_level`], [`start`], [`set_step_sink`], the [`Desk`] class and the
//!   [`OneCanvas`] class here.
//!
//! # Browser tests
//!
//! The glue cannot be reached from `cargo test`, which runs natively, where
//! there is no JS to call into. `tests/*_browser.rs` are `wasm-bindgen-test`
//! suites that run in a real headless browser instead:
//!
//! ```sh
//! PATH=$HOME/.cargo/bin:$PATH REMO_ALLOW_MISSING_ASSETS=1 \
//!     wasm-pack test --headless --firefox remo-wasm
//! ```
//!
//! They are deliberately not part of `make check`: the gate has to keep
//! working on a machine with no browser installed. The native tests and the
//! browser tests are split by `#![cfg(target_arch = "wasm32")]`, so each
//! runner compiles only its own.

// Nothing here is on crates.io, so the audience is this repository and the
// page in static/index.html; what a reader of that page needs -- which JS
// callback an item invokes, which side owns a buffer -- is not in any
// signature, so every public item has to say it.
#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![cfg_attr(
    test,
    allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )
)]

pub mod ahead;
pub mod avc;
#[cfg(feature = "bench")]
pub mod bench;
pub mod cancel;
pub mod canvas;
pub mod cursors;
pub mod deliver;
pub mod desk;
pub mod devices;
pub mod events;
pub mod input;
pub mod late;
pub mod license;
pub mod link;
pub mod logger;
pub mod login;
pub mod options;
pub mod pace;
pub mod panic_hook;
pub mod paste;
pub mod policy;
pub mod probe;
pub mod query;
pub mod session;
pub mod socket;
pub mod timer;
pub mod tls_io;
pub mod transport;
pub mod tunnel;
pub mod webcrypto;

pub use input::RdpController;
pub use query::console_level_from_query;

use futures_channel::oneshot;
use js_sys::{Array, Object, Uint8ClampedArray};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

/// The size of `text` as the clipboard's CF_UNICODETEXT carries it, which
/// is what [`max_clipboard_text_bytes`] holds a text to: core's rule,
/// `unicode_text_len`, so the page measures an offer as core will and keeps
/// no size rule of its own (CLAUDE.md, "A parser of wire data exists
/// once"). UTF-16, a CR before every LF not already after one, the text cut
/// at its first U+0000, and the closing NUL. The page calls it only for a
/// text within its `2 x (length + 1)` bound, since the string is copied
/// into the wasm's memory, which never shrinks.
#[wasm_bindgen]
pub fn clipboard_text_bytes(text: &str) -> usize {
    remo_core::unicode_text_len(text)
}

/// The most a connection's text limit can be, core's
/// `MAX_CLIPBOARD_TEXT_BYTES` (32 MiB): the largest of the sizes the page
/// offers, which a test holds it to.
#[wasm_bindgen]
pub fn max_clipboard_text_bytes() -> usize {
    remo_core::MAX_CLIPBOARD_TEXT_BYTES
}

/// The text limit of a connection that names none, core's
/// `DEFAULT_CLIPBOARD_TEXT_BYTES` (2 MiB): an offer past a session's limit
/// is refused as too large, and a remote copy past it is not copied.
#[wasm_bindgen]
pub fn default_clipboard_text_bytes() -> usize {
    remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES
}

/// The image clipboard's cap each way, core's `MAX_CLIPBOARD_IMAGE_BYTES`
/// (32 MiB): the page refuses a pasted image whose PNG or `width × height ×
/// 4` pixels exceed it before the wasm sees it, and a remote image past it
/// is not copied (D4 and D7 of docs/design/2026-10-17-clipboard-images.md).
#[wasm_bindgen]
pub fn max_clipboard_image_bytes() -> usize {
    remo_core::MAX_CLIPBOARD_IMAGE_BYTES
}

/// The most files one clipboard list may hold either way, core's
/// `MAX_CLIPBOARD_FILES` (1024): the page refuses a larger paste or drop
/// before the wasm sees it (docs/design/2026-10-22-files-through-the-clipboard.md, 4).
#[wasm_bindgen]
pub fn max_clipboard_files() -> usize {
    remo_core::MAX_CLIPBOARD_FILES
}

/// The most bytes one range of a file carries either way, core's
/// `MAX_FILE_RANGE_BYTES` (1 MiB): what `RdpController.fetch_file_range`'s
/// `length` is held to (decision 5), and the most a `file-range` event
/// ever asks the page for, since core FAILs a server's request for more.
#[wasm_bindgen]
pub fn max_file_range_bytes() -> u32 {
    remo_core::MAX_FILE_RANGE_BYTES
}

/// The desktop, in device pixels, that a `width` x `height` desktop in CSS
/// px is at `ratio`, the page's `devicePixelRatio` as it reads it: `{ width,
/// height, scale }`, `scale` a percent and 100 for none, as `connect()`'s
/// `scale` and `request_desktop_size`'s third argument take one. Core's
/// rule, rounded to the nearest device pixel; the page's floor, ceiling and
/// even sides go on top of it ([`canvas::desktop_pixels`]; R2 and R4 of
/// `docs/design/2026-10-02-page-geometry-onto-core.md`).
///
/// # Errors
///
/// A string naming `width` or `height` when it is not a whole number of CSS
/// px.
#[wasm_bindgen]
pub fn desktop_pixels(width: f64, height: f64, ratio: f64) -> Result<Object, JsValue> {
    canvas::desktop_pixels(width, height, ratio)
        .map(|pixels| deliver::object(&canvas::pixels_fields(&pixels)))
        .map_err(|e| JsValue::from_str(&e))
}

/// How many of the display's pixels there are to each pixel of a desktop
/// that looks `width` x `height`, shown whole in a `room_width` x
/// `room_height` CSS px room and enlarged `zoom` times, at `ratio`, the
/// page's `devicePixelRatio` ([`canvas::desktop_density`], core's
/// `shown_density`): the measure a touch screen asks its desktop's density
/// by, the steps and the bounds on top being the page's policy
/// (`docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md`).
///
/// # Errors
///
/// A string naming `width` or `height` when it is not a whole number of
/// pixels, or `room_width` or `room_height` when it is negative or not a
/// finite number.
#[wasm_bindgen]
pub fn desktop_density(
    width: f64,
    height: f64,
    room_width: f64,
    room_height: f64,
    ratio: f64,
    zoom: f64,
) -> Result<f64, JsValue> {
    canvas::desktop_density(width, height, room_width, room_height, ratio, zoom)
        .map_err(|e| JsValue::from_str(&e))
}

/// The desktop the layout `monitors` makes, `{ width, height, parts }`: the
/// union's size, and each monitor's part of it as a server that honours the
/// layout serves it, an array in `onResize`'s shape
/// ([`canvas::layout_desktop`]). `monitors` is an array like `connect()`'s,
/// read by the same reader.
///
/// # Errors
///
/// A string naming `monitors`, or the entry or key of it, that is not a
/// monitor (`options::monitor_requests`), or saying which rule of
/// MS-RDPBCGR 2.2.1.3.6 the layout breaks.
#[wasm_bindgen]
pub fn layout_desktop(monitors: &JsValue) -> Result<Object, JsValue> {
    let monitors = options::monitor_requests(monitors, "layout_desktop", "monitors")
        .map_err(|e| JsValue::from_str(&e))?;
    let layout = canvas::layout_desktop(&monitors).map_err(|e| JsValue::from_str(&e))?;
    let out = deliver::object(&canvas::layout_fields(&layout));
    deliver::set(&out, "parts", &deliver::part_array(&layout.parts).into());
    Ok(out)
}

/// Runs once, from the page's `init()`, before anything calls [`connect`].
///
/// Not named `main`: `#[wasm_bindgen(start)]` exports the function under its
/// Rust name, and a `main` export from this rlib collides with the one every
/// `wasm-bindgen-test` harness exports, which made the crate impossible to
/// test in a browser. The page never names it -- `init()` calls the start
/// function for you -- so the name is ours to choose.
///
/// The panic hook goes in first, so a panic anywhere after it closes every
/// socket and says where it happened ([`panic_hook`], R1-56);
/// `tests/panic_hook.rs` holds it there.
#[wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(panic_hook::on_panic));
    let query = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default();
    let level = console_level_from_query(&query);
    logger::install(level);
    log::info!(
        "remo wasm client: console log level {level} (set with ?log=trace|debug|info|warn|error)"
    );
}

/// The console's level, as `?log=` set it at start-up: `"off"`, `"error"`,
/// `"warn"`, `"info"`, `"debug"` or `"trace"`. The page writes its own lines
/// to the console at that level too, and to Debug whatever it is
/// (`docs/design/2026-10-29-one-log.md`), so `?log=` is read once, here.
#[wasm_bindgen]
pub fn console_level() -> String {
    logger::console_level().as_str().to_ascii_lowercase()
}

/// Hands the page every log record of `remo_core`, `remo_tls` and
/// `remo_wasm` at `debug` or above, and the proxy's step lines, for the
/// card's Details (`docs/design/2026-10-19-connect-details.md`). Called once,
/// at start-up.
///
/// `sink` is called as `sink(level, source, text)`: `level` is `"error"`,
/// `"warn"`, `"info"` or `"debug"`, never `trace`; `source` is `"core"`,
/// `"tls"`, `"wasm"` or `"proxy"`; `text` is the record's message, its
/// control characters but LF and TAB escaped. A sink that throws is
/// ignored. While one is set the log facade formats `debug` records
/// whatever `?log=` says; the console still shows only what `?log=` asks
/// for.
///
/// # Errors
///
/// A string when `sink` is neither a function nor `null` or `undefined`,
/// which remove the sink.
#[wasm_bindgen]
pub fn set_step_sink(sink: JsValue) -> Result<(), JsValue> {
    if sink.is_null() || sink.is_undefined() {
        logger::set_sink(None);
        return Ok(());
    }
    let sink = sink.dyn_into::<js_sys::Function>().map_err(|_| {
        JsValue::from_str("set_step_sink: the sink must be a function, null or undefined")
    })?;
    logger::set_sink(Some(sink));
    Ok(())
}

/// Connect to an RDP host through the proxy.
///
/// Waits for the first login sequence to complete before resolving. If the
/// server later sends a Server Redirection PDU, the spawned task follows it
/// internally (a new WebSocket to the same proxy URL, a fresh login with the
/// redirect's credentials and routing token) while keeping the same input
/// channel and JS callbacks, and reports the transitions through `on_status`.
/// `on_resize(width, height, parts)` reports a server-side desktop size
/// change (ResetGraphics) before the first frame at the new size, so the page
/// sets the canvas size and restarts its decoder; `parts` is each monitor's
/// part of that desktop. Without `monitors` those are the server's monitors,
/// one each and never `null`; with them, one per monitor asked for, `null`
/// for one the server did not serve (see [`session::Callbacks::on_resize`]).
/// `on_status(state, detail)` is called with ("connected", ""),
/// ("redirecting", host), ("stage", name), ("audio", "agreed") and ("audio",
/// "none"), and ("closed", reason, status). The audio pair says whether an
/// audio format is agreed with the server now (core's
/// `RdpEvent::AudioAgreed`, [`events::audio_status`]), only when that
/// changes: each login, a redirect's included, starts with none agreed and
/// unsaid, so the page draws its speaker on only after "agreed", never from
/// `audio` alone (R3-11). ("program", word) says what became of the one
/// program `program` asked for ([`events::program_status`]). `reason` is empty only when the returned
/// `RdpController` was freed (a user disconnect) and every other end of the
/// task names its cause (see `TaskEnd::reason`), and `status` is `{ kind,
/// code, reason }`, the kind of end the page reads its reconnect rule from
/// (`deliver::notify_closed`, `events::EndStatus`; D-7 in
/// docs/audit/2026-10-30-full-review/).
///
/// From JavaScript this is `await connect({ url, domain, user, password,
/// width, height, audio, scale, monitors, rejoin, clipboard,
/// clipboardControls, onBitmap, onH264, onPicture, onAudio, onPointerHide,
/// onPointerCached, onPointerUpdate, onResize, onStatus, onClipboard })` —
/// one object, every key but `monitors` and `rejoin` required, read by
/// [`options::ConnectOptions::from_js`]. It was
/// sixteen positional arguments until 2026-09-22, eight of them functions in
/// a row that nothing could tell apart: names make a swapped pair impossible
/// rather than merely unlikely. The ten callbacks are the fields of
/// [`session::Callbacks`], each documented there with the arguments it is
/// called with. `url` is the page's own
/// `ws(s)://…/ws?target=host:port`; `width` and `height` are the desktop
/// size to ask the server for, in the display's own pixels. `scale` is that
/// display's pixel ratio as a percentage -- 200 on a Retina screen, 100 or 0
/// on an ordinary one, any whole number a `u32` holds, and above 500 asks
/// for 500% (see [`login::login_scale`]) -- and is what stops a desktop of
/// twice the pixels arriving at half the apparent size. It goes out in the
/// login block, so the first frame is already right; the same pair can be
/// changed later over MS-RDPEDISP. `audio` decides whether the session asks for
/// sound at all: `false` names neither audio channel, which is what stops a
/// server capturing the session's audio for a page that will not play it
/// (see `LoginOptions::audio`). It cannot be changed once the session is up,
/// because the channels are negotiated during login. `password` stays in wasm memory for the
/// life of the session, since a redirected reconnect logs in again.
///
/// `clipboard` is `'off'`, which names no clipboard channel at all, or the
/// way text may cross, `'both'`, `'to-remote'`, `'to-local'` or `'paused'`
/// (the channel, nothing crossing it); like `audio`
/// it is fixed at login, though the direction can change mid-session
/// (`RdpController.set_clipboard_direction`). `clipboardControls` is which
/// control characters a remote text loses before `onClipboard` sees it,
/// `'strip'`, `'strip-bidi'` or `'keep'`, spelled as core's
/// `ClipboardControls` spells them, and is required with the clipboard off
/// too, where it does nothing, so a stored mode is never dropped by a key
/// left out (docs/design/2026-09-28-clipboard.md, "wasm"). Images cross
/// under the same switch and direction, never the control characters: a
/// session sharing the clipboard asks core for them, `onClipboard` gets a
/// remote image as `{ kind: 'image', format, bytes, width, height }` with
/// `png`, `rgba`, `jpeg` or `gif` as fresh JS arrays, and the page offers
/// one with `RdpController.share_clipboard_image`, with the pasted file's
/// own type and bytes when it was a JPEG or GIF, held to
/// [`max_clipboard_image_bytes`] (docs/design/2026-10-17-clipboard-images.md,
/// D6). What the remote clipboard holds reaches `onClipboard` too, as `{
/// kind: 'remote-copy', text, image, files, other, intent }` for every list
/// the server announces, fetched or not, `intent` saying it followed the
/// person's key or button, and the server's answer to the page's
/// latest offer as `{ kind: 'offer-answered', ok }`, booleans all
/// (docs/design/2026-10-23-drop-pastes-and-clipboard-summary.md, 3). The
/// server's clipboard starting, its first Monitor Ready of a login, is
/// `{ kind: 'started' }`, until which every offer is `not-ready` (SC-10 of
/// docs/audit/2026-11-16-server-compatibility.md). A
/// server clipboard that starts over, Monitor Ready again as a restarted
/// rdpclip.exe sends it, forgets that offer and the requests for its files
/// waiting on the page, and says so as `{ kind: 'offer-dropped' }` (Q2-10 of
/// docs/audit/2026-11-06-release-review/). The page empties the remote
/// clipboard with `RdpController.clear_remote_clipboard()`, an offer of the
/// empty text reported as `{ kind: 'offer', outcome, ..., clear: true }`
/// (docs/design/2026-10-24-file-transfer-settings.md, 4).
///
/// `rejoin`, when given (`null` and `undefined` are absent), is a
/// `Uint8Array`: the routing token of a session the page lost, as
/// `RdpController.rejoin_token()` handed it over when that session ended.
/// The first login then carries it in place of the user's cookie, with the
/// person's own credential over CredSSP and no RDSTLS (`LoginOptions::rejoin`),
/// and grd hands that session straight back, with no greeter
/// (docs/design/2026-10-21-rejoin-after-a-drop.md, D4). It must be at least
/// one byte and no more than an X.224 Connection Request can carry; anything
/// else is a connect-time error naming `rejoin`. The console's opening line
/// says the connect rejoins, never the token.
///
/// `monitors`, when given, is an array of `{ left, top, width, height,
/// primary, scale }`: where each remote monitor is relative to the primary's
/// corner and how big, in device pixels, and its display's ratio as a percent
/// like `scale` (0 or absent for none). It goes out at login, and again at
/// every redirected login, and it replaces `width`, `height` and `scale`,
/// which are still required and are not used: the desktop asked for is the
/// monitors' union, at the primary's scale. Two or more are sent as Client
/// Monitor Data only to a server whose RDP_NEG_RSP has
/// EXTENDED_CLIENT_DATA_SUPPORTED, since that block "MUST NOT be sent"
/// otherwise (MS-RDPBCGR 2.2.1.3.6); any other server is asked for the
/// primary alone. One is sent as the single desktop it is, so its login
/// block is the one that desktop always sent. See
/// [`login::LoginRequest::session_login`].
///
/// The promise resolves once the *first* login has finished and the session
/// is waiting on the server or the page, not once the session ends:
/// everything after that is reported through `on_status`. A session that
/// ends before it ever waits, its end in the same websocket message as the
/// login's last PDU, is no live session: the promise rejects with the end's
/// text, the one `on_status("closed", ..)` has just given, as for a login
/// that failed (`session::run`, R2-01 in
/// docs/audit/2026-11-06-release-review/). The
/// `RdpController` it resolves to must be freed (`controller.free()`) to
/// end the session; dropping the reference without freeing it leaves the
/// task running and the WebSocket open.
///
/// `signal`, when given (`null` and `undefined` are absent), is the
/// attempt's `AbortSignal`: aborted, by the page's Cancel or a newer
/// Connect, it ends the attempt wherever it is, the socket's open or the
/// first login, closing the socket, and the promise rejects with
/// [`CANCELLED`] once the socket is closed (`cancel`, COR-002). Without
/// one the attempt runs to its end, as every attempt did before the key.
///
/// No example here: every line of this crosses into JS, and a `js_sys` call
/// on a native target aborts the process, so a doctest could not run.
/// `static/index.html` is the worked example.
///
/// # Errors
///
/// A string `JsValue` for the page to show, except where noted: the options
/// object was missing a key, or had one of the wrong type or out of range,
/// and the message names it; `monitors` was not a layout MS-RDPBCGR
/// 2.2.1.3.6 allows, which is found before any socket opens; the
/// WebSocket would not open inside [`remo_core::CONNECT_TIMEOUT`] or failed
/// before it opened (a `DOMException` here, when the URL itself is the
/// problem); the login failed, with core's own message; the session ended
/// before it ever waited, with the end's text; the page aborted
/// `signal` ([`CANCELLED`]); or the session task was dropped before it
/// answered, which should not happen and is reported rather than hidden.
/// A `connect` that returns an error has already closed its socket.
#[wasm_bindgen]
pub async fn connect(options: JsValue) -> Result<RdpController, JsValue> {
    let options::ConnectOptions {
        proxy_url,
        login,
        callbacks,
        cancel,
    } = options::ConnectOptions::from_js(&options).map_err(|e| {
        log::error!("{e}");
        JsValue::from_str(&e)
    })?;
    let text_limit = login.clipboard_text_limit;
    // Before the socket opens: a layout the spec forbids is the page's
    // mistake, and no connection is worth making for it.
    let login = login.session_login().map_err(|e| {
        log::error!("{e}");
        JsValue::from_str(&e)
    })?;
    // The controller is built first: it holds the inbound queue's gauge,
    // which every socket of this session (the first one and any the
    // redirects open) counts into and the page polls (WASM-06).
    let (controller, input_rx) = input::input_channel();
    controller.keep_text_limit(text_limit);
    let queue = controller.traffic();
    // A proxy that accepts the TCP connection and then stalls must not leave
    // the page at "connecting" for ever (WASM-14).
    let link = controller.link();
    // The page's Cancel, or a newer Connect, aborts `signal`: the open and
    // then the first login are raced against it (`cancel`, COR-002).
    let cancelled = cancel::watch(cancel.as_ref());
    futures_util::pin_mut!(cancelled);
    // In a block of its own, so the open's borrows end before the task
    // takes what it borrowed.
    let transport = {
        let opening = transport::WsTransport::open(&proxy_url, &queue, &link);
        futures_util::pin_mut!(opening);
        match futures_util::future::select(opening, cancelled.as_mut()).await {
            futures_util::future::Either::Left((Ok(transport), _)) => transport,
            futures_util::future::Either::Left((Err(msg), _)) => {
                log::error!("{msg}");
                return Err(JsValue::from_str(&msg));
            }
            // The open is dropped here, which closes a socket still
            // CONNECTING (`socket::PendingOpen`) before its handlers come off.
            futures_util::future::Either::Right(((), _)) => {
                log::info!("{CANCELLED}");
                return Err(JsValue::from_str(CANCELLED));
            }
        }
    };

    // The session runs in a spawned task, which has no way to answer the
    // promise this function is; the oneshot is how the first login's result
    // gets back here to resolve or reject it, `Ok` only once the session
    // waits, so a session that ended in the poll its login finished in
    // rejects it (`session::run`). Every later transition goes to the page
    // through `on_status` instead.
    let (login_tx, login_rx) = oneshot::channel::<Result<(), String>>();

    spawn_local(session::run(
        transport,
        proxy_url,
        login,
        input_rx,
        login_tx,
        session::BrowserHost::new(callbacks, queue, link),
    ));

    // A dropped sender means the task ended before it answered, which
    // only a cancel's end does (below); the arm keeps this total rather
    // than leaving the promise unresolved.
    match futures_util::future::select(login_rx, cancelled).await {
        futures_util::future::Either::Left((Ok(Ok(())), _)) => Ok(controller),
        futures_util::future::Either::Left((Ok(Err(msg)), _)) => Err(JsValue::from_str(&msg)),
        futures_util::future::Either::Left((Err(_), _)) => {
            Err(JsValue::from_str("Login task was cancelled"))
        }
        futures_util::future::Either::Right(((), login_rx)) => {
            // Closing the queue is the Disconnect the task honours at its
            // next poll (`session::unless_disconnected`): the login is
            // dropped there, and the transport with it, which closes the
            // socket. The task's answer is awaited so that a `connect` that
            // returns has closed its socket, as its contract says; a login
            // that finished in the same moment is ended by the closed queue
            // at the session's first batch.
            drop(controller);
            let _ = login_rx.await;
            log::info!("{CANCELLED}");
            Err(JsValue::from_str(CANCELLED))
        }
    }
}

/// What `connect` rejects with when the page aborted its `signal`: the
/// person's Cancel, or a newer Connect, which the page's `connectAttempts`
/// drops as a superseded attempt's end.
pub const CANCELLED: &str = "connect cancelled before the login finished";

/// "Use all screens" (C): the page's handle on [`desk::Desk`], its windows
/// as core's display geometry (item 5 of
/// `docs/design/2026-09-25-browser-multi-monitor.md`, and item 6's window
/// mode, `docs/design/2026-09-28-use-all-screens-window.md`, where the tab
/// is an ordinary window rather than fullscreen).
///
/// From JavaScript: `const desk = new Desk({ displays: [{ screen: { left,
/// top, width, height }, view: { ... }, ratio }, ...], primary, matchDensity
/// })`, one display per window in the order the page numbers its views, the
/// tab's first; then `connect({ ..., monitors: desk.monitors() })`, and
/// `desk.set_parts(parts)` from each `onResize`. In the window mode the page
/// calls `desk.view_measured(0, room)` whenever the tab's window has moved,
/// resized or changed inside, and, in item 7
/// (`docs/design/2026-09-29-use-all-screens-follow.md`), `desk.follow(0)`
/// once the window has stopped changing, handing a layout it answers to
/// `controller.request_monitor_layout`; `desk.view_scaled(0)` for its scaled
/// line and `desk.carry(i, width, height)` for where a resized store's old
/// picture goes. Views are numbered as the displays were. The page frees it
/// with `desk.free()` when the session's windows close; every method throws
/// after that, as `RdpController`'s do.
///
/// Every number the page passes is read as it gave it and checked by
/// [`desk::Desk`], and every answer is a fresh object the page owns: the
/// keys are listed by [`desk::monitor_fields`] (`monitors` and `follow`),
/// [`desk::point_fields`], [`cursors::cursor_fields`] and [`desk::rect_fields`]
/// (`view_measured` and `carry`). A `view` argument that is not the index of
/// one of the views throws, naming `view`.
#[wasm_bindgen]
pub struct Desk {
    desk: desk::Desk,
}

#[wasm_bindgen]
impl Desk {
    /// `new Desk({ displays, primary, matchDensity })`: the layout of the
    /// desk the page measured once both windows had settled.
    ///
    /// # Errors
    ///
    /// A string for the page's status line, starting `Desk: ` and naming the
    /// key at fault (`displays[1].view.height`) or the layout rule broken:
    /// a key missing or of the wrong type ([`options::desk_request`]), or a
    /// measurement [`desk::Desk::new`] refuses.
    #[wasm_bindgen(constructor)]
    pub fn new(options: &JsValue) -> Result<Desk, JsValue> {
        let request = options::desk_request(options).map_err(|e| JsValue::from_str(&e))?;
        desk::Desk::new(&request)
            .map(|desk| Desk { desk })
            .map_err(|e| JsValue::from_str(&e))
    }

    /// The layout last asked for, an array of `{ left, top, width, height,
    /// primary, scale }`, scale a percent and 0 for none: `connect()`'s
    /// `monitors` at login, then each layout [`follow`](Self::follow) has
    /// answered.
    pub fn monitors(&self) -> Array {
        monitor_array(&self.desk.monitors())
    }

    /// Item 7: the layout the views' rooms ask for, an array like
    /// [`monitors`](Self::monitors)'s, which the page hands the
    /// controller's `request_monitor_layout`; or `undefined` for nothing to
    /// ask: the tab gone, rooms that make no layout, or no monitor whose
    /// size would change ([`desk::Desk::follow`]). A layout answered is the
    /// layout last asked for from then on.
    ///
    /// # Errors
    ///
    /// A string naming `view` when it is not the index of one of the views
    /// ([`desk::Desk::view_index`]); nothing changes.
    pub fn follow(&mut self, view: &JsValue) -> Result<Option<Array>, JsValue> {
        let view = self.view("follow", view)?;
        Ok(self.desk.follow(view).as_deref().map(monitor_array))
    }

    /// Whether view `view` shows its part at another size than the part's
    /// own, which the page's scaled line asks; `false` for a view with no
    /// part or gone ([`desk::Desk::view_scaled`]).
    ///
    /// # Errors
    ///
    /// A string naming `view` when it is not the index of one of the views.
    pub fn view_scaled(&self, view: &JsValue) -> Result<bool, JsValue> {
        let view = self.view("view_scaled", view)?;
        Ok(self.desk.view_scaled(view))
    }

    /// Where view `view`'s old picture, `width` x `height`, goes in its store
    /// once the store is its part: `{ left, top, width, height }` in the
    /// part's pixels, or `undefined` for a view with no part and a store of
    /// 0 x 0 ([`desk::Desk::carry`]). `width` and `height` are taken as
    /// wasm-bindgen integers, which wrap rather than fail (BR-43); the page
    /// passes its store's own `width` and `height`, which a canvas holds as
    /// unsigned longs set from the wasm's sizes.
    ///
    /// # Errors
    ///
    /// A string naming `view` when it is not the index of one of the views.
    pub fn carry(
        &self,
        view: &JsValue,
        width: u32,
        height: u32,
    ) -> Result<Option<Object>, JsValue> {
        let view = self.view("carry", view)?;
        Ok(self
            .desk
            .carry(view, width, height)
            .map(|r| deliver::object(&desk::rect_fields(r))))
    }

    /// Each view's part of the desktop: `onResize`'s `parts`, as they came.
    ///
    /// # Errors
    ///
    /// A string naming the entry or key that is not a part
    /// ([`options::desk_parts`]); the parts the Desk had are kept.
    pub fn set_parts(&mut self, parts: &JsValue) -> Result<(), JsValue> {
        let parts = options::desk_parts(parts).map_err(|e| JsValue::from_str(&e))?;
        self.desk.set_parts(parts);
        Ok(())
    }

    /// Where a pointer event at CSS position `(x, y)` from view `view`'s
    /// top-left corner lands: `{ view, x, y }`, the view the pointer is over
    /// and the desktop pixel to send, or `undefined` for nowhere
    /// ([`desk::Desk::pointer`]).
    ///
    /// # Errors
    ///
    /// A string naming `view` when it is not the index of one of the views
    /// ([`desk::Desk::view_index`]).
    pub fn pointer(&self, view: &JsValue, x: f64, y: f64) -> Result<Option<Object>, JsValue> {
        let view = self.view("pointer", view)?;
        Ok(self
            .desk
            .pointer(view, x, y)
            .map(|point| deliver::object(&desk::point_fields(point))))
    }

    /// The view that draws a picture whose origin on the desktop is `(x, y)`,
    /// or `undefined` ([`desk::Desk::view_at`]).
    pub fn view_at(&self, x: f64, y: f64) -> Option<u32> {
        self.desk
            .view_at(x, y)
            .and_then(|view| u32::try_from(view).ok())
    }

    /// View `view` closed, left fullscreen, or in the window mode cannot be
    /// shown in its window as it is: no target for the pointer until
    /// [`view_back`](Self::view_back), or until
    /// [`view_measured`](Self::view_measured) places it again.
    ///
    /// # Errors
    ///
    /// A string naming `view` when it is not the index of one of the views;
    /// no view is marked gone.
    pub fn view_gone(&mut self, view: &JsValue) -> Result<(), JsValue> {
        let view = self.view("view_gone", view)?;
        self.desk.view_gone(view);
        Ok(())
    }

    /// View `view` settled again where the Desk last placed it, at login or
    /// by [`view_measured`](Self::view_measured).
    ///
    /// # Errors
    ///
    /// A string naming `view` when it is not the index of one of the views.
    pub fn view_back(&mut self, view: &JsValue) -> Result<(), JsValue> {
        let view = self.view("view_back", view)?;
        self.desk.view_back(view);
        Ok(())
    }

    /// Item 6's window mode: view `view`'s window was moved, resized or
    /// changed inside, and `room`, `{ left, top, width, height }` in CSS px
    /// on the screens, is where its box can go now. The answer is `{ left,
    /// top, width, height }`, the view placed there with its proportions at
    /// login kept, which the page sizes the box by and makes the box's
    /// margins from; or `undefined` for a room it does not fit at 200 CSS
    /// px, after which the view is gone ([`desk::Desk::view_measured`]).
    ///
    /// # Errors
    ///
    /// A string starting `Desk.view_measured: `. Naming `view` when it is
    /// not the index of one of the views, and nothing changes. Otherwise
    /// the view is gone, since its window has changed: naming `room` when it
    /// is not an object, or `room.width` or another of its keys when it is
    /// missing or not a number ([`options::desk_room`]), or not a whole
    /// number of CSS px or a negative side (the `Desk`'s own check of a
    /// rectangle); or saying which rule the view placed there breaks.
    pub fn view_measured(
        &mut self,
        view: &JsValue,
        room: &JsValue,
    ) -> Result<Option<Object>, JsValue> {
        let view = self.view("view_measured", view)?;
        let room = match options::desk_room(room) {
            Ok(room) => room,
            Err(e) => {
                // As for a room the Desk refuses: where the view was no
                // longer holds, whatever the page could not read.
                self.desk.view_gone(view);
                return Err(JsValue::from_str(&e));
            }
        };
        self.desk
            .view_measured(view, &room)
            .map(|placed| placed.map(|r| deliver::object(&desk::rect_fields(r))))
            .map_err(|e| JsValue::from_str(&e))
    }

    /// `onPointerUpdate(index, hotX, hotY, image)`'s image, kept for every
    /// view: `rgba` is the image's pixels, copied by the page with
    /// `image.data.slice()` before this call, since `image` is a view of the
    /// wasm's memory ([`options::pointer_pixels`]).
    ///
    /// # Errors
    ///
    /// A string naming `rgba` when it is not a copy of a `width` x `height`
    /// image; nothing is kept. The integers are taken as wasm-bindgen
    /// integers, which wrap rather than fail (BR-43): the page passes on
    /// exactly what the wasm's `onPointerUpdate` gave it, and a hotspot
    /// outside the image is held inside it further down (BR-7).
    pub fn pointer_update(
        &mut self,
        index: u16,
        hot_x: u32,
        hot_y: u32,
        width: u32,
        height: u32,
        rgba: &JsValue,
    ) -> Result<(), JsValue> {
        let rgba = options::pointer_pixels("Desk.pointer_update", rgba)
            .map_err(|e| JsValue::from_str(&e))?;
        self.desk
            .pointer_update(index, (hot_x, hot_y), width, height, rgba)
            .map_err(|e| JsValue::from_str(&e))
    }

    /// View `view`'s cursor for pointer image `index`: `{ key, width, height,
    /// hotX, hotY, rgba, sharp }` in CSS px, `rgba` a `Uint8ClampedArray` the
    /// page owns and `sharp` the server's own pixels or `null`
    /// ([`cursors::sharp_fields`]), or `undefined` for an image never sent.
    /// `key` changes only when the cursor was made anew, so the page makes
    /// one CSS value per key ([`desk::Desk::cursor`]).
    ///
    /// # Errors
    ///
    /// A string naming `view` when it is not the index of one of the views.
    pub fn cursor(&mut self, view: &JsValue, index: u16) -> Result<Option<Object>, JsValue> {
        let view = self.view("cursor", view)?;
        Ok(self.desk.cursor(view, index).map(cursor_object))
    }

    /// Forget every pointer image, at `onStatus('redirecting')`.
    pub fn clear_pointers(&mut self) {
        self.desk.clear_pointers();
    }
}

impl Desk {
    /// The view `view` names, read as a JS value rather than a `u32`, which
    /// would make `undefined` the tab ([`desk::Desk::view_index`]).
    fn view(&self, method: &str, view: &JsValue) -> Result<usize, JsValue> {
        self.desk
            .view_index(method, view.as_f64())
            .map_err(|e| JsValue::from_str(&e))
    }
}

/// One window and A: the page's handle on [`canvas::OneCanvas`], the one
/// canvas's desktop as core's display geometry, the `Desk`'s sibling for a
/// window with no screens to measure (R1 of
/// `docs/design/2026-10-02-page-geometry-onto-core.md`).
///
/// From JavaScript: `const oneCanvas = new OneCanvas()` at Connect; then
/// `oneCanvas.desktop_shown(canvas.width, canvas.height, desktopRatio)` on
/// every path that leaves the canvas at a size, which answers the CSS size
/// to give its box, and on a touch screen `oneCanvas.fitted(width, height)`
/// with the stage's size, which answers the box that shows it whole;
/// `oneCanvas.pointer(x, y, box, devicePixelRatio)` for
/// each pointer event, `x` and `y` from the box's corner and `box` its
/// `getBoundingClientRect()`; `oneCanvas.pointer_update(...)` from each
/// `onPointerUpdate`, after copying its pixels, and `oneCanvas.cursor(i)`
/// for the cursor to show; and `oneCanvas.clear_pointers()` at a redirect.
/// The page frees it with `oneCanvas.free()` as it frees the `Desk`; every
/// method throws after that.
///
/// Every number the page passes is read as it gave it and checked, and
/// every answer is a fresh object the page owns: the keys are listed by
/// [`canvas::shown_fields`], [`canvas::pixel_fields`] and
/// [`cursors::cursor_fields`].
#[wasm_bindgen]
pub struct OneCanvas {
    canvas: canvas::OneCanvas,
}

#[wasm_bindgen]
impl OneCanvas {
    /// `new OneCanvas()`: a canvas with no desktop on it yet.
    #[wasm_bindgen(constructor)]
    pub fn new() -> OneCanvas {
        OneCanvas {
            canvas: canvas::OneCanvas::new(),
        }
    }

    /// The canvas's store is a `width` x `height` desktop asked at `ratio`,
    /// the `devicePixelRatio` it was asked at: `{ width, height }`, the CSS
    /// size to give the canvas's box, with its fraction
    /// ([`canvas::OneCanvas::desktop_shown`]).
    ///
    /// # Errors
    ///
    /// A string naming `width` or `height` when it is not a whole number of
    /// device pixels a desktop can be ([`canvas::store_side`]); nothing
    /// changes.
    pub fn desktop_shown(
        &mut self,
        width: f64,
        height: f64,
        ratio: f64,
    ) -> Result<Object, JsValue> {
        let who = "OneCanvas.desktop_shown";
        let width = canvas::store_side(who, "width", width).map_err(|e| JsValue::from_str(&e))?;
        let height =
            canvas::store_side(who, "height", height).map_err(|e| JsValue::from_str(&e))?;
        let shown = self.canvas.desktop_shown(width, height, ratio);
        Ok(deliver::object(&canvas::shown_fields(shown)))
    }

    /// The CSS size `{ width, height }` of a box showing the canvas's whole
    /// desktop in a `room_width` x `room_height` CSS px room, its
    /// proportions kept, or `undefined` before
    /// [`desktop_shown`](Self::desktop_shown) ([`canvas::OneCanvas::fitted`]):
    /// one window on a touch screen.
    ///
    /// # Errors
    ///
    /// A string naming `room_width` or `room_height` when it is negative or
    /// not a finite number ([`canvas::room_side`]).
    pub fn fitted(&self, room_width: f64, room_height: f64) -> Result<Option<Object>, JsValue> {
        let who = "OneCanvas.fitted";
        let width =
            canvas::room_side(who, "room_width", room_width).map_err(|e| JsValue::from_str(&e))?;
        let height = canvas::room_side(who, "room_height", room_height)
            .map_err(|e| JsValue::from_str(&e))?;
        Ok(self
            .canvas
            .fitted(width, height)
            .map(|shown| deliver::object(&canvas::shown_fields(shown))))
    }

    /// Where a pointer event at CSS position `(x, y)` from the canvas box's
    /// corner lands: `{ x, y }`, the desktop pixel to send, or `undefined`
    /// before [`desktop_shown`](Self::desktop_shown)
    /// ([`canvas::OneCanvas::pointer`]). `rect` is the box's
    /// `getBoundingClientRect()`, and `ratio` the window's
    /// `devicePixelRatio`.
    ///
    /// # Errors
    ///
    /// A string naming `box`, `box.width` or `box.height` when it is not an
    /// object or the key is missing or not a number
    /// ([`options::canvas_box`]).
    pub fn pointer(
        &self,
        x: f64,
        y: f64,
        rect: &JsValue,
        ratio: f64,
    ) -> Result<Option<Object>, JsValue> {
        let (width, height) = options::canvas_box(rect).map_err(|e| JsValue::from_str(&e))?;
        Ok(self
            .canvas
            .pointer(x, y, width, height, ratio)
            .map(|pixel| deliver::object(&canvas::pixel_fields(pixel))))
    }

    /// `onPointerUpdate(index, hotX, hotY, image)`'s image, kept as it was
    /// sent: `rgba` is the image's pixels, copied by the page with
    /// `image.data.slice()` before this call, since `image` is a view of the
    /// wasm's memory ([`options::pointer_pixels`]).
    ///
    /// # Errors
    ///
    /// A string naming `rgba` when it is not a copy of a `width` x `height`
    /// image; nothing is kept. The integers are taken as wasm-bindgen
    /// integers, which wrap rather than fail (BR-43): the page passes on
    /// exactly what the wasm's `onPointerUpdate` gave it, and a hotspot
    /// outside the image is held inside it further down (BR-7).
    pub fn pointer_update(
        &mut self,
        index: u16,
        hot_x: u32,
        hot_y: u32,
        width: u32,
        height: u32,
        rgba: &JsValue,
    ) -> Result<(), JsValue> {
        let rgba = options::pointer_pixels("OneCanvas.pointer_update", rgba)
            .map_err(|e| JsValue::from_str(&e))?;
        self.canvas
            .pointer_update(index, (hot_x, hot_y), width, height, rgba)
            .map_err(|e| JsValue::from_str(&e))
    }

    /// The cursor for pointer image `index`: `{ key, width, height, hotX,
    /// hotY, rgba, sharp }` in CSS px, `rgba` a `Uint8ClampedArray` the page
    /// owns and `sharp` the server's own pixels or `null`
    /// ([`cursors::sharp_fields`]), or `undefined` for an image never sent.
    /// `key` changes only when the cursor was made anew, so the page makes
    /// one CSS value per key ([`canvas::OneCanvas::cursor`]).
    pub fn cursor(&mut self, index: u16) -> Option<Object> {
        self.canvas.cursor(index).map(cursor_object)
    }

    /// Forget every pointer image, at `onStatus('redirecting')`.
    pub fn clear_pointers(&mut self) {
        self.canvas.clear_pointers();
    }
}

impl Default for OneCanvas {
    fn default() -> Self {
        Self::new()
    }
}

/// A cursor as the page reads one, `{ key, width, height, hotX, hotY, rgba,
/// sharp }`, `sharp` `{ width, height, resolution, rgba }` or `null`: what
/// the `Desk`'s and `OneCanvas`'s `cursor` answer, in one shape because the
/// page turns either into a CSS `cursor` the same way.
fn cursor_object(cursor: &cursors::Cursor) -> Object {
    let out = deliver::object(&cursors::cursor_fields(cursor));
    deliver::set(
        &out,
        "rgba",
        &Uint8ClampedArray::from(cursor.rgba.as_slice()).into(),
    );
    let sharp = match (&cursor.sharp, cursors::sharp_fields(cursor)) {
        (Some(image), Some(fields)) => {
            let sharp = deliver::object(&fields);
            deliver::set(
                &sharp,
                "rgba",
                &Uint8ClampedArray::from(image.rgba.as_slice()).into(),
            );
            sharp.into()
        }
        _ => JsValue::NULL,
    };
    deliver::set(&out, "sharp", &sharp);
    out
}

/// A layout as the page reads one, `[{ left, top, width, height, primary,
/// scale }, ...]`: what `desk.monitors()` and `desk.follow()` answer, in one
/// shape because the page hands either on as it came.
fn monitor_array(monitors: &[login::MonitorRequest]) -> Array {
    monitors
        .iter()
        .map(|m| JsValue::from(deliver::object(&desk::monitor_fields(m))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{clipboard_text_bytes, max_clipboard_image_bytes, max_clipboard_text_bytes};
    use remo_core::{unicode_text_len, MAX_CLIPBOARD_IMAGE_BYTES, MAX_CLIPBOARD_TEXT_BYTES};

    /// The page holds a text to the clipboard's cap by core's rule, through
    /// these two, rather than by a size of its own (CLAUDE.md, "A parser of
    /// wire data exists once"): CF_UNICODETEXT's UTF-16, a CR before every
    /// lone LF, the text cut at a NUL, and the closing NUL.
    #[test]
    fn the_pages_clipboard_measures_are_cores() {
        assert_eq!(max_clipboard_text_bytes(), MAX_CLIPBOARD_TEXT_BYTES);
        assert_eq!(max_clipboard_image_bytes(), MAX_CLIPBOARD_IMAGE_BYTES);
        assert_eq!(clipboard_text_bytes("a\nb"), 10, "a, CR, LF, b, NUL");
        for text in ["", "a", "line\nline", "cr\r\nlf", "å😀", "cut\0here"] {
            assert_eq!(
                clipboard_text_bytes(text),
                unicode_text_len(text),
                "{text:?}"
            );
        }
    }
}
