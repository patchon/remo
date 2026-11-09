//! Minimal PER (ASN.1 Packed Encoding Rules, X.691) for the MCS PDUs that use
//! it.
//!
//! PER packs values without tags, so the reader and the writer have to agree
//! on the shape of every field in advance; these helpers cover the length
//! determinants, integers, enumerations and octet strings that the MCS PDUs
//! (`mcs`) and the GCC conference wrapper (`gcc`) need. They are the one
//! PER reader and writer set in the tree (CL-7): neither of those spells a
//! PER field by hand. Like the BER module, every reader is fed bytes from a
//! peer and reports malformed input rather than panicking.

use crate::core::io::*;
use crate::error::RdpError;

/// The largest length the determinant takes unfragmented: one octet below
/// 0x80, else two with the top two bits `10`, which leaves fourteen bits
/// (X.691 10.9.3.7). From 16384 on the octet starts `11` and means a
/// fragment (10.9.3.8), which no T.125 PDU this client sends needs (CL-53).
pub(crate) const MAX_LENGTH: usize = 0x3FFF;

/// Length determinant (X.691 10.9.3.6, 10.9.3.7): one octet below 0x80,
/// otherwise two with the top bit set.
///
/// # Errors
///
/// [`RdpError::Protocol`] for a length past [`MAX_LENGTH`], which has no
/// unfragmented encoding; nothing is written then.
pub(crate) fn write_length(buf: &mut Vec<u8>, length: usize) -> Result<(), RdpError> {
    match u8::try_from(length) {
        Ok(short) if short < 0x80 => write_u8(buf, short),
        _ => {
            let long = u16::try_from(length)
                .ok()
                .filter(|&n| usize::from(n) <= MAX_LENGTH)
                .ok_or_else(|| {
                    RdpError::Protocol(format!(
                        "PER: a length of {length} is past the {MAX_LENGTH} the determinant takes"
                    ))
                })?;
            write_u16_be(buf, long | 0x8000);
        }
    }
    Ok(())
}

/// Octet string with a lower bound (X.691 16): the determinant carries
/// `data.len() - min`, so `min` must be the same value the reader is given or
/// the string comes back a different length.
///
/// # Errors
///
/// [`RdpError::Protocol`] for `data` shorter than `min`, or longer than the
/// determinant can say ([`write_length`]); nothing is written then.
pub(crate) fn write_octet_string(
    buf: &mut Vec<u8>,
    data: &[u8],
    min: usize,
) -> Result<(), RdpError> {
    let above_min = data.len().checked_sub(min).ok_or_else(|| {
        RdpError::Protocol(format!(
            "PER: an octet string of {} bytes is below its lower bound {min}",
            data.len()
        ))
    })?;
    write_length(buf, above_min)?;
    write_bytes(buf, data);
    Ok(())
}

/// Constrained integer in two octets (X.691 10.5): the wire carries
/// `v - min`, big-endian. `min` is the lower bound from the ASN.1 definition
/// of the field — MCS channel ids, for instance, are constrained from 1001 —
/// and the reader must be given the same one.
///
/// # Panics
///
/// If `v < min`, on a debug build, through the subtraction. Every caller
/// passes a value it produced itself against the bound the field's definition
/// gives, so this cannot be reached from the wire.
pub(crate) fn write_integer_16(buf: &mut Vec<u8>, v: u16, min: u16) {
    write_u16_be(buf, v - min);
}

/// Length-prefixed unsigned integer (X.691 10.3): one, two or four octets,
/// the widths FreeRDP's per_write_integer/per_read_integer agree on.
pub(crate) fn write_integer(buf: &mut Vec<u8>, v: u32) {
    // The value is already big-endian in `be`, so each width is a suffix of
    // it rather than a narrowing cast.
    let be = v.to_be_bytes();
    if v <= 0xFF {
        write_u8(buf, 1);
        write_bytes(buf, &be[3..]);
    } else if v <= 0xFFFF {
        write_u8(buf, 2);
        write_bytes(buf, &be[2..]);
    } else {
        write_u8(buf, 4);
        write_u32_be(buf, v);
    }
}

fn short(what: &str) -> RdpError {
    RdpError::Protocol(format!("PER: unexpected end of data reading {what}"))
}

/// Length determinant (X.691 10.9.3.6/10.9.3.7): one octet below 0x80, else
/// two octets with the top bit set.
///
/// The value is only a claim about what follows; the caller still has to
/// check it against the bytes that remain.
///
/// # Errors
///
/// [`RdpError::Protocol`] if the one or two octets it needs are not there.
pub(crate) fn read_length(data: &[u8], pos: &mut usize) -> Result<usize, RdpError> {
    let b = *data.get(*pos).ok_or_else(|| short("length"))? as usize;
    *pos += 1;
    if b & 0x80 != 0 {
        let lo = *data.get(*pos).ok_or_else(|| short("length"))? as usize;
        *pos += 1;
        Ok(((b & 0x7F) << 8) | lo)
    } else {
        Ok(b)
    }
}

/// Length-prefixed unsigned integer (X.691 10.3 semi-constrained whole
/// number). Only 0, 1, 2 and 4 octets fit the `u32` this returns; anything
/// longer is malformed rather than silently folded.
///
/// # Errors
///
/// [`RdpError::Protocol`] if the length octet or the value octets are
/// missing, or if the length is above four.
pub(crate) fn read_integer(data: &[u8], pos: &mut usize) -> Result<u32, RdpError> {
    let len = *data.get(*pos).ok_or_else(|| short("integer"))? as usize;
    *pos += 1;
    if len > 4 {
        return Err(RdpError::Protocol(format!(
            "PER: integer of {len} octets does not fit u32"
        )));
    }
    let octets = data
        .get(*pos..pos.saturating_add(len))
        .ok_or_else(|| short("integer"))?;
    let v = octets.iter().fold(0u32, |v, &b| (v << 8) | u32::from(b));
    *pos += len;
    Ok(v)
}

/// Read a two-octet constrained integer and add `min` back, the inverse of
/// [`write_integer_16`]. `min` must be the field's lower bound from the ASN.1
/// definition.
///
/// # Errors
///
/// [`RdpError::Protocol`] if fewer than two octets remain, or if the encoded
/// value plus `min` does not fit a `u16` — which is malformed input, not a
/// channel id to wrap around.
pub(crate) fn read_integer_16(data: &[u8], pos: &mut usize, min: u16) -> Result<u16, RdpError> {
    let octets = data
        .get(*pos..pos.saturating_add(2))
        .ok_or_else(|| short("integer16"))?;
    let v = u16::from_be_bytes([octets[0], octets[1]]);
    *pos += 2;
    // the wire carries value - min (X.691 10.5.7); a raw value that does not
    // fit back below 65536 is malformed, not a wrapped channel id
    v.checked_add(min).ok_or_else(|| {
        RdpError::Protocol(format!("PER: integer16 {v} + minimum {min} exceeds u16"))
    })
}

/// Read a one-octet ENUMERATED value. The value is not checked against any
/// set of valid alternatives; the caller matches on it.
///
/// # Errors
///
/// [`RdpError::Protocol`] if no octet remains.
pub(crate) fn read_enumerated(data: &[u8], pos: &mut usize) -> Result<u8, RdpError> {
    let v = *data.get(*pos).ok_or_else(|| short("enumerated"))?;
    *pos += 1;
    Ok(v)
}

/// Read an octet string whose determinant is relative to `min`, the inverse
/// of [`write_octet_string`].
///
/// # Errors
///
/// [`RdpError::Protocol`] if the determinant cannot be read, or if it claims
/// more octets than remain — so the returned `Vec` is never longer than what
/// was actually in `data`, however large a length the peer wrote.
pub(crate) fn read_octet_string(
    data: &[u8],
    pos: &mut usize,
    min: usize,
) -> Result<Vec<u8>, RdpError> {
    let len = read_length(data, pos)?.saturating_add(min);
    let v = data
        .get(*pos..pos.saturating_add(len))
        .ok_or_else(|| short("octet string"))?
        .to_vec();
    *pos += len;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    // ── writers: exact bytes (X.691 10.9 length determinant, 10.5 constrained
    // integers, 13 enumerated, 16 octet strings)

    #[test]
    fn write_length_one_byte_up_to_0x7f_then_two_bytes_with_high_bit() {
        let mut buf = Vec::new();
        for len in [0, 0x7F, 0x80, 0x1234, 0x3FFF] {
            write_length(&mut buf, len).unwrap();
        }
        assert_eq!(buf, vec![0x00, 0x7F, 0x80, 0x80, 0x92, 0x34, 0xBF, 0xFF]);
    }

    /// CL-53 (inventory 2026-10-17): the two-octet form stops at 16383
    /// (X.691 10.9.3.7); a longer length is refused, not written with its
    /// top bits dropped or into the fragmentation form.
    #[test]
    fn write_length_refuses_past_16383() {
        for len in [0x4000, 0x7FFF, 0x8001, usize::MAX] {
            let mut buf = Vec::new();
            assert!(write_length(&mut buf, len).is_err(), "{len:#x}");
            assert!(buf.is_empty());
        }
    }

    #[test]
    fn write_octet_string_subtracts_the_minimum_from_the_length() {
        let mut buf = Vec::new();
        write_octet_string(&mut buf, b"Duca", 4).unwrap();
        assert_eq!(buf, vec![0x00, b'D', b'u', b'c', b'a']);

        let mut buf = Vec::new();
        write_octet_string(&mut buf, &[1, 2, 3], 0).unwrap();
        assert_eq!(buf, vec![0x03, 1, 2, 3]);
    }

    /// Shorter than the minimum has no encoding, so nothing is written.
    #[test]
    fn write_octet_string_below_minimum_is_refused() {
        let mut buf = Vec::new();
        assert!(write_octet_string(&mut buf, &[7, 8], 4).is_err());
        assert!(buf.is_empty());
    }

    #[test]
    fn write_integer_16_is_big_endian_minus_minimum() {
        let mut buf = Vec::new();
        write_integer_16(&mut buf, 1003, 1001);
        write_integer_16(&mut buf, 0xABCD, 0);
        assert_eq!(buf, vec![0x00, 0x02, 0xAB, 0xCD]);
    }

    /// One, two or four octets after a length byte, like FreeRDP's
    /// per_write_integer, so read_integer gets the value back.
    #[test]
    fn write_integer_uses_one_two_or_four_octets() {
        let mut buf = Vec::new();
        write_integer(&mut buf, 0);
        write_integer(&mut buf, 0xFF);
        write_integer(&mut buf, 0x100);
        write_integer(&mut buf, 0xFFFF);
        write_integer(&mut buf, 0x1_0000);
        assert_eq!(
            buf,
            vec![
                0x01, 0x00, 0x01, 0xFF, 0x02, 0x01, 0x00, 0x02, 0xFF, 0xFF, 0x04, 0x00, 0x01, 0x00,
                0x00
            ]
        );
    }

    // ── readers: happy paths

    #[test]
    fn read_length_short_and_long_forms() {
        let data = [0x05, 0x80, 0x80, 0x92, 0x34];
        let mut pos = 0;
        assert_eq!(read_length(&data, &mut pos).unwrap(), 5);
        assert_eq!(read_length(&data, &mut pos).unwrap(), 0x80);
        assert_eq!(read_length(&data, &mut pos).unwrap(), 0x1234);
        assert_eq!(pos, 5);
    }

    #[test]
    fn read_integer_folds_length_prefixed_big_endian_octets() {
        let data = [
            0x01, 0x2A, 0x02, 0x01, 0x00, 0x04, 0xDE, 0xAD, 0xBE, 0xEF, 0x00,
        ];
        let mut pos = 0;
        assert_eq!(read_integer(&data, &mut pos).unwrap(), 42);
        assert_eq!(read_integer(&data, &mut pos).unwrap(), 256);
        assert_eq!(read_integer(&data, &mut pos).unwrap(), 0xDEAD_BEEF);
        assert_eq!(read_integer(&data, &mut pos).unwrap(), 0);
        assert_eq!(pos, 11);
    }

    #[test]
    fn read_integer_16_adds_the_minimum() {
        let mut pos = 0;
        assert_eq!(
            read_integer_16(&[0x00, 0x06], &mut pos, 1001).unwrap(),
            1007
        );
        assert_eq!(pos, 2);
    }

    #[test]
    fn read_enumerated_is_one_byte() {
        let mut pos = 1;
        assert_eq!(read_enumerated(&[0xFF, 0x03], &mut pos).unwrap(), 3);
        assert_eq!(pos, 2);
    }

    #[test]
    fn read_octet_string_adds_the_minimum_to_the_length() {
        let data = [0x00, b'D', b'u', b'c', b'a', 0x02, 0xAA, 0xBB];
        let mut pos = 0;
        assert_eq!(read_octet_string(&data, &mut pos, 4).unwrap(), b"Duca");
        assert_eq!(
            read_octet_string(&data, &mut pos, 0).unwrap(),
            vec![0xAA, 0xBB]
        );
        assert_eq!(pos, 8);
    }

    // ── readers must not panic on a short buffer (bytes from the wire)

    #[test]
    fn readers_return_an_error_on_a_short_buffer() {
        let mut pos = 0;
        assert!(read_length(&[], &mut pos).is_err());
        let mut pos = 0;
        assert!(read_length(&[0x80], &mut pos).is_err());
        let mut pos = 0;
        assert!(read_integer(&[], &mut pos).is_err());
        let mut pos = 0;
        assert!(read_integer(&[0x04, 0x01, 0x02], &mut pos).is_err());
        let mut pos = 0;
        assert!(read_integer_16(&[0x01], &mut pos, 0).is_err());
        let mut pos = 0;
        assert!(read_enumerated(&[], &mut pos).is_err());
        let mut pos = 0;
        assert!(read_octet_string(&[0x03, 0xAA], &mut pos, 0).is_err());
        let mut pos = 0;
        assert!(read_octet_string(&[0x00], &mut pos, 4).is_err());
        // a cursor at the end of the address space is short too, not an
        // overflow
        let data = [0x01, 0x02, 0x03];
        let mut pos = usize::MAX;
        assert!(read_integer(&data, &mut pos).is_err());
        let mut pos = usize::MAX;
        assert!(read_integer_16(&data, &mut pos, 0).is_err());
        let mut pos = usize::MAX;
        assert!(read_octet_string(&data, &mut pos, 4).is_err());
    }

    /// The wire value is `v - min` (X.691 10.5.7); a raw value that does not
    /// fit back into a u16 is malformed.
    #[test]
    fn read_integer_16_rejects_a_value_that_overflows_with_the_minimum() {
        let mut pos = 0;
        assert!(read_integer_16(&[0xFC, 0x18], &mut pos, 1001).is_err());
        let mut pos = 0;
        assert_eq!(
            read_integer_16(&[0xFC, 0x16], &mut pos, 1001).unwrap(),
            65535
        );
    }

    /// PER integers longer than four octets do not fit the u32 the reader
    /// returns (X.691 10.3; FreeRDP accepts lengths 0, 1, 2 and 4).
    #[test]
    fn read_integer_rejects_more_than_four_octets() {
        let mut pos = 0;
        assert!(read_integer(&[0x05, 1, 2, 3, 4, 5], &mut pos).is_err());
    }

    /// Fuzz-style: arbitrary bytes at an arbitrary start never panic, and a
    /// successful read leaves `pos` inside the buffer.
    #[test]
    fn readers_never_panic_on_arbitrary_bytes() {
        let mut runner = proptest::test_runner::TestRunner::default();
        let strategy = (
            prop::collection::vec(any::<u8>(), 0..24),
            0usize..30,
            0usize..6,
        );
        runner
            .run(&strategy, |(data, start, min)| {
                let mut pos = start;
                if read_length(&data, &mut pos).is_ok() {
                    prop_assert!(pos <= data.len());
                }
                let mut pos = start;
                if read_integer(&data, &mut pos).is_ok() {
                    prop_assert!(pos <= data.len());
                }
                let mut pos = start;
                if read_integer_16(&data, &mut pos, min as u16).is_ok() {
                    prop_assert!(pos <= data.len());
                }
                let mut pos = start;
                if read_enumerated(&data, &mut pos).is_ok() {
                    prop_assert!(pos <= data.len());
                }
                let mut pos = start;
                if read_octet_string(&data, &mut pos, min).is_ok() {
                    prop_assert!(pos <= data.len());
                }
                Ok(())
            })
            .unwrap();
    }

    /// Structural mutation: a valid record truncated at every offset.
    #[test]
    fn readers_survive_truncation_at_every_offset() {
        let mut full = Vec::new();
        write_length(&mut full, 0x123).unwrap();
        write_integer(&mut full, 7);
        write_integer_16(&mut full, 1007, 1001);
        full.push(0); // an ENUMERATED is one octet
        write_octet_string(&mut full, b"Duca", 4).unwrap();
        for cut in 0..full.len() {
            let data = &full[..cut];
            let mut pos = 0;
            let _ = read_length(data, &mut pos)
                .and_then(|_| read_integer(data, &mut pos))
                .and_then(|_| read_integer_16(data, &mut pos, 1001).map(u32::from))
                .and_then(|_| read_enumerated(data, &mut pos).map(u32::from))
                .and_then(|_| read_octet_string(data, &mut pos, 4).map(|_| 0));
        }
    }

    /// CL-7 (inventory 2026-10-17): the MCS and GCC code reads and writes
    /// PER through this module alone. A hand-rolled length determinant is
    /// spelled with the two-octet form's top bit or its fifteen-bit mask,
    /// so their library code (before its tests) must not name either.
    #[test]
    fn mcs_and_gcc_write_no_per_length_of_their_own() {
        for (name, source) in [
            ("gcc.rs", include_str!("gcc.rs")),
            ("mcs.rs", include_str!("mcs.rs")),
        ] {
            let library = source
                .split("#[cfg(test)]")
                .next()
                .unwrap()
                .to_ascii_lowercase();
            for mark in ["0x8000", "0x7fff", "0x3fff"] {
                assert!(
                    !library.contains(mark),
                    "{name} spells a PER length ({mark}) instead of calling per::write_length"
                );
            }
        }
    }

    // ── proptest round trips over the ranges the writers encode faithfully

    proptest! {
        #[test]
        fn length_round_trips_up_to_14_bits(len in 0usize..=MAX_LENGTH) {
            let mut buf = Vec::new();
            write_length(&mut buf, len).unwrap();
            let mut pos = 0;
            prop_assert_eq!(read_length(&buf, &mut pos).unwrap(), len);
            prop_assert_eq!(pos, buf.len());
        }

        #[test]
        fn octet_string_round_trips(
            data in prop::collection::vec(any::<u8>(), 0..300),
            min in 0usize..8,
        ) {
            prop_assume!(data.len() >= min);
            let mut buf = Vec::new();
            write_octet_string(&mut buf, &data, min).unwrap();
            let mut pos = 0;
            prop_assert_eq!(read_octet_string(&buf, &mut pos, min).unwrap(), data);
            prop_assert_eq!(pos, buf.len());
        }

        #[test]
        fn integer_16_round_trips(v in any::<u16>(), min in any::<u16>()) {
            prop_assume!(v >= min);
            let mut buf = Vec::new();
            write_integer_16(&mut buf, v, min);
            let mut pos = 0;
            prop_assert_eq!(read_integer_16(&buf, &mut pos, min).unwrap(), v);
            prop_assert_eq!(pos, 2);
        }

        #[test]
        fn integer_round_trips(v in any::<u32>()) {
            let mut buf = Vec::new();
            write_integer(&mut buf, v);
            let mut pos = 0;
            prop_assert_eq!(read_integer(&buf, &mut pos).unwrap(), v);
            prop_assert_eq!(pos, buf.len());
        }
    }
}
