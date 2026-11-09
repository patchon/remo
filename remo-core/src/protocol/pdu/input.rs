//! Client input events (MS-RDPBCGR 2.2.8.1.1.3).
//!
//! Each `build_*` function returns one `TS_INPUT_EVENT` — a four-byte
//! `eventTime` (which servers ignore, so it is always zero here), a
//! `messageType`, and the event body. [`wrap_input_pdu`] batches events into
//! the `TS_INPUT_PDU_DATA` body that a `PDUTYPE2_INPUT` Data PDU carries.
//!
//! Nothing here fails: the builders take whatever they are given and encode
//! it, because every value originates on this side.

use crate::core::io::*;

// The `messageType` of a TS_INPUT_EVENT (MS-RDPBCGR 2.2.8.1.1.3.1.1).

/// Toggle-key state (TS_SYNC_EVENT).
pub(crate) const INPUT_EVENT_SYNC: u16 = 0x0000;
/// A key identified by its PC/XT set 1 scancode (TS_KEYBOARD_EVENT).
pub const INPUT_EVENT_SCANCODE: u16 = 0x0004;
/// A character, as one UTF-16 code unit (TS_UNICODE_KEYBOARD_EVENT), sent
/// only to a server whose Input Capability Set has `INPUT_FLAG_UNICODE`.
pub(crate) const INPUT_EVENT_UNICODE: u16 = 0x0005;
/// Pointer movement, buttons 1-3 and the wheels (TS_POINTER_EVENT).
pub const INPUT_EVENT_MOUSE: u16 = 0x8001;
/// The X1/X2 side buttons, which do not fit in the event above
/// (TS_POINTERX_EVENT).
pub(crate) const INPUT_EVENT_MOUSEX: u16 = 0x8002;

/// TS_KEYBOARD_EVENT keyboardFlags: the scancode carries the E0 prefix
/// (MS-RDPBCGR 2.2.8.1.1.3.1.1.1). It is part of the key's identity, so the
/// release repeats the flag of the press; without it an arrow arrives as a
/// keypad digit and the key stays down on the server.
///
/// Re-exported from the crate root: a frontend needs it to build its own
/// keyboard table, and takes it from here rather than declaring a copy
/// (WASM-15).
pub const KBDFLAGS_EXTENDED: u16 = 0x0100;
/// TS_KEYBOARD_EVENT keyboardFlags: the scancode carries the E1 prefix
/// (MS-RDPBCGR 2.2.8.1.1.3.1.1.1), which only the Ctrl half of the Pause
/// sequence uses.
pub const KBDFLAGS_EXTENDED1: u16 = 0x0200;
/// TS_KEYBOARD_EVENT keyboardFlags: "the key was down prior to this event"
/// (MS-RDPBCGR 2.2.8.1.1.3.1.1.1), which is an auto-repeat press. It says
/// nothing about whether *this* event is a press — [`KBDFLAGS_KEYUP`] does
/// that — so the two are independent bits and only a caller that knows the
/// platform's repeat flag can set this one.
///
/// **It reaches the wire only on a slow-path session.** The fast-path keyboard
/// event's eventFlags is five bits carrying RELEASE, EXTENDED and EXTENDED1
/// and nothing else (2.2.8.1.2.2.1), so this has no fast-path spelling and
/// `fastpath_input::keyboard_event` drops it. A server that advertises
/// `INPUT_FLAG_FASTPATH_INPUT2` therefore never sees it, which is every
/// session against gnome-remote-desktop (`inputFlags=0x013D`).
pub const KBDFLAGS_DOWN: u16 = 0x4000;
/// TS_KEYBOARD_EVENT keyboardFlags: this is a release, not a press. The spec
/// calls it KBDFLAGS_RELEASE; its absence is what makes an event a press.
pub const KBDFLAGS_KEYUP: u16 = 0x8000;

// The `pointerFlags` of a TS_POINTER_EVENT (MS-RDPBCGR 2.2.8.1.1.3.1.1.3).
// One of the action bits below picks what the event is; PTRFLAGS_DOWN then
// turns a button event from a release into a press.

/// Left button (button 1). Combine with [`PTRFLAGS_DOWN`] for a press.
pub(crate) const PTRFLAGS_BUTTON1: u16 = 0x1000;
/// Right button (button 2).
pub(crate) const PTRFLAGS_BUTTON2: u16 = 0x2000;
/// Middle button (button 3).
pub(crate) const PTRFLAGS_BUTTON3: u16 = 0x4000;
/// The button named by the flags above is being pressed; without it the same
/// event is the release.
pub(crate) const PTRFLAGS_DOWN: u16 = 0x8000;
/// The event is a move to the `xPos`/`yPos` it carries. Those coordinates are
/// present on every pointer event, so a click already says where it happened.
pub(crate) const PTRFLAGS_MOVE: u16 = 0x0800;
/// Vertical wheel rotation; the low nine bits are the amount, see
/// [`WHEEL_ROTATION_MASK`].
pub const PTRFLAGS_WHEEL: u16 = 0x0200;
/// Horizontal wheel rotation, encoded like [`PTRFLAGS_WHEEL`].
pub const PTRFLAGS_HWHEEL: u16 = 0x0400;
/// The sign bit of the wheel rotation field: it is bit 8 of the nine-bit
/// two's-complement value, not a separate flag to OR on top of a magnitude.
pub const PTRFLAGS_WHEEL_NEGATIVE: u16 = 0x0100;
/// The 9-bit two's-complement rotation field of a wheel event; its top bit
/// is `PTRFLAGS_WHEEL_NEGATIVE`.
pub const WHEEL_ROTATION_MASK: u16 = 0x01FF;

// The `pointerFlags` of a TS_POINTERX_EVENT (MS-RDPBCGR 2.2.8.1.1.3.1.1.4).
// A separate namespace from the PTRFLAGS_* above: the values overlap.

/// The X1 side button ("back").
pub const PTRXFLAGS_BUTTON1: u16 = 0x0001;
/// The X2 side button ("forward").
pub(crate) const PTRXFLAGS_BUTTON2: u16 = 0x0002;
/// Press rather than release, as [`PTRFLAGS_DOWN`] is for the ordinary
/// buttons.
pub(crate) const PTRXFLAGS_DOWN: u16 = 0x8000;

// The `toggleFlags` of a TS_SYNC_EVENT (MS-RDPBCGR 2.2.8.1.1.3.1.1.5): the
// toggles that are *on* right now. The server sets its own state to match, so
// a flag left out turns that toggle off.

/// Scroll Lock is on.
pub const TS_SYNC_SCROLL_LOCK: u32 = 0x01;
/// Num Lock is on.
pub const TS_SYNC_NUM_LOCK: u32 = 0x02;
/// Caps Lock is on.
pub const TS_SYNC_CAPS_LOCK: u32 = 0x04;
/// Kana Lock is on, for Japanese keyboards.
pub const TS_SYNC_KANA_LOCK: u32 = 0x08;

/// TS_KEYBOARD_EVENT (MS-RDPBCGR 2.2.8.1.1.3.1.1.1): press or release
/// `scancode`, a PC/XT set 1 make code.
///
/// `flags` is the `KBDFLAGS_*` set: [`KBDFLAGS_KEYUP`] for a release, and
/// [`KBDFLAGS_EXTENDED`] or [`KBDFLAGS_EXTENDED1`] where the key's real
/// scancode has an E0 or E1 prefix. The prefix flags are part of the key's
/// identity and must be repeated on the release.
///
/// The server maps the scancode through the keyboard layout that was
/// advertised in Client Core Data, so this sends a key *position*.
pub fn build_keyboard_event(flags: u16, scancode: u8) -> Vec<u8> {
    let mut buf = Vec::new();
    write_u32_le(&mut buf, 0); // eventTime (4 bytes, ignored by server)
    write_u16_le(&mut buf, INPUT_EVENT_SCANCODE);
    write_u16_le(&mut buf, flags);
    write_u16_le(&mut buf, u16::from(scancode));
    write_u16_le(&mut buf, 0); // pad2Octets
    buf
}

/// TS_UNICODE_KEYBOARD_EVENT (MS-RDPBCGR 2.2.8.1.1.3.1.1.2): press or
/// release the character `code`, one UTF-16 code unit. `keyboardFlags`
/// carries only `KBDFLAGS_RELEASE` ([`KBDFLAGS_KEYUP`]) here: a character
/// has no E0 or E1 prefix.
///
/// The server types the character whatever its keyboard layout, where it can:
/// gnome-remote-desktop finds a key for it on the session's own layout and
/// types nothing for a character that layout lacks (the spike in
/// docs/design/2026-10-20-phone-step-3.md).
pub(crate) fn build_unicode_event(code: u16, release: bool) -> Vec<u8> {
    let mut buf = Vec::new();
    write_u32_le(&mut buf, 0); // eventTime (4 bytes, ignored by server)
    write_u16_le(&mut buf, INPUT_EVENT_UNICODE);
    write_u16_le(&mut buf, if release { KBDFLAGS_KEYUP } else { 0 });
    write_u16_le(&mut buf, code);
    write_u16_le(&mut buf, 0); // pad2Octets
    buf
}

/// TS_POINTER_EVENT (MS-RDPBCGR 2.2.8.1.1.3.1.1.3): movement, buttons 1-3
/// and the wheels.
///
/// `x` and `y` are absolute desktop pixels and go out on every pointer event,
/// including button presses and wheel rotations — RDP has no relative pointer
/// mode here. Nothing clamps them to the desktop; that is the caller's job.
pub fn build_mouse_event(flags: u16, x: u16, y: u16) -> Vec<u8> {
    let mut buf = Vec::new();
    write_u32_le(&mut buf, 0); // eventTime (4 bytes, ignored by server)
    write_u16_le(&mut buf, INPUT_EVENT_MOUSE);
    write_u16_le(&mut buf, flags);
    write_u16_le(&mut buf, x);
    write_u16_le(&mut buf, y);
    buf
}

/// TS_POINTERX_EVENT (MS-RDPBCGR 2.2.8.1.1.3.1.1.4): the X1/X2 side buttons.
pub(crate) fn build_mouse_x_event(flags: u16, x: u16, y: u16) -> Vec<u8> {
    let mut buf = Vec::new();
    write_u32_le(&mut buf, 0); // eventTime (4 bytes, ignored by server)
    write_u16_le(&mut buf, INPUT_EVENT_MOUSEX);
    write_u16_le(&mut buf, flags);
    write_u16_le(&mut buf, x);
    write_u16_le(&mut buf, y);
    buf
}

/// The 9-bit wheel rotation field for `delta` units (120 per notch; negative
/// is down/left). The low 9 bits of the two's-complement value already carry
/// the sign in bit 8, which is `PTRFLAGS_WHEEL_NEGATIVE`; encoding
/// `WHEEL_NEGATIVE | abs(delta)` instead yields -136 for -120 on the server.
fn wheel_rotation(delta: i16) -> u16 {
    delta.clamp(-256, 255).cast_unsigned() & WHEEL_ROTATION_MASK
}

/// pointerFlags for a vertical wheel event of `delta` units.
pub fn wheel_flags(delta: i16) -> u16 {
    PTRFLAGS_WHEEL | wheel_rotation(delta)
}

/// pointerFlags for a horizontal wheel event of `delta` units (negative = left).
pub fn hwheel_flags(delta: i16) -> u16 {
    PTRFLAGS_HWHEEL | wheel_rotation(delta)
}

/// TS_SYNC_EVENT (MS-RDPBCGR 2.2.8.1.1.3.1.1.5): `flags` is the set of
/// `TS_SYNC_*` toggle keys currently active on the client.
pub fn build_sync_event(flags: u32) -> Vec<u8> {
    let mut buf = Vec::new();
    write_u32_le(&mut buf, 0); // eventTime (4 bytes, ignored by server)
    write_u16_le(&mut buf, INPUT_EVENT_SYNC);
    write_u16_le(&mut buf, 0); // pad2Octets
    write_u32_le(&mut buf, flags); // toggleFlags
    buf
}

/// Batch already-built events into the TS_INPUT_PDU_DATA body of a
/// `PDUTYPE2_INPUT` Data PDU (MS-RDPBCGR 2.2.8.1.1.3.1).
///
/// `numberEvents` is a `UINT16`, so a batch longer than 65535 is **trimmed**
/// rather than counted with a wrapped number: the extra events are dropped,
/// not silently misframed.
pub fn wrap_input_pdu(events: &[Vec<u8>]) -> Vec<u8> {
    // MS-RDPBCGR 2.2.8.1.1.3.1: numberEvents is a UINT16 and has to match the
    // events that follow it, so a longer batch is trimmed here rather than
    // counted with a wrapped number that would leave the server reading the
    // tail of the PDU as another one.
    let events = &events[..events.len().min(usize::from(u16::MAX))];
    let mut buf = Vec::new();
    write_u16_le(&mut buf, u16::try_from(events.len()).unwrap_or(u16::MAX));
    write_u16_le(&mut buf, 0);
    for ev in events {
        buf.extend_from_slice(ev);
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// (eventTime, messageType, the three u16 fields after it) of one
    /// 12-byte TS_INPUT_EVENT (MS-RDPBCGR 2.2.8.1.1.3.1.1).
    fn fields(ev: &[u8]) -> (u32, u16, [u16; 3]) {
        assert_eq!(ev.len(), 12);
        let u16_at = |i: usize| u16::from_le_bytes([ev[i], ev[i + 1]]);
        (
            u32::from_le_bytes([ev[0], ev[1], ev[2], ev[3]]),
            u16_at(4),
            [u16_at(6), u16_at(8), u16_at(10)],
        )
    }

    #[test]
    fn unicode_event_carries_one_utf16_unit_and_release_in_the_high_bit() {
        // TS_UNICODE_KEYBOARD_EVENT (2.2.8.1.1.3.1.1.2): keyboardFlags,
        // unicodeCode, pad2Octets, under messageType INPUT_EVENT_UNICODE.
        assert_eq!(INPUT_EVENT_UNICODE, 0x0005);
        assert_eq!(
            fields(&build_unicode_event(0x00E5, false)),
            (0, INPUT_EVENT_UNICODE, [0, 0x00E5, 0])
        );
        assert_eq!(
            fields(&build_unicode_event(0x20AC, true)),
            (0, INPUT_EVENT_UNICODE, [KBDFLAGS_KEYUP, 0x20AC, 0])
        );
    }

    #[test]
    fn keyboard_event_is_a_scancode_event_with_a_zero_time() {
        assert_eq!(
            fields(&build_keyboard_event(KBDFLAGS_EXTENDED, 0x1D)),
            (0, INPUT_EVENT_SCANCODE, [KBDFLAGS_EXTENDED, 0x1D, 0])
        );
    }

    #[test]
    fn mouse_event_carries_flags_and_position() {
        assert_eq!(
            fields(&build_mouse_event(PTRFLAGS_MOVE, 1279, 799)),
            (0, INPUT_EVENT_MOUSE, [PTRFLAGS_MOVE, 1279, 799])
        );
        assert_eq!(
            fields(&build_mouse_event(PTRFLAGS_BUTTON1 | PTRFLAGS_DOWN, 0, 0)),
            (0, INPUT_EVENT_MOUSE, [0x9000, 0, 0])
        );
    }

    #[test]
    fn the_flag_constants_match_the_spec() {
        // MS-RDPBCGR 2.2.8.1.1.3.1.1.1 (keyboard), .3 (mouse), .4 (extended
        // mouse), .5 (sync).
        assert_eq!(INPUT_EVENT_SYNC, 0x0000);
        assert_eq!(INPUT_EVENT_SCANCODE, 0x0004);
        assert_eq!(INPUT_EVENT_MOUSE, 0x8001);
        assert_eq!(INPUT_EVENT_MOUSEX, 0x8002);
        assert_eq!(KBDFLAGS_EXTENDED, 0x0100);
        assert_eq!(KBDFLAGS_EXTENDED1, 0x0200);
        assert_eq!(KBDFLAGS_DOWN, 0x4000);
        assert_eq!(KBDFLAGS_KEYUP, 0x8000);
        assert_eq!(PTRFLAGS_WHEEL, 0x0200);
        assert_eq!(PTRFLAGS_HWHEEL, 0x0400);
        assert_eq!(PTRFLAGS_WHEEL_NEGATIVE, 0x0100);
        assert_eq!(WHEEL_ROTATION_MASK, 0x01FF);
        assert_eq!(
            PTRXFLAGS_BUTTON1 | PTRXFLAGS_BUTTON2 | PTRXFLAGS_DOWN,
            0x8003
        );
        assert_eq!(
            TS_SYNC_SCROLL_LOCK | TS_SYNC_NUM_LOCK | TS_SYNC_CAPS_LOCK | TS_SYNC_KANA_LOCK,
            0x0F
        );
    }

    #[test]
    fn wrap_input_pdu_concatenates_the_events_in_order() {
        let a = build_keyboard_event(0, 0x1E);
        let b = build_mouse_event(PTRFLAGS_MOVE, 5, 6);
        let pdu = wrap_input_pdu(&[a.clone(), b.clone()]);
        assert_eq!(&pdu[..4], &[2, 0, 0, 0]);
        assert_eq!(&pdu[4..16], &a[..]);
        assert_eq!(&pdu[16..], &b[..]);
        assert_eq!(wrap_input_pdu(&[]), [0, 0, 0, 0]);
    }

    proptest! {
        #[test]
        fn keyboard_events_round_trip(flags in any::<u16>(), scancode in any::<u8>()) {
            prop_assert_eq!(
                fields(&build_keyboard_event(flags, scancode)),
                (0, INPUT_EVENT_SCANCODE, [flags, u16::from(scancode), 0])
            );
        }

        #[test]
        fn mouse_events_round_trip(flags in any::<u16>(), x in any::<u16>(), y in any::<u16>()) {
            prop_assert_eq!(
                fields(&build_mouse_event(flags, x, y)),
                (0, INPUT_EVENT_MOUSE, [flags, x, y])
            );
            prop_assert_eq!(
                fields(&build_mouse_x_event(flags, x, y)),
                (0, INPUT_EVENT_MOUSEX, [flags, x, y])
            );
        }

        #[test]
        fn sync_events_round_trip(flags in any::<u32>()) {
            let ev = build_sync_event(flags);
            prop_assert_eq!(ev.len(), 12);
            prop_assert_eq!(&ev[4..8], &[0, 0, 0, 0]);
            prop_assert_eq!(u32::from_le_bytes([ev[8], ev[9], ev[10], ev[11]]), flags);
        }

        #[test]
        fn wheel_flags_keep_the_wheel_bit_and_a_nine_bit_rotation(delta in any::<i16>()) {
            let v = wheel_flags(delta);
            let h = hwheel_flags(delta);
            prop_assert_eq!(v & !WHEEL_ROTATION_MASK, PTRFLAGS_WHEEL);
            prop_assert_eq!(h & !WHEEL_ROTATION_MASK, PTRFLAGS_HWHEEL);
            prop_assert_eq!(v & WHEEL_ROTATION_MASK, h & WHEEL_ROTATION_MASK);
            let decoded = (((v & WHEEL_ROTATION_MASK) << 7) as i16) >> 7;
            prop_assert_eq!(decoded, delta.clamp(-256, 255));
            prop_assert_eq!(v & PTRFLAGS_WHEEL_NEGATIVE != 0, delta < 0);
        }

        #[test]
        fn wrap_input_pdu_counts_events_and_keeps_their_bytes(
            events in proptest::collection::vec(
                proptest::collection::vec(any::<u8>(), 12..=12),
                0..8,
            ),
        ) {
            let pdu = wrap_input_pdu(&events);
            prop_assert_eq!(u16::from_le_bytes([pdu[0], pdu[1]]) as usize, events.len());
            prop_assert_eq!(&pdu[2..4], &[0, 0]);
            prop_assert_eq!(&pdu[4..], &events.concat()[..]);
        }
    }

    #[test]
    fn extended_key_release_keeps_the_extended_flag() {
        // ArrowLeft is E0 4B: its release must carry KBDFLAGS_EXTENDED or the
        // server sees Numpad4 released instead and ArrowLeft stays held.
        let ev = build_keyboard_event(KBDFLAGS_KEYUP | KBDFLAGS_EXTENDED, 0x4B);
        assert_eq!(
            ev,
            [0, 0, 0, 0, 0x04, 0x00, 0x00, 0x81, 0x4B, 0x00, 0x00, 0x00]
        );
        let press = build_keyboard_event(KBDFLAGS_EXTENDED, 0x4B);
        let mut expected = press;
        expected[7] |= 0x80; // only the KEYUP bit differs
        assert_eq!(ev, expected);
    }

    #[test]
    fn sync_event_carries_the_toggle_flags() {
        assert_eq!(
            build_sync_event(TS_SYNC_CAPS_LOCK),
            [0, 0, 0, 0, 0x00, 0x00, 0x00, 0x00, 0x04, 0, 0, 0]
        );
        assert_eq!(
            build_sync_event(TS_SYNC_SCROLL_LOCK | TS_SYNC_NUM_LOCK)[8],
            0x03
        );
    }

    #[test]
    fn wrap_input_pdu_counts_the_events() {
        let pdu = wrap_input_pdu(&[build_sync_event(0)]);
        assert_eq!(pdu.len(), 4 + 12);
        assert_eq!(&pdu[..4], &[1, 0, 0, 0]);
    }

    #[test]
    fn x_button_event_uses_the_mousex_message_type() {
        let ev = build_mouse_x_event(PTRXFLAGS_BUTTON1 | PTRXFLAGS_DOWN, 10, 20);
        assert_eq!(&ev[4..6], &INPUT_EVENT_MOUSEX.to_le_bytes());
        assert_eq!(&ev[6..8], &0x8001u16.to_le_bytes());
        assert_eq!(&ev[8..12], &[10, 0, 20, 0]);
    }

    #[test]
    fn wheel_rotation_is_nine_bit_twos_complement() {
        assert_eq!(wheel_flags(120), 0x0278);
        assert_eq!(wheel_flags(-120), 0x0388);
        assert_eq!(wheel_flags(-1), 0x03FF);
        assert_eq!(hwheel_flags(120), 0x0478);
        assert_eq!(hwheel_flags(-120), 0x0588);
        assert_eq!(
            wheel_flags(-120) & PTRFLAGS_WHEEL_NEGATIVE,
            PTRFLAGS_WHEEL_NEGATIVE
        );
        assert_eq!(wheel_flags(120) & PTRFLAGS_WHEEL_NEGATIVE, 0);
        for delta in -256..=255i16 {
            let field = wheel_flags(delta) & WHEEL_ROTATION_MASK;
            let decoded = ((field << 7) as i16) >> 7; // sign-extend the 9-bit field
            assert_eq!(decoded, delta, "delta {delta}");
        }
        // Out-of-range rotations are clamped, never wrapped.
        assert_eq!(wheel_flags(1000), wheel_flags(255));
        assert_eq!(wheel_flags(-1000), wheel_flags(-256));
    }
}
