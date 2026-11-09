// Native-only: reads the crate's own sources. The browser tests are the
// `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Guards: `start()` installs the panic hook before anything else, and the
//! hook closes the sockets before it writes its line (R1-56, Q2-09,
//! docs/audit/2026-11-06-release-review/).
//!
//! On wasm32 a panic aborts: the instance traps and no destructor runs after
//! it, so without the hook a session's socket stays open at the proxy until
//! its idle timeout, holding the session's slot, and the person's Logs say
//! nothing. The hook is installed only on the browser's path through
//! `start()`, which no native test runs and the browser tests cannot survive
//! a panic to check, so a scan of the source is what notices it gone.

use std::fs;
use std::path::Path;

/// The body of `pub fn start()` in `src/lib.rs`, up to the line that closes
/// it at the left margin.
fn start_body() -> String {
    let lib = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"))
        .expect("readable lib.rs");
    let at = lib.find("pub fn start()").expect("start() in lib.rs");
    let rest = &lib[at..];
    let open = rest.find('{').expect("start() has a body");
    let close = rest
        .find("\n}\n")
        .expect("start()'s body closes at the margin");
    rest[open + 1..close].to_string()
}

#[test]
fn start_installs_the_panic_hook_before_anything_else() {
    let body = start_body();
    let first = body
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("//"));
    assert_eq!(
        first,
        Some("std::panic::set_hook(Box::new(panic_hook::on_panic));"),
        "start() must install the panic hook first, so a panic anywhere after it closes the \
         sockets and says where it happened:\n{body}"
    );
}

/// The body of the function whose signature starts with `signature` in
/// `src/panic_hook.rs`, up to the line that closes it at the left margin.
fn panic_hook_body(signature: &str) -> String {
    let hook = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/panic_hook.rs"))
        .expect("readable panic_hook.rs");
    let at = hook
        .find(signature)
        .unwrap_or_else(|| panic!("`{signature}` in panic_hook.rs"));
    let rest = &hook[at..];
    let open = rest.find('{').expect("the function has a body");
    let close = rest
        .find("\n}\n")
        .expect("the function's body closes at the margin");
    rest[open + 1..close].to_string()
}

/// The code of a body, its comments left out, so a call named in a comment
/// is not taken for the call.
fn code(body: &str) -> String {
    body.lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Q2-09 (docs/audit/2026-11-06-release-review/): the hook closes the
/// sockets, and before its line is written. No test survives a panic to see
/// the hook run, and the browser test of `after_panic` is opt-in, so without
/// this a hook that stopped closing sockets (`let closed = 0;`) passed every
/// test `make check` runs, and a session that panicked held its slot at the
/// proxy until the idle timeout again.
#[test]
fn the_hook_closes_the_sockets_before_it_writes_its_line() {
    let hook = code(&panic_hook_body("pub fn on_panic("));
    let work = code(&panic_hook_body("pub fn after_panic("));
    let call = hook
        .find("after_panic(")
        .unwrap_or_else(|| panic!("on_panic must do its work through after_panic:\n{hook}"));
    let log = hook
        .find("log::error!")
        .unwrap_or_else(|| panic!("on_panic must write the panic's line:\n{hook}"));
    assert!(
        call < log,
        "on_panic must close the sockets before the line goes through the logger, which a \
         second panic would cut short:\n{hook}"
    );
    let abandon = work.find("abandon_sockets()").unwrap_or_else(|| {
        panic!("after_panic must close the sockets, through abandon_sockets():\n{work}")
    });
    let line = work
        .find("panic_line(")
        .unwrap_or_else(|| panic!("after_panic must answer the panic's line:\n{work}"));
    assert!(
        abandon < line,
        "after_panic must close the sockets before it makes the line, which says how many \
         it closed:\n{work}"
    );
}
