//! Client fast-path input (MS-RDPBCGR 2.2.8.1.2).
//!
//! The slow-path form in [`super::input`] wraps every event in a
//! `TS_INPUT_PDU_DATA`, a `PDUTYPE2_INPUT` Data PDU, an MCS Send Data Request
//! and a TPKT frame. Fast-path replaces all of it with a two-byte header
//! written straight onto the X.224 stream: the first byte coincides with what
//! would have been TPKT's version byte, which is how the server tells the two
//! apart (`action` = 0 here, 3 for a TPKT `03`).
//!
//! Only sent when the server advertised `INPUT_FLAG_FASTPATH_INPUT2` in its
//! Input Capability Set (2.2.7.1.6, `caps::server_input_flags`).
//!
//! # The bit layout is not the one the diagrams suggest
//!
//! Both packed bytes here are documented with a bitmask diagram whose
//! left-to-right order is the opposite of the bit order. The annotated dumps
//! in the spec settle it and are what the tests below encode:
//!
//! - `fpInputHeader` (2.2.8.1.2): `0xc4` decodes as `11 0001 00` =
//!   flags `0x3`, numEvents `1`, action `0`. So `flags` are the high two
//!   bits, `numEvents` the middle four, `action` the low two.
//! - `eventHeader` (2.2.8.1.2.2): `0x20` decodes as `001 00000` =
//!   eventCode `1` (mouse), eventFlags `0`. So `eventCode` is the high
//!   three bits and `eventFlags` the low five.
//!
//! Every value originates on this side; a builder answers `None` rather than
//! a PDU whose fields cannot describe what it was given.

use crate::core::io::*;
use crate::protocol::pdu::input::{KBDFLAGS_EXTENDED, KBDFLAGS_EXTENDED1, KBDFLAGS_KEYUP};

/// `fpInputHeader` action: this is a fast-path PDU (2.2.8.1.2). The value is
/// 0, so the first byte can never be mistaken for TPKT's `0x03`.
const ACTION_FASTPATH: u8 = 0x0;

/// `eventCode` values (2.2.8.1.2.2), in the high three bits of `eventHeader`.
const EVENT_SCANCODE: u8 = 0x0;
const EVENT_MOUSE: u8 = 0x1;
const EVENT_MOUSEX: u8 = 0x2;
const EVENT_SYNC: u8 = 0x3;
const EVENT_UNICODE: u8 = 0x4;

/// `TS_FP_KEYBOARD_EVENT` eventFlags (2.2.8.1.2.2.1). Five bits, and none of
/// them share a value with the 16-bit slow-path `keyboardFlags`, which is why
/// [`keyboard_event`] translates rather than truncates.
const KBDFLAGS_FP_RELEASE: u8 = 0x01;
const KBDFLAGS_FP_EXTENDED: u8 = 0x02;
const KBDFLAGS_FP_EXTENDED1: u8 = 0x04;

/// The most events one PDU can carry in the header's four-bit `numEvents`.
/// Beyond this the field is set to 0 and a separate byte carries the count;
/// this client sends one event per PDU, so that form is never built.
const MAX_PACKED_EVENTS: usize = 15;

/// One `TS_FP_INPUT_EVENT` header byte: `eventCode` high, `eventFlags` low.
fn event_header(event_code: u8, event_flags: u8) -> u8 {
    (event_code << 5) | (event_flags & 0x1F)
}

/// `TS_FP_KEYBOARD_EVENT` (2.2.8.1.2.2.1): two bytes, against twelve for the
/// slow-path event and forty-eight for its framing.
///
/// `flags` is the slow-path `keyboardFlags` the browser already builds, so
/// callers do not need a second keyboard table; the three bits that mean
/// anything here are translated to their fast-path values, which are
/// different numbers for the same meanings.
pub(crate) fn keyboard_event(flags: u16, scancode: u8) -> Vec<u8> {
    let mut event_flags = 0u8;
    if flags & KBDFLAGS_KEYUP != 0 {
        event_flags |= KBDFLAGS_FP_RELEASE;
    }
    if flags & KBDFLAGS_EXTENDED != 0 {
        event_flags |= KBDFLAGS_FP_EXTENDED;
    }
    if flags & KBDFLAGS_EXTENDED1 != 0 {
        event_flags |= KBDFLAGS_FP_EXTENDED1;
    }
    vec![event_header(EVENT_SCANCODE, event_flags), scancode]
}

/// `TS_FP_UNICODE_KEYBOARD_EVENT` (2.2.8.1.2.2.2): the character `code`,
/// one UTF-16 code unit, pressed or released (`FASTPATH_INPUT_KBDFLAGS_RELEASE`,
/// the keyboard event's 0x01). Three bytes.
pub(crate) fn unicode_event(code: u16, release: bool) -> Vec<u8> {
    let mut buf = vec![event_header(
        EVENT_UNICODE,
        if release { KBDFLAGS_FP_RELEASE } else { 0 },
    )];
    write_u16_le(&mut buf, code);
    buf
}

/// `TS_FP_POINTER_EVENT` (2.2.8.1.2.2.3): seven bytes. `pointerFlags` is the
/// same `PTRFLAGS_*` value the slow-path event carries, unchanged.
pub(crate) fn pointer_event(pointer_flags: u16, x: u16, y: u16) -> Vec<u8> {
    let mut buf = vec![event_header(EVENT_MOUSE, 0)];
    write_u16_le(&mut buf, pointer_flags);
    write_u16_le(&mut buf, x);
    write_u16_le(&mut buf, y);
    buf
}

/// `TS_FP_POINTERX_EVENT` (2.2.8.1.2.2.4): the X1/X2 side buttons, same shape
/// as [`pointer_event`] under a different event code.
pub(crate) fn pointer_x_event(pointer_flags: u16, x: u16, y: u16) -> Vec<u8> {
    let mut buf = vec![event_header(EVENT_MOUSEX, 0)];
    write_u16_le(&mut buf, pointer_flags);
    write_u16_le(&mut buf, x);
    write_u16_le(&mut buf, y);
    buf
}

/// `TS_FP_SYNC_EVENT` (2.2.8.1.2.2.5): one byte, and the toggle-key state
/// rides in the five `eventFlags` bits -- there is no event body at all,
/// where the slow-path form spends twelve bytes on the same four bits.
///
/// `toggle_flags` is the slow-path `TS_SYNC_EVENT` `toggleFlags`, whose four
/// defined bits (scroll, num, caps, kana) have the same values in both forms,
/// so only the width changes.
pub(crate) fn sync_event(toggle_flags: u32) -> Vec<u8> {
    let toggles = u8::try_from(toggle_flags & 0x0F).unwrap_or(0);
    vec![event_header(EVENT_SYNC, toggles)]
}

/// Wrap already-built events in a `TS_FP_INPUT_PDU` (2.2.8.1.2), ready to go
/// straight onto the X.224 stream.
///
/// No `dataSignature` and no `fipsInformation`: both are present only under
/// an encryption method this client never negotiates -- the session runs
/// inside TLS with `ENCRYPTION_METHOD_NONE` -- so `flags` is zero.
///
/// Returns `None` for more than 15 events (what the header's `numEvents`
/// field holds) or a body that
/// would not fit the header's length field, rather than emitting a PDU whose
/// length disagrees with its contents. This client sends at most two events
/// a PDU (a key tapped), so neither is reachable from the session; the check
/// is here because the function is public and the failure mode is a
/// desynchronised stream.
pub(crate) fn build_input_pdu(events: &[Vec<u8>]) -> Option<Vec<u8>> {
    if events.is_empty() || events.len() > MAX_PACKED_EVENTS {
        return None;
    }
    let body: usize = events.iter().map(Vec::len).sum();

    // length1 alone covers a PDU of 1..=127 bytes; past that the high bit of
    // length1 marks a two-byte length, big-endian, of 15 bits (2.2.8.1.2).
    // This builder stops at 16383 bytes, well inside that and far past the
    // fifteen events of a dozen bytes it could ever be given.
    let header_len = if body + 2 <= 127 { 2 } else { 3 };
    let total = body + header_len;
    if total > 16383 {
        return None;
    }

    // Both fit by construction -- the count is at most 15 and the total at
    // most 16383, both checked above -- so these conversions cannot fail.
    // They are written as fallible ones anyway: a cast here would turn a
    // future mistake into a PDU whose length field disagrees with its body,
    // and that desynchronises the stream rather than failing a send.
    let count = u8::try_from(events.len()).ok()?;
    let total_u16 = u16::try_from(total).ok()?;

    let mut pdu = Vec::with_capacity(total);
    // action in the low two bits, numEvents in the middle four, flags (none)
    // in the high two.
    pdu.push(ACTION_FASTPATH | (count << 2));
    if header_len == 2 {
        pdu.push(low_byte(total_u16));
    } else {
        pdu.push(0x80 | u8::try_from(total_u16 >> 8).ok()?);
        pdu.push(low_byte(total_u16));
    }
    for event in events {
        pdu.extend_from_slice(event);
    }
    Some(pdu)
}

/// The low byte of a length field.
fn low_byte(value: u16) -> u8 {
    (value & 0xFF) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::pdu::input::{PTRFLAGS_BUTTON1, PTRFLAGS_DOWN, PTRFLAGS_MOVE};
    use proptest::prelude::*;

    /// The spec's own annotated fast-path input PDU (MS-RDPBCGR 2.2.8.1.2,
    /// "Annotated Fast-Path Input Event PDU"), decrypted: one mouse move to
    /// (683, 367). This is the only place the bit order is unambiguous, so
    /// it is the fixture the builders are checked against.
    #[test]
    fn a_pointer_event_matches_the_specs_annotated_dump() {
        assert_eq!(
            pointer_event(PTRFLAGS_MOVE, 683, 367),
            vec![0x20, 0x00, 0x08, 0xab, 0x02, 0x6f, 0x01]
        );
    }

    #[test]
    fn the_event_header_packs_the_code_high_and_the_flags_low() {
        // 0x20 = 001 00000: eventCode 1 (mouse), eventFlags 0.
        assert_eq!(event_header(EVENT_MOUSE, 0), 0x20);
        // A keyboard release: eventCode 0, eventFlags 0x01.
        assert_eq!(event_header(EVENT_SCANCODE, KBDFLAGS_FP_RELEASE), 0x01);
        // Sync sits at code 3 with its toggles in the low five bits.
        assert_eq!(event_header(EVENT_SYNC, 0x0F), 0x6F);
        // Five bits is all eventFlags has; a sixth must not reach eventCode.
        assert_eq!(event_header(EVENT_SCANCODE, 0xFF), 0x1F);
    }

    #[test]
    fn a_unicode_event_is_code_four_with_the_unit_after_it() {
        // TS_FP_UNICODE_KEYBOARD_EVENT (2.2.8.1.2.2.2): eventCode 4 high,
        // RELEASE (0x01) low, then unicodeCode little-endian.
        assert_eq!(unicode_event(0x00E5, false), vec![0x80, 0xE5, 0x00]);
        assert_eq!(unicode_event(0x20AC, true), vec![0x81, 0xAC, 0x20]);
    }

    #[test]
    fn the_pdu_header_packs_action_low_and_numevents_in_the_middle() {
        // One event of seven bytes: action 0, numEvents 1, flags 0, and a
        // total of nine that fits length1 on its own.
        let pdu = build_input_pdu(&[pointer_event(PTRFLAGS_MOVE, 1, 2)]).unwrap();
        assert_eq!(pdu[0], 0b0000_0100, "numEvents 1 in the middle four bits");
        assert_eq!(pdu[1], 9, "length1 counts the header too");
        assert_eq!(pdu.len(), 9);
    }

    /// KBDFLAGS_DOWN has no fast-path spelling and is dropped, not truncated
    /// into some other bit.
    ///
    /// The fast-path eventFlags is five bits and 2.2.8.1.2.2.1 defines exactly
    /// three: RELEASE 0x01, EXTENDED 0x02, EXTENDED1 0x04. The slow path's
    /// "key was down prior to this event" (0x4000, 2.2.8.1.1.3.1.1.1) is not
    /// among them, so a repeating key on a fast-path session is indistinguish-
    /// able from a first press. That is the protocol's answer, not ours.
    #[test]
    fn a_keyboard_event_has_nowhere_to_put_kbdflags_down() {
        use crate::protocol::pdu::input::KBDFLAGS_DOWN;
        let plain = keyboard_event(0, 0x1E);
        assert_eq!(keyboard_event(KBDFLAGS_DOWN, 0x1E), plain);
        // The bits that do exist still translate alongside it.
        assert_eq!(
            keyboard_event(KBDFLAGS_DOWN | KBDFLAGS_EXTENDED, 0x4B),
            keyboard_event(KBDFLAGS_EXTENDED, 0x4B)
        );
        assert_eq!(
            event_header(EVENT_SCANCODE, KBDFLAGS_FP_EXTENDED),
            plain[0] | 0x02
        );
    }

    #[test]
    fn a_keyboard_event_is_two_bytes_and_translates_the_slow_path_flags() {
        // A plain press.
        assert_eq!(keyboard_event(0, 0x1E), vec![0x00, 0x1E]);
        // A release: slow-path 0x8000 becomes fast-path 0x01.
        assert_eq!(keyboard_event(KBDFLAGS_KEYUP, 0x1E), vec![0x01, 0x1E]);
        // An extended key: slow-path 0x0100 becomes fast-path 0x02. Nothing
        // is truncated from the 16-bit value -- these are different numbers
        // for the same meanings, which is why they are translated.
        assert_eq!(keyboard_event(KBDFLAGS_EXTENDED, 0x48), vec![0x02, 0x48]);
        assert_eq!(
            keyboard_event(KBDFLAGS_EXTENDED | KBDFLAGS_KEYUP, 0x48),
            vec![0x03, 0x48]
        );
        // The Pause sequence's Ctrl, which is the only user of E1.
        assert_eq!(keyboard_event(KBDFLAGS_EXTENDED1, 0x1D), vec![0x04, 0x1D]);
    }

    #[test]
    fn a_whole_key_press_is_four_bytes_on_the_wire() {
        // The number this work exists for: 4 against the 48 the bench
        // measured for the slow-path form.
        let pdu = build_input_pdu(&[keyboard_event(0, 0x1E)]).unwrap();
        assert_eq!(pdu, vec![0b0000_0100, 4, 0x00, 0x1E]);
    }

    #[test]
    fn a_whole_pointer_move_is_nine_bytes_on_the_wire() {
        let pdu = build_input_pdu(&[pointer_event(PTRFLAGS_MOVE, 100, 200)]).unwrap();
        assert_eq!(pdu.len(), 9);
        assert_eq!(pdu[1] as usize, pdu.len());
    }

    #[test]
    fn a_sync_event_has_no_body_at_all() {
        // Twelve bytes of slow-path event for four bits of toggle state
        // become one byte, and the four bits keep their values.
        assert_eq!(sync_event(0), vec![0x60]);
        assert_eq!(sync_event(0x02), vec![0x62], "num lock");
        assert_eq!(sync_event(0x0F), vec![0x6F], "all four");
        // Anything above the four defined bits is not ours to forward.
        assert_eq!(sync_event(0xFFFF_FFFF), vec![0x6F]);
    }

    #[test]
    fn the_first_byte_can_never_look_like_a_tpkt_frame() {
        // The server tells fast-path from slow-path by this byte alone: a
        // TPKT frame starts 0x03, which is action 3. Ours must not be.
        for count in 1..=MAX_PACKED_EVENTS {
            let events = vec![keyboard_event(0, 0x1E); count];
            let pdu = build_input_pdu(&events).unwrap();
            assert_eq!(pdu[0] & 0x03, 0, "action must stay 0 for {count} events");
            assert_ne!(pdu[0], 0x03);
        }
    }

    /// length1 alone holds a PDU of up to 127 bytes, so the one-byte header
    /// frames a body of up to 125 bytes and the two-byte one a body from 126
    /// (cargo-mutants, 2026-10-30: `body + 2 <= 127` read as `body * 2 <= 127`
    /// lived, which framed a 64- to 125-byte body the long way: legal, but
    /// not the shortest form, which is what the builder promises).
    #[test]
    fn the_one_byte_length_frames_a_pdu_of_up_to_127_bytes() {
        let pdu = build_input_pdu(&[vec![0u8; 125]]).unwrap();
        assert_eq!(pdu.len(), 127);
        assert_eq!(pdu[1], 127, "one length byte, high bit clear");
        let pdu = build_input_pdu(&[vec![0u8; 126]]).unwrap();
        assert_eq!(pdu.len(), 129);
        assert_eq!(pdu[1] & 0x80, 0x80, "two length bytes from 128 on");
    }

    #[test]
    fn a_long_pdu_takes_the_two_byte_length() {
        // 18 pointer events would be 128 bytes, past what length1 holds --
        // but 18 is also past numEvents, so the boundary is reached with
        // bigger events rather than more of them.
        let big = vec![0u8; 130];
        let pdu = build_input_pdu(std::slice::from_ref(&big)).unwrap();
        assert_eq!(pdu.len(), 133);
        assert_eq!(pdu[1] & 0x80, 0x80, "the high bit marks a two-byte length");
        let total = (usize::from(pdu[1] & 0x7F) << 8) | usize::from(pdu[2]);
        assert_eq!(total, pdu.len(), "big-endian, and it counts the header");
    }

    #[test]
    fn the_builder_refuses_what_it_cannot_frame() {
        assert_eq!(build_input_pdu(&[]), None, "a PDU with no events");
        let one = keyboard_event(0, 0x1E);
        assert!(build_input_pdu(&vec![one.clone(); MAX_PACKED_EVENTS]).is_some());
        assert_eq!(
            build_input_pdu(&vec![one; MAX_PACKED_EVENTS + 1]),
            None,
            "past what numEvents holds"
        );
        assert_eq!(build_input_pdu(&[vec![0u8; 16_384]]), None, "past 16383");
        assert_eq!(
            build_input_pdu(&[vec![0u8; 16_380]]).map(|pdu| pdu.len()),
            Some(16_383),
            "exactly 16383 (cargo-mutants, 2026-10-30: `>` read as `>=` lived)"
        );
    }

    proptest! {
        /// Whatever it builds, the length field and the real length agree,
        /// the action stays 0 and the count in the header is the count that
        /// was passed. A PDU where these drift desynchronises the stream for
        /// the rest of the session.
        #[test]
        fn a_built_pdu_always_describes_itself(
            events in proptest::collection::vec(
                proptest::collection::vec(any::<u8>(), 1..40), 1..=MAX_PACKED_EVENTS),
        ) {
            let pdu = build_input_pdu(&events).unwrap();
            prop_assert_eq!(pdu[0] & 0x03, 0);
            prop_assert_eq!(usize::from((pdu[0] >> 2) & 0x0F), events.len());
            let (declared, header) = if pdu[1] & 0x80 == 0 {
                (usize::from(pdu[1]), 2)
            } else {
                ((usize::from(pdu[1] & 0x7F) << 8) | usize::from(pdu[2]), 3)
            };
            prop_assert_eq!(declared, pdu.len());
            let body: usize = events.iter().map(Vec::len).sum();
            prop_assert_eq!(pdu.len(), body + header);
        }

        /// Every pointer event is seven bytes and says back what it was
        /// given, whatever the flags and coordinates.
        #[test]
        fn a_pointer_event_round_trips(flags in any::<u16>(), x in any::<u16>(), y in any::<u16>()) {
            let e = pointer_event(flags, x, y);
            prop_assert_eq!(e.len(), 7);
            prop_assert_eq!(e[0], 0x20);
            prop_assert_eq!(u16::from_le_bytes([e[1], e[2]]), flags);
            prop_assert_eq!(u16::from_le_bytes([e[3], e[4]]), x);
            prop_assert_eq!(u16::from_le_bytes([e[5], e[6]]), y);
        }

        /// A keyboard event never loses its scancode and never lets a
        /// slow-path flag bit leak into the event code.
        #[test]
        fn a_keyboard_event_keeps_its_scancode(flags in any::<u16>(), scancode in any::<u8>()) {
            let e = keyboard_event(flags, scancode);
            prop_assert_eq!(e.len(), 2);
            prop_assert_eq!(e[1], scancode);
            prop_assert_eq!(e[0] >> 5, 0, "eventCode stays FASTPATH_INPUT_EVENT_SCANCODE");
            prop_assert!(e[0] & 0x1F <= 0x07, "only the three defined flags");
        }
    }

    #[test]
    fn a_button_press_carries_the_same_pointer_flags_as_slow_path() {
        // The PTRFLAGS_* values are shared between the two forms, so a
        // frontend builds them once.
        let e = pointer_event(PTRFLAGS_BUTTON1 | PTRFLAGS_DOWN, 5, 6);
        assert_eq!(
            u16::from_le_bytes([e[1], e[2]]),
            PTRFLAGS_BUTTON1 | PTRFLAGS_DOWN
        );
    }

    #[test]
    fn an_x_button_event_differs_from_a_pointer_event_only_in_its_code() {
        let p = pointer_event(0x1234, 7, 8);
        let x = pointer_x_event(0x1234, 7, 8);
        assert_eq!(x[0] >> 5, EVENT_MOUSEX);
        assert_eq!(p[1..], x[1..]);
    }
}
