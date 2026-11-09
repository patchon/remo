//! Characterization of `remo_core::protocol::zgfx::ZgfxContext` through
//! the public API: round trips against the test-side encoder, framing edge
//! cases, and fuzz-style inputs that must return without panicking. Since
//! DEC-REQ-004 (audit 2026-10-22) a payload that cannot be read whole is an
//! error, never a prefix: the history would be short of the server's.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_core::protocol::zgfx::{ZgfxContext, STREAM_LOST};
use remo_core::RdpError;

#[path = "core_codecs_support/zgfx_encode.rs"]
mod enc;

fn decode(payload: &[u8]) -> Result<Vec<u8>, RdpError> {
    ZgfxContext::new().decompress(payload)
}

/// The payload is refused as a lost stream: a protocol error whose text
/// starts with `STREAM_LOST`. Returns the text.
#[track_caller]
fn lost(payload: &[u8]) -> String {
    match decode(payload) {
        Err(RdpError::Protocol(text)) if text.starts_with(STREAM_LOST) => text,
        other => panic!("not a lost stream: {other:?}"),
    }
}

#[test]
fn literal_payload_round_trips() {
    let data: Vec<u8> = (0..=255u8).collect();
    assert_eq!(decode(&enc::compress_literals(&data)).unwrap(), data);
    assert_eq!(decode(&enc::compress_short_literals(&data)).unwrap(), data);
}

#[test]
fn raw_block_payload_round_trips() {
    // One segment carries at most 65 535 uncompressed bytes (MS-RDPEGFX
    // 3.1.9.1.2), so more than that is a multipart payload of unencoded
    // blocks, not a longer segment.
    let data = enc::synthetic_stream(65_535, 7);
    assert_eq!(decode(&enc::compress_raw_blocks(&data)).unwrap(), data);
    let long = enc::synthetic_stream(70_000, 7);
    assert_eq!(
        decode(&enc::compress_raw_blocks_multipart(&long)).unwrap(),
        long
    );
}

#[test]
fn lz77_payload_round_trips() {
    let data = enc::synthetic_stream(20_000, 3);
    assert_eq!(decode(&enc::compress(&data)).unwrap(), data);
}

#[test]
fn uncompressed_segment_is_copied_through() {
    let data = b"plain segment".to_vec();
    assert_eq!(
        decode(&enc::single(&enc::segment_uncompressed(&data))).unwrap(),
        data
    );
}

#[test]
fn history_persists_across_payloads() {
    // A match in the second payload points back into the first one.
    let mut ctx = ZgfxContext::new();
    let first = b"abcdefgh".to_vec();
    assert_eq!(
        ctx.decompress(&enc::compress_literals(&first)).unwrap(),
        first
    );
    let mut w = enc::BitWriter::new();
    enc::match_token(&mut w, 8, 8);
    let second = enc::single(&enc::segment_compressed(&w.finish()));
    assert_eq!(ctx.decompress(&second).unwrap(), first);
}

#[test]
fn a_lost_payload_loses_every_later_one() {
    // DEC-REQ-004: the second payload's match would read the bytes the
    // lost one should have left in the history, so it is refused too.
    let mut ctx = ZgfxContext::new();
    assert!(ctx.decompress(&[0xE2, 1, 2, 3]).is_err());
    let mut w = enc::BitWriter::new();
    enc::literal(&mut w, b'a');
    let good = enc::single(&enc::segment_compressed(&w.finish()));
    let Err(RdpError::Protocol(text)) = ctx.decompress(&good) else {
        panic!("a payload after a lost one was decoded");
    };
    assert!(text.starts_with(STREAM_LOST), "{text}");
}

#[test]
fn multipart_concatenates_segments_in_order() {
    let a = enc::segment_uncompressed(b"one,");
    let mut w = enc::BitWriter::new();
    for b in b"two" {
        enc::literal(&mut w, *b);
    }
    let b = enc::segment_compressed(&w.finish());
    let payload = enc::multipart(&[a, b], 7);
    assert_eq!(decode(&payload).unwrap(), b"one,two");
}

#[test]
fn an_unknown_descriptor_is_refused() {
    // CH-37: MS-RDPEGFX 2.2.5.1 allows 0xE0 and 0xE1 only; this test used
    // to pin a pass-through, then an empty output.
    assert!(lost(&[0xE2u8, 1, 2, 3]).contains("0xE2"));
    assert!(lost(&[0x00]).contains("0x00"));
}

#[test]
fn an_empty_payload_is_nothing_and_a_header_alone_is_lost() {
    assert_eq!(decode(&[]).unwrap(), b"");
    lost(&[0xE0]);
    // A compressed segment with no padding byte.
    lost(&[0xE0, 0x24]);
    // One whose padding byte says it holds no bits: an empty segment.
    assert_eq!(decode(&[0xE0, 0x24, 0x00]).unwrap(), b"");
    lost(&[0xE1, 0, 0, 0, 0, 0]);
    // No segments and nothing promised.
    assert_eq!(decode(&[0xE1, 0, 0, 0, 0, 0, 0]).unwrap(), b"");
}

#[test]
fn multipart_cut_short_is_lost() {
    let a = enc::segment_uncompressed(b"first");
    let b = enc::segment_uncompressed(b"second");
    let full = enc::multipart(&[a.clone(), b], 11);
    assert_eq!(decode(&full).unwrap(), b"firstsecond");
    // Cut inside the second segment.
    lost(&full[..full.len() - 2]);
    // Cut inside the second size field.
    lost(&full[..1 + 6 + 4 + a.len() + 2]);
    // A count larger than the segments present.
    let mut over = full;
    over[1] = 9;
    assert!(lost(&over).contains("2 of 9"));
}

fn truncations(payload: &[u8]) -> impl Iterator<Item = &[u8]> {
    (0..payload.len()).map(move |n| &payload[..n])
}

#[test]
fn a_truncated_literal_payload_never_panics_and_is_lost_or_a_prefix() {
    // Cutting a payload moves its padding byte, so some cuts still read as
    // a shorter stream; what they decode to is then a prefix.
    let data = enc::synthetic_stream(300, 11);
    let payload = enc::compress_literals(&data);
    for cut in truncations(&payload) {
        if let Ok(out) = decode(cut) {
            assert!(out.len() <= data.len());
            assert_eq!(&out[..], &data[..out.len()]);
        }
    }
}

#[test]
fn a_truncated_raw_block_payload_never_panics_and_is_lost_or_a_prefix() {
    let data = enc::synthetic_stream(200, 5);
    let payload = enc::compress_raw_blocks(&data);
    for cut in truncations(&payload) {
        if let Ok(out) = decode(cut) {
            assert!(out.len() <= data.len());
            assert_eq!(&out[..], &data[..out.len()]);
        }
    }
}

#[test]
fn a_truncated_multipart_payload_never_panics_and_is_lost() {
    let segs: Vec<Vec<u8>> = (0..4)
        .map(|i| enc::segment_uncompressed(&vec![i as u8; 5 + i]))
        .collect();
    let payload = enc::multipart(&segs, 26);
    for cut in truncations(&payload) {
        // Every cut is short of the 26 bytes the header promised; the
        // empty one is an empty payload.
        if !cut.is_empty() {
            lost(cut);
        }
    }
    assert_eq!(decode(&payload).unwrap().len(), 26);
}

#[test]
fn a_match_distance_beyond_the_history_is_lost() {
    // MATCH token 382 (24 value bits, base 17 094 304; MS-RDPEGFX 4.2.1.2
    // sample decoder table) reaches far past the 2 500 000 byte maximum
    // match distance of 3.1.9.1.2.
    let mut w = enc::BitWriter::new();
    w.push(382, 9);
    w.push(0, 24);
    enc::match_count(&mut w, 3);
    let payload = enc::single(&enc::segment_compressed(&w.finish()));
    assert!(lost(&payload).contains("17094304"));
}

#[test]
fn a_run_length_past_the_table_is_lost() {
    // distance 1, then a length field of 28 ones: count = 4 << 27.
    let mut w = enc::BitWriter::new();
    enc::literal(&mut w, 0x41);
    w.push(17, 5);
    w.push(1, 5);
    for _ in 0..28 {
        w.push(1, 1);
    }
    w.push(0, 1);
    w.push(0, 30);
    let payload = enc::single(&enc::segment_compressed(&w.finish()));
    lost(&payload);
}

/// A single compressed segment that reaches the 65 535 byte segment maximum
/// with `literal 'a'` plus `match(1, 65 534)`, then keeps emitting whatever
/// `tail` writes.
fn segment_past_the_cap(tail: impl FnOnce(&mut enc::BitWriter)) -> Vec<u8> {
    let mut w = enc::BitWriter::new();
    enc::literal(&mut w, b'a');
    enc::match_token(&mut w, 1, 65_534);
    tail(&mut w);
    enc::single(&enc::segment_compressed(&w.finish()))
}

#[test]
fn literal_tokens_cannot_carry_a_segment_past_the_cap() {
    // CP-02: "a single compressed segment MUST NOT translate to more than
    // 65,535 uncompressed bytes" (MS-RDPEGFX 3.1.9.1.2.4), and that is the
    // bound `decompress` documents, so it has to hold for every token type
    // and not only for matches.
    let payload = segment_past_the_cap(|w| {
        for _ in 0..100 {
            enc::literal(w, b'z');
        }
    });
    assert!(lost(&payload).contains("65535"));
    assert_eq!(decode(&segment_past_the_cap(|_| {})).unwrap().len(), 65_535);
}

#[test]
fn unencoded_blocks_cannot_carry_a_segment_past_the_cap() {
    // CP-02: same bound for the unencoded block of 3.1.9.1.2.4, which
    // appends up to 32 767 bytes without going through the match path.
    let payload = segment_past_the_cap(|w| enc::raw_block(w, &[b'z'; 100]));
    assert!(lost(&payload).contains("65535"));
}

#[test]
fn an_uncompressed_segment_past_the_cap_is_lost() {
    // CP-02: "maximum number of uncompressed bytes in a single segment:
    // 65,535" (MS-RDPEGFX 3.1.9.1.2) binds a segment whose
    // PACKET_COMPRESSED bit is clear as well. Keeping the first 65,535
    // bytes, as before, left the history short of the server's.
    let payload = enc::single(&enc::segment_uncompressed(&vec![b'u'; 70_000]));
    assert!(lost(&payload).contains("70000"));
    let payload = enc::single(&enc::segment_uncompressed(&vec![b'u'; 65_535]));
    assert_eq!(decode(&payload).unwrap().len(), 65_535);
}

/// A multipart payload of 256 compressed segments, each `literal 'a'` then
/// `match(1, 65 534)`: 13 bytes in and the 65 535 byte segment maximum out,
/// so 3 335 bytes of PDU stand for 16 776 960 bytes of output. The header's
/// uncompressedSize (MS-RDPEGFX 2.2.5.1) is whatever the caller claims.
fn expanding_multipart(uncompressed_size: u32) -> Vec<u8> {
    let segments: Vec<Vec<u8>> = (0..256)
        .map(|_| {
            let mut w = enc::BitWriter::new();
            enc::literal(&mut w, b'a');
            enc::match_token(&mut w, 1, 65_534);
            enc::segment_compressed(&w.finish())
        })
        .collect();
    enc::multipart(&segments, uncompressed_size)
}

#[test]
fn multipart_output_is_exactly_its_declared_uncompressed_size() {
    // CP-02: the segment cap bounds one segment, the header bounds the sum,
    // and since DEC-REQ-004 the sum must be what the header said.
    let payload = expanding_multipart(100_000);
    assert!(payload.len() < 3_400, "payload is {} bytes", payload.len());
    // One segment fits under 100 000 bytes, appending the second would not.
    for size in [100_000, 65_535, 65_534, 0] {
        assert!(lost(&expanding_multipart(size)).contains("uncompressedSize"));
    }
}

#[test]
fn multipart_rejects_an_uncompressed_size_over_the_budget() {
    // CP-02: uncompressedSize is a u32 the server chooses, so it is checked
    // against a fixed budget before any segment is decoded. An honest
    // declaration inside the budget decodes in full.
    assert!(lost(&expanding_multipart(u32::MAX)).contains("budget"));
    let out = decode(&expanding_multipart(256 * 65_535)).unwrap();
    assert_eq!(out.len(), 256 * 65_535);
    assert!(out.iter().all(|&b| b == b'a'));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn prop_literals_round_trip(data in proptest::collection::vec(any::<u8>(), 0..2000)) {
        prop_assert_eq!(&decode(&enc::compress_literals(&data)).unwrap(), &data);
        prop_assert_eq!(decode(&enc::compress_short_literals(&data)).unwrap(), data);
    }

    #[test]
    fn prop_lz77_round_trip(data in proptest::collection::vec(0u8..8, 0..3000)) {
        prop_assert_eq!(decode(&enc::compress(&data)).unwrap(), data);
    }

    #[test]
    fn prop_raw_blocks_round_trip(data in proptest::collection::vec(any::<u8>(), 0..70000)) {
        // Input past the segment maximum is framed as multipart, as a
        // compliant compressor frames it (MS-RDPEGFX 3.1.9.1.2.1).
        prop_assert_eq!(decode(&enc::compress_raw_blocks_multipart(&data)).unwrap(), data);
    }

    #[test]
    fn prop_multipart_of_uncompressed_segments_round_trips(
        segs in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..64), 0..8)
    ) {
        let framed: Vec<Vec<u8>> = segs.iter().map(|s| enc::segment_uncompressed(s)).collect();
        let expected: Vec<u8> = segs.concat();
        prop_assert_eq!(decode(&enc::multipart(&framed, expected.len() as u32)).unwrap(), expected);
    }

    #[test]
    fn prop_uncompressed_framing_never_panics(
        bytes in proptest::collection::vec(any::<u8>(), 0..300),
        descriptor in prop_oneof![Just(0xE0u8), Just(0xE1u8), any::<u8>()],
    ) {
        // Segment headers without PACKET_COMPRESSED skip the token decoder,
        // so this exercises the descriptor and multipart framing only.
        let mut payload = vec![descriptor];
        payload.extend_from_slice(&bytes);
        if descriptor == 0xE0 && payload.len() > 1 {
            payload[1] &= !0x20;
        }
        if let Ok(out) = decode(&payload) {
            prop_assert!(out.len() <= payload.len());
        }
    }

    #[test]
    fn prop_truncated_lz77_payload_never_panics(
        data in proptest::collection::vec(0u8..4, 1..400),
        cut in 0usize..400,
    ) {
        let payload = enc::compress(&data);
        let cut = cut.min(payload.len());
        if let Ok(out) = decode(&payload[..cut]) {
            prop_assert!(out.len() <= data.len() + 3);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn prop_arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
        if let Ok(out) = decode(&bytes) {
            prop_assert!(out.len() <= 1 << 24);
        }
    }

    /// A multipart payload (2.2.5.1) whose segmentCount, uncompressedSize
    /// and every segment's size are the server's u32s, honest or not: the
    /// 64-byte property above never reaches a segment table, and the sizes
    /// near u32::MAX are the ones a 32-bit offset sum wraps on (CH-1, CH-54).
    /// Whatever decodes is exactly what the header promised.
    #[test]
    fn prop_multipart_with_arbitrary_sizes_never_panics(
        segs in proptest::collection::vec(
            (
                proptest::collection::vec(any::<u8>(), 0..48),
                prop_oneof![
                    Just(None),
                    any::<u32>().prop_map(Some),
                    (0u32..64).prop_map(|d| Some(u32::MAX - d)),
                ],
            ),
            0..8,
        ),
        count in prop_oneof![Just(None), any::<u16>().prop_map(Some)],
        uncompressed in prop_oneof![0u32..4096, any::<u32>()],
    ) {
        let honest = u16::try_from(segs.len()).unwrap();
        let mut payload = vec![0xE1];
        payload.extend_from_slice(&count.unwrap_or(honest).to_le_bytes());
        payload.extend_from_slice(&uncompressed.to_le_bytes());
        for (data, claimed) in &segs {
            let seg = enc::segment_uncompressed(data);
            let size = claimed.unwrap_or(seg.len() as u32);
            payload.extend_from_slice(&size.to_le_bytes());
            payload.extend_from_slice(&seg);
        }
        if let Ok(out) = decode(&payload) {
            prop_assert_eq!(out.len(), uncompressed as usize);
            prop_assert!(out.len() <= payload.len());
        }
    }

    #[test]
    fn prop_bit_flipped_payload_never_panics(
        data in proptest::collection::vec(any::<u8>(), 1..200),
        flip in 0usize..1600,
    ) {
        let mut payload = enc::compress(&data);
        let byte = 1 + (flip / 8) % (payload.len() - 1);
        payload[byte] ^= 1 << (flip % 8);
        if let Ok(out) = decode(&payload) {
            prop_assert!(out.len() <= 1 << 24);
        }
    }
}
