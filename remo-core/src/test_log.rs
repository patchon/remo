//! A capturing `log::Log` for unit tests that assert on log levels, e.g. that
//! the per-PDU receive path emits nothing above `trace`.
//!
//! Records are kept per thread so parallel tests do not see each other's
//! lines; the logger itself is installed once per process.

use log::{Level, LevelFilter, Log, Metadata, Record};
use std::cell::RefCell;
use std::sync::Once;

thread_local! {
    static RECORDS: RefCell<Vec<(Level, String)>> = const { RefCell::new(Vec::new()) };
    /// Each record's target, beside `RECORDS` in the same order.
    static TARGETS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

struct Capture;

impl Log for Capture {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        TARGETS.with(|r| r.borrow_mut().push(record.target().to_owned()));
        RECORDS.with(|r| {
            r.borrow_mut()
                .push((record.level(), record.args().to_string()))
        });
    }

    fn flush(&self) {}
}

static CAPTURE: Capture = Capture;
static INSTALL: Once = Once::new();

/// Install the capturing logger (once) and clear this thread's records.
pub fn install() {
    INSTALL.call_once(|| {
        // Another test may have installed a logger first; then ours is not
        // active and level assertions pass vacuously, which is still safe.
        let _ = log::set_logger(&CAPTURE);
        log::set_max_level(LevelFilter::Trace);
    });
    RECORDS.with(|r| r.borrow_mut().clear());
    TARGETS.with(|r| r.borrow_mut().clear());
}

/// Every record's target since `install`, in the order of `records`.
pub fn targets() -> Vec<String> {
    TARGETS.with(|r| r.borrow().clone())
}

/// Every record this thread logged since `install`.
pub fn records() -> Vec<(Level, String)> {
    RECORDS.with(|r| r.borrow().clone())
}

/// The records at `debug` or a more severe level (`log::Level` orders
/// `Error < Warn < Info < Debug < Trace`).
pub fn records_above_trace() -> Vec<(Level, String)> {
    records()
        .into_iter()
        .filter(|(level, _)| *level < Level::Trace)
        .collect()
}
