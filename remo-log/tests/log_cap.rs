//! The cap on third-party libraries' records: `LibraryCap` in front of the
//! logger `builder` makes, as `init` installs it.
//!
//! A library writes its `trace` lines for its own debugging, with no idea what
//! passes through it, and the proxy relays the password and the clipboard in
//! clear: tungstenite's print every websocket frame (PRX-TRACE-1,
//! `docs/audit/2026-09-29-proxy-trace-logs-payloads.md`). `RUST_LOG` cannot be
//! trusted to keep them out, since `env_filter` takes the longest directive
//! that matches, and a user's `tungstenite::protocol::frame=trace` beats any
//! shorter one a binary adds. So these tests hold the cap to dropping every
//! record above `debug` from outside this workspace's crates under
//! any filter at all, and to changing nothing else.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::sync::atomic::{AtomicUsize, Ordering};

mod common;

use common::{captured, Capture};
use log::{Level, LevelFilter, Log};
use proptest::prelude::*;
use remo_log::{LibraryCap, LIBRARY_MAX_LEVEL, WORKSPACE_CRATES};

/// That logger behind the cap.
fn capped(filter: &str) -> (LibraryCap<env_logger::Logger>, Capture) {
    let (logger, sink) = captured(Some(filter));
    (LibraryCap::new(logger), sink)
}

fn emit(logger: &dyn Log, level: Level, target: &str, message: &str) {
    logger.log(
        &log::Record::builder()
            .level(level)
            .target(target)
            .args(format_args!("{message}"))
            .build(),
    );
}

fn enabled(logger: &dyn Log, level: Level, target: &str) -> bool {
    logger.enabled(&log::Metadata::builder().level(level).target(target).build())
}

/// tungstenite's module for frames, whose `trace` lines print them.
const FRAMES: &str = "tungstenite::protocol::frame";

#[test]
fn the_cap_is_debug() {
    assert_eq!(LIBRARY_MAX_LEVEL, LevelFilter::Debug);
}

#[test]
fn under_rust_log_trace_a_library_keeps_debug_and_loses_trace() {
    let (logger, sink) = capped("trace");
    emit(&logger, Level::Trace, FRAMES, "a frame");
    emit(&logger, Level::Debug, FRAMES, "a step");
    emit(&logger, Level::Trace, "remo_proxy", "ours");
    assert_eq!(
        sink.lines(),
        [
            "DEBUG tungstenite::protocol::frame: a step",
            "TRACE remo_proxy: ours",
        ]
    );
}

#[test]
fn a_longer_directive_for_the_library_does_not_lift_the_cap() {
    let filter = format!("warn,{FRAMES}=trace");
    // The directive itself lets the frame through: what drops it is the cap.
    let (bare, _) = captured(Some(&filter));
    assert!(enabled(&bare, Level::Trace, FRAMES));

    let (logger, sink) = capped(&filter);
    emit(&logger, Level::Trace, FRAMES, "a frame");
    emit(&logger, Level::Debug, FRAMES, "a step");
    assert_eq!(sink.lines(), ["DEBUG tungstenite::protocol::frame: a step"]);
}

#[test]
fn under_rust_log_trace_every_crate_of_ours_keeps_trace() {
    let (logger, sink) = capped("trace");
    for target in [
        "remo_core",
        "remo_core::protocol::rdpgfx",
        "remo_proxy",
        "remo_live",
        "remo_log",
        "remo_spki",
    ] {
        emit(&logger, Level::Trace, target, "ours");
    }
    assert_eq!(sink.lines().len(), 6, "{:#?}", sink.lines());
}

#[test]
fn only_a_target_in_a_remo_crate_is_ours() {
    // A crate of ours is named `remo-*`, so its targets start
    // `remo_`; a name that only looks close, or that has ours further
    // down its path, is a library's.
    let (logger, sink) = capped("trace");
    for target in [
        "remo",
        "remox",
        "remo-core",
        "x::remo_core",
        "",
        "rustls",
        "tokio_tungstenite::compat",
        // PX-10 (inventory 2026-10-17): the prefix alone is not ours. A
        // crates.io crate may be named `remo_*`, and any library may log
        // with an explicit `target:` that starts so.
        "remo_evil",
        "remo_core_x",
        "remo_proxyx::frame",
        "remo_",
    ] {
        emit(&logger, Level::Trace, target, "a library's");
    }
    assert_eq!(sink.lines(), Vec::<String>::new());
}

/// Whether `target` is in one of `WORKSPACE_CRATES`, as the cap reads it.
fn is_ours(target: &str) -> bool {
    WORKSPACE_CRATES.iter().any(|name| {
        target
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    })
}

#[test]
fn the_crates_called_ours_are_the_workspace_members() {
    // A crate added to the workspace and not here would be capped like a
    // library; one named here and not a member would let a stranger by.
    let manifest =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../Cargo.toml")).unwrap();
    let members = manifest
        .split_once("members = [")
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(list, _)| list)
        .expect("the root manifest lists its members");
    let mut members: Vec<String> = members
        .split(',')
        .map(|m| m.trim().trim_matches('"').replace('-', "_"))
        .filter(|m| !m.is_empty())
        .collect();
    let mut ours: Vec<String> = WORKSPACE_CRATES.iter().map(|c| (*c).to_owned()).collect();
    members.sort();
    ours.sort();
    assert_eq!(members, ours);
}

/// The libraries the proxy and the live checks run, by the names they log
/// under: those that write through `log`
/// (`cargo tree -e normal -i log --depth 1` for `remo-proxy`), those whose
/// `tracing` events reached it through `tracing`'s `log` feature, which
/// axum's default `tower-log` turned on in the proxy's graph until those
/// defaults were turned off (P-12, docs/audit/2026-11-06-release-review/: no
/// crate of the graph depends on `tracing` since, `-i tracing`), every
/// direct dependency of the proxy or of `remo-tls`, which both run, as of
/// 2026-10-01, and the live harness's as of 2026-11-06. The properties below
/// draw targets at random as well, but a random target never spells a real
/// crate's name, so an exception made for one by name would pass them.
const LIBRARIES: [&str; 23] = [
    // Through `log` today.
    "tungstenite",
    "tokio_tungstenite",
    "rustls",
    // Through `tracing` until 2026-11-06; kept, as a name costs nothing to
    // hold and a dependency's defaults can bring the bridge back.
    "tracing",
    "axum",
    "axum_core",
    "tower",
    // The proxy's direct dependencies.
    "tower_http",
    "tokio",
    "hyper",
    "hyper_util",
    "tower_service",
    "futures_util",
    "clap",
    "log",
    // The live harness's own, by
    // `cargo tree -p remo-live -e normal --depth 1`, and the socket
    // libraries under tokio, which both run.
    "socket2",
    "libc",
    "async_trait",
    "zeroize",
    // `remo-tls`'s.
    "tokio_rustls",
    "sha2",
    // The logger's own, which both install.
    "env_logger",
    "env_filter",
];

#[test]
fn every_library_the_binaries_run_is_capped_by_name() {
    for name in LIBRARIES {
        let module = format!("{name}::protocol");
        for filter in [
            "trace".to_owned(),
            format!("{name}=trace"),
            format!("warn,{module}=trace"),
        ] {
            let (logger, sink) = capped(&filter);
            emit(&logger, Level::Trace, &module, "a library's");
            // Live: the same target's `debug` gets through the same filter,
            // so what drops the `trace` record is the cap.
            emit(&logger, Level::Debug, &module, "a step");
            assert_eq!(
                sink.lines(),
                [format!("DEBUG {module}: a step")],
                "under {filter:?}"
            );
        }
        let (logger, sink) = capped("trace");
        emit(&logger, Level::Trace, name, "a library's");
        assert!(sink.lines().is_empty(), "{name}: {:?}", sink.lines());
    }
}

#[test]
fn enabled_answers_as_log_does() {
    let (logger, _) = capped("trace");
    assert!(!enabled(&logger, Level::Trace, FRAMES));
    assert!(enabled(&logger, Level::Debug, FRAMES));
    assert!(enabled(&logger, Level::Trace, "remo_core::client"));
    let (logger, _) = capped("info");
    assert!(!enabled(&logger, Level::Debug, FRAMES));
    assert!(!enabled(&logger, Level::Trace, "remo_core::client"));
}

/// A logger that counts the flushes it is asked for.
#[derive(Default)]
struct Flushes(AtomicUsize);

impl Log for Flushes {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, _: &log::Record) {}

    fn flush(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn a_flush_reaches_the_logger_behind_the_cap() {
    // Behind a reference, as a test's own capture sits behind it.
    let flushes = Flushes::default();
    let logger = LibraryCap::new(&flushes);
    logger.flush();
    assert_eq!(flushes.0.load(Ordering::Relaxed), 1);
}

fn any_level() -> impl Strategy<Value = Level> {
    prop_oneof![
        Just(Level::Error),
        Just(Level::Warn),
        Just(Level::Info),
        Just(Level::Debug),
        Just(Level::Trace),
    ]
}

/// A target outside this workspace: module paths, anything at all, and the
/// modules of the libraries the proxy and the live checks run.
///
/// Never a line break: `Capture` tells records apart by line.
fn library_target() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z_][a-z0-9_]*(::[a-z_][a-z0-9_]*){0,3}",
        ".*",
        "remo[^_\n].*",
        "remo_[a-z0-9_]*(::[a-z_][a-z0-9_]*){0,3}",
        (
            prop::sample::select(&LIBRARIES[..]),
            "(::[a-z_][a-z0-9_]*){0,3}"
        )
            .prop_map(|(name, path)| format!("{name}{path}")),
    ]
    .prop_filter("not ours", |t| !is_ours(t))
}

/// A `RUST_LOG` value: anything at all, which seldom turns `trace` on, and
/// directive lists, which often do, for everything or for a module.
fn any_filter() -> impl Strategy<Value = String> {
    prop_oneof![
        ".*",
        "(trace|debug|info|warn|off|)(,[a-z_:]{0,12}(=(trace|debug|info|off))?)*",
        "([a-z_:]{0,12}=(trace|debug|off),)*(trace|TRACE|5)(/.*)?",
    ]
}

/// Any target: a library's, or one of ours.
fn any_target() -> impl Strategy<Value = String> {
    prop_oneof![
        library_target(),
        (
            prop::sample::select(&WORKSPACE_CRATES[..]),
            "(::[a-z_][a-z0-9_]*){0,3}"
        )
            .prop_map(|(name, path)| format!("{name}{path}")),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn no_library_record_above_debug_passes_under_any_filter(
        filter in any_filter(),
        target in library_target(),
    ) {
        let (logger, sink) = capped(&filter);
        emit(&logger, Level::Trace, &target, "m");
        prop_assert!(sink.lines().is_empty(), "{:?}", sink.lines());
        prop_assert!(!enabled(&logger, Level::Trace, &target));
    }

    #[test]
    fn no_library_record_above_debug_passes_a_directive_naming_it(
        target in "[a-z_][a-z0-9_]*(::[a-z_][a-z0-9_]*){0,3}",
        rest in "(,[a-z_:]*=(trace|debug|off))*",
    ) {
        prop_assume!(!is_ours(&target));
        let filter = format!("{target}=trace{rest}");
        let (logger, sink) = capped(&filter);
        emit(&logger, Level::Trace, &target, "m");
        prop_assert!(sink.lines().is_empty(), "{filter:?}: {:?}", sink.lines());
    }

    #[test]
    fn otherwise_the_cap_changes_nothing(
        filter in any_filter(),
        level in any_level(),
        target in any_target(),
    ) {
        let (bare, bare_sink) = captured(Some(&filter));
        let (logger, sink) = capped(&filter);
        emit(&bare, level, &target, "m");
        emit(&logger, level, &target, "m");
        let capped_away = level > LIBRARY_MAX_LEVEL && !is_ours(&target);
        if capped_away {
            prop_assert!(sink.lines().is_empty());
        } else {
            prop_assert_eq!(sink.lines(), bare_sink.lines());
            prop_assert_eq!(
                enabled(&logger, level, &target),
                enabled(&bare, level, &target)
            );
        }
    }
}
