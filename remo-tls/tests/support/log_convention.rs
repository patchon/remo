//! The scan behind the log-wording guards, `remo-tls/tests/log_convention.rs`
//! and `remo-live/tests/live_log_convention.rs`, which include
//! this file by path so that there is one reading of the rule for both
//! (PX-32, inventory 2026-10-17). Each guard reads its own crate's `src/`.
//!
//! `CLAUDE.md`'s logging conventions set the rule out: the words we write
//! ourselves are lowercase, like std's own error messages, with no trailing
//! punctuation or ellipsis, while identifiers, protocol names and values keep
//! their spelling (`X.224`, `TLS`, `AVC420`, `START_FRAME`, `--server-ca`).
//! Neither rustc nor clippy reads message text, so three habits break it
//! quietly: a sentence opened with a capitalised English word, a typographic
//! dash or ellipsis pasted into the text, and a sentence's full stop (or an
//! ASCII `...`) at the end. Each costs the reader: capitalisation makes one
//! line look like the start of a record when it is not, a non-ASCII dash
//! cannot be typed into a `grep` or a `RUST_LOG` filter from a plain keyboard,
//! and a trailing stop makes the line read as prose rather than one record.

// Each guard that includes this uses part of it.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

/// The `log` facade macros that take a message.
const LEVELS: &[&str] = &["error", "warn", "info", "debug", "trace"];

/// Characters that belong to prose, not to a log line: the reader cannot type
/// them into a filter. The arrow `→` is deliberately not here; it stands
/// between two values (`{}x{} → {}:{}`) rather than inside our wording, and
/// core writes transitions the same way.
const TYPOGRAPHIC: &[(char, &str)] = &[
    ('\u{2014}', "em dash"),
    ('\u{2013}', "en dash"),
    ('\u{2026}', "ellipsis"),
];

/// What a message may not end with: a sentence's punctuation. A message that
/// ends in a value (`{}`, `{:?}`) is not affected, whatever the value prints.
const TRAILING: &[char] = &['.', '!', '?', ',', ';', ':'];

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("readable source dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// True when `haystack[..at]` ends where an identifier cannot continue, so
/// `log::warn!(` and a bare imported `warn!(` both count while the `warn!(`
/// inside `my_warn!(` does not.
fn is_macro_start(haystack: &str, at: usize) -> bool {
    let before = &haystack[..at];
    if let Some(head) = before.strip_suffix("log::") {
        return !head.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ':');
    }
    !before.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == ':')
}

/// Reads a Rust string literal that starts at the opening quote of `s`,
/// resolving the two escapes that appear in message text (`\"` and `\\`).
/// `None` when `s` does not start with a quote, which is how a call whose
/// first argument is not a literal is skipped.
fn read_literal(s: &str) -> Option<String> {
    let mut chars = s.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => out.push(chars.next()?),
            _ => out.push(c),
        }
    }
    None
}

/// Every `log::` message in `text`, as (1-based line of the call, message).
/// rustfmt leaves the format string on the macro's own line or alone on the
/// next one, so those are the two places looked at; anything else is not a
/// literal and is left to the reader.
pub fn log_messages(text: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        for level in LEVELS {
            let pattern = format!("{level}!(");
            for (at, _) in line.match_indices(&pattern) {
                if !is_macro_start(line, at) {
                    continue;
                }
                let rest = &line[at + pattern.len()..];
                let arg = if rest.trim().is_empty() {
                    lines.get(idx + 1).map(|l| l.trim()).unwrap_or("")
                } else {
                    rest.trim_start()
                };
                if let Some(message) = read_literal(arg) {
                    out.push((idx + 1, message));
                }
            }
        }
        // `log!(level, "...")`, whose level is a value the caller chose:
        // the message is the literal after the first comma, on the macro's
        // line or one of the next two, which is where rustfmt puts it.
        for (at, _) in line.match_indices("log!(") {
            if !is_macro_start(line, at) {
                continue;
            }
            let call: String = std::iter::once(&line[at + "log!(".len()..])
                .chain(lines.iter().skip(idx + 1).take(2).copied())
                .collect::<Vec<_>>()
                .join(" ");
            if let Some((_, after)) = call.split_once(',') {
                if let Some(message) = read_literal(after.trim_start()) {
                    out.push((idx + 1, message));
                }
            }
        }
    }
    out
}

/// The message without the `[module]` prefix core and the libraries put in
/// front of protocol lines, since the prefix is a name and not our wording.
pub fn message_text(message: &str) -> &str {
    match message.strip_prefix('[') {
        Some(rest) => match rest.split_once("] ") {
            Some((_, text)) => text,
            None => message,
        },
        None => message,
    }
}

/// True when `word` is an English word we capitalised: an initial capital
/// with nothing but lowercase letters behind it. `RDP`, `AVC420`, `X.224`,
/// `ServerTls` and `RdpEvent::Bitmap` are names that keep their spelling, so
/// they are not.
pub fn capitalised_prose(word: &str) -> bool {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let rest = chars.as_str();
    first.is_ascii_uppercase() && !rest.is_empty() && rest.chars().all(|c| c.is_ascii_lowercase())
}

/// What `text` breaks of the rules, one line per offence.
pub fn offences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (line, message) in log_messages(text) {
        let word = message_text(&message)
            .split_whitespace()
            .next()
            .unwrap_or("");
        if capitalised_prose(word) {
            out.push(format!("{line}: opens with a capital: {message}"));
        }
        for (ch, name) in TYPOGRAPHIC {
            if message.contains(*ch) {
                out.push(format!("{line}: {name} in {message}"));
            }
        }
        if message.contains("...") {
            out.push(format!("{line}: ASCII ellipsis in {message}"));
        } else if message.trim_end().ends_with(TRAILING) {
            out.push(format!("{line}: trailing punctuation in {message}"));
        }
    }
    out
}

/// Every offence under the crate's `src/`, as `file:line: offence`. Fails
/// the test when the scan finds no message at all, since a guard that reads
/// nothing passes on everything.
pub fn crate_offences(manifest_dir: &str) -> Vec<String> {
    let src = Path::new(manifest_dir).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src, &mut files);
    let mut found = 0;
    let mut offenders = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("readable source file");
        found += log_messages(&text).len();
        for offence in offences(&text) {
            offenders.push(format!("{}:{offence}", file.display()));
        }
    }
    assert!(found > 0, "no log messages found under {}", src.display());
    offenders
}

/// A guard that passes on what it cannot see is worse than none, so the
/// scan is shown to find each kind of offence, in both of rustfmt's shapes
/// and through `log!`, and to leave names, prefixes, values and other macros
/// alone.
#[test]
fn the_scan_finds_each_offence_and_nothing_else() {
    let text = concat!(
        "log::warn!(\"[tls] No system root certificates\");\n",
        "    log::debug!(\n        \"[tls] roots \u{2014} {}\",\n        n\n    );\n",
        "log::debug!(\"[tls] TLS handshake complete\");\n",
        "log::info!(\"ServerTls built\");\n",
        "my_log::warn!(\"Other macro\");\n",
        "log::trace!(count);\n",
        "log::log!(level, \"[tls] Roots counted\");\n",
        "        log::log!(\n            counts,\n            \"[tls] System roots: {n}\"\n        );\n",
        "log::log!(level, \"[tls] system roots: {n}\");\n",
        "log::info!(\"connected.\");\n",
        "warn!(\"waiting for the server...\");\n",
        "log::error!(\"failed: {}\", e);\n",
        "log::debug!(\"version {:?}\", v);\n",
        "log::info!(\"stopped: \");\n",
        "log::debug!(\"lc=2, X.224 ok\");\n",
    );
    assert_eq!(
        offences(text),
        vec![
            "1: opens with a capital: [tls] No system root certificates".to_owned(),
            "2: em dash in [tls] roots \u{2014} {}".to_owned(),
            "10: opens with a capital: [tls] Roots counted".to_owned(),
            "11: opens with a capital: [tls] System roots: {n}".to_owned(),
            "16: trailing punctuation in connected.".to_owned(),
            "17: ASCII ellipsis in waiting for the server...".to_owned(),
            "20: trailing punctuation in stopped: ".to_owned(),
        ]
    );
}

#[test]
fn capitalised_prose_spots_a_sentence_not_a_name() {
    assert!(capitalised_prose("Starting"));
    assert!(capitalised_prose("Video"));
    assert!(!capitalised_prose("RDP"));
    assert!(!capitalised_prose("AVC420"));
    assert!(!capitalised_prose("X.224"));
    assert!(!capitalised_prose("RdpEvent::Bitmap"));
    assert!(!capitalised_prose("reconnecting"));
    assert!(!capitalised_prose("{}"));
    assert!(!capitalised_prose(""));
}

#[test]
fn message_text_drops_only_a_module_prefix() {
    assert_eq!(message_text("[h264] no IDR yet"), "no IDR yet");
    assert_eq!(message_text("retrying in {:?}"), "retrying in {:?}");
    // No space after the bracket: not the prefix shape, so nothing goes.
    assert_eq!(message_text("[weird]stuck"), "[weird]stuck");
}

#[test]
fn log_messages_reads_both_rustfmt_shapes() {
    let text = concat!(
        "log::info!(\"one liner {}\", x);\n",
        "    log::warn!(\n        \"wrapped call {}\",\n        x\n    );\n",
        "log::debug!(\"escaped \\\" quote\");\n",
        "my_log::info!(\"other macro\");\n",
        "log::trace!(count);\n",
    );
    assert_eq!(
        log_messages(text),
        vec![
            (1, "one liner {}".to_owned()),
            (2, "wrapped call {}".to_owned()),
            (6, "escaped \" quote".to_owned()),
        ]
    );
}

#[test]
fn log_messages_finds_a_bare_imported_macro() {
    assert_eq!(
        log_messages("    warn!(\"queue full\");\n"),
        vec![(1, "queue full".to_owned())]
    );
}
