//! Shared presentation for the remo native binary, the proxy: the logger
//! it installs, and the help page it prints. A crate of its own, though it
//! has one binary to serve, because the live checks install the same
//! logger, cap included.
//!
//! Libraries in this workspace only use the [`log`] facade. The binary calls
//! [`init`] once at startup so every crate emits lines in the same shape:
//!
//! ```text
//! 2026-09-19T16:04:12.345Z INFO  remo_proxy: listening on http://127.0.0.1:8081
//! ```
//!
//! The level is chosen with the standard `RUST_LOG` variable (for example
//! `RUST_LOG=debug` or `RUST_LOG=remo_core::protocol::rdpgfx=trace`). When it
//! is not set, `info` and above are shown. A `/text` after the directives
//! keeps only the records whose message contains that text as it is written
//! (`RUST_LOG=info/session`): env_logger is built without its regex feature,
//! which was 1.4 MB of the proxy (RD-5,
//! `docs/audit/2026-11-06-release-review/`). Whatever it says, a library from
//! outside this workspace logs at most at `debug` ([`LibraryCap`]): its
//! `trace` lines are for its own debugging, and the websocket library's print
//! every frame the proxy relays, the password and the clipboard among them.
//!
//! Message convention: text we write ourselves is lowercase without trailing
//! punctuation, like std's own error messages. Protocol names, PDU names,
//! identifiers and values keep their own spelling (`X.224`, `START_FRAME`, `TLS`).

#![forbid(unsafe_code)]

use std::io::Write;

use env_logger::Builder;
use log::{Level, LevelFilter, Log};

/// Level used when `RUST_LOG` is not set.
pub const DEFAULT_FILTER: &str = "info";

/// Render one log line without the trailing newline.
///
/// Kept free of I/O so the exact output shape can be unit tested. Control
/// characters in the message other than LF and tab are written escaped, as
/// `char::escape_default` spells them (`\u{1b}`, `\r`): a message may carry
/// a peer's text, and on a terminal env_logger writes it unfiltered, where
/// an ESC is an escape sequence and a CR overwrites the line (PX-51).
fn format_line(timestamp: &str, level: Level, target: &str, message: &str) -> String {
    let mut line = format!("{timestamp} {level:<5} {target}: ");
    for c in message.chars() {
        if c.is_control() && c != '\n' && c != '\t' {
            line.extend(c.escape_default());
        } else {
            line.push(c);
        }
    }
    line
}

/// Build the logger from `filter`, or from [`DEFAULT_FILTER`] when `None`.
///
/// `filter` uses the `RUST_LOG` syntax, its `/text` looked for in each
/// message as written rather than read as a regex. The builder is returned so
/// callers and tests can inspect or adjust it before installing.
///
/// Install it only through [`init`], or as `install(builder(f).build(), max)`
/// ([`install`]). `env_logger`'s own `init` and `try_init` would install it
/// without the [`LibraryCap`], and a library's `trace` lines, the websocket
/// frames the proxy relays among them, would reach the log (PRX-TRACE-1).
pub fn builder(filter: Option<&str>) -> Builder {
    let mut builder = Builder::new();
    builder.parse_filters(filter.unwrap_or(DEFAULT_FILTER));
    builder.format(|buf, record| {
        let ts = buf.timestamp_millis();
        writeln!(
            buf,
            "{}",
            format_line(
                &ts.to_string(),
                record.level(),
                record.target(),
                &record.args().to_string()
            )
        )
    });
    builder
}

/// The most detail a library outside this workspace may log, whatever
/// `RUST_LOG` asks for.
///
/// A library writes its `trace` lines for its own debugging, with no idea
/// what passes through it, and the proxy relays the password and the
/// clipboard in clear: tungstenite's print every websocket frame, both ways
/// (PRX-TRACE-1, `docs/audit/2026-09-29-proxy-trace-logs-payloads.md`).
pub const LIBRARY_MAX_LEVEL: LevelFilter = LevelFilter::Debug;

/// This workspace's crates, by the names they log under. Held to the root
/// manifest's members by `tests/log_cap.rs`.
pub const WORKSPACE_CRATES: [&str; 7] = [
    "remo_core",
    "remo_wasm",
    "remo_proxy",
    "remo_log",
    "remo_spki",
    "remo_tls",
    "remo_live",
];

/// Whether `target` is in one of [`WORKSPACE_CRATES`]: the crate's name,
/// alone or followed by `::`. The `remo_` prefix alone would let by a
/// crates.io crate so named, or any library logging with an explicit
/// `target:` that starts so (PX-10).
fn from_this_workspace(target: &str) -> bool {
    WORKSPACE_CRATES.iter().any(|name| {
        target
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    })
}

/// A logger in front of another that drops every record above
/// [`LIBRARY_MAX_LEVEL`] from outside this workspace's crates, and hands
/// every other record to the logger behind it, whose own filter decides.
///
/// A wrapper, and not a filter directive, because `env_filter` takes the
/// longest directive that matches a target: a `tungstenite=debug` added to
/// `RUST_LOG`'s would lose to a user's `tungstenite::protocol::frame=trace`.
/// Generic over the logger it fronts so that a test's own capture can sit
/// behind it as `env_logger`'s does in [`init`].
pub struct LibraryCap<L> {
    inner: L,
}

impl<L> LibraryCap<L> {
    /// Put the cap in front of `inner`.
    pub const fn new(inner: L) -> Self {
        Self { inner }
    }

    fn allows(metadata: &log::Metadata) -> bool {
        metadata.level() <= LIBRARY_MAX_LEVEL || from_this_workspace(metadata.target())
    }
}

impl<L: Log> Log for LibraryCap<L> {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        Self::allows(metadata) && self.inner.enabled(metadata)
    }

    // The `log!` macros call this without asking `enabled` first, so the cap
    // is applied here on its own account.
    fn log(&self, record: &log::Record) {
        if Self::allows(record.metadata()) {
            self.inner.log(record);
        }
    }

    fn flush(&self) {
        self.inner.flush();
    }
}

/// Install `logger` as the global logger behind a [`LibraryCap`], with
/// `max_level` as the most detail any record may have.
///
/// This is how [`init`] installs `env_logger`, and how a test installs a
/// capture of its own and still sees what the binary's log would.
///
/// # Errors
///
/// When a global logger is already installed, which the process keeps.
pub fn install<L: Log + 'static>(
    logger: L,
    max_level: LevelFilter,
) -> Result<(), log::SetLoggerError> {
    log::set_boxed_logger(Box::new(LibraryCap::new(logger)))?;
    // Not lowered to the cap: our own crates keep whatever `RUST_LOG` gives
    // them, and the cap drops the libraries' records one by one.
    log::set_max_level(max_level);
    Ok(())
}

/// Install the global logger, reading the filter from `RUST_LOG`, behind the
/// cap on libraries' records.
///
/// Safe to call more than once: later calls are ignored.
pub fn init() {
    let filter = std::env::var("RUST_LOG").ok();
    let logger = builder(filter.as_deref()).build();
    let max_level = logger.filter();
    let _ = install(logger, max_level);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn any_level() -> impl Strategy<Value = Level> {
        prop_oneof![
            Just(Level::Error),
            Just(Level::Warn),
            Just(Level::Info),
            Just(Level::Debug),
            Just(Level::Trace),
        ]
    }

    #[test]
    fn default_filter_is_info() {
        assert_eq!(DEFAULT_FILTER, "info");
    }

    #[test]
    fn format_line_has_timestamp_level_target_and_message() {
        let line = format_line(
            "2026-09-19T16:04:12.345Z",
            Level::Info,
            "remo_proxy",
            "listening",
        );
        assert_eq!(line, "2026-09-19T16:04:12.345Z INFO  remo_proxy: listening");
    }

    #[test]
    fn format_line_pads_level_so_messages_align() {
        let warn = format_line("t", Level::Warn, "x", "m");
        let error = format_line("t", Level::Error, "x", "m");
        assert_eq!(warn, "t WARN  x: m");
        assert_eq!(error, "t ERROR x: m");
        assert_eq!(warn.find(": m"), error.find(": m"));
    }

    #[test]
    fn format_line_renders_every_level_upper_case() {
        assert_eq!(format_line("t", Level::Error, "x", "m"), "t ERROR x: m");
        assert_eq!(format_line("t", Level::Warn, "x", "m"), "t WARN  x: m");
        assert_eq!(format_line("t", Level::Info, "x", "m"), "t INFO  x: m");
        assert_eq!(format_line("t", Level::Debug, "x", "m"), "t DEBUG x: m");
        assert_eq!(format_line("t", Level::Trace, "x", "m"), "t TRACE x: m");
    }

    #[test]
    fn format_line_keeps_message_verbatim() {
        let line = format_line("t", Level::Debug, "x", "X.224 connect: user=Alice");
        assert!(line.ends_with("X.224 connect: user=Alice"));
    }

    #[test]
    fn format_line_does_not_trim_anything() {
        // Empty parts, embedded newlines and tabs pass straight through.
        assert_eq!(format_line("", Level::Info, "", ""), " INFO  : ");
        assert_eq!(
            format_line("t", Level::Info, "x", "two\nlines\t "),
            "t INFO  x: two\nlines\t "
        );
    }

    /// A message can carry a peer's text, and on a terminal env_logger
    /// writes it as it is, so an ESC in it would be a terminal escape and a
    /// CR could overwrite the line (PX-51). Every other control character
    /// (Unicode Cc: C0, DEL, C1) is written escaped, whatever the sink.
    #[test]
    fn format_line_escapes_control_characters_but_newline_and_tab() {
        assert_eq!(
            format_line("t", Level::Info, "x", "a\0b\x1b[31mc\rd\x7fe\u{9b}f"),
            "t INFO  x: a\\u{0}b\\u{1b}[31mc\\rd\\u{7f}e\\u{9b}f"
        );
    }

    #[test]
    fn init_can_be_called_twice() {
        init();
        init();
    }

    proptest! {
        #[test]
        fn format_line_round_trips(
            ts in "[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}\\.[0-9]{3}Z",
            level in any_level(),
            target in "[a-z_][a-z0-9_]*(::[a-z_][a-z0-9_]*)*",
            message in "([^\\p{Cc}]|[\\n\\t])*",
        ) {
            let line = format_line(&ts, level, &target, &message);
            let (got_ts, rest) = line.split_once(' ').unwrap();
            prop_assert_eq!(got_ts, ts.as_str());
            let (got_level, rest) = rest.split_at(5);
            prop_assert_eq!(got_level.trim_end(), level.as_str());
            let rest = rest.strip_prefix(' ').unwrap();
            let (got_target, got_message) = rest.split_once(": ").unwrap();
            prop_assert_eq!(got_target, target.as_str());
            prop_assert_eq!(got_message, message.as_str());
        }

        #[test]
        fn format_line_never_panics_and_has_fixed_overhead(
            ts in ".*",
            level in any_level(),
            target in ".*",
            message in "([^\\p{Cc}]|[\\n\\t])*",
        ) {
            let line = format_line(&ts, level, &target, &message);
            // "<ts> " + 5-wide level + " " + "<target>: " + message
            prop_assert_eq!(line.len(), ts.len() + 1 + 5 + 1 + target.len() + 2 + message.len());
            prop_assert!(line.starts_with(&ts));
            prop_assert!(line.ends_with(&message));
        }

        /// Whatever the message holds, what the line carries of it has no
        /// control character but LF and tab, and every other character of
        /// it is still there, in order.
        #[test]
        fn format_line_leaves_no_control_character_in_the_message(message in "\\PC*|.*|[\\x00-\\x{a0}]*") {
            let line = format_line("t", Level::Info, "x", &message);
            let written = line.strip_prefix("t INFO  x: ").unwrap();
            prop_assert!(
                !written.chars().any(|c| c.is_control() && c != '\n' && c != '\t'),
                "{:?}", written
            );
            let kept: String = message.chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').collect();
            let mut rest = written;
            for c in kept.chars() {
                let at = rest.find(c);
                prop_assert!(at.is_some(), "{:?} lost from {:?}", c, written);
                rest = &rest[at.unwrap() + c.len_utf8()..];
            }
        }

    }
}

/// Printing the help page the way the proxy wants it.
pub mod cli {
    /// Lay out a clap help page: two-space flags, one column of breathing
    /// room, and a blank line top and bottom.
    ///
    /// Three things, none of which clap can be asked for:
    ///
    /// 1. clap pads a flag that has no short form with four spaces so it
    ///    lines up under one that does (`help_template.rs`, `fn short`), then
    ///    prefixes every entry with a two-space `TAB`. Both are hard-coded and
    ///    `TAB` is `pub(crate)`. Those four columns come back out here, and
    ///    every line of a section moves together so the description column
    ///    stays where clap put it.
    /// 2. Every line gains one leading space, so no text sits against the
    ///    left edge of the terminal.
    /// 3. A blank line opens and closes the page, so it does not run into the
    ///    command that produced it or the prompt that follows.
    ///
    /// Pass what `clap::Command::render_help` returns for `-h`, or
    /// `render_long_help` for `--help`. This crate does not depend on clap,
    /// which is why those are named and not linked: the input is just text.
    #[must_use]
    pub fn help_page(help: &str) -> String {
        let body: Vec<String> = help
            .lines()
            .map(|line| match line.strip_prefix("      --") {
                Some(rest) => format!("  --{rest}"),
                None => line.to_string(),
            })
            // A blank line stays blank. clap indents the separator between a
            // flag's label and its detail, so in the long help these arrive
            // as whitespace rather than as an empty string; padding either
            // would leave trailing spaces on every blank line of the page.
            .map(|line| {
                if line.trim().is_empty() {
                    String::new()
                } else {
                    format!(" {line}")
                }
            })
            .collect();
        format!("\n{}\n\n", body.join("\n").trim_end())
    }

    #[cfg(test)]
    mod tests {
        use super::help_page;

        /// Only a long-only flag line loses four columns, and every line
        /// gains the one space that keeps text off the left edge.
        #[test]
        fn a_long_only_flag_loses_four_columns() {
            let before =
                "Options:\n  -h, --help  Print help\n\nListening:\n      --listen <L>  Address\n";
            let after = help_page(before);
            assert!(
                after.contains("\n   --listen <L>  Address"),
                "four columns out, one space in"
            );
            assert!(
                after.contains("   -h, --help  Print help"),
                "a short flag only gains the space"
            );
            assert!(
                after.starts_with("\n Options:"),
                "blank line first, then the padded heading"
            );
            assert!(after.ends_with("\n\n"), "and a blank line last");
        }

        /// Text that merely begins with six spaces is not a flag line.
        #[test]
        fn prose_indented_six_spaces_is_left_alone() {
            assert_eq!(help_page("      not a flag"), "\n       not a flag\n\n");
        }

        /// The page ends in exactly one blank line however many newlines
        /// clap put there, so the prompt never lands on the last flag and
        /// never floats three lines below it.
        #[test]
        fn the_page_ends_in_one_blank_line() {
            assert_eq!(help_page("      --a  x\n"), "\n   --a  x\n\n");
            assert_eq!(help_page("      --a  x"), "\n   --a  x\n\n");
            assert_eq!(help_page("      --a  x\n\n\n"), "\n   --a  x\n\n");
        }

        /// A blank line inside the page stays blank rather than becoming a
        /// line with one space on it, whether clap left it empty or left its
        /// indentation on it.
        #[test]
        fn a_blank_line_gains_no_trailing_space() {
            assert!(help_page("A:\n\nB:").contains("A:\n\n B:"));
            let long_help = help_page("      --a  label\n          \n          detail");
            assert!(
                long_help.contains("label\n\n"),
                "clap's indented separator is emptied, not padded: {long_help:?}"
            );
            assert!(
                !long_help.lines().any(|l| l.ends_with(' ')),
                "no line ends in a space"
            );
        }
    }
}
