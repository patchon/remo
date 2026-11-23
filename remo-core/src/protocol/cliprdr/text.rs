//! CF_UNICODETEXT, the one clipboard format this client reads and offers,
//! and the rules two texts are compared by.
//!
//! MS-RDPECLIP names format 13 and leaves it to Win32's "Standard Clipboard
//! Formats": UTF-16LE, CR-LF line ends, and a NUL at the end. Crate-private,
//! and the only place the text changes form, so the size the cap is held to
//! ([`unicode_text_len`](super::unicode_text_len)), the bytes on the wire and
//! the text a frontend receives cannot disagree.

use super::pdu::ClipboardBytes;
use super::{ClipboardControls, ClipboardText};
use std::borrow::Cow;

/// The outgoing rule: `text` goes up to its first U+0000, with every LF not
/// already after a CR made CR-LF, as UTF-16. [`encode_unicode_text`] writes
/// it and [`wire_unit_count`] counts it, each in one pass over the text's
/// bytes; the rule as first written, an iterator of the units, is kept in
/// the tests (`wire_units`), which hold both to it for any text.
///
/// `text` up to its first U+0000, which is the one character whose UTF-8
/// has a zero byte, so the cut is at a character's boundary.
fn until_nul(text: &str) -> &str {
    let nul = text.as_bytes().iter().position(|&b| b == 0);
    nul.and_then(|at| text.get(..at)).unwrap_or(text)
}

/// How many UTF-16 units `text` takes on the wire, without the closing NUL.
///
/// Counted off the UTF-8 bytes, which is what makes a megabyte cheap to
/// measure (docs/design/2026-11-23-a-paste-in-slices.md, 4): every character
/// is one unit but those of four bytes, which are a surrogate pair, so the
/// units are the bytes that begin a character and the four-byte leads once
/// more; and an LF whose byte before is not a CR brings a CR with it.
pub(crate) fn wire_unit_count(text: &str) -> usize {
    let mut units = 0usize;
    let mut before = 0u8;
    for &b in until_nul(text).as_bytes() {
        units += usize::from(b & 0xC0 != 0x80)
            + usize::from(b >= 0xF0)
            + usize::from(b == b'\n' && before != b'\r');
        before = b;
    }
    units
}

/// `text` as CF_UNICODETEXT: its units on the wire as UTF-16LE, then
/// `00 00`. grd converts CR-LF back to LF and cuts at the first NUL
/// (`grd-clipboard-rdp.c`), so the remote gets the text as it was, up to a
/// NUL.
pub(crate) fn encode_unicode_text(text: &str) -> ClipboardBytes {
    encode_unicode_text_of(text, wire_unit_count(text))
}

/// [`encode_unicode_text`] for a caller that has counted the text's units
/// already ([`wire_unit_count`]), as an offer has, to hold it to the cap.
///
/// Written into a buffer of exactly its size, a run of plain ASCII at a
/// time: built as an iterator of bytes it took 10 ms a megabyte, a third of
/// what a paste held a browser's main thread for
/// (docs/design/2026-11-23-a-paste-in-slices.md, 4 and 5). `units` only
/// sizes the buffer, so a wrong count costs a reallocation and nothing else.
pub(crate) fn encode_unicode_text_of(text: &str, units: usize) -> ClipboardBytes {
    let mut bytes = Vec::with_capacity(units.saturating_add(1).saturating_mul(2));
    let mut after_cr = false;
    let mut rest = until_nul(text);
    while !rest.is_empty() {
        // A run of ASCII with no LF in it, which most of a text is: a byte
        // a unit. It ends at a character's boundary, an LF's or that of a
        // character past ASCII.
        let plain = rest
            .as_bytes()
            .iter()
            .position(|&b| b >= 0x80 || b == b'\n')
            .unwrap_or(rest.len());
        let Some((run, after)) = rest.split_at_checked(plain) else {
            break;
        };
        widen(run.as_bytes(), &mut bytes);
        if let Some(&last) = run.as_bytes().last() {
            after_cr = last == b'\r';
        }
        // Then the character that ended the run: an LF, with a CR before it
        // unless one is there, or one past ASCII, a unit or a surrogate
        // pair.
        let mut chars = after.chars();
        if let Some(c) = chars.next() {
            if c == '\n' && !after_cr {
                bytes.extend_from_slice(&[0x0D, 0x00]);
            }
            after_cr = false;
            let mut pair = [0u16; 2];
            for unit in c.encode_utf16(&mut pair) {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
        }
        rest = chars.as_str();
    }
    bytes.extend_from_slice(&[0, 0]);
    ClipboardBytes::from(bytes)
}

/// `run`, ASCII, onto `out` as UTF-16LE: each byte and a zero. The zeros
/// first and then every other byte, a loop the compiler makes many bytes an
/// instruction of.
fn widen(run: &[u8], out: &mut Vec<u8>) {
    let start = out.len();
    out.resize(start.saturating_add(run.len().saturating_mul(2)), 0);
    let Some(wide) = out.get_mut(start..) else {
        return;
    };
    for ([low, _], &b) in wide.as_chunks_mut::<2>().0.iter_mut().zip(run) {
        *low = b;
    }
}

/// CF_UNICODETEXT as text: UTF-16LE up to the first `00 00` unit, a lone
/// surrogate as U+FFFD, an odd last byte ignored, and every CR-LF, and every
/// lone CR, made LF.
///
/// Untrusted bytes, straight from a Format Data Response: nothing here can
/// panic, and the text is at most 3/2 the length of the bytes, since a
/// UTF-16 unit is at most three bytes of UTF-8.
///
/// The text is counted before it is collected, into a `String` of exactly
/// its size. Collected straight from the units, which give no size hint past
/// the first NUL, it grew by doubling and held its old and new buffers at
/// once on each step: 3 MiB for a 1.5 MiB text at the cap, where it now
/// holds the 1.5 MiB (`tests/cliprdr_allocs.rs`).
pub(crate) fn decode_unicode_text(bytes: &[u8]) -> ClipboardText {
    let mut text = String::with_capacity(decoded_len(bytes));
    text.extend(decoded_chars(bytes));
    ClipboardText::from(text)
}

/// The bytes of UTF-8 [`decode_unicode_text`] makes of `bytes`: its
/// characters, counted and not kept. The sum cannot overflow, being at most
/// 3/2 of a slice's length, which `isize::MAX` bounds.
fn decoded_len(bytes: &[u8]) -> usize {
    decoded_chars(bytes).map(char::len_utf8).sum()
}

/// CF_UNICODETEXT's characters, the one statement of the incoming rule, so
/// that the count [`decoded_len`] makes and the text
/// [`decode_unicode_text`] makes are of the same characters, a surrogate
/// pair, a lone surrogate and a CR-LF included.
fn decoded_chars(bytes: &[u8]) -> impl Iterator<Item = char> + '_ {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&unit| u16::from_le_bytes(unit))
        .take_while(|&unit| unit != 0);
    lf_line_ends(char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)))
}

/// The form two texts are compared by: cut at the first NUL, with CR-LF and
/// a lone CR made LF, which is what [`decode_unicode_text`] makes of
/// [`encode_unicode_text`]'s bytes. Borrowed when there is nothing to change.
pub(crate) fn normalise(text: &str) -> Cow<'_, str> {
    // By byte: neither a CR nor a NUL is part of another character's UTF-8.
    if text.as_bytes().iter().any(|&b| b == b'\r' || b == 0) {
        Cow::Owned(lf_line_ends(text.chars().take_while(|&c| c != '\0')).collect())
    } else {
        Cow::Borrowed(text)
    }
}

impl ClipboardControls {
    /// Whether this mode takes `c` out of a remote text: the one statement of
    /// the rule [`clean_remote_text`] applies.
    ///
    /// `strip` removes Unicode's general category Cc (`UnicodeData.txt`:
    /// U+0000 to U+001F and U+007F to U+009F, which is what
    /// `char::is_control` tests) but TAB and LF. ESC introduces every 7-bit
    /// escape sequence and U+009B is CSI in an 8-bit one (ECMA-48), so none
    /// reaches a local terminal. `strip-bidi` adds UAX #9's explicit
    /// formatting characters (revision 52, 2.1 to 2.5): the embeddings,
    /// overrides and PDF, U+202A to U+202E, and the isolates and PDI, U+2066
    /// to U+2069. The implicit marks (2.6) stay under every mode.
    pub(crate) fn removes(self, c: char) -> bool {
        let control = c.is_control() && c != '\t' && c != '\n';
        match self {
            ClipboardControls::Strip => control,
            ClipboardControls::StripBidi => {
                control || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
            }
            ClipboardControls::Keep => false,
        }
    }
}

/// A remote text without the characters `controls` names, and how many
/// went (decision 9 of `docs/design/2026-09-28-clipboard.md`).
///
/// Applied by the handler to every text before it becomes an event, so no
/// frontend sees what the mode removes and none filters again. Only the
/// remote's text is cleaned. The text goes in and comes out as a
/// [`ClipboardText`], which cannot print itself, and is never copied: what
/// the mode removes is taken out of the text's own buffer. A cleaned copy,
/// collected by doubling beside the text, held 3 MiB at once for a 1.5 MiB
/// text at the cap (`tests/cliprdr_allocs.rs`).
pub(crate) fn clean_remote_text(
    text: ClipboardText,
    controls: ClipboardControls,
) -> (ClipboardText, usize) {
    if controls == ClipboardControls::Keep {
        return (text, 0);
    }
    let mut removed = 0usize;
    let mut cleaned = text.into_string();
    cleaned.retain(|c| {
        let goes = controls.removes(c);
        removed += usize::from(goes);
        !goes
    });
    (ClipboardText::from(cleaned), removed)
}

/// CR-LF and a lone CR as LF: the one incoming line-end rule, shared by the
/// decoder and [`normalise`].
fn lf_line_ends(chars: impl Iterator<Item = char>) -> impl Iterator<Item = char> {
    let mut after_cr = false;
    chars.filter_map(move |c| {
        let lf_of_crlf = c == '\n' && after_cr;
        after_cr = c == '\r';
        match c {
            _ if lf_of_crlf => None,
            '\r' => Some('\n'),
            c => Some(c),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::cliprdr::unicode_text_len;

    /// The outgoing rule as first written: the UTF-16 units `text` takes on
    /// the wire, without the closing NUL, a character at a time. What
    /// [`encode_unicode_text`] writes and [`wire_unit_count`] counts is held
    /// to it for any text.
    fn wire_units(text: &str) -> impl Iterator<Item = u16> + '_ {
        let mut after_cr = false;
        text.chars().take_while(|&c| c != '\0').flat_map(move |c| {
            let cr_first = c == '\n' && !after_cr;
            after_cr = c == '\r';
            let mut units = [0u16; 2];
            let len = c.encode_utf16(&mut units).len();
            cr_first
                .then_some(0x000D)
                .into_iter()
                .chain(units.into_iter().take(len))
        })
    }

    /// Texts with the characters the rule turns on: CR, LF and NUL among
    /// characters of one to four UTF-8 bytes.
    fn any_outgoing_text() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop_oneof![
                Just('\n'),
                Just('\r'),
                Just('\0'),
                Just('a'),
                Just('å'),
                Just('€'),
                Just('😀'),
                any::<char>(),
            ],
            0..64,
        )
        .prop_map(|chars| chars.into_iter().collect())
    }

    proptest! {
        /// The encoder and the count are the rule as first written, unit
        /// for unit, for any text.
        #[test]
        fn the_encoder_and_the_count_are_the_rule_as_first_written(text in any_outgoing_text()) {
            let units: Vec<u16> = wire_units(&text).collect();
            prop_assert_eq!(wire_unit_count(&text), units.len());
            let bytes: Vec<u8> = units.iter().chain([&0]).flat_map(|u| u.to_le_bytes()).collect();
            let encoded = encode_unicode_text(&text);
            prop_assert_eq!(encoded.as_slice(), bytes.as_slice());
            // The count a caller hands over only sizes the buffer.
            for units in [0, units.len(), 3 * units.len() + 7] {
                let sized = encode_unicode_text_of(&text, units);
                prop_assert_eq!(sized.as_slice(), bytes.as_slice());
            }
            prop_assert_eq!(unicode_text_len(&text), bytes.len());
        }
    }
    use crate::testing::RDPECLIP_4_4_2;
    use proptest::prelude::*;

    fn utf16le(units: &[u16]) -> Vec<u8> {
        units.iter().flat_map(|u| u.to_le_bytes()).collect()
    }

    /// Any unit a quarter of the time, and otherwise one where the decoder's
    /// rules or UTF-8's lengths change, which uniform units would seldom
    /// give: a NUL, a CR or LF, either half of a surrogate pair, and the last
    /// unit of each UTF-8 length and the first of the next.
    fn unit_near_the_rules() -> impl Strategy<Value = u16> {
        prop_oneof![
            any::<u16>(),
            proptest::sample::select(vec![
                0x0000, 0x000D, 0x000A, 0x007F, 0x0080, 0x07FF, 0x0800, 0x20AC, 0xFFFF,
            ]),
            0xD800u16..=0xDBFF,
            0xDC00u16..=0xDFFF,
        ]
    }

    #[test]
    fn hello_world_is_the_specs_bytes_both_ways() {
        assert_eq!(
            encode_unicode_text("hello world").as_slice(),
            &RDPECLIP_4_4_2[8..]
        );
        assert_eq!(
            decode_unicode_text(&RDPECLIP_4_4_2[8..]).as_str(),
            "hello world"
        );
    }

    /// Win32's CF_UNICODETEXT ends lines with CR-LF and the text with a NUL;
    /// grd turns CR-LF back into LF and cuts at the first NUL (spike A).
    #[test]
    fn outgoing_text_has_crlf_line_ends_and_a_closing_nul() {
        let a_crlf_b_nul = utf16le(&[0x61, 0x0D, 0x0A, 0x62, 0x00]);
        assert_eq!(encode_unicode_text("a\nb").as_slice(), a_crlf_b_nul);
        assert_eq!(encode_unicode_text("a\r\nb").as_slice(), a_crlf_b_nul);
        // A lone CR is not a line end this client invents one for.
        assert_eq!(
            encode_unicode_text("a\rb").as_slice(),
            utf16le(&[0x61, 0x0D, 0x62, 0x00])
        );
        assert_eq!(encode_unicode_text("").as_slice(), [0, 0]);
    }

    #[test]
    fn outgoing_text_ends_at_its_first_nul() {
        assert_eq!(
            encode_unicode_text("a\0b").as_slice(),
            utf16le(&[0x61, 0x00])
        );
    }

    #[test]
    fn outgoing_text_beyond_the_bmp_is_a_surrogate_pair() {
        assert_eq!(
            encode_unicode_text("😀").as_slice(),
            utf16le(&[0xD83D, 0xDE00, 0x00])
        );
    }

    #[test]
    fn incoming_line_ends_are_lf() {
        let text = |units: &[u16]| decode_unicode_text(&utf16le(units)).into_string();
        assert_eq!(text(&[0x61, 0x0D, 0x0A, 0x62]), "a\nb");
        assert_eq!(text(&[0x61, 0x0D, 0x62]), "a\nb");
        assert_eq!(text(&[0x61, 0x0D, 0x0D, 0x0A, 0x62]), "a\n\nb");
        assert_eq!(text(&[0x61, 0x0A, 0x0A]), "a\n\n");
        assert_eq!(text(&[0x0D]), "\n");
    }

    #[test]
    fn incoming_text_ends_at_its_first_nul_unit() {
        let text = |bytes: &[u8]| decode_unicode_text(bytes).into_string();
        assert_eq!(text(&[0x61, 0x00, 0x00, 0x00, 0x62, 0x00]), "a");
        // `00 00` counts only as a whole unit: here the units are U+6100
        // and a NUL.
        assert_eq!(text(&[0x00, 0x61, 0x00, 0x00]), "\u{6100}");
        assert_eq!(text(&[]), "");
        assert_eq!(text(&[0x00, 0x00]), "");
    }

    #[test]
    fn incoming_lone_surrogates_are_replacement_characters() {
        let text = |units: &[u16]| decode_unicode_text(&utf16le(units)).into_string();
        assert_eq!(text(&[0xD800, 0x61]), "\u{FFFD}a");
        assert_eq!(text(&[0x61, 0xDC00]), "a\u{FFFD}");
        assert_eq!(text(&[0xD83D, 0xDE00]), "😀");
    }

    #[test]
    fn an_odd_last_byte_is_ignored() {
        assert_eq!(decode_unicode_text(&[0x61, 0x00, 0x62]).as_str(), "a");
        assert_eq!(decode_unicode_text(&[0x61]).as_str(), "");
    }

    /// What two texts are compared by: the echo rule's digest is taken over
    /// this, so a platform that hands a written `a\nb` back as `a\r\nb`
    /// compares equal.
    #[test]
    fn normalised_text_is_cut_at_nul_with_lf_line_ends() {
        assert_eq!(normalise("a\r\nb\rc\0d"), "a\nb\nc");
        assert_eq!(normalise("plain"), "plain");
        assert!(matches!(
            normalise("plain\n"),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    proptest! {
        /// Untrusted bytes: decoding never panics, and what it returns is at
        /// most 3/2 of what it read, since a UTF-16 unit is at most three
        /// bytes of UTF-8.
        #[test]
        fn decoding_arbitrary_bytes_never_panics_and_stays_bounded(
            data in proptest::collection::vec(any::<u8>(), 0..1024),
        ) {
            let text = decode_unicode_text(&data);
            prop_assert!(text.len() * 2 <= data.len() * 3);
        }

        /// The count the text is sized by is the text's length, whatever
        /// the units: a smaller one would grow the `String` by doubling
        /// again, a larger one hold more than the text.
        #[test]
        fn the_count_is_the_decoded_length(
            units in proptest::collection::vec(unit_near_the_rules(), 0..64),
            odd_byte in proptest::option::of(any::<u8>()),
        ) {
            let mut data = utf16le(&units);
            data.extend(odd_byte);
            prop_assert_eq!(decoded_len(&data), decode_unicode_text(&data).len());
        }

        #[test]
        fn a_text_comes_back_as_its_normal_form(text in any::<String>()) {
            let back = decode_unicode_text(encode_unicode_text(&text).as_slice());
            prop_assert_eq!(back.as_str(), normalise(&text));
        }

        /// The same with the characters that matter to the rule made likely.
        #[test]
        fn a_text_of_line_ends_and_nuls_comes_back_as_its_normal_form(
            text in "[ab\r\n\0😀]{0,32}",
        ) {
            let back = decode_unicode_text(encode_unicode_text(&text).as_slice());
            prop_assert_eq!(back.as_str(), normalise(&text));
        }

        /// The cap is held to the size the text really has on the wire.
        #[test]
        fn the_size_is_what_encoding_writes(text in any::<String>()) {
            prop_assert_eq!(encode_unicode_text(&text).len(), unicode_text_len(&text));
        }

        #[test]
        fn normalising_twice_changes_nothing(text in "[ab\r\n\0]{0,32}|\\PC{0,32}") {
            let once = normalise(&text).into_owned();
            prop_assert_eq!(normalise(&once), once.as_str());
        }
    }

    // ── the control-character clean-up (decision 9) ─────────────────────

    const MODES: [ClipboardControls; 3] = [
        ClipboardControls::Strip,
        ClipboardControls::StripBidi,
        ClipboardControls::Keep,
    ];

    fn clean(text: &str, controls: ClipboardControls) -> (String, usize) {
        let (cleaned, removed) = clean_remote_text(ClipboardText::from(text.to_string()), controls);
        (cleaned.into_string(), removed)
    }

    /// Every class at its boundary, the code points written out rather than
    /// asked of `char::is_control`: (code point, removed under `strip`,
    /// removed under `strip-bidi`). Nothing is removed under `keep`.
    const BOUNDARIES: [(char, bool, bool); 29] = [
        ('\u{0000}', true, true),   // NUL, the first C0 control
        ('\u{0008}', true, true),   // BS, the last before TAB
        ('\u{0009}', false, false), // TAB
        ('\u{000A}', false, false), // LF
        ('\u{000B}', true, true),   // VT, the first after LF
        ('\u{000D}', true, true),   // CR
        ('\u{001B}', true, true),   // ESC, every 7-bit sequence's introducer
        ('\u{001F}', true, true),   // US, the last C0 control
        ('\u{0020}', false, false), // SPACE
        ('\u{007E}', false, false), // ~
        ('\u{007F}', true, true),   // DEL
        ('\u{0080}', true, true),   // the first C1 control
        ('\u{009B}', true, true),   // CSI in its 8-bit form
        ('\u{009F}', true, true),   // APC, the last C1 control
        ('\u{00A0}', false, false), // NO-BREAK SPACE
        ('\u{2029}', false, false), // PARAGRAPH SEPARATOR
        ('\u{202A}', false, true),  // LRE, the first embedding
        ('\u{202E}', false, true),  // RLO, the last override
        ('\u{202F}', false, false), // NARROW NO-BREAK SPACE
        ('\u{2065}', false, false), // unassigned, just below the isolates
        ('\u{2066}', false, true),  // LRI, the first isolate
        ('\u{2069}', false, true),  // PDI, the last
        ('\u{206A}', false, false), // INHIBIT SYMMETRIC SWAPPING
        ('\u{061C}', false, false), // ALM, an implicit mark
        ('\u{200E}', false, false), // LRM
        ('\u{200F}', false, false), // RLM
        ('a', false, false),
        ('é', false, false),
        ('😀', false, false),
    ];

    fn removed_in_table(row: (char, bool, bool), controls: ClipboardControls) -> bool {
        match controls {
            ClipboardControls::Strip => row.1,
            ClipboardControls::StripBidi => row.2,
            _ => false,
        }
    }

    #[test]
    fn every_class_at_its_boundary_under_every_mode() {
        for row in BOUNDARIES {
            for controls in MODES {
                let c = row.0;
                let removed = removed_in_table(row, controls);
                let expected = if removed {
                    "ab".to_string()
                } else {
                    format!("a{c}b")
                };
                assert_eq!(
                    clean(&format!("a{c}b"), controls),
                    (expected, usize::from(removed)),
                    "U+{:04X} under {controls}",
                    u32::from(c)
                );
                assert_eq!(
                    controls.removes(c),
                    removed,
                    "U+{:04X} under {controls}",
                    u32::from(c)
                );
            }
        }
    }

    #[test]
    fn the_count_is_how_many_went() {
        let all: String = BOUNDARIES.iter().map(|row| row.0).collect();
        for controls in MODES {
            let gone = BOUNDARIES
                .iter()
                .filter(|&&row| removed_in_table(row, controls))
                .count();
            assert_eq!(clean(&all, controls).1, gone, "{controls}");
        }
        assert_eq!(clean("\u{1b}[201~\u{1b}", ClipboardControls::Strip).1, 2);
    }

    // The classes, written as ranges here and not taken from `removes`, so
    // that the properties check the rule rather than restate it.
    fn c0_but_tab_and_lf(c: char) -> bool {
        matches!(u32::from(c), 0x00..=0x08 | 0x0B..=0x1F)
    }

    fn del_and_c1(c: char) -> bool {
        matches!(u32::from(c), 0x7F..=0x9F)
    }

    fn bidi_explicit(c: char) -> bool {
        matches!(u32::from(c), 0x202A..=0x202E | 0x2066..=0x2069)
    }

    fn removed_by(controls: ClipboardControls, c: char) -> bool {
        match controls {
            ClipboardControls::Strip => c0_but_tab_and_lf(c) || del_and_c1(c),
            ClipboardControls::StripBidi => {
                c0_but_tab_and_lf(c) || del_and_c1(c) || bidi_explicit(c)
            }
            _ => false,
        }
    }

    /// Uniform characters would almost never land in a 32-wide range, so
    /// half the strings are drawn from the boundaries and their neighbours.
    fn text_near_the_boundaries() -> impl Strategy<Value = String> {
        let near = prop_oneof![
            proptest::char::range('\u{0}', '\u{A1}'),
            proptest::char::range('\u{2027}', '\u{2030}'),
            proptest::char::range('\u{2064}', '\u{206B}'),
            proptest::sample::select(vec!['\u{061C}', '\u{200E}', '\u{200F}', 'é', '😀']),
        ];
        prop_oneof![
            proptest::collection::vec(near, 0..48).prop_map(|cs| cs.into_iter().collect()),
            any::<String>(),
        ]
    }

    fn any_mode() -> impl Strategy<Value = ClipboardControls> {
        proptest::sample::select(MODES.to_vec())
    }

    proptest! {
        /// What comes out holds nothing the mode removes, is the input with
        /// exactly those characters taken out, in order, and the count is
        /// how many went.
        #[test]
        fn the_clean_up_removes_exactly_the_modes_classes(
            text in text_near_the_boundaries(),
            controls in any_mode(),
        ) {
            let (cleaned, removed) = clean(&text, controls);
            prop_assert!(!cleaned.chars().any(|c| removed_by(controls, c)));
            let expected: String = text.chars().filter(|&c| !removed_by(controls, c)).collect();
            prop_assert_eq!(&cleaned, &expected);
            prop_assert_eq!(removed, text.chars().count() - cleaned.chars().count());
        }

        /// `keep` is the identity, and no mode copies the text, whatever it
        /// removes: a 1.5 MiB text is cleaned in its own buffer, never held
        /// twice.
        #[test]
        fn the_clean_up_never_copies_the_text(
            text in text_near_the_boundaries(),
            controls in any_mode(),
        ) {
            let before = ClipboardText::from(text.clone());
            let at = before.as_str().as_ptr();
            let (after, removed) = clean_remote_text(before, controls);
            if controls == ClipboardControls::Keep {
                prop_assert_eq!(after.as_str(), text.as_str());
                prop_assert_eq!(removed, 0);
            }
            prop_assert_eq!(after.as_str().as_ptr(), at);
        }

        #[test]
        fn cleaning_twice_changes_nothing(
            text in text_near_the_boundaries(),
            controls in any_mode(),
        ) {
            let (once, _) = clean(&text, controls);
            prop_assert_eq!(clean(&once, controls), (once, 0));
        }

        /// `strip-bidi` is `strip` and the two bidi ranges, nothing more.
        #[test]
        fn strip_bidi_is_strip_without_the_bidi_ranges(text in text_near_the_boundaries()) {
            let (strip, _) = clean(&text, ClipboardControls::Strip);
            let (bidi, _) = clean(&text, ClipboardControls::StripBidi);
            let expected: String = strip.chars().filter(|&c| !bidi_explicit(c)).collect();
            prop_assert_eq!(bidi, expected);
        }
    }
}
