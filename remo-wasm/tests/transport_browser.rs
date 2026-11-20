//! Browser tests for `transport.rs`, `timer.rs`, the page's entry points in
//! `lib.rs` and the browser host's clock in `session.rs`: the parts that need
//! a real `WebSocket`, a real `setTimeout`, a real `performance.now()` and a
//! real `window`, so they cannot run under `cargo test`.
//!
//! What is exercised here is the failure side of opening a socket, which is
//! the side that has produced bugs: a socket that errors or closes before it
//! opens used to leave its handlers attached to a freed closure (WASM-12), and
//! a proxy that accepts and stalls used to leave the page at "connecting"
//! (WASM-14). The command is in the crate's module docs, under "Browser
//! tests".
#![cfg(target_arch = "wasm32")]

use remo_core::CONNECT_TIMEOUT;
use remo_wasm::link::Link;
use remo_wasm::options::ConnectOptions;
use remo_wasm::panic_hook::after_panic;
use remo_wasm::session::{BrowserHost, SessionHost};
use remo_wasm::socket::{send_note, send_raw, wait_open, Attached, Held, NoteKind, Traffic};
use remo_wasm::timer::{sleep, with_timeout};
use remo_wasm::transport::{abandon_sockets, js_error_text, opened_within, WsTransport};
use std::time::Duration;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

/// A `ws://` URL on the test harness's own HTTP server. It answers the
/// upgrade with plain HTTP, so the socket always fails the handshake: a
/// refusal that is here whenever the tests are, with no port to guess.
fn no_websocket_here() -> String {
    let location = web_sys::window()
        .expect("a browser test has a window")
        .location();
    let host = location.host().expect("the test server has a host");
    format!("ws://{host}/not-a-websocket")
}

#[wasm_bindgen_test]
async fn a_url_the_browser_rejects_fails_the_connect_rather_than_panicking() {
    let traffic = Traffic::default();
    // The constructor upgrades http: and https: to ws: and wss:, but throws
    // a SyntaxError on any other scheme, before a handler is installed. The
    // page builds the URL from its own form fields, so this is the shape of
    // a typo reaching `connect`.
    let error = WsTransport::connect("ftp://example.invalid/", &traffic, &Link::default())
        .await
        .err()
        .expect("a non-websocket scheme cannot open");
    assert!(
        format!("{error:?}").contains("SyntaxError"),
        "the DOMException should reach the caller, got {error:?}"
    );
    assert_eq!(traffic.queued_bytes(), 0);
}

#[wasm_bindgen_test]
async fn a_socket_that_never_opens_fails_the_connect_and_leaves_no_queue() {
    let traffic = Traffic::default();
    let error = WsTransport::connect(&no_websocket_here(), &traffic, &Link::default())
        .await
        .err()
        .expect("a server that does not speak websocket cannot open");
    // `open_outcome` turns the error-or-close race into one reason for the
    // page; either handler may win, so both texts are accepted.
    let text = format!("{error:?}");
    assert!(
        text.contains("error") || text.contains("closed"),
        "the reason should name what happened, got {text}"
    );
    assert_eq!(
        traffic.queued_bytes(),
        0,
        "a socket that never opened queued nothing"
    );
}

#[wasm_bindgen_test]
async fn a_failed_connect_can_be_retried_on_the_same_gauge() {
    // A redirect reconnects on the controller's gauge, so a failed attempt
    // must leave it usable rather than poisoned (WASM-06).
    let traffic = Traffic::default();
    let url = no_websocket_here();
    for _ in 0..3 {
        assert!(WsTransport::connect(&url, &traffic, &Link::default())
            .await
            .is_err());
        assert_eq!(traffic.queued_bytes(), 0);
    }
    // A socket that never opened carried nothing either way, so the debug
    // overlay's counters must not be moved by a failed attempt.
    assert_eq!((traffic.bytes_in(), traffic.bytes_out()), (0, 0));
}

/// A socket closed while it was still connecting is CLOSING (WebSockets
/// standard, `close()`), and a CLOSING or CLOSED socket takes a `send()`
/// without throwing, discards the bytes and grows `bufferedAmount` by them,
/// which Chrome reports as a console error. That is the state `Drop`'s
/// close_notify meets at the end of most sessions, so nothing may be handed
/// to such a socket or counted as sent (BT-W1). The native tests hold
/// `send_raw` to the rule over a stand-in; this holds the real socket's
/// `readyState` to it.
#[wasm_bindgen_test]
async fn a_socket_no_longer_open_is_sent_nothing_and_nothing_is_counted() {
    let ws = web_sys::WebSocket::new(&no_websocket_here()).expect("a ws:// URL makes a socket");
    ws.close().expect("a connecting socket can be closed");
    assert_ne!(ws.ready_state(), web_sys::WebSocket::OPEN);
    let traffic = Traffic::default();
    // A TLS 1.2 close_notify, as a record before encryption would read.
    send_raw(&ws, &traffic, &[0x15, 0x03, 0x03, 0x00, 0x02, 0x01, 0x00])
        .expect("a socket that is going is no error to send to");
    assert_eq!(ws.buffered_amount(), 0, "the socket was handed bytes");
    assert_eq!(traffic.bytes_out(), 0, "bytes counted that never left");
}

/// A note to a socket that is not open is no error and hands the browser
/// nothing, and a link with no socket takes a note without throwing
/// (docs/design/2026-10-21-end-reports.md).
#[wasm_bindgen_test]
async fn a_note_to_a_socket_no_longer_open_is_sent_nothing() {
    let ws = web_sys::WebSocket::new(&no_websocket_here()).expect("a ws:// URL makes a socket");
    ws.close().expect("a connecting socket can be closed");
    send_note(&ws, NoteKind::End, "the connection before ended")
        .expect("no error to a socket that is going");
    send_note(&ws, NoteKind::Debug, "window 844 × 290 at 2.625x")
        .expect("no error to a socket that is going");
    assert_eq!(ws.buffered_amount(), 0, "the socket was handed a note");

    let link = Link::default();
    link.note("before any socket");
    let number = link.socket_opened(Box::new(ws.clone()));
    link.note("on a closed socket");
    link.debug_line("on a closed socket");
    link.socket_closed(number);
    assert_eq!(ws.buffered_amount(), 0);
}

#[wasm_bindgen_test]
async fn the_browser_clock_completes_a_sleep() {
    // The native tests can only check `timed_out`'s text; that the delay is
    // really scheduled on `window.setTimeout` needs a window.
    sleep(Duration::from_millis(10)).await;
}

/// The clock the browser host lends every login of a session sharing the
/// clipboard (`LoginOptions::clock`) moves with the browser's time. The
/// native tests run on the test host's fake clock, so a clock read once and
/// kept, or a constant, would pass all of them, and with it no clipboard
/// request would ever expire and every key since the server's answer would
/// count as a copy for the whole session.
#[wasm_bindgen_test]
async fn the_hosts_clock_moves_with_the_browsers_time() {
    let options = ConnectOptions::from_js(&connect_options(&no_websocket_here()))
        .expect("the fixture is a whole options object");
    let host = BrowserHost::new(options.callbacks, Traffic::default(), Link::default());
    let clock = host.clock();
    let before = clock();
    sleep(Duration::from_millis(50)).await;
    let moved = clock().saturating_sub(before);
    // Not the whole 50 ms: Firefox coarsens `performance.now()` against
    // timing attacks (HR-Time 3, 9), so a reading can land a little short
    // of the delay `setTimeout` kept. A clock that does not move reads 0.
    assert!(
        moved >= Duration::from_millis(40),
        "the clock moved {moved:?} over a 50 ms sleep"
    );
}

/// The page's `performance.now()`, read the way the host reads it, through
/// the global rather than a web-sys feature the crate does not enable.
fn performance_now() -> f64 {
    let performance = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("performance"))
        .expect("a browser has a performance object");
    let now: js_sys::Function = js_sys::Reflect::get(&performance, &JsValue::from_str("now"))
        .expect("performance has a now")
        .dyn_into()
        .expect("performance.now is a function");
    now.call0(&performance)
        .expect("performance.now answers")
        .as_f64()
        .expect("performance.now answers a number")
}

/// The clock is the page's monotonic one, `performance.now()` since the
/// page's time origin (HR-Time), not `Date.now()`, the wall clock, which a
/// change of the system's time steps back as well as forth. Core reads a
/// time before one it recorded as no time since it, so a clock stepped back
/// would keep a key pressed before the step counting as copy intent for as
/// long as the step.
///
/// The reading must fall between two readings of `performance.now()` taken
/// around it: HR-Time 3 has every `now()` of one time origin read one
/// monotonic clock, coarsened or not, so the only slack is the nanosecond a
/// `Duration` rounds to. `Date.now()` is decades past that. So is a wall
/// clock that starts at zero when the host lends it: it reads well short
/// once the page's clock is past `FLOOR`, which is why the test waits for
/// that first (a window of a second let such a clock through while the page
/// was younger than a second). What no test here can tell apart is a wall
/// clock less the time origin, which reads the same until the system's time
/// steps.
#[wasm_bindgen_test]
async fn the_hosts_clock_is_the_pages_monotonic_clock() {
    const FLOOR: Duration = Duration::from_millis(100);
    const ROUNDING_MS: f64 = 0.001;
    while performance_now() < FLOOR.as_secs_f64() * 1000.0 {
        sleep(FLOOR).await;
    }
    let options = ConnectOptions::from_js(&connect_options(&no_websocket_here()))
        .expect("the fixture is a whole options object");
    let host = BrowserHost::new(options.callbacks, Traffic::default(), Link::default());
    let clock = host.clock();
    let before = performance_now();
    let read = clock().as_secs_f64() * 1000.0;
    let after = performance_now();
    assert!(
        read >= before - ROUNDING_MS && read <= after + ROUNDING_MS,
        "the clock read {read} ms where performance.now() read {before} to {after} ms"
    );
}

/// A socket whose connect timed out must not stay CONNECTING: its upgrade
/// would complete later with nobody holding it, and the proxy would hold a
/// session slot and a dial to the target until its idle timeout (BR-2).
#[wasm_bindgen_test]
async fn a_connect_that_times_out_closes_its_socket() {
    // An open answer that never comes plays the stalled proxy; the socket
    // is a real one, still CONNECTING when the wait is dropped, which is
    // what `with_timeout` does to the loser. Polled once and dropped in the
    // same turn, so no event of the socket's can close it first.
    let ws = web_sys::WebSocket::new(&no_websocket_here()).expect("a ws: URL is accepted");
    assert_eq!(ws.ready_state(), web_sys::WebSocket::CONNECTING);
    let (_open_tx, open_rx) = futures_channel::oneshot::channel::<Result<(), String>>();
    let mut waiting = Box::pin(wait_open(Attached::new(ws.clone(), ()), open_rx));
    assert!(
        futures_util::FutureExt::now_or_never(&mut waiting).is_none(),
        "nothing answered the open"
    );
    drop(waiting);
    assert_eq!(
        ws.ready_state(),
        web_sys::WebSocket::CLOSING,
        "the abandoned socket must be failed at once"
    );
}

/// R1-56 (docs/audit/2026-11-06-release-review/): the panic hook's close,
/// over the socket `connect` holds while its open is awaited. The panic
/// itself is what no test survives, since it aborts the wasm; what is held
/// here is that a `WsTransport`'s socket is the hook's while its handlers
/// are on it, and no longer once they are off, abandoned or not.
#[wasm_bindgen_test]
async fn the_panic_hook_closes_the_sockets_connect_holds_and_no_other() {
    // Tests run one at a time; whatever one before this left is not this
    // one's to count.
    abandon_sockets();
    let (url, traffic, link) = (no_websocket_here(), Traffic::default(), Link::default());
    let mut opening = Box::pin(WsTransport::connect(&url, &traffic, &link));
    assert!(
        futures_util::FutureExt::now_or_never(&mut opening).is_none(),
        "the socket is opening"
    );
    assert_eq!(abandon_sockets(), 1, "the opening socket is the hook's");
    assert_eq!(abandon_sockets(), 0, "and the hook's no more once closed");
    drop(opening);
    assert!(WsTransport::connect(&url, &traffic, &link).await.is_err());
    assert_eq!(
        abandon_sockets(),
        0,
        "a socket whose handlers came off the ordinary way is not the hook's"
    );
}

/// Q2-09 (docs/audit/2026-11-06-release-review/): the hook's own work, run
/// with no panic, over an opening `WsTransport`'s socket: the socket closed
/// by it, and its line saying so.
#[wasm_bindgen_test]
async fn the_hooks_work_closes_an_opening_sessions_socket_and_says_so() {
    // Tests run one at a time; whatever one before this left is not this
    // one's to count.
    abandon_sockets();
    let (url, traffic, link) = (no_websocket_here(), Traffic::default(), Link::default());
    let mut opening = Box::pin(WsTransport::connect(&url, &traffic, &link));
    assert!(
        futures_util::FutureExt::now_or_never(&mut opening).is_none(),
        "the socket is opening"
    );
    assert_eq!(
        after_panic(Some(("remo-tls/src/web/mod.rs", 120, 9))),
        "the browser client panicked at remo-tls/src/web/mod.rs:120:9 and cannot go on: \
         its connection to the proxy is closed, reload the page"
    );
    assert_eq!(abandon_sockets(), 0, "the hook's work left no socket held");
    drop(opening);
}

/// What the hook does to each socket, on a real one: every handler taken off
/// first, so the close event it queues calls nothing of the wasm, and the
/// socket CLOSING at once (WebSockets standard, `close()` on a socket still
/// connecting).
#[wasm_bindgen_test]
fn a_socket_the_panic_hook_abandons_is_closing_with_no_handler_on_it() {
    let ws = web_sys::WebSocket::new(&no_websocket_here()).expect("a ws: URL is accepted");
    let handler = Closure::wrap(Box::new(|_: JsValue| {}) as Box<dyn FnMut(JsValue)>);
    let handler_ref = handler.as_ref().unchecked_ref();
    ws.set_onopen(Some(handler_ref));
    ws.set_onerror(Some(handler_ref));
    ws.set_onmessage(Some(handler_ref));
    ws.set_onclose(Some(handler_ref));
    let mut held = Held::default();
    held.hold(ws.clone());

    assert_eq!(held.abandon_all(), 1);
    assert_eq!(ws.ready_state(), web_sys::WebSocket::CLOSING);
    assert!(ws.onopen().is_none(), "onopen left on the socket");
    assert!(ws.onerror().is_none(), "onerror left on the socket");
    assert!(ws.onmessage().is_none(), "onmessage left on the socket");
    assert!(ws.onclose().is_none(), "onclose left on the socket");
}

/// What the page shows of a JS error is its name and message, never the
/// Debug form `JsValue(SyntaxError: ...)` (WASM-09, BR-22).
#[wasm_bindgen_test]
fn a_js_error_reads_as_its_name_and_message() {
    let thrown = web_sys::WebSocket::new("ftp://example.invalid/")
        .expect_err("a non-websocket scheme throws");
    let text = js_error_text(&thrown);
    assert!(text.starts_with("SyntaxError: "), "got {text}");
    assert!(!text.contains("JsValue"), "got {text}");
    assert_eq!(js_error_text(&JsValue::from_str("as said")), "as said");
    let plain = js_sys::Error::new("no proxy");
    assert_eq!(js_error_text(&plain.into()), "Error: no proxy");
    assert!(!js_error_text(&JsValue::from_f64(3.0)).contains("JsValue"));
}

#[wasm_bindgen_test]
async fn with_timeout_returns_the_future_that_finishes_first() {
    let done = with_timeout(CONNECT_TIMEOUT, async { 42 }).await;
    assert_eq!(done, Some(42));

    let timed_out = with_timeout(Duration::from_millis(1), async {
        sleep(Duration::from_millis(500)).await;
        42
    })
    .await;
    assert_eq!(timed_out, None, "the slow future loses and is dropped");
}

/// The deadline every socket of a session is opened under, a redirect's
/// included (`WsTransport::open`, BR-50): a proxy that never answers is a
/// timeout the page can show, and one that refuses is its own words.
#[wasm_bindgen_test]
async fn an_open_that_never_answers_times_out_and_a_refusal_is_read() {
    let stalled = opened_within(
        Duration::from_millis(1),
        std::future::pending::<Result<(), JsValue>>(),
    )
    .await;
    assert_eq!(
        stalled,
        Err(remo_wasm::timer::timed_out(
            "waiting for the proxy to open the connection",
            Duration::from_millis(1)
        ))
    );
    let refused = opened_within(CONNECT_TIMEOUT, async {
        Err::<(), _>(JsValue::from_str("websocket closed before open"))
    })
    .await;
    assert_eq!(refused, Err("websocket closed before open".to_string()));
}

#[wasm_bindgen_test]
async fn the_page_entry_point_reads_its_log_level_from_the_query_string() {
    // `start` is what `init()` calls; it needs `window().location().search()`
    // and the console, so this is the only place it runs. It installs the
    // page's panic hook, which would take the harness's place and with it
    // the message of every test failing after this one, so the harness's is
    // put back.
    let harness = std::panic::take_hook();
    remo_wasm::start();
    std::panic::set_hook(harness);
}

/// The options object `connect` takes, pointed at a URL that is not a
/// websocket.
fn connect_options(url: &str) -> JsValue {
    let o = js_sys::Object::new();
    let set = |k: &str, v: JsValue| js_sys::Reflect::set(&o, &JsValue::from_str(k), &v).unwrap();
    set("url", JsValue::from_str(url));
    set("domain", JsValue::from_str(""));
    set("user", JsValue::from_str("user"));
    set("password", JsValue::from_str("password"));
    set("width", JsValue::from_f64(1280.0));
    set("height", JsValue::from_f64(800.0));
    set("audio", JsValue::from_bool(false));
    set("scale", JsValue::from_f64(100.0));
    set("clipboard", JsValue::from_str("off"));
    set("clipboardControls", JsValue::from_str("strip"));
    for cb in [
        "onBitmap",
        "onH264",
        "onPicture",
        "onAudio",
        "onPointerHide",
        "onPointerCached",
        "onPointerUpdate",
        "onResize",
        "onStatus",
        "onClipboard",
    ] {
        set(cb, js_sys::Function::new_no_args("").into());
    }
    o.into()
}

#[wasm_bindgen_test]
async fn connect_reports_a_proxy_it_cannot_reach_instead_of_hanging() {
    let error = remo_wasm::connect(connect_options(&no_websocket_here()))
        .await
        .err()
        .expect("there is no proxy behind the test server");
    // The socket's own reason, as `open_outcome` words it: an options error
    // (`connect: ...`) is refused before any socket opens, so a test that
    // took any text would pass without ever reaching the proxy.
    let text = error.as_string().unwrap_or_default();
    assert!(
        [
            "websocket error before open",
            "websocket closed before open"
        ]
        .contains(&text.as_str()),
        "the connect should fail at the socket, got {error:?}"
    );
}

/// An options object missing a key fails before any socket is opened, and the
/// message names the key. This is the check the sixteen positional arguments
/// could not make: eight of them were functions nothing could tell apart.
#[wasm_bindgen_test]
async fn connect_names_a_key_the_options_object_is_missing() {
    let opts = connect_options(&no_websocket_here());
    js_sys::Reflect::delete_property(
        opts.dyn_ref::<js_sys::Object>().unwrap(),
        &JsValue::from_str("onResize"),
    )
    .unwrap();
    let error = remo_wasm::connect(opts)
        .await
        .err()
        .expect("a missing callback is an error");
    assert!(
        error.as_string().unwrap_or_default().contains("onResize"),
        "the error must name the missing key, got {error:?}"
    );
}

/// A layout MS-RDPBCGR 2.2.1.3.6 forbids -- here one with no primary -- is
/// refused before any socket opens: the URL has no websocket behind it, so an
/// error that named anything else would be the socket's.
#[wasm_bindgen_test]
async fn connect_refuses_a_layout_the_spec_forbids_before_it_opens_a_socket() {
    let opts = connect_options(&no_websocket_here());
    let monitor = js_sys::Object::new();
    for (k, v) in [
        ("left", 0.0),
        ("top", 0.0),
        ("width", 1280.0),
        ("height", 800.0),
    ] {
        js_sys::Reflect::set(&monitor, &JsValue::from_str(k), &JsValue::from_f64(v)).unwrap();
    }
    js_sys::Reflect::set(
        &monitor,
        &JsValue::from_str("primary"),
        &JsValue::from_bool(false),
    )
    .unwrap();
    js_sys::Reflect::set(
        &opts,
        &JsValue::from_str("monitors"),
        &js_sys::Array::of1(&monitor),
    )
    .unwrap();
    let error = remo_wasm::connect(opts)
        .await
        .err()
        .expect("a layout without a primary is an error");
    assert!(
        error
            .as_string()
            .unwrap_or_default()
            .starts_with("connect: `monitors`"),
        "the layout is refused before the socket, got {error:?}"
    );
}
