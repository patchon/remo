//! Minimal BER (ASN.1 Basic Encoding Rules) for the MCS connect PDUs.
//!
//! Only what T.125 and MS-CSSP need: definite-length tags, integers, octet
//! strings, booleans, enumerated values and the application/context
//! constructed tags around them. Every reader takes bytes from a peer, so a
//! tag that does not match or a length that overruns the buffer is an error
//! rather than a panic.

use crate::error::RdpError;

const TAG_BOOLEAN: u8 = 0x01;
const TAG_INTEGER: u8 = 0x02;
const TAG_OCTET_STRING: u8 = 0x04;
const TAG_ENUMERATED: u8 = 0x0A;
const TAG_SEQUENCE: u8 = 0x30;

/// X.690 8.1.3: the short form for a length below 0x80, otherwise the
/// minimal long form, an initial octet `0x80 | n` followed by the length in
/// `n` big-endian octets. Encoding only the 0x81 and 0x82 forms truncated
/// every length of 0x10000 and above to its low 16 bits (SEC-16).
pub(crate) fn encode_length(len: usize) -> Vec<u8> {
    let be = len.to_be_bytes();
    // The short form is the low octet of the big-endian encoding, and it only
    // applies when every higher octet is zero, so `be` already holds it.
    if len < 0x80 {
        return vec![be[be.len() - 1]];
    }
    // len >= 0x80, so at least one octet is significant and at most
    // size_of::<usize>() are, which keeps the count inside the 0x7F the
    // initial octet can carry.
    let skip = be.iter().take_while(|&&b| b == 0).count();
    let significant = &be[skip..];
    let mut out = Vec::with_capacity(1 + significant.len());
    // X.690 8.1.3.5: the initial octet is 0x80 | n, with n the number of
    // length octets. n is `significant.len()`, between 1 and
    // size_of::<usize>(), so the cast to u8 and the OR are both exact.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "n <= size_of::<usize>() = 8 by construction"
    )]
    out.push(0x80 | significant.len() as u8);
    out.extend_from_slice(significant);
    out
}

/// A complete TLV: the identifier octet `tag`, the length of `content`
/// encoded by [`encode_length`], then `content`. The building block every
/// other encoder here uses.
pub(crate) fn encode_tag_len(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut buf = vec![tag];
    buf.extend_from_slice(&encode_length(content.len()));
    buf.extend_from_slice(content);
    buf
}

/// BOOLEAN (X.690 8.2). `true` is encoded as `0xFF`, which is what T.125
/// peers expect, rather than any other non-zero octet.
pub fn encode_bool(v: bool) -> Vec<u8> {
    encode_tag_len(TAG_BOOLEAN, &[if v { 0xFF } else { 0x00 }])
}

/// X.690 8.3.2: the minimal number of two's-complement octets. The value is
/// already two's complement in its big-endian form, so each branch is a
/// suffix of `to_be_bytes` rather than a hand-assembled shift chain.
pub fn encode_integer(v: i32) -> Vec<u8> {
    let be = v.to_be_bytes();
    let bytes: &[u8] = if v == 0 {
        &[0x00]
    } else if v > 0 && v < 0x80 {
        &be[3..]
    } else if v > 0 && v < 0x8000 {
        &be[2..]
    } else if v > 0 && v < 0x0080_0000 {
        &be[1..]
    } else {
        &be
    };
    encode_tag_len(TAG_INTEGER, bytes)
}

/// OCTET STRING (X.690 8.7), primitive form, carrying `data` unchanged.
pub fn encode_octet_string(data: &[u8]) -> Vec<u8> {
    encode_tag_len(TAG_OCTET_STRING, data)
}

/// SEQUENCE (tag `0x30`) around `content`, which the caller has already
/// encoded as the concatenation of its members.
pub fn encode_sequence(content: &[u8]) -> Vec<u8> {
    encode_tag_len(TAG_SEQUENCE, content)
}

/// Read a length (X.690 8.1.3) in either the short or the long form,
/// advancing `pos` past it.
///
/// The value returned is only the peer's claim: it is checked against the
/// length octets being present, not against the content being present. A
/// caller must slice with it rather than index by it, which is what the
/// decoders below do.
///
/// The indefinite form (`0x80`, X.690 8.1.3.6) is refused, since nothing in
/// T.125 or MS-CSSP uses it, and so is a long form of more than four length
/// octets (CL-10): no PDU here comes near 4 GiB, and more octets than a
/// `usize` holds would alias a short length.
///
/// # Errors
///
/// [`RdpError::Protocol`] if the initial octet is missing, the form is
/// indefinite or longer than four octets, or the long form announces more
/// length octets than remain.
pub fn decode_length(data: &[u8], pos: &mut usize) -> Result<usize, RdpError> {
    let b = *data
        .get(*pos)
        .ok_or_else(|| RdpError::Protocol("BER: unexpected end of data".into()))?;
    *pos += 1;
    if b & 0x80 == 0 {
        return Ok(usize::from(b));
    }
    let n = usize::from(b & 0x7F);
    if n == 0 {
        return Err(RdpError::Protocol(
            "BER: indefinite length is not supported".into(),
        ));
    }
    if n > 4 {
        return Err(RdpError::Protocol(format!(
            "BER: a length of {n} octets is past the 4 this reader takes"
        )));
    }
    let octets = data
        .get(*pos..*pos + n)
        .ok_or_else(|| RdpError::Protocol("BER: length overflow".into()))?;
    *pos += n;
    let len = octets
        .iter()
        .fold(0u32, |len, &octet| (len << 8) | u32::from(octet));
    usize::try_from(len).map_err(|_| RdpError::Protocol(format!("BER: length {len} too large")))
}

/// Returns the identifier octet at `*pos` (X.690 8.1.2) without consuming
/// it, so a caller that rejects the tag leaves `pos` where it was. The MCS
/// Connect Response (T.125 11.2, MS-RDPBCGR 2.2.1.4) comes from the server,
/// so a missing tag is a protocol error, never a panic.
fn peek_tag(data: &[u8], pos: usize) -> Result<u8, RdpError> {
    data.get(pos)
        .copied()
        .ok_or_else(|| RdpError::Protocol("BER: unexpected end of data".into()))
}

/// Returns the `len` content octets that follow the length (X.690 8.1.4)
/// and advances past them. `decode_length` only checks that the length
/// octets themselves are present; the value they carry is unchecked and
/// can exceed the buffer, so the slice is taken with `get`.
fn read_content<'a>(data: &'a [u8], pos: &mut usize, len: usize) -> Result<&'a [u8], RdpError> {
    let end = pos
        .checked_add(len)
        .ok_or_else(|| RdpError::Protocol("BER: length overflow".into()))?;
    let content = data
        .get(*pos..end)
        .ok_or_else(|| RdpError::Protocol("BER: content exceeds data".into()))?;
    *pos = end;
    Ok(content)
}

/// Read an INTEGER, accepting an ENUMERATED tag as well since the two encode
/// identically.
///
/// The content is read as big-endian two's complement, so a four-octet value
/// with its top bit set comes back negative. Every integer on the MCS connect
/// path fits in 32 bits.
///
/// # Errors
///
/// [`RdpError::Protocol`] if the tag is neither INTEGER nor ENUMERATED
/// (leaving `pos` untouched), if the length exceeds four octets — refused
/// rather than folded into an `i32` with octets dropped — or if the content
/// does not fit in `data`.
pub fn decode_integer(data: &[u8], pos: &mut usize) -> Result<i32, RdpError> {
    // Accept both INTEGER (0x02) and ENUMERATED (0x0A) — both encode the same way
    let tag = peek_tag(data, *pos)?;
    if tag != TAG_INTEGER && tag != TAG_ENUMERATED {
        return Err(RdpError::Protocol(format!(
            "BER: expected INTEGER tag, got {:02x}",
            tag
        )));
    }
    *pos += 1;
    let len = decode_length(data, pos)?;
    // Every INTEGER on the MCS connect path (result, calledConnectId, the
    // DomainParameters) fits in 32 bits; a longer one cannot be folded into
    // an i32 without silently dropping octets.
    if len > 4 {
        return Err(RdpError::Protocol(format!(
            "BER: INTEGER length {} exceeds 4 octets",
            len
        )));
    }
    let content = read_content(data, pos, len)?;
    Ok(content.iter().fold(0i32, |v, &b| (v << 8) | i32::from(b)))
}

/// Read an OCTET STRING and copy its content out.
///
/// The returned `Vec` is never longer than what was in `data`: the length is
/// used to slice, so a peer claiming a gigabyte allocates nothing.
///
/// # Errors
///
/// [`RdpError::Protocol`] if the tag is not OCTET STRING (leaving `pos`
/// untouched), or if the content runs past the end of `data`.
pub fn decode_octet_string(data: &[u8], pos: &mut usize) -> Result<Vec<u8>, RdpError> {
    let tag = peek_tag(data, *pos)?;
    if tag != TAG_OCTET_STRING {
        return Err(RdpError::Protocol(format!(
            "BER: expected OCTET STRING tag, got {:02x}",
            tag
        )));
    }
    *pos += 1;
    let len = decode_length(data, pos)?;
    Ok(read_content(data, pos, len)?.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    // ── encoders: exact bytes (X.690 8.1.3 lengths, 8.2 BOOLEAN, 8.3 INTEGER)

    #[test]
    fn encode_length_short_form_below_0x80() {
        assert_eq!(encode_length(0), vec![0x00]);
        assert_eq!(encode_length(0x7F), vec![0x7F]);
    }

    #[test]
    fn encode_length_one_byte_long_form_below_0x100() {
        assert_eq!(encode_length(0x80), vec![0x81, 0x80]);
        assert_eq!(encode_length(0xFF), vec![0x81, 0xFF]);
    }

    #[test]
    fn encode_length_two_byte_long_form_below_0x10000() {
        assert_eq!(encode_length(0x100), vec![0x82, 0x01, 0x00]);
        assert_eq!(encode_length(0xFFFF), vec![0x82, 0xFF, 0xFF]);
    }

    #[test]
    fn ber_encode_length_four_byte_form() {
        assert_eq!(encode_length(0x1_0000), vec![0x83, 0x01, 0x00, 0x00]);
        assert_eq!(encode_length(0x1_2345), vec![0x83, 0x01, 0x23, 0x45]);
        assert_eq!(
            encode_length(0x0100_0000),
            vec![0x84, 0x01, 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn encode_tag_len_prefixes_tag_and_length() {
        assert_eq!(encode_tag_len(0xA0, &[1, 2, 3]), vec![0xA0, 0x03, 1, 2, 3]);
        assert_eq!(encode_tag_len(0x30, &[]), vec![0x30, 0x00]);
        let long = encode_tag_len(0x04, &[0xAB; 0x80]);
        assert_eq!(&long[..3], &[0x04, 0x81, 0x80]);
        assert_eq!(long.len(), 3 + 0x80);
    }

    #[test]
    fn encode_bool_uses_ff_and_00() {
        assert_eq!(encode_bool(true), vec![0x01, 0x01, 0xFF]);
        assert_eq!(encode_bool(false), vec![0x01, 0x01, 0x00]);
    }

    #[test]
    fn encode_integer_minimal_positive_forms() {
        assert_eq!(encode_integer(0), vec![0x02, 0x01, 0x00]);
        assert_eq!(encode_integer(1), vec![0x02, 0x01, 0x01]);
        assert_eq!(encode_integer(0x7F), vec![0x02, 0x01, 0x7F]);
        // 0x80 needs a leading zero octet so the sign bit stays clear
        assert_eq!(encode_integer(0x80), vec![0x02, 0x02, 0x00, 0x80]);
        assert_eq!(encode_integer(0x7FFF), vec![0x02, 0x02, 0x7F, 0xFF]);
        assert_eq!(encode_integer(0x8000), vec![0x02, 0x03, 0x00, 0x80, 0x00]);
        assert_eq!(
            encode_integer(0x7F_FFFF),
            vec![0x02, 0x03, 0x7F, 0xFF, 0xFF]
        );
        assert_eq!(
            encode_integer(0x80_0000),
            vec![0x02, 0x04, 0x00, 0x80, 0x00, 0x00]
        );
        assert_eq!(encode_integer(65535), vec![0x02, 0x03, 0x00, 0xFF, 0xFF]);
        assert_eq!(
            encode_integer(i32::MAX),
            vec![0x02, 0x04, 0x7F, 0xFF, 0xFF, 0xFF]
        );
    }

    /// Negative values always take the 4-byte two's-complement form (valid
    /// BER, not the minimal DER form). No caller encodes a negative value.
    #[test]
    fn encode_integer_negative_is_four_bytes() {
        assert_eq!(encode_integer(-1), vec![0x02, 0x04, 0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(
            encode_integer(i32::MIN),
            vec![0x02, 0x04, 0x80, 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn encode_octet_string_sequence_and_constructed_tags() {
        assert_eq!(
            encode_octet_string(&[0xDE, 0xAD]),
            vec![0x04, 0x02, 0xDE, 0xAD]
        );
        assert_eq!(
            encode_sequence(&[0x02, 0x01, 0x05]),
            vec![0x30, 0x03, 0x02, 0x01, 0x05]
        );
    }

    // ── decoders: happy paths and the error paths that exist today

    #[test]
    fn decode_length_short_and_long_forms() {
        let mut pos = 0;
        assert_eq!(decode_length(&[0x05], &mut pos).unwrap(), 5);
        assert_eq!(pos, 1);

        let mut pos = 0;
        assert_eq!(decode_length(&[0x81, 0xC8], &mut pos).unwrap(), 200);
        assert_eq!(pos, 2);

        let mut pos = 0;
        assert_eq!(decode_length(&[0x82, 0x01, 0x02], &mut pos).unwrap(), 258);
        assert_eq!(pos, 3);

        let mut pos = 1;
        assert_eq!(
            decode_length(&[0xFF, 0x83, 0x01, 0x00, 0x00], &mut pos).unwrap(),
            0x1_0000
        );
        assert_eq!(pos, 5);

        let mut pos = 0;
        assert_eq!(
            decode_length(&[0x84, 0xFF, 0xFF, 0xFF, 0xFF], &mut pos).unwrap(),
            0xFFFF_FFFF
        );
        assert_eq!(pos, 5);
    }

    /// CL-10 (inventory 2026-10-17): the indefinite form (0x80) is refused,
    /// where it used to read as a length of zero.
    #[test]
    fn decode_length_refuses_the_indefinite_form() {
        let mut pos = 0;
        assert!(matches!(
            decode_length(&[0x80, 0x00, 0x00], &mut pos),
            Err(RdpError::Protocol(_))
        ));
    }

    /// CL-10 (inventory 2026-10-17): more than four length octets are
    /// refused. Shifting them into a `usize` dropped the high ones, so
    /// `85 01 00 00 00 05` read as 5 on wasm32.
    #[test]
    fn decode_length_refuses_more_than_four_length_octets() {
        for data in [
            &[0x85, 0x01, 0x00, 0x00, 0x00, 0x05][..],
            &[0x89, 0x01, 0, 0, 0, 0, 0, 0, 0, 0x05][..],
            &[0x85, 0x00, 0x00, 0x00, 0x00, 0x05][..],
        ] {
            let mut pos = 0;
            assert!(
                matches!(decode_length(data, &mut pos), Err(RdpError::Protocol(_))),
                "{data:02x?}"
            );
        }
    }

    #[test]
    fn decode_length_at_end_of_data_is_error() {
        let mut pos = 0;
        assert!(matches!(
            decode_length(&[], &mut pos),
            Err(RdpError::Protocol(_))
        ));
        let mut pos = 3;
        assert!(matches!(
            decode_length(&[1, 2, 3], &mut pos),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn decode_length_long_form_with_missing_octets_is_error() {
        let mut pos = 0;
        assert!(matches!(
            decode_length(&[0x82, 0x01], &mut pos),
            Err(RdpError::Protocol(_))
        ));
        // the first byte was consumed before the check
        assert_eq!(pos, 1);
    }

    #[test]
    fn decode_integer_accepts_integer_and_enumerated_tags() {
        let mut pos = 0;
        assert_eq!(decode_integer(&[0x02, 0x01, 0x2A], &mut pos).unwrap(), 42);
        assert_eq!(pos, 3);
        let mut pos = 0;
        assert_eq!(decode_integer(&[0x0A, 0x01, 0x00], &mut pos).unwrap(), 0);
        assert_eq!(pos, 3);
        let mut pos = 0;
        assert_eq!(
            decode_integer(&[0x02, 0x03, 0x00, 0xFF, 0xFF], &mut pos).unwrap(),
            65535
        );
        let mut pos = 0;
        assert_eq!(decode_integer(&[0x02, 0x00], &mut pos).unwrap(), 0);
        assert_eq!(pos, 2);
    }

    #[test]
    fn decode_integer_wrong_tag_is_error() {
        let mut pos = 0;
        assert!(matches!(
            decode_integer(&[0x04, 0x01, 0x01], &mut pos),
            Err(RdpError::Protocol(_))
        ));
        assert_eq!(pos, 0);
    }

    #[test]
    fn ber_decode_integer_rejects_more_than_four_octets() {
        let mut pos = 0;
        let data = [0x02, 0x05, 0x01, 0x00, 0x00, 0x00, 0x07];
        assert!(matches!(
            decode_integer(&data, &mut pos),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn decode_octet_string_returns_content_and_advances() {
        let data = [0x04, 0x03, 0xAA, 0xBB, 0xCC, 0x04, 0x00];
        let mut pos = 0;
        assert_eq!(
            decode_octet_string(&data, &mut pos).unwrap(),
            vec![0xAA, 0xBB, 0xCC]
        );
        assert_eq!(pos, 5);
        assert_eq!(
            decode_octet_string(&data, &mut pos).unwrap(),
            Vec::<u8>::new()
        );
        assert_eq!(pos, 7);
    }

    #[test]
    fn decode_octet_string_wrong_tag_is_error() {
        let mut pos = 0;
        assert!(matches!(
            decode_octet_string(&[0x30, 0x00], &mut pos),
            Err(RdpError::Protocol(_))
        ));
    }

    // ── SEC-04: the decoders stop at the end of the buffer

    #[test]
    fn ber_decode_integer_truncated_is_error() {
        // INTEGER claims 4 octets, 2 present (audit trigger 7F 66 05 02 04 00 01)
        let mut pos = 0;
        assert!(matches!(
            decode_integer(&[0x02, 0x04, 0x00, 0x01], &mut pos),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn ber_decode_octet_string_overlong_is_error() {
        let mut pos = 0;
        assert!(matches!(
            decode_octet_string(&[0x04, 0x05, 0xAA], &mut pos),
            Err(RdpError::Protocol(_))
        ));
    }

    #[test]
    fn ber_decode_at_end_is_error() {
        let mut pos = 0;
        assert!(matches!(
            decode_integer(&[], &mut pos),
            Err(RdpError::Protocol(_))
        ));
        let mut pos = 0;
        assert!(matches!(
            decode_octet_string(&[], &mut pos),
            Err(RdpError::Protocol(_))
        ));
    }

    // ── proptest: round trips and fuzz-style no-panic properties

    proptest! {
        #[test]
        fn integer_round_trips(v in any::<i32>()) {
            let enc = encode_integer(v);
            let mut pos = 0;
            prop_assert_eq!(decode_integer(&enc, &mut pos).unwrap(), v);
            prop_assert_eq!(pos, enc.len());
        }

        #[test]
        fn octet_string_round_trips(data in prop::collection::vec(any::<u8>(), 0..600)) {
            let enc = encode_octet_string(&data);
            let mut pos = 0;
            prop_assert_eq!(decode_octet_string(&enc, &mut pos).unwrap(), data);
            prop_assert_eq!(pos, enc.len());
        }

        /// Every length round-trips, in the short form and in the long
        /// forms up to the four octets the reader takes.
        #[test]
        fn length_round_trips(len in any::<u32>()) {
            let len = usize::try_from(len).unwrap();
            let enc = encode_length(len);
            let mut pos = 0;
            prop_assert_eq!(decode_length(&enc, &mut pos).unwrap(), len);
            prop_assert_eq!(pos, enc.len());
        }

        /// `decode_length` is bounds-checked: arbitrary bytes at an arbitrary
        /// start never panic, and on success `pos` stays inside the buffer.
        #[test]
        fn decode_length_never_panics(data in prop::collection::vec(any::<u8>(), 0..64), start in 0usize..70) {
            let mut pos = start;
            match decode_length(&data, &mut pos) {
                Ok(_) => prop_assert!(pos <= data.len()),
                Err(RdpError::Protocol(_)) => {}
                Err(e) => prop_assert!(false, "unexpected error {e}"),
            }
        }

        /// A single tag-length-value whose length is consistent decodes
        /// without touching bytes past its own end.
        #[test]
        fn well_formed_tlv_decodes_and_ignores_trailing_bytes(
            tag in prop::sample::select(vec![0x02u8, 0x04, 0x0A]),
            content in prop::collection::vec(any::<u8>(), 1..5),
            trailing in prop::collection::vec(any::<u8>(), 0..8),
        ) {
            let mut data = encode_tag_len(tag, &content);
            let tlv_len = data.len();
            data.extend_from_slice(&trailing);
            let mut pos = 0;
            match tag {
                0x02 | 0x0A => { decode_integer(&data, &mut pos).unwrap(); }
                _ => { prop_assert_eq!(decode_octet_string(&data, &mut pos).unwrap(), content); }
            }
            prop_assert_eq!(pos, tlv_len);
        }
    }
}
