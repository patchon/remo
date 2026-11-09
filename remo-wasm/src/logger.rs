//! The wasm's logger: the console at the `?log=` level, as `console_log`
//! wrote it, and the page's step sink, which the card's Details reads
//! (`docs/design/2026-10-19-connect-details.md`, "The wasm forwards its log
//! records").
//!
//! One global sink, set by [`crate::set_step_sink`], not one per `connect()`:
//! log records are global, so a sink per call could not be told which
//! session a record belongs to. The page decides which attempt a line is for,
//! as it does for every other callback.
//!
//! What goes where is decided by the pure rules here ([`sink_record`],
//! [`max_level`], [`escape_controls`]), which `cargo test` sees; the glue
//! below them only carries the decision out.

use log::{Level, LevelFilter, Log, Metadata, Record};
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use wasm_bindgen::JsValue;

/// The target the proxy's step lines are logged under, which the sink hands
/// on with source `proxy` rather than `wasm`.
pub const PROXY_TARGET: &str = "remo_wasm::proxy";

/// The crates whose records the sink takes, each with the source the page
/// shows for it. Nothing of a third party's: their lines are not written for
/// a person at the card, and their `debug` is not held to this tree's
/// privacy rules.
const SOURCES: [(&str, &str); 3] = [
    ("remo_core", "core"),
    ("remo_tls", "tls"),
    ("remo_wasm", "wasm"),
];

/// Whether `target` is `name` itself or a module under it: the name alone or
/// followed by `::`, so `remo_corex` is not `remo_core`.
fn under(target: &str, name: &str) -> bool {
    target
        .strip_prefix(name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
}

/// The source the page shows for a record of `target`: `proxy` for the
/// proxy's step lines, else `core`, `tls` or `wasm` by crate, and `None` for
/// any other crate's, which the sink never sees.
pub fn sink_source(target: &str) -> Option<&'static str> {
    if under(target, PROXY_TARGET) {
        return Some("proxy");
    }
    SOURCES
        .iter()
        .find(|(name, _)| under(target, name))
        .map(|(_, source)| *source)
}

/// The level as the sink is called with it, `None` for `trace`: per PDU and
/// byte-level, never for the card (Logging conventions).
pub fn sink_level(level: Level) -> Option<&'static str> {
    match level {
        Level::Error => Some("error"),
        Level::Warn => Some("warn"),
        Level::Info => Some("info"),
        Level::Debug => Some("debug"),
        Level::Trace => None,
    }
}

/// `(level, source)` for a record the sink takes, `None` for one it does
/// not: [`sink_level`] and [`sink_source`] together.
pub fn sink_record(target: &str, level: Level) -> Option<(&'static str, &'static str)> {
    Some((sink_level(level)?, sink_source(target)?))
}

/// The log facade's maximum level: the console's, raised to `debug` while a
/// sink is set, so the login's debug lines are formatted for the card when
/// the console shows `info`. The console's own filter stays the logger's.
pub fn max_level(console: LevelFilter, sink_set: bool) -> LevelFilter {
    if sink_set {
        console.max(LevelFilter::Debug)
    } else {
        console
    }
}

/// `text` with every control character but those in `keep` escaped as
/// `char::escape_default` spells it (`\u{1b}`, `\r`), so a line cannot
/// drive whatever shows it (PX-51). Everything else, non-ASCII letters
/// included, is left as it is.
pub fn escape_controls(text: &str, keep: &[char]) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_control() && !keep.contains(&ch) {
            out.extend(ch.escape_default());
        } else {
            out.push(ch);
        }
    }
    out
}

thread_local! {
    /// The page's sink. The wasm is single-threaded, so a thread-local is
    /// the one place it lives; a `Log` must be `Sync`, which a JS function
    /// is not.
    static SINK: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
}

/// Whether the page has set a sink.
fn sink_set() -> bool {
    SINK.with(|sink| sink.borrow().is_some())
}

/// Set or clear the page's sink, and the facade's level with it.
pub fn set_sink(sink: Option<js_sys::Function>) {
    let set = sink.is_some();
    SINK.with(|slot| *slot.borrow_mut() = sink);
    log::set_max_level(max_level(LOGGER.console(), set));
}

/// The logger [`crate::start`] installs.
pub struct PageLogger {
    /// The console's `LevelFilter` as a `usize` (its discriminant), atomic
    /// because a `Log` must be `Sync`.
    console: AtomicUsize,
}

/// The one instance, installed by [`install`].
static LOGGER: PageLogger = PageLogger {
    console: AtomicUsize::new(LevelFilter::Info as usize),
};

impl PageLogger {
    fn console(&self) -> LevelFilter {
        match self.console.load(Ordering::Relaxed) {
            0 => LevelFilter::Off,
            1 => LevelFilter::Error,
            2 => LevelFilter::Warn,
            3 => LevelFilter::Info,
            4 => LevelFilter::Debug,
            _ => LevelFilter::Trace,
        }
    }
}

impl Log for PageLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= self.console()
            || (sink_set() && sink_record(metadata.target(), metadata.level()).is_some())
    }

    fn log(&self, record: &Record) {
        if record.level() <= self.console() {
            console_log::log(record);
        }
        let Some((level, source)) = sink_record(record.target(), record.level()) else {
            return;
        };
        // Cloned out of the cell before the call, so a sink that logs or
        // sets another sink does not meet the cell borrowed.
        let Some(sink) = SINK.with(|sink| sink.borrow().clone()) else {
            return;
        };
        let text = escape_controls(&record.args().to_string(), &['\n', '\t']);
        // A sink that throws costs the page its line, never the session.
        let _ = sink.call3(
            &JsValue::NULL,
            &JsValue::from_str(level),
            &JsValue::from_str(source),
            &JsValue::from_str(&text),
        );
    }

    fn flush(&self) {}
}

/// Install the logger with the console at `console`, `off` for a console
/// that writes nothing. A logger already installed (a test harness's)
/// stays, and only the facade's level follows `console`.
pub fn install(console: LevelFilter) {
    LOGGER.console.store(console as usize, Ordering::Relaxed);
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(max_level(console, sink_set()));
}

/// The console's level as [`install`] set it, for the page's own lines,
/// which go to the console at that level too.
pub fn console_level() -> LevelFilter {
    LOGGER.console()
}

#[cfg(test)]
mod tests {
    use super::{escape_controls, max_level, sink_level, sink_record, sink_source};
    use log::{Level, LevelFilter};

    /// Each crate by its name alone or followed by `::`, the proxy's step
    /// lines by their own target, and nothing else: a stranger whose name
    /// starts like ours is not ours.
    #[test]
    fn the_sink_takes_this_trees_crates_by_name_and_the_proxys_lines_as_proxy() {
        assert_eq!(sink_source("remo_core"), Some("core"));
        assert_eq!(sink_source("remo_core::protocol::x224"), Some("core"));
        assert_eq!(sink_source("remo_tls::web"), Some("tls"));
        assert_eq!(sink_source("remo_wasm"), Some("wasm"));
        assert_eq!(sink_source("remo_wasm::transport"), Some("wasm"));
        assert_eq!(sink_source("remo_wasm::proxy"), Some("proxy"));
        assert_eq!(sink_source("remo_wasm::proxy::x"), Some("proxy"));
        assert_eq!(sink_source("remo_wasm::proxyish"), Some("wasm"));
        assert_eq!(sink_source("remo_corex"), None);
        assert_eq!(sink_source("remo_core_evil::x"), None);
        assert_eq!(sink_source("rustls::client"), None);
        assert_eq!(sink_source("remo_spki"), None);
        assert_eq!(sink_source(""), None);
    }

    /// `debug` and above, by the names the page reads; never `trace`.
    #[test]
    fn the_sink_takes_debug_and_above_and_never_trace() {
        assert_eq!(sink_level(Level::Error), Some("error"));
        assert_eq!(sink_level(Level::Warn), Some("warn"));
        assert_eq!(sink_level(Level::Info), Some("info"));
        assert_eq!(sink_level(Level::Debug), Some("debug"));
        assert_eq!(sink_level(Level::Trace), None);
        assert_eq!(
            sink_record("remo_core::client", Level::Debug),
            Some(("debug", "core"))
        );
        assert_eq!(sink_record("remo_core::client", Level::Trace), None);
        assert_eq!(sink_record("tungstenite", Level::Error), None);
    }

    /// A sink raises the facade to `debug` at least and never lowers it;
    /// without one the console's level is the facade's.
    #[test]
    fn a_sink_raises_the_facade_to_debug_and_its_removal_restores_the_console() {
        assert_eq!(max_level(LevelFilter::Info, true), LevelFilter::Debug);
        assert_eq!(max_level(LevelFilter::Error, true), LevelFilter::Debug);
        assert_eq!(max_level(LevelFilter::Trace, true), LevelFilter::Trace);
        assert_eq!(max_level(LevelFilter::Info, false), LevelFilter::Info);
        assert_eq!(max_level(LevelFilter::Trace, false), LevelFilter::Trace);
    }

    /// Control characters are escaped as `escape_default` spells them but
    /// those kept; everything else, non-ASCII letters included, stays.
    #[test]
    fn control_characters_are_escaped_but_the_kept_ones() {
        assert_eq!(
            escape_controls("a\u{1b}[2Jb\r\nc\td\u{85}é😀", &['\n', '\t']),
            "a\\u{1b}[2Jb\\r\nc\td\\u{85}é😀"
        );
        assert_eq!(escape_controls("x\ny\tz", &['\t']), "x\\ny\tz");
        assert_eq!(
            escape_controls("plain \"quoted\" \\", &[]),
            "plain \"quoted\" \\"
        );
    }
}
