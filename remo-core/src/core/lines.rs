//! How many lines one message of the server's may write (CLAUDE.md,
//! Logging conventions; audit 2026-10-22, BUG-006).
//!
//! A line written for each element of a message, a warning about one that
//! is skipped or a debug step, is bounded by the message's size alone, and
//! an RDPGFX message is up to 64 MiB of PDUs as small as 8 bytes: millions
//! of lines on the console and in the card's Details from one message. A
//! [`PerMessage`] lets each kind of line through [`LINES_A_KIND`] times a
//! message and counts the rest, which [`PerMessage::finish`] says in one
//! line.

use log::Level;

/// The lines of one kind a message writes before the rest are counted:
/// as many as a session has monitors (MS-RDPBCGR 2.2.1.3.6), so a server's
/// ordinary message, a surface or two for each monitor, loses none.
pub(crate) const LINES_A_KIND: u32 = 16;

/// The kinds of line one message has written, and how many of each.
#[derive(Debug, Default)]
pub(crate) struct PerMessage {
    /// Each kind: the target its lines go under, its name, the level its
    /// lines are at, and how many came.
    kinds: Vec<Kind>,
}

#[derive(Debug)]
struct Kind {
    target: &'static str,
    name: &'static str,
    level: Level,
    count: u32,
}

impl PerMessage {
    /// Whether this line of `kind`, at `level`, under `target`, is
    /// written: the first [`LINES_A_KIND`] of a kind in a message are.
    /// Every call is counted.
    pub(crate) fn admit(&mut self, target: &'static str, kind: &'static str, level: Level) -> bool {
        let at = match self
            .kinds
            .iter()
            .position(|k| k.name == kind && k.target == target)
        {
            Some(at) => at,
            None => {
                self.kinds.push(Kind {
                    target,
                    name: kind,
                    level,
                    count: 0,
                });
                self.kinds.len() - 1
            }
        };
        let count = &mut self.kinds[at].count;
        *count = count.saturating_add(1);
        *count <= LINES_A_KIND
    }

    /// The end of a message: one line for each kind that went past
    /// [`LINES_A_KIND`], at its level and under its lines' target (so a
    /// per-module filter that lets them through lets it through), saying
    /// how many more there were. The counts then start over.
    pub(crate) fn finish(&mut self, channel: &str) {
        for kind in self.kinds.drain(..) {
            if kind.count > LINES_A_KIND {
                log::log!(
                    target: kind.target,
                    kind.level,
                    "[{channel}] {} more {} lines in this message, not written",
                    kind.count - LINES_A_KIND,
                    kind.name
                );
            }
        }
    }
}

/// `log::log!` at `$level` for one element of a message, written only
/// while `$lines` (a [`PerMessage`]) admits its `$kind`. The line keeps its
/// own module as its target, and is not formatted when it is not written.
macro_rules! log_per_message {
    ($lines:expr, $level:ident, $kind:expr, $($arg:tt)+) => {
        if $lines.admit(module_path!(), $kind, log::Level::$level) {
            log::log!(log::Level::$level, $($arg)+);
        }
    };
}
pub(crate) use log_per_message;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_log;

    #[test]
    fn each_kind_writes_its_first_lines_and_one_count_of_the_rest() {
        test_log::install();
        let mut lines = PerMessage::default();
        for n in 0..40u32 {
            log_per_message!(lines, Warn, "refused", "[x] refused {n}");
        }
        for n in 0..3u32 {
            log_per_message!(lines, Debug, "step", "[x] step {n}");
        }
        lines.finish("x");
        let written = test_log::records();
        let refused: Vec<_> = written
            .iter()
            .filter(|(_, t)| t.starts_with("[x] refused"))
            .collect();
        assert_eq!(refused.len(), LINES_A_KIND as usize);
        assert_eq!(refused.last().unwrap().1, "[x] refused 15");
        assert_eq!(
            written
                .iter()
                .filter(|(_, t)| t.starts_with("[x] step"))
                .count(),
            3
        );
        // One count for the kind that went past, at its level; none for
        // the one that did not.
        let counts: Vec<_> = written.iter().filter(|(_, t)| t.contains("more")).collect();
        assert_eq!(
            counts,
            [&(
                Level::Warn,
                "[x] 24 more refused lines in this message, not written".to_owned()
            )]
        );
    }

    /// The count goes out under the target of the lines it counts, so a
    /// per-module filter that lets them through lets it through as well.
    #[test]
    fn the_count_has_the_target_of_the_lines_it_counts() {
        test_log::install();
        let mut lines = PerMessage::default();
        for n in 0..20u32 {
            log_per_message!(lines, Debug, "step", "[x] step {n}");
        }
        lines.finish("x");
        let targets = test_log::targets();
        assert_eq!(targets.len(), 17);
        assert!(targets.iter().all(|t| t == module_path!()), "{targets:?}");
    }

    #[test]
    fn the_next_message_starts_over() {
        test_log::install();
        let mut lines = PerMessage::default();
        for n in 1..=LINES_A_KIND + 1 {
            assert_eq!(
                lines.admit("t", "k", Level::Warn),
                n <= LINES_A_KIND,
                "line {n}"
            );
        }
        lines.finish("x");
        assert!(
            lines.admit("t", "k", Level::Warn),
            "a new message writes again"
        );
        test_log::install();
        lines.finish("x");
        assert!(test_log::records().is_empty(), "one line is no count");
    }
}
