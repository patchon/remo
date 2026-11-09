//! Browser tests for `cancel.rs`: a real `AbortSignal`, which `cargo test`
//! has no JS to make. What is held is the half that has produced bugs in
//! the socket's handlers (WASM-02, WASM-12): the handler comes off the
//! signal whichever way the watch ends, settled or dropped, so an abort
//! after the attempt settled calls no freed closure. The command is in the
//! crate's module docs, under "Browser tests".
#![cfg(target_arch = "wasm32")]

use js_sys::{Function, Reflect};
use remo_wasm::cancel::watch;
use remo_wasm::timer::with_timeout;
use std::time::Duration;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

/// A fresh `AbortController` and its signal, made in JS as the page makes
/// them: the controller is the page's, so the crate has no web-sys feature
/// for it.
fn aborter() -> (JsValue, web_sys::AbortSignal) {
    let controller = js_sys::eval("new AbortController()").expect("a browser has AbortController");
    let signal = Reflect::get(&controller, &JsValue::from_str("signal"))
        .expect("a controller has a signal")
        .dyn_into()
        .expect("an AbortSignal");
    (controller, signal)
}

/// `controller.abort()`, as the page's `connectAttempts` calls it.
fn abort(controller: &JsValue) {
    Reflect::get(controller, &JsValue::from_str("abort"))
        .expect("a controller has abort")
        .dyn_into::<Function>()
        .expect("a function")
        .call0(controller)
        .expect("abort() throws nothing");
}

#[wasm_bindgen_test]
async fn an_abort_resolves_the_watch_and_takes_the_handler_off_with_it() {
    let (controller, signal) = aborter();
    let cancelled = watch(Some(&signal));
    assert!(
        signal.onabort().is_some(),
        "the handler is on the signal while the attempt runs"
    );
    abort(&controller);
    assert_eq!(
        with_timeout(Duration::from_secs(1), cancelled).await,
        Some(()),
        "the abort ends the watch"
    );
    assert!(
        signal.onabort().is_none(),
        "the watch, consumed, took its handler off the signal"
    );
}

#[wasm_bindgen_test]
fn a_watch_dropped_unresolved_takes_its_handler_off_before_the_closure_goes() {
    // The attempt settled first, by a login or a failure: the signal lives
    // on in the page, and a later abort must find no freed closure on it.
    let (controller, signal) = aborter();
    let cancelled = watch(Some(&signal));
    assert!(signal.onabort().is_some());
    drop(cancelled);
    assert!(signal.onabort().is_none(), "nothing is left on the signal");
    abort(&controller);
}

#[wasm_bindgen_test]
async fn a_signal_already_aborted_ends_the_watch_at_once_and_none_never_does() {
    let (controller, signal) = aborter();
    abort(&controller);
    assert_eq!(
        with_timeout(Duration::from_secs(1), watch(Some(&signal))).await,
        Some(()),
        "a Cancel that came before the watch still counts"
    );
    assert!(signal.onabort().is_none(), "no handler was needed");
    assert_eq!(
        with_timeout(Duration::from_millis(50), watch(None)).await,
        None,
        "an attempt with no signal is never cancelled"
    );
}
