//! Characterization of `remo_log::init()`: it installs the global logger
//! once, on stderr, with the filter taken from `RUST_LOG`, behind the cap on
//! libraries' records (`LibraryCap`).
//!
//! The global logger can only be installed once per process and writes to
//! stderr, so each case re-runs this test binary as a child with the wanted
//! environment and reads the child's stderr. The child branch is
//! `child_logs_at_every_level`, which does nothing unless `REMO_LOG_CHILD`
//! is set.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::process::Command;

const CHILD_VAR: &str = "REMO_LOG_CHILD";

/// Emitted by the child in this order, one line each when the filter allows.
/// Two targets in crates of ours, which the cap leaves to the filter, and one
/// in a library's, which it caps at `debug`: tungstenite's frames, whose
/// `trace` lines print every websocket frame (PRX-TRACE-1).
const LINES: [(log::Level, &str, &str); 10] = [
    (log::Level::Error, "remo_core::client", "a error"),
    (log::Level::Warn, "remo_core::client", "a warn"),
    (log::Level::Info, "remo_core::client", "a info"),
    (log::Level::Debug, "remo_core::client", "a debug"),
    (log::Level::Trace, "remo_core::client", "a trace"),
    (log::Level::Info, "remo_proxy", "b info"),
    (log::Level::Debug, "remo_proxy", "b debug"),
    (log::Level::Trace, "remo_proxy", "b trace"),
    (log::Level::Debug, FRAMES, "frame debug"),
    (log::Level::Trace, FRAMES, "frame trace"),
];

const FRAMES: &str = "tungstenite::protocol::frame";

#[test]
fn child_logs_at_every_level() {
    if std::env::var_os(CHILD_VAR).is_none() {
        return;
    }
    remo_log::init();
    // A second call must be a no-op: the parent asserts no line is doubled.
    remo_log::init();
    for (level, target, message) in LINES {
        log::log!(target: target, level, "{message}");
    }
}

/// Run the child with `RUST_LOG` set to `filter` (unset when `None`) and
/// return the `<LEVEL> <target>: <message>` part of each stderr line.
fn child_lines(filter: Option<&str>) -> Vec<String> {
    let exe = std::env::current_exe().expect("test binary path");
    let mut cmd = Command::new(exe);
    cmd.args([
        "--exact",
        "child_logs_at_every_level",
        "--nocapture",
        "--quiet",
    ])
    .env(CHILD_VAR, "1")
    .env_remove("RUST_LOG_STYLE");
    match filter {
        Some(f) => cmd.env("RUST_LOG", f),
        None => cmd.env_remove("RUST_LOG"),
    };
    let out = cmd.output().expect("spawn child test binary");
    assert!(out.status.success(), "child failed: {out:?}");
    let stderr = String::from_utf8(out.stderr).expect("stderr is utf-8");
    stderr
        .lines()
        .map(|line| {
            let (ts, rest) = line.split_once(' ').expect("timestamp then space");
            assert_eq!(ts.len(), 24, "rfc3339 millis utc timestamp: {line:?}");
            assert!(ts.ends_with('Z'), "utc timestamp: {line:?}");
            rest.to_owned()
        })
        .collect()
}

#[test]
fn init_defaults_to_info_when_rust_log_is_unset() {
    assert_eq!(
        child_lines(None),
        [
            "ERROR remo_core::client: a error",
            "WARN  remo_core::client: a warn",
            "INFO  remo_core::client: a info",
            "INFO  remo_proxy: b info",
        ]
    );
}

#[test]
fn init_reads_the_level_from_rust_log() {
    assert_eq!(
        child_lines(Some("debug")),
        [
            "ERROR remo_core::client: a error",
            "WARN  remo_core::client: a warn",
            "INFO  remo_core::client: a info",
            "DEBUG remo_core::client: a debug",
            "INFO  remo_proxy: b info",
            "DEBUG remo_proxy: b debug",
            "DEBUG tungstenite::protocol::frame: frame debug",
        ]
    );
}

#[test]
fn init_honours_per_module_filters() {
    assert_eq!(
        child_lines(Some("warn,remo_proxy=trace")),
        [
            "ERROR remo_core::client: a error",
            "WARN  remo_core::client: a warn",
            "INFO  remo_proxy: b info",
            "DEBUG remo_proxy: b debug",
            "TRACE remo_proxy: b trace",
        ]
    );
}

#[test]
fn init_under_rust_log_trace_caps_a_library_at_debug() {
    assert_eq!(
        child_lines(Some("trace")),
        [
            "ERROR remo_core::client: a error",
            "WARN  remo_core::client: a warn",
            "INFO  remo_core::client: a info",
            "DEBUG remo_core::client: a debug",
            "TRACE remo_core::client: a trace",
            "INFO  remo_proxy: b info",
            "DEBUG remo_proxy: b debug",
            "TRACE remo_proxy: b trace",
            "DEBUG tungstenite::protocol::frame: frame debug",
        ]
    );
}

#[test]
fn init_under_a_longer_directive_for_the_library_still_caps_it() {
    // `env_filter` takes the longest directive that matches, so this beats
    // any shorter one a binary could add; the cap is not a directive.
    assert_eq!(
        child_lines(Some(&format!("{FRAMES}=trace"))),
        ["DEBUG tungstenite::protocol::frame: frame debug"]
    );
}

#[test]
fn init_keeps_only_the_messages_containing_rust_logs_slash_text() {
    assert_eq!(
        child_lines(Some("trace/b ")),
        [
            "INFO  remo_proxy: b info",
            "DEBUG remo_proxy: b debug",
            "TRACE remo_proxy: b trace",
        ]
    );
    // The text is looked for as written (RD-5): a lone `[` is a character,
    // not a regex env_filter would refuse with a warning on stderr, outside
    // the line shape, and then ignore.
    assert_eq!(child_lines(Some("trace/[")), Vec::<String>::new());
}

#[test]
fn init_with_rust_log_off_is_silent() {
    assert_eq!(child_lines(Some("off")), Vec::<String>::new());
}

#[test]
fn init_with_empty_rust_log_shows_errors_only() {
    // Set-but-empty is not the same as unset: env_logger falls back to error.
    assert_eq!(child_lines(Some("")), ["ERROR remo_core::client: a error"]);
}

#[test]
fn init_with_unknown_filter_word_treats_it_as_a_module_name() {
    // "verbose" is not a level, so env_logger reads it as module "verbose"
    // at max level, and nothing else matches.
    assert_eq!(child_lines(Some("verbose")), Vec::<String>::new());
}

#[test]
fn init_writes_to_stderr_not_stdout() {
    let exe = std::env::current_exe().expect("test binary path");
    let out = Command::new(exe)
        .args([
            "--exact",
            "child_logs_at_every_level",
            "--nocapture",
            "--quiet",
        ])
        .env(CHILD_VAR, "1")
        .env_remove("RUST_LOG")
        .env_remove("RUST_LOG_STYLE")
        .output()
        .expect("spawn child test binary");
    assert!(out.status.success(), "child failed: {out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(!stdout.contains("remo_core::client"), "{stdout}");
    // Without a line on stderr the check above would pass for a child that
    // logged nothing at all.
    assert!(
        stderr.contains("INFO  remo_core::client: a info"),
        "{stderr}"
    );
}
