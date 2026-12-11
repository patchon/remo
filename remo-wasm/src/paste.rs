//! A large pasted text, taken into the wasm a piece a task.
//!
//! A text handed over whole is encoded as UTF-8 by the browser, copied into
//! the wasm's memory, counted and written as CF_UNICODETEXT in the task that
//! handed it over, the paste event's, which the browser's own hand-over of
//! the text has held already. At 8 MiB that task was 173 ms, and 443 ms on a
//! computer a quarter as fast, of which the hand-over was 59 and 74; the
//! page schedules its sound 150 ms ahead on the same thread, and the sound
//! broke (docs/design/2026-11-23-a-paste-in-slices.md, 10 to 12). So a text
//! whose answer will leave in slices is taken [`PIECE_UNITS`] of its UTF-16
//! units at a time, each piece in a task of its own
//! ([`timer::next_task`](crate::timer::next_task)), into core's
//! [`ClipboardTextPieces`], which makes of the pieces what it makes of the
//! text whole; the offer is queued once the last piece is in. A text within
//! a slice is taken whole as before, in the call.
//!
//! The rule is here, over [`PastedText`], so that `cargo test` holds it
//! with a text of its own; the page's string is [`JsText`](crate::input::JsText),
//! held in a browser (`tests/text_browser.rs`).

use remo_core::{ClipboardTextOffered, ClipboardTextPieces, CLIPBOARD_SLICE_BYTES};
use std::future::Future;

/// How many UTF-16 units of the page's string one piece is: 256 KiB on the
/// wire for a text of ASCII, which a browser encodes and core counts and
/// writes in a few milliseconds.
pub const PIECE_UNITS: u32 = 128 * 1024;

/// Whether a text of `units` UTF-16 units is taken in pieces: one of at
/// least a slice on the wire, `2 x (units + 1)` being the least a text is
/// there, so that its answer to the server's request waits and leaves in
/// slices. For such a text the page hears `leaving` and `left`, and holds
/// the paste's keys until then.
pub fn in_pieces(units: u32) -> bool {
    (units as usize).saturating_add(1).saturating_mul(2) > CLIPBOARD_SLICE_BYTES
}

/// A text as the page holds it: UTF-16 units, read a range at a time.
pub trait PastedText {
    /// How many UTF-16 units the text is.
    fn units(&self) -> u32;
    /// The unit at `at`, 0 past the end.
    fn unit(&self, at: u32) -> u16;
    /// Units `from..to` as text, a surrogate with no partner as U+FFFD.
    fn text(&self, from: u32, to: u32) -> String;
}

/// Where the piece that begins at `from` ends: [`PIECE_UNITS`] on, or at
/// the text's end, and a unit short of that where it would part a surrogate
/// pair, each half of which alone would be U+FFFD.
pub fn piece_end(text: &impl PastedText, from: u32) -> u32 {
    let units = text.units();
    let end = from.saturating_add(PIECE_UNITS).min(units);
    let high = |at: u32| (0xD800..=0xDBFF).contains(&text.unit(at));
    match end.checked_sub(1) {
        Some(last) if end < units && last > from && high(last) => last,
        _ => end,
    }
}

/// `text` as core's pieces, to be held to `cap` bytes on the wire: one
/// piece after each `breath`, the first included, so the caller's own task
/// ends before any of the text is read. `wanted` is asked after each
/// breath, and a text no longer wanted, a newer offer having come, is given
/// up with `None`.
///
/// `offered` answers the text core holds offered to the remote desktop, as
/// the session loop last said it (`Link::text_offered`), and is asked once,
/// after the first breath and before the first piece is read: each piece is
/// compared with it as it is written (`ClipboardTextPieces::compare_with`),
/// so that core finds a paste of the text it holds offered to be that offer
/// with no pass over the whole in the task that offers it, and sends
/// nothing (docs/design/2026-12-11-an-offer-sent-once.md).
pub async fn prepare<T, B, F>(
    text: &T,
    cap: usize,
    breath: B,
    wanted: impl Fn() -> bool,
    offered: impl FnOnce() -> Option<ClipboardTextOffered>,
) -> Option<ClipboardTextPieces>
where
    T: PastedText,
    B: Fn() -> F,
    F: Future<Output = ()>,
{
    let units = text.units();
    let mut pieces = ClipboardTextPieces::new(cap, units as usize);
    let mut offered = Some(offered);
    let mut at = 0;
    while at < units {
        breath().await;
        if !wanted() {
            return None;
        }
        if let Some(offered) = offered.take() {
            pieces.compare_with(offered());
        }
        let end = piece_end(text, at);
        pieces.push(&text.text(at, end));
        at = end;
    }
    Some(pieces)
}

// Core's `testing` is a dev-dependency of the native build alone.
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use remo_core::testing::block_on;
    use remo_core::unicode_text_len;
    use std::cell::{Cell, RefCell};

    /// A text held as the page holds one.
    struct Units(Vec<u16>);

    impl Units {
        fn of(text: &str) -> Self {
            Units(text.encode_utf16().collect())
        }
    }

    impl PastedText for Units {
        fn units(&self) -> u32 {
            self.0.len() as u32
        }
        fn unit(&self, at: u32) -> u16 {
            self.0.get(at as usize).copied().unwrap_or(0)
        }
        fn text(&self, from: u32, to: u32) -> String {
            String::from_utf16_lossy(&self.0[from as usize..to as usize])
        }
    }

    const CAP: usize = 64 << 20;

    #[test]
    fn a_text_within_a_slice_is_taken_whole_and_one_past_it_in_pieces() {
        assert!(!in_pieces(0));
        assert!(!in_pieces(31_999), "64,000 bytes at least: one slice");
        assert!(in_pieces(32_000));
        assert!(in_pieces(u32::MAX));
    }

    /// The pieces make what the text whole makes, a breath before each, for
    /// a text of several pieces with line ends to convert and characters of
    /// every length.
    #[test]
    fn the_pieces_are_the_text() {
        let line = "000000 a line of the pasted text, räksmörgås \u{1F980}\r\n and one\n";
        let text = line.repeat(3 * PIECE_UNITS as usize / line.len());
        let units = Units::of(&text);
        assert!(units.units() > 2 * PIECE_UNITS);
        let breaths = Cell::new(0u32);
        let breath = || {
            breaths.set(breaths.get() + 1);
            std::future::ready(())
        };
        let pieces =
            block_on(prepare(&units, CAP, breath, || true, || None)).expect("wanted throughout");
        assert_eq!(breaths.get(), units.units().div_ceil(PIECE_UNITS));
        assert_eq!(pieces.wire_len(), unicode_text_len(&text));
        assert!(pieces == ClipboardTextPieces::whole(&text, CAP));
    }

    /// A piece that would end between the halves of a surrogate pair ends
    /// before the pair, so the character arrives as itself.
    #[test]
    fn a_piece_never_parts_a_surrogate_pair() {
        let mut text = "a".repeat(PIECE_UNITS as usize - 1);
        text.push('\u{1F980}');
        text.push_str("after");
        let units = Units::of(&text);
        assert_eq!(piece_end(&units, 0), PIECE_UNITS - 1);
        assert_eq!(piece_end(&units, PIECE_UNITS - 1), units.units());
        let pieces = block_on(prepare(
            &units,
            CAP,
            || std::future::ready(()),
            || true,
            || None,
        ))
        .unwrap();
        assert!(pieces == ClipboardTextPieces::whole(&text, CAP));
        // A high surrogate with no partner at a piece's end goes on to the
        // next piece, where it is U+FFFD as it is anywhere.
        let mut lone = vec![0x61u16; PIECE_UNITS as usize - 1];
        lone.extend([0xD83E, 0x62]);
        let lone = Units(lone);
        assert_eq!(piece_end(&lone, 0), PIECE_UNITS - 1);
        let pieces = block_on(prepare(
            &lone,
            CAP,
            || std::future::ready(()),
            || true,
            || None,
        ))
        .unwrap();
        let mut whole = "a".repeat(PIECE_UNITS as usize - 1);
        whole.push_str("\u{FFFD}b");
        assert!(pieces == ClipboardTextPieces::whole(&whole, CAP));
    }

    #[test]
    fn the_last_piece_ends_at_the_texts_end() {
        let units = Units::of("short");
        assert_eq!(piece_end(&units, 0), 5);
        assert_eq!(piece_end(&units, 5), 5);
        // A text that is one high surrogate is one piece, not none.
        assert_eq!(piece_end(&Units(vec![0xD83E]), 0), 1);
    }

    /// A text a newer offer replaced is given up at the next breath, and
    /// nothing of it is read after.
    #[test]
    fn a_text_no_longer_wanted_is_given_up() {
        let text = "x".repeat(3 * PIECE_UNITS as usize);
        let units = Units::of(&text);
        let breaths = Cell::new(0u32);
        let breath = || {
            breaths.set(breaths.get() + 1);
            std::future::ready(())
        };
        let none = block_on(prepare(&units, CAP, breath, || breaths.get() < 2, || None));
        assert!(none.is_none());
        assert_eq!(breaths.get(), 2);
    }

    /// An empty text takes no breath and is the empty offer core refuses.
    #[test]
    fn an_empty_text_is_no_piece() {
        let pieces = block_on(prepare(
            &Units(Vec::new()),
            CAP,
            || std::future::ready(()),
            || true,
            || None,
        ))
        .unwrap();
        assert_eq!(pieces.wire_len(), 2);
    }

    /// A text that tells when it is read.
    struct Watched<'a> {
        units: Units,
        seen: &'a RefCell<Vec<&'static str>>,
    }

    impl PastedText for Watched<'_> {
        fn units(&self) -> u32 {
            self.units.units()
        }
        fn unit(&self, at: u32) -> u16 {
            self.units.unit(at)
        }
        fn text(&self, from: u32, to: u32) -> String {
            self.seen.borrow_mut().push("read");
            self.units.text(from, to)
        }
    }

    /// The text core holds offered is asked for once, after the first
    /// breath and before any of the text is read, so that each piece is
    /// compared with it as it is written (docs/design/2026-12-11-an-offer-sent-once.md);
    /// a text given up at its first breath asks for nothing.
    #[test]
    fn the_text_offered_is_asked_for_once_before_the_first_piece() {
        let seen = RefCell::new(Vec::new());
        let text = "y".repeat(2 * PIECE_UNITS as usize + 5);
        let watched = Watched {
            units: Units::of(&text),
            seen: &seen,
        };
        let pieces = block_on(prepare(
            &watched,
            CAP,
            || {
                seen.borrow_mut().push("breath");
                std::future::ready(())
            },
            || true,
            || {
                seen.borrow_mut().push("offered");
                None
            },
        ))
        .expect("wanted throughout");
        assert_eq!(
            *seen.borrow(),
            ["breath", "offered", "read", "breath", "read", "breath", "read"]
        );
        assert!(pieces == ClipboardTextPieces::whole(&text, CAP));

        seen.borrow_mut().clear();
        let none = block_on(prepare(
            &watched,
            CAP,
            || {
                seen.borrow_mut().push("breath");
                std::future::ready(())
            },
            || false,
            || {
                seen.borrow_mut().push("offered");
                None
            },
        ));
        assert!(none.is_none());
        assert_eq!(*seen.borrow(), ["breath"]);
    }
}
