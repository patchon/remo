//! What the log tests share: a sink that keeps what the logger writes, the
//! logger `init` would build writing into one, and the timestamp's shape.
//! One copy, so that `log_cap.rs` and `log_format.rs` read lines the same
//! way (PX-31, inventory 2026-10-17).

// Each test file that includes this uses part of it.
#![allow(dead_code)]

use std::io::Write;
use std::sync::{Arc, Mutex};

use log::Level;
use proptest::prelude::*;

/// `Target::Pipe` sink that keeps the bytes so a test can read them back.
#[derive(Clone, Default)]
pub struct Capture(Arc<Mutex<Vec<u8>>>);

impl Capture {
    /// Everything written, as text.
    pub fn contents(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    /// Each line written, less its timestamp: `<LEVEL> <target>: <message>`.
    pub fn lines(&self) -> Vec<String> {
        self.contents()
            .lines()
            .map(|l| l.split_once(' ').expect("a timestamp first").1.to_owned())
            .collect()
    }
}

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The logger `init` would build from `filter`, writing into a capture with
/// no colours.
pub fn captured(filter: Option<&str>) -> (env_logger::Logger, Capture) {
    let sink = Capture::default();
    let logger = remo_log::builder(filter)
        .target(env_logger::Target::Pipe(Box::new(sink.clone())))
        .write_style(env_logger::WriteStyle::Never)
        .build();
    (logger, sink)
}

/// `2026-09-19T16:04:12.345Z`: RFC 3339, millisecond precision, UTC.
pub fn is_rfc3339_millis_utc(ts: &str) -> bool {
    let b = ts.as_bytes();
    b.len() == 24
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'.',
            23 => *c == b'Z',
            _ => c.is_ascii_digit(),
        })
}

pub fn any_level() -> impl Strategy<Value = Level> {
    prop_oneof![
        Just(Level::Error),
        Just(Level::Warn),
        Just(Level::Info),
        Just(Level::Debug),
        Just(Level::Trace),
    ]
}
