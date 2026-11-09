//! Characterization of the `remo_core::core::io` byte helpers and the
//! `RdpError` surface through the public API.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_core::core::io::*;
use remo_core::RdpError;

#[test]
fn round_trip_through_the_public_helpers() {
    let mut buf = Vec::new();
    write_u8(&mut buf, 7);
    write_u16_le(&mut buf, 0x1234);
    write_u32_le(&mut buf, 0xDEAD_BEEF);
    write_u16_be(&mut buf, 0x1234);
    write_u32_be(&mut buf, 0xDEAD_BEEF);
    write_bytes(&mut buf, b"tail");
    assert_eq!(
        buf,
        [
            7, 0x34, 0x12, 0xEF, 0xBE, 0xAD, 0xDE, 0x12, 0x34, 0xDE, 0xAD, 0xBE, 0xEF, b't', b'a',
            b'i', b'l'
        ]
    );
    let mut pos = 0;
    assert_eq!(read_u8(&buf, &mut pos), 7);
    assert_eq!(read_u16_le(&buf, &mut pos), 0x1234);
    assert_eq!(read_u32_le(&buf, &mut pos), 0xDEAD_BEEF);
    pos += 6; // the big-endian fields, which no reader takes
    assert_eq!(&buf[pos..], b"tail");
    pos = buf.len();
    assert_eq!(read_u8(&buf, &mut pos), 0);
    assert_eq!(pos, buf.len() + 1);
}

#[test]
fn short_reads_saturate_to_zero_and_empty() {
    let data = [0xFFu8];
    let mut pos = 0;
    assert_eq!(read_u32_le(&data, &mut pos), 0);
    assert_eq!(pos, 4);
    assert_eq!(read_u16_le(&data, &mut pos), 0);
    assert_eq!(pos, 6);
}

#[test]
fn error_messages_are_stable() {
    assert_eq!(
        RdpError::Protocol("bad".into()).to_string(),
        "Protocol error: bad"
    );
    assert_eq!(RdpError::Closed.to_string(), "Connection closed");
    let e: RdpError = std::io::Error::other("boom").into();
    assert_eq!(e.to_string(), "IO error: boom");
}

proptest! {
    #[test]
    fn prop_le_readers_agree_with_std(bytes in proptest::collection::vec(any::<u8>(), 4..8)) {
        let mut pos = 0;
        prop_assert_eq!(read_u32_le(&bytes, &mut pos), u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
        let mut pos = 0;
        prop_assert_eq!(read_u16_le(&bytes, &mut pos), u16::from_le_bytes([bytes[0], bytes[1]]));
    }
}
