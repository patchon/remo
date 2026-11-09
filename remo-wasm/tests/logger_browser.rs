//! Browser tests for the step sink: `set_step_sink(fn)` and the logger
//! `start()` installs (`logger.rs`), with a real JS function as the sink.
//! The rules it applies are tested natively in `logger.rs`; this holds the
//! glue to them. Run by `wasm-pack test`, as the crate docs say.
#![cfg(target_arch = "wasm32")]

use js_sys::{Array, Function, Reflect};
use remo_wasm::logger;
use remo_wasm::set_step_sink;
use wasm_bindgen::JsValue;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

/// A sink that keeps each call's three arguments, as `level|source|text`,
/// in `globalThis.__steps`.
fn recording_sink() -> Function {
    Function::new_with_args(
        "level, source, text",
        "(globalThis.__steps ||= []).push(level + '|' + source + '|' + text);",
    )
}

/// What the sink has been handed since the last call, cleared.
fn taken() -> Vec<String> {
    let global = js_sys::global();
    let key = JsValue::from_str("__steps");
    let steps = Reflect::get(&global, &key).unwrap_or(JsValue::UNDEFINED);
    let _ = Reflect::set(&global, &key, &Array::new());
    if steps.is_undefined() {
        return Vec::new();
    }
    Array::from(&steps)
        .iter()
        .filter_map(|v| v.as_string())
        .collect()
}

/// One test, in order, since the sink and the facade's level are global.
#[wasm_bindgen_test]
fn the_sink_gets_this_trees_records_at_debug_and_above_and_nothing_else() {
    logger::install(log::LevelFilter::Info);
    // The page writes its own lines to the console at the level the logger
    // was installed at (docs/design/2026-10-29-one-log.md).
    assert_eq!(remo_wasm::console_level(), "info");
    set_step_sink(recording_sink().into()).expect("a function is a sink");
    let _ = taken();
    assert!(
        log::max_level() >= log::LevelFilter::Debug,
        "a sink raises the facade to debug"
    );

    log::debug!(target: "remo_core::client", "[client] X.224 sent");
    log::info!(target: "remo_wasm::proxy", "connected to 192.0.2.1:3389 in 3 ms");
    log::warn!(target: "remo_tls::web", "a warning\u{1b}[2J");
    log::trace!(target: "remo_core::client", "per PDU");
    log::error!(target: "tungstenite", "a stranger's");
    log::error!(target: "remo_corex", "a stranger's by a near name");
    assert_eq!(
        taken(),
        vec![
            "debug|core|[client] X.224 sent".to_owned(),
            "info|proxy|connected to 192.0.2.1:3389 in 3 ms".to_owned(),
            "warn|tls|a warning\\u{1b}[2J".to_owned(),
        ]
    );

    // A sink that throws costs its line and nothing else.
    let throwing = Function::new_with_args("level, source, text", "throw new Error('no');");
    set_step_sink(throwing.into()).expect("a function is a sink");
    log::info!(target: "remo_wasm::session", "still alive");

    assert!(set_step_sink(JsValue::from_str("not a function")).is_err());
    assert!(set_step_sink(JsValue::from_f64(1.0)).is_err());

    set_step_sink(recording_sink().into()).expect("a function is a sink");
    set_step_sink(JsValue::NULL).expect("null removes the sink");
    log::info!(target: "remo_wasm::session", "after removal");
    assert_eq!(taken(), Vec::<String>::new());
    assert_eq!(
        log::max_level(),
        log::LevelFilter::Info,
        "the console's level is back"
    );
    set_step_sink(recording_sink().into()).expect("a function is a sink");
    set_step_sink(JsValue::UNDEFINED).expect("undefined removes the sink");
    assert_eq!(log::max_level(), log::LevelFilter::Info);
}
