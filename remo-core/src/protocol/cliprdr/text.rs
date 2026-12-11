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
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::fmt;
use std::rc::Rc;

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
    piece_counts(until_nul(text), 0).0
}

/// The count for a piece of a text, with no U+0000 in it, whose byte before
/// was `before` (0 at the text's start): its units on the wire, and how
/// many of its LFs follow a CR, which are the bytes its normal form
/// ([`normalise`]) is shorter by.
fn piece_counts(piece: &str, mut before: u8) -> (usize, usize) {
    let mut units = 0usize;
    let mut after_cr = 0usize;
    for &b in piece.as_bytes() {
        let lf = b == b'\n';
        units += usize::from(b & 0xC0 != 0x80)
            + usize::from(b >= 0xF0)
            + usize::from(lf && before != b'\r');
        after_cr += usize::from(lf && before == b'\r');
        before = b;
    }
    (units, after_cr)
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
    encode_onto(until_nul(text), false, &mut bytes);
    bytes.extend_from_slice(&[0, 0]);
    ClipboardBytes::from(bytes)
}

/// `text`, with no U+0000 in it, onto `bytes` by the outgoing rule, as
/// UTF-16LE with no closing NUL. `after_cr` is whether the byte before
/// `text` was a CR, false at a text's start, so that a text can be written
/// a piece at a time ([`ClipboardTextPieces`]): an LF that begins a piece
/// after a CR that ended the one before brings no CR of its own.
fn encode_onto(text: &str, mut after_cr: bool, bytes: &mut Vec<u8>) {
    let mut rest = text;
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
        widen(run.as_bytes(), bytes);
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
}

/// A text on its way to being CF_UNICODETEXT, taken a piece at a time.
///
/// A megabyte counted and encoded in one go holds a browser's main thread,
/// where its sound is scheduled, for as long as it takes
/// (docs/design/2026-11-23-a-paste-in-slices.md, 10 and 12). So a frontend
/// hands a large text over in pieces, each in a turn of its own, and offers
/// what they made ([`RdpSession::share_clipboard_pieces`](crate::RdpSession::share_clipboard_pieces)).
/// The pieces are any cut of the text at characters' boundaries, which
/// `&str` is: what they make is what the text whole makes, byte for byte,
/// a CR-LF cut between two pieces and a U+0000 in any of them included.
///
/// It holds the text, so its `Debug` prints its size on the wire and
/// nothing of it, and nothing borrows what it holds but the offer.
///
/// ```
/// use remo_core::protocol::cliprdr::ClipboardTextPieces;
/// use remo_core::unicode_text_len;
///
/// let mut pieces = ClipboardTextPieces::new(1 << 20, 0);
/// pieces.push("hunter2\r");
/// pieces.push("\nåäö");
/// assert_eq!(pieces.wire_len(), unicode_text_len("hunter2\r\nåäö"));
/// assert_eq!(format!("{pieces:?}"), "ClipboardTextPieces(26 bytes on the wire)");
/// ```
#[derive(Clone)]
pub struct ClipboardTextPieces {
    /// The units so far as UTF-16LE, without the closing NUL. Emptied once
    /// the text is past `cap`, from where it is only counted.
    bytes: Vec<u8>,
    /// The units so far, past the cap too: what a refusal reports.
    units: usize,
    /// The bytes of UTF-8 its normal form has so far.
    normal_len: usize,
    /// Whether the last byte taken was a CR.
    after_cr: bool,
    /// Whether a U+0000 has come: the text ends there.
    ended: bool,
    cap: usize,
    /// What the pieces are compared with as they come, once
    /// [`compare_with`](Self::compare_with) has been called.
    compared: Option<Compared>,
}

/// The text an offer held when a frontend began handing a text over, and
/// whether every piece so far was that text's, unit for unit.
#[derive(Clone)]
struct Compared {
    offered: Option<ClipboardTextOffered>,
    same: bool,
}

impl ClipboardTextPieces {
    /// No text yet, to be held to `cap` bytes on the wire (the session's
    /// limit; the offer holds it to the session's own again). `units` is
    /// how many UTF-16 units the text is expected to be, 0 if unknown,
    /// which only sizes the buffer, and never past `cap`.
    pub fn new(cap: usize, units: usize) -> Self {
        let room = units.saturating_add(1).saturating_mul(2).min(cap);
        ClipboardTextPieces {
            bytes: Vec::with_capacity(room),
            units: 0,
            normal_len: 0,
            after_cr: false,
            ended: false,
            cap,
            compared: None,
        }
    }

    /// `text` whole, as one piece.
    pub fn whole(text: &str, cap: usize) -> Self {
        let mut pieces = ClipboardTextPieces::new(cap, 0);
        pieces.push(text);
        pieces
    }

    /// The text's next piece. Nothing after a U+0000 is taken, and a text
    /// past the cap is counted and no longer kept.
    pub fn push(&mut self, piece: &str) {
        if self.ended {
            return;
        }
        let nul = piece.as_bytes().iter().position(|&b| b == 0);
        let piece = match nul.and_then(|at| piece.get(..at)) {
            Some(before) => {
                self.ended = true;
                before
            }
            None => piece,
        };
        let (units, lf_after_cr) = piece_counts(piece, if self.after_cr { b'\r' } else { 0 });
        self.units = self.units.saturating_add(units);
        self.normal_len = self
            .normal_len
            .saturating_add(piece.len().saturating_sub(lf_after_cr));
        if self.over() {
            self.bytes = Vec::new();
            if let Some(compared) = &mut self.compared {
                compared.same = false;
            }
        } else {
            // Its units and the closing NUL: with the room `new` was told
            // of, nothing is allocated here.
            self.bytes
                .reserve(units.saturating_mul(2).saturating_add(2));
            let start = self.bytes.len();
            encode_onto(piece, self.after_cr, &mut self.bytes);
            // Compared as it was written, so that no pass over the whole
            // text is left for the offer.
            if let Some(compared) = &mut self.compared {
                compared.same = compared.same
                    && compared.offered.as_ref().is_some_and(|offered| {
                        offered.text_units().get(start..self.bytes.len()) == self.bytes.get(start..)
                    });
            }
        }
        if let Some(&last) = piece.as_bytes().last() {
            self.after_cr = last == b'\r';
        }
    }

    /// The text's size as CF_UNICODETEXT carries it
    /// ([`unicode_text_len`](super::unicode_text_len)), of the pieces so far.
    pub fn wire_len(&self) -> usize {
        self.units.saturating_add(1).saturating_mul(2)
    }

    /// How many characters the pieces so far are on the wire's terms:
    /// UTF-16 units, the closing NUL not among them.
    pub fn units(&self) -> usize {
        self.units
    }

    /// Whether the text is past the cap it was made with.
    pub(crate) fn over(&self) -> bool {
        self.wire_len() > self.cap
    }

    /// The length of the text's normal form ([`normalise`]) in bytes of
    /// UTF-8: 0 for a text with nothing to offer.
    pub(crate) fn normal_len(&self) -> usize {
        self.normal_len
    }

    /// SHA-256 of the text's normal form, which the echo rule compares
    /// texts by: read back off the units kept, a CR-LF and a lone CR as LF,
    /// which is what [`decode_unicode_text`] makes of them and what
    /// [`normalise`] makes of the text. Made only when asked, since most
    /// offers are compared with nothing; a text past the cap has none to
    /// compare.
    pub(crate) fn normal_digest(&self) -> [u8; 32] {
        let mut sha = Sha256::new();
        let mut run = String::with_capacity(4096);
        for c in decoded_chars(&self.bytes) {
            run.push(c);
            if run.len() >= 4092 {
                sha.update(run.as_bytes());
                run.clear();
            }
        }
        sha.update(run.as_bytes());
        sha.finalize().into()
    }

    /// The text as CF_UNICODETEXT, its closing NUL written.
    pub(crate) fn into_bytes(mut self) -> ClipboardBytes {
        self.bytes.extend_from_slice(&[0, 0]);
        ClipboardBytes::from(self.bytes)
    }

    /// Compare the pieces with `offered`, the text the session's offer
    /// holds ([`RdpSession::clipboard_text_offered`](crate::RdpSession::clipboard_text_offered)),
    /// `None` for none, each as it comes: called before the first piece, so
    /// that an offer of the same text is known as
    /// [`ClipboardOffer::StillOffered`](super::ClipboardOffer::StillOffered)
    /// without a pass over the whole text in the turn that offers it
    /// (docs/design/2026-12-11-an-offer-sent-once.md). Called later, it
    /// compares what has come so far at once.
    ///
    /// Comparing is the frontend's to ask for, and only pieces compared can
    /// be still offered: a frontend compares a paste that may find the
    /// remote clipboard holding its text from us already (the browser's in
    /// Chrome's automatic mode, after the offer made as the text was
    /// copied), and every other offer it makes, a copy made here above all,
    /// makes the remote clipboard ours anew. The pieces are that text only
    /// while it is still the one held: an offer that replaced it since,
    /// even of the same text, makes them a new offer.
    pub fn compare_with(&mut self, offered: Option<ClipboardTextOffered>) {
        let same = !self.over()
            && offered
                .as_ref()
                .is_some_and(|o| o.text_units().get(..self.bytes.len()) == Some(&self.bytes[..]));
        self.compared = Some(Compared { offered, same });
    }

    /// Whether the text is the one `held` holds, on the wire unit for unit,
    /// by the comparison made as the pieces came against that very text
    /// ([`compare_with`](Self::compare_with)). Pieces never compared are a
    /// new offer whatever they hold.
    pub(crate) fn still_offered(&self, held: &ClipboardTextOffered) -> bool {
        !self.over()
            && held.text_units().len() == self.bytes.len()
            && self
                .compared
                .as_ref()
                .is_some_and(|c| c.same && c.offered.as_ref().is_some_and(|o| o.is(held)))
    }
}

/// Equal when they hold the same text so far, whatever cap each was made
/// with: one past its cap holds none, and so equals only another that is
/// past its own with the same count.
impl PartialEq for ClipboardTextPieces {
    fn eq(&self, other: &Self) -> bool {
        self.units == other.units
            && self.normal_len == other.normal_len
            && self.after_cr == other.after_cr
            && self.ended == other.ended
            && self.over() == other.over()
            && self.bytes == other.bytes
    }
}

impl Eq for ClipboardTextPieces {}

impl fmt::Debug for ClipboardTextPieces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ClipboardTextPieces({} bytes on the wire)",
            self.wire_len()
        )
    }
}

/// The text an offer of this client's holds, as CF_UNICODETEXT goes on the
/// wire: the one copy core keeps to answer the server's requests, shared
/// with whatever compares a newer text with it
/// ([`ClipboardTextPieces::compare_with`]), never copied for that
/// (docs/design/2026-12-11-an-offer-sent-once.md).
///
/// It holds the text, so its `Debug` prints its size on the wire and nothing
/// of it, and nothing outside core reads what it holds.
#[derive(Clone)]
pub struct ClipboardTextOffered(Rc<ClipboardBytes>);

impl ClipboardTextOffered {
    pub(crate) fn new(bytes: ClipboardBytes) -> Self {
        ClipboardTextOffered(Rc::new(bytes))
    }

    /// Its size as CF_UNICODETEXT carries it, its closing NUL counted.
    pub fn wire_len(&self) -> usize {
        self.0.len()
    }

    /// The text as the server's request gets it: a copy for the answer,
    /// which leaves in the channel's own messages.
    pub(crate) fn to_bytes(&self) -> ClipboardBytes {
        ClipboardBytes::clone(&self.0)
    }

    /// Its units as UTF-16LE, without the closing NUL: what
    /// [`ClipboardTextPieces`] keeps of a text.
    fn text_units(&self) -> &[u8] {
        let bytes = self.0.as_slice();
        bytes.get(..bytes.len().saturating_sub(2)).unwrap_or(bytes)
    }

    /// Whether the two are the one offer's text, not merely the same bytes.
    fn is(&self, other: &ClipboardTextOffered) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for ClipboardTextOffered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ClipboardTextOffered({} bytes on the wire)",
            self.wire_len()
        )
    }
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

        /// A text taken in pieces, cut anywhere a character begins, makes
        /// what the text whole makes: its bytes, its size, the length of
        /// its normal form and that form's digest, a CR-LF cut in two and a
        /// U+0000 in any piece included.
        #[test]
        fn pieces_make_what_the_text_whole_makes(
            text in any_outgoing_text(),
            cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..6),
        ) {
            let mut at: Vec<usize> = cuts
                .iter()
                .map(|i| i.index(text.len() + 1))
                .filter(|&i| text.is_char_boundary(i))
                .collect();
            at.sort_unstable();
            let mut pieces = ClipboardTextPieces::new(1 << 20, 0);
            let mut from = 0;
            for to in at.into_iter().chain([text.len()]) {
                pieces.push(&text[from..to]);
                from = to;
            }
            prop_assert_eq!(pieces.wire_len(), unicode_text_len(&text));
            prop_assert_eq!(pieces.units(), wire_unit_count(&text));
            let normal = normalise(&text);
            prop_assert_eq!(pieces.normal_len(), normal.len());
            prop_assert_eq!(pieces.normal_digest(), <[u8; 32]>::from(Sha256::digest(normal.as_bytes())));
            prop_assert_eq!(&pieces, &ClipboardTextPieces::whole(&text, 1 << 20));
            let whole = encode_unicode_text(&text);
            let made = pieces.into_bytes();
            prop_assert_eq!(made.as_slice(), whole.as_slice());
        }

        /// Past its cap a text is counted to its end and nothing of it is
        /// kept, however it is cut.
        #[test]
        fn pieces_past_the_cap_are_counted_and_not_kept(
            text in any_outgoing_text(),
            cap in 0usize..40,
        ) {
            let mut pieces = ClipboardTextPieces::new(cap, text.len());
            for c in text.chars() {
                pieces.push(c.encode_utf8(&mut [0; 4]));
            }
            prop_assert_eq!(pieces.wire_len(), unicode_text_len(&text));
            prop_assert_eq!(pieces.over(), unicode_text_len(&text) > cap);
            if pieces.over() {
                let made = pieces.into_bytes();
                prop_assert_eq!(made.as_slice(), &[0, 0]);
            }
        }
    }

    /// The pieces hold the text, so what they print is its size.
    #[test]
    fn pieces_print_their_size_and_never_the_text() {
        let mut pieces = ClipboardTextPieces::new(1 << 20, 4);
        pieces.push("hunter2");
        let printed = format!("{pieces:?}");
        assert_eq!(printed, "ClipboardTextPieces(16 bytes on the wire)");
        for form in crate::testing::marker_forms("hunter2") {
            assert!(!printed.contains(&form), "{printed}");
        }
    }

    /// The room a caller names is never past the cap, whatever it says.
    #[test]
    fn pieces_reserve_no_more_than_the_cap() {
        let pieces = ClipboardTextPieces::new(64, usize::MAX);
        assert!(pieces.bytes.capacity() >= 64 && pieces.bytes.capacity() < 4096);
    }

    // ── an offer core still holds (docs/design/2026-12-11-an-offer-sent-once.md) ──

    /// `text`, cut at `cuts` where a character begins, as pieces compared
    /// with `offered` as they come.
    fn compared_pieces(
        text: &str,
        cuts: &[prop::sample::Index],
        offered: Option<ClipboardTextOffered>,
    ) -> ClipboardTextPieces {
        let mut at: Vec<usize> = cuts
            .iter()
            .map(|i| i.index(text.len() + 1))
            .filter(|&i| text.is_char_boundary(i))
            .collect();
        at.sort_unstable();
        let mut pieces = ClipboardTextPieces::new(1 << 20, 0);
        pieces.compare_with(offered);
        let mut from = 0;
        for to in at.into_iter().chain([text.len()]) {
            pieces.push(&text[from..to]);
            from = to;
        }
        pieces
    }

    proptest! {
        /// A text compared as it came is the one core holds exactly when the
        /// two are the same on the wire, however it was cut; a text compared
        /// with another holding, the same bytes or not, never is, since what
        /// it was compared with is not what is held; and a text never
        /// compared never is, whatever it holds.
        #[test]
        fn pieces_are_the_offer_held_only_when_the_wire_is(
            text in any_outgoing_text(),
            other in any_outgoing_text(),
            cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..6),
        ) {
            let held = ClipboardTextOffered::new(encode_unicode_text(&text));
            let twin = ClipboardTextOffered::new(encode_unicode_text(&text));
            let other_same = encode_unicode_text(&other) == encode_unicode_text(&text);
            for (candidate, same) in [(&text, true), (&other, other_same)] {
                let pieces = compared_pieces(candidate, &cuts, Some(held.clone()));
                prop_assert_eq!(pieces.still_offered(&held), same);
                prop_assert!(!pieces.still_offered(&twin), "compared with another holding");
                let whole = ClipboardTextPieces::whole(candidate, 1 << 20);
                prop_assert!(!whole.still_offered(&held), "never compared: a new offer");
                // Compared with nothing, core holding no text when they began.
                let unheld = compared_pieces(candidate, &cuts, None);
                prop_assert!(!unheld.still_offered(&held));
                // The comparison is no part of the text.
                prop_assert_eq!(&pieces, &whole);
            }
        }
    }

    /// A text that runs past the one held, one that stops short of it, and
    /// one past its cap are none of them that text, wherever the pieces are
    /// cut.
    #[test]
    fn a_text_longer_or_shorter_than_the_one_held_is_not_it() {
        let held = ClipboardTextOffered::new(encode_unicode_text("a held text"));
        let longer = compared_pieces("a held text and more", &[], Some(held.clone()));
        assert!(!longer.still_offered(&held));
        let mut shorter = ClipboardTextPieces::new(1 << 20, 0);
        shorter.compare_with(Some(held.clone()));
        shorter.push("a held");
        assert!(!shorter.still_offered(&held), "the start of it");
        shorter.push(" text");
        assert!(shorter.still_offered(&held), "and once it is all in, it");
        let mut over = ClipboardTextPieces::new(8, 0);
        over.compare_with(Some(held.clone()));
        over.push("a held text");
        assert!(over.over());
        assert!(!over.still_offered(&held), "past its cap it holds no text");
        // The same text after a U+0000 is the text up to it.
        let ended = compared_pieces("a held text\0and what follows", &[], Some(held.clone()));
        assert!(ended.still_offered(&held));
    }

    /// What core holds is the text, so it prints its size on the wire and
    /// nothing of it.
    #[test]
    fn an_offer_held_prints_its_size_and_never_the_text() {
        let held = ClipboardTextOffered::new(encode_unicode_text("hunter2"));
        let printed = format!("{held:?}");
        assert_eq!(printed, "ClipboardTextOffered(16 bytes on the wire)");
        for form in crate::testing::marker_forms("hunter2") {
            assert!(!printed.contains(&form), "{printed}");
        }
        assert_eq!(held.wire_len(), 16);
        let mut pieces = ClipboardTextPieces::new(1 << 20, 0);
        pieces.compare_with(Some(held));
        pieces.push("hunter2");
        let printed = format!("{pieces:?}");
        assert_eq!(printed, "ClipboardTextPieces(16 bytes on the wire)");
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
