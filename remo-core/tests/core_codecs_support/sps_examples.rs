//! Sequence parameter sets (ITU-T H.264 7.3.2.1.1, E.1.1), one recorded and
//! the rest written by hand, for the tests of `avc::sps` and the fuzz
//! target's seeds, shared through `#[path]`.

// Each including file uses a different subset of these.
#![allow(dead_code)]

/// The sequence parameter set Windows Server 2025 sent for a 1280 x 800
/// desktop (recorded 2026-11-17): Main profile, level 3.2, a VUI whose
/// video signal type says full range and no colour description, then
/// timing information and a bitstream restriction.
pub const WINDOWS: [u8; 24] = [
    0x67, 0x4D, 0x40, 0x20, 0x95, 0xA0, 0x14, 0x01, 0x96, 0x9B, 0x20, 0x00, 0x00, 0x03, 0x00, 0x20,
    0x00, 0x00, 0x07, 0x81, 0xB4, 0x11, 0x08, 0xD4,
];

/// The same with the colour description put in by hand, from the syntax of
/// E.1.1: after `9B`, whose last bit is the range flag, the description's
/// flag and then 01, 0D, 01, which moves what follows by three whole bytes;
/// the emulation prevention byte moves with the zeros it stands in.
pub const WINDOWS_SAYING_BT709: [u8; 27] = [
    0x67, 0x4D, 0x40, 0x20, 0x95, 0xA0, 0x14, 0x01, 0x96, 0x9B, 0x80, 0x86, 0x80, 0xA0, 0x00, 0x00,
    0x03, 0x00, 0x20, 0x00, 0x00, 0x07, 0x81, 0xB4, 0x11, 0x08, 0xD4,
];

/// Baseline profile, 1280 x 800, written by hand from 7.3.2.1.1 with no VUI:
/// `vui_parameters_present_flag` is the bit before the stop bit.
pub const NO_VUI: [u8; 9] = [0x67, 0x42, 0x00, 0x1E, 0xDA, 0x01, 0x40, 0x19, 0x64];
/// The same with a VUI that has nothing in it.
pub const EMPTY_VUI: [u8; 10] = [0x67, 0x42, 0x00, 0x1E, 0xDA, 0x01, 0x40, 0x19, 0x68, 0x02];
/// And with a VUI that says the colour and nothing else, by hand.
pub const VUI_SAYING_BT709: [u8; 14] = [
    0x67, 0x42, 0x00, 0x1E, 0xDA, 0x01, 0x40, 0x19, 0x69, 0xB8, 0x08, 0x68, 0x08, 0x10,
];
