//! Fuzz-style tests for `RdpgfxHandler::process` through the public API:
//! arbitrary bytes, and structural mutations of a valid ZGFX-framed stream
//! (truncation at every offset, lengths off by one, maximum values). Every
//! case must return, and return no more than the input can account for.
//!
//! No command is held back. CREATE_SURFACE, SOLID_FILL and SURFACE_TO_CACHE
//! used to be rewritten to an unknown cmdId before dispatch because their
//! wire-supplied sizes were unbounded; the handler now caps every pixel
//! buffer it allocates (CP-04) and clips every rect to its surface (CP-05),
//! so arbitrary bodies reach them like any other command.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod core_rdpgfx_wire;

use core_rdpgfx_wire as wire;
use proptest::prelude::*;
use remo_core::protocol::rdpgfx::{GfxOutput, RdpgfxHandler};
use remo_core::protocol::zgfx::STREAM_LOST;
use remo_core::RdpError;
use wire::*;

/// A stream exercising every handled command against two small surfaces.
fn full_valid_stream() -> Vec<u8> {
    let mut s = pdu(CMDID_CAPS_CONFIRM, &le16(&[0x0004, 0x0008, 4, 0, 0x12, 0]));
    s.extend(reset_graphics(64, 32));
    s.extend(create_surface(1, 16, 8));
    s.extend(create_surface(2, 16, 8));
    s.extend(map_surface(1, 0, 0));
    s.extend(start_frame(1));
    s.extend(wts1_uncompressed(1, (0, 0, 4, 4), 0x11));
    s.extend(wts2(2, CODEC_UNCOMPRESSED, &[0x22; 16 * 8 * 4]));
    s.extend(solid_fill(1, (1, 2, 3), &[(2, 2, 6, 6)]));
    s.extend(surface_to_cache(1, 5, (0, 0, 4, 4)));
    s.extend(cache_to_surface(5, 2, &[(4, 4)]));
    s.extend(surface_to_surface(2, 1, (0, 0, 8, 8), &[(8, 0)]));
    s.extend(evict_cache_entry(5));
    s.extend(wts1(
        1,
        CODEC_AVC420,
        (0, 0, 16, 8),
        &encode_avc420(&[(0, 0, 16, 8)], &IDR),
    ));
    s.extend(wts1(
        1,
        CODEC_AVC444,
        (0, 0, 16, 8),
        &lc0_packet(&[(0, 0, 16, 8)], &IDR, &IDR),
    ));
    s.extend(wts2(
        1,
        CODEC_AVC444V2,
        &lc2_packet(&[(0, 0, 16, 8)], &P_SLICE),
    ));
    s.extend(pdu(CMDID_CACHE_IMPORT_OFFER, &[0, 0]));
    s.extend(end_frame(1));
    s.extend(delete_surface(2));
    s
}

/// Upper bounds on what one dispatch of `full_valid_stream` can produce.
fn assert_bounded(out: &GfxOutput) {
    let (bitmaps, nals, pdus, _) = out;
    assert!(bitmaps.len() <= 3, "bitmaps: {}", bitmaps.len());
    assert!(nals.len() <= 2, "nals: {}", nals.len());
    assert!(pdus.len() <= 1, "pdus: {}", pdus.len());
}

/// What `process` may return for a payload ZGFX cannot read whole: the
/// lost stream's error (DEC-REQ-004), and nothing else.
#[track_caller]
fn assert_lost(got: &Result<GfxOutput, RdpError>) {
    match got {
        Err(RdpError::Protocol(text)) => assert!(text.starts_with(STREAM_LOST), "{text}"),
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("taken"),
    }
}

/// Bounded output, or the lost stream's error.
#[track_caller]
fn assert_bounded_or_lost(got: &Result<GfxOutput, RdpError>) {
    match got {
        Ok(out) => assert_bounded(out),
        lost => assert_lost(lost),
    }
}

#[test]
fn the_valid_stream_reaches_every_handler() {
    let mut gfx = RdpgfxHandler::new();
    let out = gfx.process(&zgfx_raw(&full_valid_stream())).unwrap();
    assert_eq!(out.0.len(), 3);
    assert_eq!(out.1.len(), 2);
    assert_eq!(out.2.len(), 1, "the frame ack alone");
    assert_eq!(out.3.map(|r| (r.width, r.height)), Some((64, 32)));
}

#[test]
fn truncation_at_every_offset_returns() {
    let stream = full_valid_stream();
    for cut in 0..=stream.len() {
        let mut gfx = RdpgfxHandler::new();
        assert_bounded(&gfx.process(&zgfx_raw(&stream[..cut])).unwrap());
    }
    // A cut inside the framing itself: nothing, the descriptor alone (a
    // lost stream), or an empty segment.
    let framed = zgfx_raw(&stream);
    for cut in 0..3 {
        let mut gfx = RdpgfxHandler::new();
        assert_bounded_or_lost(&gfx.process(&framed[..cut]));
    }
    assert_lost(&RdpgfxHandler::new().process(&framed[..1]));
}

#[test]
fn every_pdu_length_off_by_one_returns() {
    let stream = full_valid_stream();
    for off in pdu_offsets(&stream) {
        for delta in [-1i64, 1] {
            let mut mutated = stream.clone();
            let len = u32::from_le_bytes(stream[off + 4..off + 8].try_into().unwrap());
            mutated[off + 4..off + 8]
                .copy_from_slice(&((i64::from(len) + delta) as u32).to_le_bytes());
            let mut gfx = RdpgfxHandler::new();
            assert_bounded(&gfx.process(&zgfx_raw(&mutated)).unwrap());
        }
    }
}

#[test]
fn every_header_field_at_its_maximum_returns() {
    let stream = full_valid_stream();
    for off in pdu_offsets(&stream) {
        for (range, max) in [
            (0..2, &[0xFF; 2][..]),
            (2..4, &[0xFF; 2]),
            (4..8, &[0xFF; 4]),
        ] {
            let mut mutated = stream.clone();
            mutated[off + range.start..off + range.end].copy_from_slice(max);
            let mut gfx = RdpgfxHandler::new();
            assert_bounded(&gfx.process(&zgfx_raw(&mutated)).unwrap());
        }
    }
}

#[test]
fn every_body_byte_flipped_returns() {
    let stream = full_valid_stream();
    for i in 0..stream.len() {
        let mut mutated = stream.clone();
        mutated[i] ^= 0xFF;
        let mut gfx = RdpgfxHandler::new();
        gfx.process(&zgfx_raw(&mutated)).unwrap();
    }
}

#[test]
fn a_multipart_frame_truncated_at_every_offset_returns() {
    let stream = full_valid_stream();
    let (a, b) = stream.split_at(stream.len() / 2);
    let framed = zgfx_multipart(&[a, b]);
    for cut in 0..framed.len() {
        // Every cut is short of the uncompressedSize the header promised;
        // the empty one is an empty payload.
        let got = RdpgfxHandler::new().process(&framed[..cut]);
        if cut == 0 {
            assert_bounded(&got.unwrap());
        } else {
            assert_lost(&got);
        }
    }
    assert_bounded(&RdpgfxHandler::new().process(&framed).unwrap());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn process_returns_on_arbitrary_raw_segments(
        payload in proptest::collection::vec(any::<u8>(), 0..512)
    ) {
        let mut gfx = RdpgfxHandler::new();
        let (bitmaps, nals, pdus, _) = gfx.process(&zgfx_raw(&payload)).unwrap();
        let max = payload.len() / GFX_HEADER_SIZE;
        prop_assert!(pdus.len() <= max && nals.len() <= max && bitmaps.len() <= max * 2);
    }

    #[test]
    fn process_returns_on_arbitrary_bytes_with_a_zgfx_descriptor(
        descriptor in prop_oneof![Just(0xE0u8), Just(0xE1u8), any::<u8>()],
        body in proptest::collection::vec(any::<u8>(), 0..256),
    ) {
        // Compressed segments (0xE0/0xE1 without the uncompressed flag) go in
        // as generated: ZGFX bounds what one segment may expand to, so the
        // handler cannot be handed more than the decoder is allowed to emit.
        let mut data = vec![descriptor];
        data.extend(body);
        let mut gfx = RdpgfxHandler::new();
        if let Err(e) = gfx.process(&data) {
            prop_assert!(matches!(&e, RdpError::Protocol(t) if t.starts_with(STREAM_LOST)), "{e:?}");
        }
    }

    #[test]
    fn valid_streams_with_random_surface_geometry_return(
        w in 1u16..64, h in 1u16..64,
        rect in (any::<u16>(), any::<u16>(), any::<u16>(), any::<u16>()),
        point in (any::<u16>(), any::<u16>()),
    ) {
        let mut gfx = RdpgfxHandler::new();
        let mut s = create_surface(1, w, h);
        s.extend(create_surface(2, w, h));
        s.extend(map_surface(1, 0, 0));
        s.extend(wts1_uncompressed(1, (0, 0, w.min(4), h.min(4)), 0x33));
        s.extend(surface_to_surface(2, 1, rect, &[point]));
        s.extend(surface_to_cache(1, 1, (0, 0, w.min(4), h.min(4))));
        s.extend(cache_to_surface(1, 1, &[point]));
        s.extend(solid_fill(1, (1, 2, 3), &[(0, 0, w.min(8), h.min(8))]));
        let (bitmaps, _, _, _) = gfx.process(&zgfx_raw(&s)).unwrap();
        prop_assert!(bitmaps.len() <= 4);
        for b in &bitmaps {
            prop_assert_eq!(b.data.len(), (b.width * b.height * 4) as usize);
        }
    }
}
