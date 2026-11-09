//! Characterization of the line shape produced through the public API:
//! `<rfc3339 ms UTC> <LEVEL> <target>: <message>` and nothing else.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::{any_level, captured, is_rfc3339_millis_utc, Capture};
use log::{Level, LevelFilter, Log};
use proptest::prelude::*;
use remo_log::{builder, DEFAULT_FILTER};

fn record<'a>(level: Level, target: &'a str, args: std::fmt::Arguments<'a>) -> log::Record<'a> {
    log::Record::builder()
        .level(level)
        .target(target)
        .args(args)
        .build()
}

fn emit(logger: &env_logger::Logger, level: Level, target: &str, message: &str) {
    logger.log(
        &log::Record::builder()
            .level(level)
            .target(target)
            .args(format_args!("{message}"))
            .build(),
    );
}

/// Split one emitted line into (timestamp, level, target, message).
fn parse(line: &str) -> (&str, &str, &str, &str) {
    let (ts, rest) = line.split_once(' ').expect("timestamp");
    let (level, rest) = rest.split_at(5);
    let rest = rest.strip_prefix(' ').expect("space after level");
    let (target, message) = rest.split_once(": ").expect("target");
    (ts, level.trim_end(), target, message)
}

#[test]
fn line_matches_the_documented_example() {
    let (logger, sink) = captured(None);
    emit(
        &logger,
        Level::Info,
        "remo_proxy",
        "listening on http://0.0.0.0:8081",
    );
    let out = sink.contents();
    let (ts, level, target, message) = parse(out.strip_suffix('\n').unwrap());
    assert!(is_rfc3339_millis_utc(ts), "{ts:?}");
    assert_eq!(level, "INFO");
    assert_eq!(target, "remo_proxy");
    assert_eq!(message, "listening on http://0.0.0.0:8081");
}

#[test]
fn timestamp_is_current_utc_time() {
    let before = unix_seconds_now();
    let (logger, sink) = captured(None);
    emit(&logger, Level::Info, "x", "m");
    let after = unix_seconds_now();
    let out = sink.contents();
    let (ts, ..) = parse(&out);
    // The stamp is wall time in UTC: read back as seconds since the epoch it
    // falls between the clock's readings either side of the record, which a
    // local-time or epoch-based stamp would not.
    let stamped = rfc3339_seconds(ts);
    assert!(
        before <= stamped && stamped <= after,
        "{ts}: {before}..={after}"
    );
}

fn unix_seconds_now() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    i64::try_from(since.as_secs()).unwrap()
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` as whole seconds since the Unix epoch, through
/// the proleptic Gregorian day count (Howard Hinnant's `days_from_civil`).
fn rfc3339_seconds(ts: &str) -> i64 {
    let num = |range: std::ops::Range<usize>| -> i64 { ts[range].parse().unwrap() };
    let (year, month, day) = (num(0..4), num(5..7), num(8..10));
    let (hour, minute, second) = (num(11..13), num(14..16), num(17..19));
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + hour * 3_600 + minute * 60 + second
}

#[test]
fn rfc3339_seconds_reads_known_instants() {
    assert_eq!(rfc3339_seconds("1970-01-01T00:00:00.000Z"), 0);
    assert_eq!(rfc3339_seconds("2000-03-01T00:00:00.000Z"), 951_868_800);
    assert_eq!(rfc3339_seconds("2026-10-18T12:34:56.789Z"), 1_792_326_896);
}

#[test]
fn levels_are_padded_to_five_columns() {
    let (logger, sink) = captured(Some("trace"));
    for level in [
        Level::Error,
        Level::Warn,
        Level::Info,
        Level::Debug,
        Level::Trace,
    ] {
        emit(&logger, level, "x", "m");
    }
    let out = sink.contents();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 5);
    let columns: Vec<usize> = lines.iter().map(|l| l.find(" x: m").unwrap()).collect();
    assert!(columns.iter().all(|c| *c == columns[0]), "{lines:?}");
    let levels: Vec<&str> = lines.iter().map(|l| parse(l).1).collect();
    assert_eq!(levels, ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"]);
}

#[test]
fn each_record_is_exactly_one_newline_terminated_line() {
    let (logger, sink) = captured(None);
    emit(&logger, Level::Info, "x", "first");
    emit(&logger, Level::Warn, "y", "second");
    let out = sink.contents();
    assert_eq!(out.matches('\n').count(), 2);
    let tails: Vec<&str> = out.lines().map(|l| &l[25..]).collect();
    assert_eq!(tails, ["INFO  x: first", "WARN  y: second"]);
    assert!(out.ends_with('\n'));
}

#[test]
fn multi_line_messages_are_not_indented_or_prefixed_again() {
    let (logger, sink) = captured(None);
    emit(&logger, Level::Info, "x", "line one\n  line two");
    assert!(sink.contents().ends_with("INFO  x: line one\n  line two\n"));
}

#[test]
fn default_filter_shows_info_and_above_only() {
    let (logger, sink) = captured(None);
    emit(&logger, Level::Trace, "x", "t");
    emit(&logger, Level::Debug, "x", "d");
    emit(&logger, Level::Info, "x", "i");
    emit(&logger, Level::Warn, "x", "w");
    emit(&logger, Level::Error, "x", "e");
    let out = sink.contents();
    let levels: Vec<&str> = out.lines().map(|l| parse(l).1).collect();
    assert_eq!(levels, ["INFO", "WARN", "ERROR"]);
}

#[test]
fn filter_syntax_is_rust_log() {
    let (logger, sink) = captured(Some("warn,remo_core::protocol::rdpgfx=trace"));
    assert_eq!(logger.filter(), LevelFilter::Trace);
    emit(&logger, Level::Info, "remo_proxy", "hidden");
    emit(
        &logger,
        Level::Trace,
        "remo_core::protocol::rdpgfx",
        "shown",
    );
    emit(&logger, Level::Trace, "remo_core::protocol::zgfx", "hidden");
    emit(&logger, Level::Warn, "remo_core::protocol::zgfx", "shown");
    let out = sink.contents();
    let targets: Vec<(&str, &str)> = out.lines().map(|l| (parse(l).2, parse(l).3)).collect();
    assert_eq!(
        targets,
        [
            ("remo_core::protocol::rdpgfx", "shown"),
            ("remo_core::protocol::zgfx", "shown"),
        ]
    );
}

/// The messages of `messages`, each logged at `info`, that the logger built
/// from `filter` writes, in order.
fn kept(filter: &str, messages: &[&str]) -> Vec<String> {
    let (logger, sink) = captured(Some(filter));
    for message in messages {
        emit(&logger, Level::Info, "remo_proxy", message);
    }
    sink.contents()
        .lines()
        .map(|l| parse(l).3.to_owned())
        .collect()
}

/// `RUST_LOG=<directives>/<text>` keeps the records whose message contains
/// the text as it is written. env_logger is built without its regex feature
/// (RD-5, docs/audit/2026-11-06-release-review/), so `.`, `^`, `[` and the
/// rest are characters like any other: `info/a.c` no longer keeps "abc", and
/// a lone `[`, which as a regex env_filter refused with a warning and then
/// kept every line, keeps the messages that have one.
#[test]
fn a_slash_text_is_a_plain_substring_of_the_message() {
    let messages = [
        "abc",
        "a.c",
        "session opened",
        "[client] session ended",
        "^session",
    ];
    assert_eq!(kept("info/a.c", &messages), ["a.c"]);
    assert_eq!(kept("info/^session", &messages), ["^session"]);
    assert_eq!(kept("info/[", &messages), ["[client] session ended"]);
    assert_eq!(
        kept("info/session", &messages),
        ["session opened", "[client] session ended", "^session"]
    );
}

/// The text is looked for in the message alone, not in the target, the level
/// or the timestamp the written line also carries.
#[test]
fn a_slash_text_is_looked_for_in_the_message_alone() {
    let (logger, sink) = captured(Some("info/remo_proxy"));
    emit(&logger, Level::Info, "remo_proxy", "listening");
    emit(&logger, Level::Info, "x", "remo_proxy says");
    assert_eq!(sink.lines(), ["INFO  x: remo_proxy says"]);
}

#[test]
fn off_filter_emits_nothing() {
    let (logger, sink) = captured(Some("off"));
    emit(&logger, Level::Error, "x", "e");
    assert_eq!(sink.contents(), "");
}

#[test]
fn builder_can_be_adjusted_before_installing() {
    // The doc promise: callers get the Builder back and may override it.
    let (logger, sink) = {
        let sink = Capture::default();
        let mut b = remo_log::builder(Some("error"));
        b.filter_level(LevelFilter::Debug);
        b.target(env_logger::Target::Pipe(Box::new(sink.clone())));
        (b.build(), sink)
    };
    emit(&logger, Level::Debug, "x", "d");
    assert!(sink.contents().ends_with("DEBUG x: d\n"));
}

#[test]
fn builder_none_equals_builder_default_filter() {
    assert_eq!(
        builder(None).build().filter(),
        builder(Some(DEFAULT_FILTER)).build().filter()
    );
}

#[test]
fn builder_honours_an_explicit_filter() {
    assert_eq!(builder(Some("trace")).build().filter(), LevelFilter::Trace);
    assert_eq!(builder(Some("off")).build().filter(), LevelFilter::Off);
}

#[test]
fn builder_treats_empty_filter_as_error_only() {
    // env_logger's fallback directive when RUST_LOG is set but empty.
    assert_eq!(builder(Some("")).build().filter(), LevelFilter::Error);
}

#[test]
fn builder_accepts_upper_case_levels() {
    assert_eq!(builder(Some("DEBUG")).build().filter(), LevelFilter::Debug);
}

#[test]
fn builder_module_filter_matches_by_path_prefix() {
    let logger = builder(Some("remo_core=debug")).build();
    let inside = record(Level::Debug, "remo_core::client", format_args!("m"));
    let outside = record(Level::Debug, "remo_proxy", format_args!("m"));
    assert!(logger.matches(&inside));
    assert!(!logger.matches(&outside));
}

#[test]
fn builder_output_has_no_ansi_escapes() {
    let (logger, sink) = captured(Some("debug"));
    logger.log(&record(Level::Error, "x", format_args!("m")));
    assert!(!sink.contents().contains('\x1b'));
}

#[test]
fn builder_escapes_control_characters_on_a_pipe() {
    // The formatter escapes every control character but tab and LF before
    // env_logger's sink sees it (PX-51), so anstream, which on a pipe drops
    // NUL, DEL and escape sequences, has none left to drop.
    let (logger, sink) = captured(Some("trace"));
    logger.log(&record(
        Level::Info,
        "x",
        format_args!("a\0b\x1b[31mc\x1b[0md\x7fe\tf\rg"),
    ));
    assert!(
        sink.contents()
            .ends_with("INFO  x: a\\u{0}b\\u{1b}[31mc\\u{1b}[0md\\u{7f}e\tf\\rg\n"),
        "{:?}",
        sink.contents()
    );
}

#[test]
fn builder_always_style_escapes_control_characters_too() {
    // The terminal path (colours on) does not sanitise at all, so without
    // the formatter's escaping a peer's ESC would reach the terminal.
    let sink = Capture::default();
    let logger = builder(Some("trace"))
        .target(env_logger::Target::Pipe(Box::new(sink.clone())))
        .write_style(env_logger::WriteStyle::Always)
        .build();
    logger.log(&record(Level::Info, "x", format_args!("a\0b\x1b[31mc")));
    assert!(
        sink.contents().ends_with("INFO  x: a\\u{0}b\\u{1b}[31mc\n"),
        "{:?}",
        sink.contents()
    );
}

#[test]
fn builder_flush_is_a_no_op_that_does_not_panic() {
    let (logger, _sink) = captured(None);
    logger.flush();
}

/// What `a_slash_text_keeps_a_message_exactly_when_it_contains_the_text`
/// draws its text and message from: `a`, `b`, a space and every character a
/// regex reads as syntax, never the `/` that ends the directives.
const SLASH_TEXT: &str = "[ab .^$*+?()\\[\\]{}|\\\\]{0,4}";

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn any_record_round_trips_through_the_line_format(
        level in any_level(),
        target in "[a-z_][a-z0-9_]*(::[a-z_][a-z0-9_]*)*",
        // The formatter escapes control characters but tab and LF
        // (builder_escapes_control_characters_on_a_pipe), so keep the rest
        // out; LF would split the line this reads back.
        message in "([^\\p{Cc}]|\\t)*",
    ) {
        let (logger, sink) = captured(Some("trace"));
        emit(&logger, level, &target, &message);
        let out = sink.contents();
        let line = out.strip_suffix('\n').unwrap();
        let (ts, got_level, got_target, got_message) = parse(line);
        prop_assert!(is_rfc3339_millis_utc(ts));
        prop_assert_eq!(got_level, level.as_str());
        prop_assert_eq!(got_target, target.as_str());
        prop_assert_eq!(got_message, message.as_str());
    }

    #[test]
    fn any_filter_string_builds_a_logger(filter in ".*") {
        let (logger, sink) = captured(Some(&filter));
        emit(&logger, Level::Error, "remo_core::client", "m");
        emit(&logger, Level::Trace, "remo_core::client", "m");
        let out = sink.contents();
        prop_assert!(out.lines().count() <= 2);
        for line in out.lines() {
            let (ts, level, target, message) = parse(line);
            prop_assert!(is_rfc3339_millis_utc(ts));
            prop_assert!(level == "ERROR" || level == "TRACE");
            prop_assert_eq!(target, "remo_core::client");
            prop_assert_eq!(message, "m");
        }
    }

    /// Whatever the text, a record is kept exactly when its message contains
    /// it. The text and the message are drawn from `SLASH_TEXT`'s few
    /// characters, regex syntax among them, so that both answers come up and
    /// a pattern reading of the text would be caught.
    #[test]
    fn a_slash_text_keeps_a_message_exactly_when_it_contains_the_text(
        text in SLASH_TEXT,
        before in SLASH_TEXT,
        after in SLASH_TEXT,
        inside in any::<bool>(),
    ) {
        let message = if inside {
            format!("{before}{text}{after}")
        } else {
            format!("{before}{after}")
        };
        let (logger, sink) = captured(Some(&format!("trace/{text}")));
        emit(&logger, Level::Info, "x", &message);
        prop_assert_eq!(
            !sink.contents().is_empty(),
            message.contains(&text),
            "{:?} in {:?}", text, message
        );
    }

    #[test]
    fn builder_never_panics_on_structured_filters(
        module in "[a-z_][a-z0-9_]*(::[a-z_][a-z0-9_]*){0,3}",
        level in "(off|error|warn|info|debug|trace|OFF|TRACE|0|5|9|bogus)",
        // A text to look for in the message, which is not a regex (RD-5).
        text in "(/.*)?",
    ) {
        for filter in [
            level.clone(),
            format!("{module}={level}"),
            module.clone(),
            format!("{level},{module}={level}{text}"),
            format!(",,{module}=,{level}"),
            format!("{module}={level}={level}"),
        ] {
            let logger = builder(Some(&filter)).build();
            let r = record(Level::Error, &module, format_args!("m"));
            let _ = logger.matches(&r);
        }
    }
}
