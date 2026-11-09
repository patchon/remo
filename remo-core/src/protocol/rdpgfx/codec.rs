//! AVC420 and AVC444 bitmap-stream parsing and the keyframe scan.
//!
//! The packet layouts are MS-RDPEGFX 2.2.4.4 (RDPGFX_AVC420_BITMAP_STREAM)
//! and 2.2.4.5 (RDPGFX_AVC444_BITMAP_STREAM). Nothing here touches a surface
//! or the handler's state. The keyframe scan
//! takes its NAL units from [`annexb`], the one walker of the H.264 bytes.

use crate::avc::annexb;

#[derive(Clone, Debug)]
pub(super) struct AvcRect {
    pub(super) left: u16,
    pub(super) top: u16,
    pub(super) right: u16,
    pub(super) bottom: u16,
}

pub(super) fn avc_regions_bounds(regions: &[AvcRect]) -> Option<(u16, u16, u16, u16)> {
    let mut left = u16::MAX;
    let mut top = u16::MAX;
    let mut right = u16::MIN;
    let mut bottom = u16::MIN;
    let mut seen = false;

    for rc in regions {
        if rc.right <= rc.left || rc.bottom <= rc.top {
            continue;
        }
        seen = true;
        left = left.min(rc.left);
        top = top.min(rc.top);
        right = right.max(rc.right);
        bottom = bottom.max(rc.bottom);
    }

    if seen {
        Some((left, top, right, bottom))
    } else {
        None
    }
}

pub(super) struct Avc420Stream {
    pub(super) regions: Vec<AvcRect>,
    pub(super) h264_data: Vec<u8>,
}

/// An RFX_AVC420_BITMAP_STREAM (MS-RDPEGFX 2.2.4.4), or why it is not one.
/// The reason is the caller's to write, at most so many times a message
/// (`core::lines`, BUG-006).
pub(super) fn parse_avc420(data: &[u8]) -> Result<Avc420Stream, String> {
    if data.len() < 4 {
        return Err(format!("AVC420 stream of {} bytes, too short", data.len()));
    }
    let num_regions = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if num_regions > 65536 {
        return Err(format!("AVC420 numRegionRects={num_regions} too large"));
    }
    // 4 header + 8 bytes rect + 2 bytes quant per region
    let meta_size = 4 + num_regions * 10;
    if meta_size > data.len() {
        return Err(format!(
            "AVC420 metadata of {meta_size} bytes past its stream of {}",
            data.len()
        ));
    }
    log::trace!(
        "[rdpgfx] parse_avc420: num_regions={} meta_size={} h264_data_len={}",
        num_regions,
        meta_size,
        data.len() - meta_size
    );

    let mut regions = Vec::with_capacity(num_regions);
    let mut off = 4usize;
    // Region rects come first (8 bytes each), then quant/quality (2 bytes each)
    for _ in 0..num_regions {
        let left = u16::from_le_bytes([data[off], data[off + 1]]);
        let top = u16::from_le_bytes([data[off + 2], data[off + 3]]);
        let right = u16::from_le_bytes([data[off + 4], data[off + 5]]);
        let bottom = u16::from_le_bytes([data[off + 6], data[off + 7]]);
        regions.push(AvcRect {
            left,
            top,
            right,
            bottom,
        });
        off += 8;
    }
    // skip quant/quality bytes (2 per region)
    Ok(Avc420Stream {
        regions,
        h264_data: data[meta_size..].to_vec(),
    })
}

/// Result of parsing an AVC444/AVC444v2 packet.
pub(super) struct ParsedAvc444 {
    /// Main YUV420 H.264 stream (lc=0 or lc=1).  `None` when lc=2.
    pub(super) stream1: Option<Avc420Stream>,
    /// Bytes of the auxiliary chroma view (lc=0's second stream, lc=2's
    /// only one), 0 for lc=1. Measured, not parsed: it completes the main
    /// view to 4:4:4 only for a decoder that combines the two (MS-RDPEGFX
    /// 3.3.8.3.2), which the browser's is not, so nothing reads it.
    pub(super) aux_len: usize,
    pub(super) lc: u8,
}

/// An RFX_AVC444_BITMAP_STREAM (MS-RDPEGFX 2.2.4.5), or why it is not one;
/// the reason is the caller's to write, as `parse_avc420`'s is.
pub(super) fn parse_avc444(data: &[u8]) -> Result<ParsedAvc444, String> {
    if data.len() < 4 {
        return Err(format!("AVC444 stream of {} bytes, too short", data.len()));
    }
    let cb_field = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let lc = ((cb_field >> 30) & 0x03) as u8;
    let cb_stream1 = (cb_field & 0x3FFF_FFFF) as usize;
    let rest = &data[4..];
    log::trace!(
        "[rdpgfx] parse_avc444: data={} lc={} cb_stream1={} rest={}",
        data.len(),
        lc,
        cb_stream1,
        rest.len()
    );
    // cbAvc420EncodedBitstream1 (2.2.4.5) sizes the first stream for every
    // LC, so one past the packet is refused for all three, as FreeRDP's
    // decoder refuses it (CH-42); for LC=1 and LC=2, where it is the only
    // stream, 0 is refused too, and bytes after it are ignored.
    if cb_stream1 > rest.len() || (lc != 0 && cb_stream1 == 0) {
        return Err(format!(
            "AVC444 LC={lc} cbAvc420EncodedBitstream1={cb_stream1} with {} bytes after it",
            rest.len()
        ));
    }
    match lc {
        0 => {
            // lc=0: Both streams present; stream1 = H264 YUV420 base layer, stream2 = aux chroma.
            let s1 = parse_avc420(&rest[..cb_stream1])?;
            let aux_data = &rest[cb_stream1..];
            log::trace!(
                "[rdpgfx] parse_avc444: lc=0 stream1={} stream2={} regions={} h264_len={} bounds={:?}",
                cb_stream1,
                aux_data.len(),
                s1.regions.len(),
                s1.h264_data.len(),
                avc_regions_bounds(&s1.regions)
            );
            Ok(ParsedAvc444 {
                stream1: Some(s1),
                aux_len: aux_data.len(),
                lc,
            })
        }
        1 => {
            // lc=1: Main stream only.
            let stream_data = &rest[..cb_stream1];
            let s = parse_avc420(stream_data)?;
            log::trace!(
                "[rdpgfx] parse_avc444: lc=1 stream={} regions={} h264_len={} bounds={:?}",
                stream_data.len(),
                s.regions.len(),
                s.h264_data.len(),
                avc_regions_bounds(&s.regions)
            );
            Ok(ParsedAvc444 {
                stream1: Some(s),
                aux_len: 0,
                lc,
            })
        }
        2 => {
            // lc=2: Auxiliary chroma-upgrade frame only (P-frame in aux stream).
            // It completes the last main view to 4:4:4 (MS-RDPEGFX 3.3.8.3.2,
            // 3.3.8.3.3) and is no picture on its own.
            let aux_data = &rest[..cb_stream1];
            log::trace!(
                "[rdpgfx] parse_avc444: lc=2 aux_len={} cb_stream1={}",
                aux_data.len(),
                cb_stream1
            );
            Ok(ParsedAvc444 {
                stream1: None,
                aux_len: aux_data.len(),
                lc,
            })
        }
        _ => Err(format!(
            "AVC444 LC={lc}, which MS-RDPEGFX 2.2.4.5 does not define"
        )),
    }
}

/// Returns true when the H.264 Annex-B bitstream contains an IDR (keyframe) slice.
pub(super) fn is_h264_keyframe(data: &[u8]) -> bool {
    annexb::nal_units(data).any(|nal| annexb::nal_unit_type(nal) == Some(annexb::IDR_SLICE))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::protocol::rdpgfx::tests::{le16, IDR};

    // ── characterization: AVC420 / AVC444 packet parsers ─────────────────────

    // `encode_avc420` and `encode_avc444` also build the packets the handler
    // tests in `mod.rs` feed it; `mod tests` is `pub(super)`, so
    // their `pub(crate)` reaches no further than `rdpgfx`.

    /// Test-side encoder for RDPGFX_AVC420_BITMAP_STREAM (MS-RDPEGFX 2.2.4.4):
    /// numRegionRects, regionRects, quantQualityVals, then the H.264 data.
    pub(crate) fn encode_avc420(regions: &[(u16, u16, u16, u16)], h264: &[u8]) -> Vec<u8> {
        let mut v = (regions.len() as u32).to_le_bytes().to_vec();
        for r in regions {
            v.extend(le16(&[r.0, r.1, r.2, r.3]));
        }
        v.extend(std::iter::repeat_n([0x16u8, 0x64], regions.len()).flatten());
        v.extend_from_slice(h264);
        v
    }

    /// Test-side encoder for RDPGFX_AVC444_BITMAP_STREAM (MS-RDPEGFX 2.2.4.5):
    /// LC in the top two bits of the first u32, cbAvc420EncodedBitstream1 in
    /// the rest, then stream 1 and (lc=0) stream 2.
    pub(crate) fn encode_avc444(
        lc: u8,
        cb_stream1: u32,
        stream1: &[u8],
        stream2: &[u8],
    ) -> Vec<u8> {
        let field = (u32::from(lc) << 30) | (cb_stream1 & 0x3FFF_FFFF);
        let mut v = field.to_le_bytes().to_vec();
        v.extend_from_slice(stream1);
        v.extend_from_slice(stream2);
        v
    }

    fn rects(regions: &[AvcRect]) -> Vec<(u16, u16, u16, u16)> {
        regions
            .iter()
            .map(|r| (r.left, r.top, r.right, r.bottom))
            .collect()
    }

    #[test]
    fn parse_avc420_splits_regions_from_the_bitstream_and_skips_quant_values() {
        let data = encode_avc420(&[(1, 2, 3, 4), (10, 20, 30, 40)], &IDR);
        let s = parse_avc420(&data).expect("valid packet");
        assert_eq!(rects(&s.regions), [(1, 2, 3, 4), (10, 20, 30, 40)]);
        assert_eq!(s.h264_data, IDR);
    }

    #[test]
    fn parse_avc420_accepts_zero_regions_and_an_empty_bitstream() {
        let s = parse_avc420(&encode_avc420(&[], &[])).unwrap();
        assert!(s.regions.is_empty() && s.h264_data.is_empty());
        let s = parse_avc420(&encode_avc420(&[(0, 0, 1, 1)], &[])).unwrap();
        assert_eq!(s.regions.len(), 1);
        assert!(s.h264_data.is_empty());
    }

    #[test]
    fn parse_avc420_rejects_short_headers_oversized_counts_and_truncated_metadata() {
        assert!(parse_avc420(&[]).is_err());
        assert!(parse_avc420(&[1, 0, 0]).is_err());
        assert!(
            parse_avc420(&65536u32.to_le_bytes()).is_err(),
            "65536 needs 655360 bytes"
        );
        assert!(parse_avc420(&65537u32.to_le_bytes()).is_err());
        assert!(parse_avc420(&u32::MAX.to_le_bytes()).is_err());
        let mut one_region = encode_avc420(&[(0, 0, 8, 8)], &[]);
        one_region.pop();
        assert!(parse_avc420(&one_region).is_err(), "one quant byte short");
    }

    /// The bounds skip a rectangle empty either way (cargo-mutants,
    /// 2026-10-30: `||` read as `&&` lived, which counted a zero-width or
    /// zero-height rectangle), and are none when every rectangle is empty.
    #[test]
    fn avc_regions_bounds_skip_rectangles_empty_either_way() {
        let rect = |left, top, right, bottom| AvcRect {
            left,
            top,
            right,
            bottom,
        };
        assert_eq!(
            avc_regions_bounds(&[rect(0, 0, 0, 50), rect(0, 0, 50, 0)]),
            None
        );
        assert_eq!(
            avc_regions_bounds(&[rect(0, 0, 0, 50), rect(10, 10, 20, 20), rect(0, 0, 50, 0)]),
            Some((10, 10, 20, 20))
        );
    }

    /// numRegionRects of exactly 65,536 is within the bound and refused for
    /// its metadata's size instead; 65,537 and 70,000 for the count itself
    /// (cargo-mutants, 2026-10-30: `> 65536` read as `>= 65536` and as
    /// `== 65536` lived).
    #[test]
    fn parse_avc420_bounds_the_region_count_above_65536() {
        let Err(err) = parse_avc420(&65536u32.to_le_bytes()) else {
            panic!("65536 regions in 4 bytes");
        };
        assert!(err.contains("metadata of 655364 bytes"), "{err}");
        for count in [65537u32, 70_000] {
            let Err(err) = parse_avc420(&count.to_le_bytes()) else {
                panic!("{count} regions");
            };
            assert_eq!(err, format!("AVC420 numRegionRects={count} too large"));
        }
    }

    /// A four-byte AVC444 stream is a header with nothing after it, which
    /// the AVC420 reader inside refuses, not the AVC444 one (cargo-mutants,
    /// 2026-10-30: `< 4` read as `<= 4` lived).
    #[test]
    fn parse_avc444_of_its_header_alone_is_refused_by_the_stream_inside() {
        let Err(err) = parse_avc444(&[0, 0, 0, 0]) else {
            panic!("a header alone");
        };
        assert_eq!(err, "AVC420 stream of 0 bytes, too short");
    }

    #[test]
    fn parse_avc420_keeps_inverted_and_empty_rects_for_the_caller() {
        let s = parse_avc420(&encode_avc420(&[(5, 5, 1, 1), (2, 2, 2, 2)], &[7])).unwrap();
        assert_eq!(rects(&s.regions), [(5, 5, 1, 1), (2, 2, 2, 2)]);
    }

    #[test]
    fn parse_avc444_lc0_carries_both_streams() {
        let s1 = encode_avc420(&[(0, 0, 4, 4)], &IDR);
        let s2 = encode_avc420(&[(0, 0, 4, 4)], &[0, 0, 0, 1, 0x41]);
        let p = parse_avc444(&encode_avc444(0, s1.len() as u32, &s1, &s2)).unwrap();
        assert_eq!(p.lc, 0);
        assert_eq!(p.stream1.as_ref().unwrap().h264_data, IDR);
        assert_eq!(p.aux_len, s2.len());
    }

    #[test]
    fn parse_avc444_lc0_without_aux_bytes_has_an_empty_aux_view() {
        let s1 = encode_avc420(&[(0, 0, 4, 4)], &IDR);
        let p = parse_avc444(&encode_avc444(0, s1.len() as u32, &s1, &[])).unwrap();
        assert!(p.stream1.is_some());
        assert_eq!(p.aux_len, 0);
    }

    /// The auxiliary view is measured, not read, so what it holds cannot
    /// cost the main view its picture.
    #[test]
    fn parse_avc444_lc0_keeps_stream1_whatever_the_aux_view_holds() {
        let s1 = encode_avc420(&[(0, 0, 4, 4)], &IDR);
        let p = parse_avc444(&encode_avc444(0, s1.len() as u32, &s1, &[1, 2])).unwrap();
        assert!(p.stream1.is_some());
        assert_eq!(p.aux_len, 2);
    }

    #[test]
    fn parse_avc444_lc0_rejects_a_stream1_length_past_the_packet_or_a_bad_stream1() {
        let s1 = encode_avc420(&[(0, 0, 4, 4)], &IDR);
        assert!(parse_avc444(&encode_avc444(0, s1.len() as u32 + 1, &s1, &[])).is_err());
        assert!(
            parse_avc444(&encode_avc444(0, 2, &s1, &[])).is_err(),
            "2-byte stream1"
        );
    }

    /// These two tests pinned the leniency CH-42 names (a length of 0 or
    /// past the packet taken as "the rest" for LC=1 and LC=2); they now
    /// assert the refusal LC=0 already made, as FreeRDP's decoder makes for
    /// every LC. Bytes after the stream are still ignored.
    #[test]
    fn parse_avc444_lc1_takes_its_prefix_and_refuses_a_zero_or_too_big_length() {
        let s1 = encode_avc420(&[(0, 0, 4, 4)], &IDR);
        let mut padded = s1.clone();
        padded.extend_from_slice(&[0xEE; 3]);

        let p = parse_avc444(&encode_avc444(1, s1.len() as u32, &padded, &[])).unwrap();
        assert_eq!(p.lc, 1);
        assert_eq!(p.aux_len, 0);
        assert_eq!(p.stream1.unwrap().h264_data, IDR, "exact prefix");

        assert!(parse_avc444(&encode_avc444(1, 0, &padded, &[])).is_err());
        assert!(parse_avc444(&encode_avc444(1, 9999, &padded, &[])).is_err());
    }

    #[test]
    fn parse_avc444_lc2_yields_only_the_aux_view() {
        let s2 = encode_avc420(&[(0, 0, 4, 4)], &[0, 0, 0, 1, 0x41]);
        let p = parse_avc444(&encode_avc444(2, s2.len() as u32, &s2, &[])).unwrap();
        assert_eq!(p.lc, 2);
        assert!(p.stream1.is_none());
        assert_eq!(p.aux_len, s2.len());
        let p = parse_avc444(&encode_avc444(2, s2.len() as u32, &s2, &[0xEE])).unwrap();
        assert_eq!(p.aux_len, s2.len(), "bytes after the stream are not its");
        assert!(parse_avc444(&encode_avc444(2, 0, &s2, &[])).is_err());
        assert!(parse_avc444(&encode_avc444(2, s2.len() as u32 + 1, &s2, &[])).is_err());
    }

    /// LC=3 is reserved (MS-RDPEGFX 2.2.4.5). Its packet sizes a stream
    /// that fits, so it passes the length check and is refused by the
    /// match's own arm, whose reason says so: with a stream of 0 bytes it
    /// was refused by the length check instead, and the arm went untested
    /// (audit 2026-10-22, TST-009).
    #[test]
    fn parse_avc444_rejects_lc3_short_packets_and_an_unparseable_main_stream() {
        assert_eq!(
            parse_avc444(&encode_avc444(3, 8, &[0; 8], &[]))
                .err()
                .as_deref(),
            Some("AVC444 LC=3, which MS-RDPEGFX 2.2.4.5 does not define"),
            "refused by the arm for an unknown LC"
        );
        assert!(parse_avc444(&[0, 0, 0]).is_err());
        assert!(parse_avc444(&encode_avc444(1, 2, &[1, 2], &[])).is_err());
        // LC=2's one stream is the auxiliary view, measured and never read,
        // so its contents are not checked and nothing of it is handed on.
        let p = parse_avc444(&encode_avc444(2, 2, &[1, 2], &[])).unwrap();
        assert!(p.stream1.is_none());
        assert_eq!(p.aux_len, 2);
    }

    #[test]
    fn avc444_and_avc420_packets_truncated_at_every_offset_never_panic() {
        let s1 = encode_avc420(&[(0, 0, 4, 4), (4, 4, 8, 8)], &IDR);
        let s2 = encode_avc420(&[(0, 0, 4, 4)], &[0, 0, 0, 1, 0x41]);
        let packet = encode_avc444(0, s1.len() as u32, &s1, &s2);
        for cut in 0..=packet.len() {
            let _ = parse_avc444(&packet[..cut]);
            let _ = parse_avc420(&packet[..cut]);
        }
    }

    proptest::proptest! {
        #[test]
        fn avc420_round_trips_through_the_parser(
            regions in proptest::collection::vec(
                (proptest::prelude::any::<u16>(), proptest::prelude::any::<u16>(),
                 proptest::prelude::any::<u16>(), proptest::prelude::any::<u16>()),
                0..8,
            ),
            h264 in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..64),
        ) {
            let s = parse_avc420(&encode_avc420(&regions, &h264)).unwrap();
            proptest::prop_assert_eq!(rects(&s.regions), regions);
            proptest::prop_assert_eq!(s.h264_data, h264);
        }

        #[test]
        fn avc444_round_trips_through_the_parser(
            lc in 0u8..3,
            r1 in proptest::collection::vec(
                (proptest::prelude::any::<u16>(), proptest::prelude::any::<u16>(),
                 proptest::prelude::any::<u16>(), proptest::prelude::any::<u16>()),
                0..4,
            ),
            h1 in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..32),
            h2 in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..32),
        ) {
            let s1 = encode_avc420(&r1, &h1);
            let s2 = encode_avc420(&[(0, 0, 1, 1)], &h2);
            let packet = match lc {
                0 => encode_avc444(0, s1.len() as u32, &s1, &s2),
                1 => encode_avc444(1, s1.len() as u32, &s1, &[]),
                _ => encode_avc444(2, s2.len() as u32, &s2, &[]),
            };
            let p = parse_avc444(&packet).unwrap();
            proptest::prop_assert_eq!(p.lc, lc);
            if lc != 2 {
                let got = p.stream1.unwrap();
                proptest::prop_assert_eq!(rects(&got.regions), r1);
                proptest::prop_assert_eq!(got.h264_data, h1);
            } else {
                proptest::prop_assert!(p.stream1.is_none());
            }
            proptest::prop_assert_eq!(p.aux_len, if lc == 1 { 0 } else { s2.len() });
        }

        #[test]
        fn avc_parsers_return_on_arbitrary_bytes(
            data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..300)
        ) {
            if let Ok(s) = parse_avc420(&data) {
                proptest::prop_assert!(s.regions.len() * 10 + 4 + s.h264_data.len() == data.len());
            }
            if let Ok(p) = parse_avc444(&data) {
                proptest::prop_assert!(p.lc < 3);
                proptest::prop_assert!(p.stream1.is_some() || p.aux_len > 0);
                proptest::prop_assert!(p.aux_len < data.len());
            }
        }

        #[test]
        fn is_h264_keyframe_returns_on_arbitrary_bytes(
            data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..300)
        ) {
            let _ = is_h264_keyframe(&data);
        }
    }

    // ── keyframe detection ───────────────────────────────────────────────────

    #[test]
    fn is_h264_keyframe_finds_an_idr_after_a_three_or_four_byte_start_code() {
        assert!(is_h264_keyframe(&IDR));
        assert!(is_h264_keyframe(&[0, 0, 1, 0x65, 0x88]));
        assert!(
            is_h264_keyframe(&[0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x65]),
            "SPS then IDR"
        );
        assert!(
            is_h264_keyframe(&[0xAA, 0, 0, 1, 0x25]),
            "nal_ref_idc bits are masked"
        );
    }

    #[test]
    fn is_h264_keyframe_is_false_for_non_idr_slices_and_bare_bytes() {
        assert!(!is_h264_keyframe(&[]));
        assert!(!is_h264_keyframe(&[0x65]));
        assert!(!is_h264_keyframe(&[0, 0, 0, 1, 0x41, 0x9A]), "P slice");
        assert!(
            !is_h264_keyframe(&[0, 0, 0, 1, 0x67, 0, 0, 0, 1, 0x68]),
            "SPS + PPS"
        );
        assert!(
            !is_h264_keyframe(&[0, 0, 0, 1]),
            "start code with no NAL byte"
        );
        assert!(!is_h264_keyframe(&[0, 0, 1]));
        assert!(!is_h264_keyframe(&[0, 0, 0, 0, 5]), "not a start code");
    }

    // ── region helpers ───────────────────────────────────────────────────────

    fn avc_rects(r: &[(u16, u16, u16, u16)]) -> Vec<AvcRect> {
        r.iter()
            .map(|&(left, top, right, bottom)| AvcRect {
                left,
                top,
                right,
                bottom,
            })
            .collect()
    }

    #[test]
    fn region_bounds_skip_empty_and_inverted_rects() {
        let r = avc_rects(&[(0, 0, 2, 2), (5, 5, 5, 9), (9, 9, 1, 1), (10, 20, 12, 21)]);
        assert_eq!(avc_regions_bounds(&r), Some((0, 0, 12, 21)));
        assert_eq!(avc_regions_bounds(&[]), None);
        assert_eq!(avc_regions_bounds(&avc_rects(&[(3, 3, 3, 3)])), None);
    }
}
