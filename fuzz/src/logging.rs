//! A logger that formats every record and keeps none, for every target.
//!
//! With no logger the `log` macros evaluate none of their arguments, and an
//! argument that slices wire bytes, or a hand-written `Debug`, would then
//! never run in a target. The browser runs them: the wasm hands every record
//! of `debug` and above to the page, and `?log=trace` the rest. Until
//! 2026-11-21 only the `cliprdr` target installed one.
//!
//! It is installed with a bare `log::set_logger`, which CLAUDE.md's logging
//! conventions rule out, because the rule's reason does not reach it:
//! `remo_log`'s cap on third-party libraries is there to keep what they print
//! of a payload out of a log, and this logger keeps no record at all, so the
//! cap would have nothing to hold back. A logger here that wrote a record
//! anywhere would go through `remo_log::install` instead.

use log::{LevelFilter, Log, Metadata, Record};
use std::fmt::{self, Write as _};
use std::sync::Once;

struct Discard;

impl Log for Discard {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        struct Sink;
        impl fmt::Write for Sink {
            fn write_str(&mut self, _: &str) -> fmt::Result {
                Ok(())
            }
        }
        let _ = Sink.write_fmt(*record.args());
    }

    fn flush(&self) {}
}

static DISCARD: Discard = Discard;
static INSTALLED: Once = Once::new();

/// Every record from here on formatted and dropped, at every level.
pub(crate) fn all() {
    INSTALLED.call_once(|| {
        // Another logger installed first (none is, in a target) keeps its
        // place; the level below still opens every macro.
        let _ = log::set_logger(&DISCARD);
    });
    log::set_max_level(LevelFilter::Trace);
}

/// No record evaluated: for a step whose records are not worth formatting,
/// such as a login that is the same for every input.
pub(crate) fn none() {
    log::set_max_level(LevelFilter::Off);
}
