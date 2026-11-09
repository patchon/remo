//! What a panic does in the browser (R1-56,
//! docs/audit/2026-11-06-release-review/).
//!
//! On wasm32 a panic aborts: the instance traps with `unreachable`, and no
//! destructor runs after it. So no `WsTransport` closes its socket, and the
//! proxy keeps the session's slot until its idle timeout; `onStatus('closed')`
//! never comes; every message still arriving calls into a wasm that only
//! traps again; and the console said `RuntimeError: unreachable` while Logs
//! said nothing, wasm32's own hook writing to a stderr the browser does not
//! have. remo-tls and remo-spki keep their overflow checks in the bundle
//! (CLAUDE.md, D-5), so a checked overflow on a server's bytes is one way
//! here, by design.
//!
//! The hook [`crate::start`] installs runs once, before the abort: it takes
//! the handlers off every socket a `WsTransport` holds and closes it
//! ([`crate::transport::abandon_sockets`]), so the proxy gets its slot back
//! at once and nothing more reaches the wasm, and then writes where the
//! panic happened at `error`, which the page's step sink takes into Logs and
//! the card's Details. That line is all the page hears: the session task
//! that would say `onStatus('closed')` is what the abort stopped.

use std::panic::PanicHookInfo;

/// The panic hook: see the module docs.
pub fn on_panic(info: &PanicHookInfo<'_>) {
    let at = info
        .location()
        .map(|at| (at.file(), at.line(), at.column()));
    // The sockets first, inside `after_panic`: the line goes through the
    // logger and the page's sink, which a second panic would cut short.
    let line = after_panic(at);
    log::error!("{line}");
}

/// The hook's work but the logging, apart so that a test can run it with no
/// panic, which no test survives (Q2-09, docs/audit/2026-11-06-release-review/):
/// close every socket a `WsTransport` holds, since they are what the panic
/// leaves held at the proxy, and then answer the line saying where the panic
/// happened (`at`) and how many it closed.
pub fn after_panic(at: Option<(&str, u32, u32)>) -> String {
    let closed = crate::transport::abandon_sockets();
    panic_line(at, closed)
}

/// The line a panic writes: where it happened, as `file:line:column`, and
/// how many connections to the proxy the hook closed. Never what the panic
/// said: `expect` and `unwrap` print the error's `Debug`, which can carry a
/// server's bytes, and a `str` cut off a character's boundary prints the
/// text it cut, which can be a clipboard's or a password (CLAUDE.md,
/// Clipboard privacy and Logging conventions).
pub fn panic_line(at: Option<(&str, u32, u32)>, closed: usize) -> String {
    let at = at.map_or_else(String::new, |(file, line, column)| {
        format!(" at {file}:{line}:{column}")
    });
    let closed = match closed {
        0 => String::new(),
        1 => "its connection to the proxy is closed, ".to_string(),
        n => format!("its {n} connections to the proxy are closed, "),
    };
    format!("the browser client panicked{at} and cannot go on: {closed}reload the page")
}

#[cfg(test)]
mod tests {
    use super::panic_line;

    /// Where, and what became of the connections; never what the panic said,
    /// which the line has no way to be handed.
    #[test]
    fn a_panic_says_where_it_happened_and_which_connections_it_closed() {
        let at = Some(("remo-tls/src/web/mod.rs", 120, 9));
        assert_eq!(
            panic_line(at, 1),
            "the browser client panicked at remo-tls/src/web/mod.rs:120:9 and cannot go on: \
             its connection to the proxy is closed, reload the page"
        );
        assert_eq!(
            panic_line(at, 2),
            "the browser client panicked at remo-tls/src/web/mod.rs:120:9 and cannot go on: \
             its 2 connections to the proxy are closed, reload the page"
        );
        assert_eq!(
            panic_line(at, 0),
            "the browser client panicked at remo-tls/src/web/mod.rs:120:9 and cannot go on: \
             reload the page",
            "a panic with no session, in a Desk's method, closes nothing"
        );
        assert_eq!(
            panic_line(None, 1),
            "the browser client panicked and cannot go on: its connection to the proxy is \
             closed, reload the page"
        );
    }
}
