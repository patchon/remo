//! The NSCodec decoder a surface bits command reaches for codecId 1.
//!
//! `decode_nscodec` reads the stream header and the four planes, undoes the
//! run-length coding of each one and converts the YCoCg samples to BGRA
//! (MS-RDPNSC 3.1.8.2.2, as the tests below cite it). Nothing here touches a
//! surface command or a fast-path update, so it sits below both. A
//! picture it refuses is reported as a [`Fault`] rather than logged, so
//! that the caller writes it under the line bound of the message it came
//! in (CLAUDE.md, Logging conventions; BUG-006).

use crate::client::bitmap_update::MAX_BITMAP_BYTES;
use crate::core::io::*;
use crate::core::lines::{log_per_message, PerMessage};

/// The largest ColorLossLevel of MS-RDPNSC 2.2.2, and so the largest chroma
/// shift: level 7 shifts a sample left by 6 bits, which still leaves it
/// inside the byte it came in.
const MAX_COLOR_LOSS_LEVEL: u8 = 7;

/// The fixed part of an NSCODEC_BITMAP_STREAM (MS-RDPNSC 2.2.2): four plane
/// byte counts, ColorLossLevel, ChromaSubsamplingLevel and Reserved.
const STREAM_HEADER: usize = 20;

/// Why [`decode_nscodec`] refused a picture: nothing of it is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// `len` bytes cannot hold the stream header.
    Short { len: usize },
    /// `width` x `height` in BGRA would pass [`MAX_BITMAP_BYTES`].
    TooLarge { width: usize, height: usize },
    /// A ColorLossLevel past the 7 MS-RDPNSC 2.2.2 allows.
    ColorLossLevel { level: u8 },
    /// The plane byte counts add up to more than the stream holds.
    PlanesPastData,
}

impl Fault {
    /// Write this refusal's line, as one of the message's that `lines`
    /// holds to its bound.
    pub(super) fn say(self, lines: &mut PerMessage) {
        const KIND: &str = "NSCodec picture refused";
        match self {
            Fault::Short { len } => {
                log_per_message!(lines, Warn, KIND, "[nscodec] data too short: {len}");
            }
            Fault::TooLarge { width, height } => log_per_message!(
                lines,
                Warn,
                KIND,
                "[nscodec] {width}x{height} exceeds the bitmap size cap"
            ),
            Fault::ColorLossLevel { level } => log_per_message!(
                lines,
                Warn,
                KIND,
                "[nscodec] ColorLossLevel {level} is past {MAX_COLOR_LOSS_LEVEL}, frame dropped"
            ),
            Fault::PlanesPastData => {
                log_per_message!(lines, Warn, KIND, "[nscodec] plane lengths exceed data");
            }
        }
    }
}

pub(crate) fn decode_nscodec(data: &[u8], width: usize, height: usize) -> Result<Vec<u8>, Fault> {
    if data.len() < STREAM_HEADER {
        return Err(Fault::Short { len: data.len() });
    }
    let mut pos = 0;
    let luma_len = read_u32_le(data, &mut pos) as usize;
    let orange_len = read_u32_le(data, &mut pos) as usize;
    let green_len = read_u32_le(data, &mut pos) as usize;
    let alpha_len = read_u32_le(data, &mut pos) as usize;
    let mut color_loss_level = read_u8(data, &mut pos);
    let chroma_subsampling_level = read_u8(data, &mut pos);
    pos += 2; // reserved

    // The planes and the BGRA output are all sized from width x height; refuse
    // the frame before the first allocation when that would exceed the cap.
    let pixel_bytes = width
        .checked_mul(height)
        .and_then(|px| px.checked_mul(4))
        .filter(|bytes| *bytes <= MAX_BITMAP_BYTES);
    let Some(pixel_bytes) = pixel_bytes else {
        return Err(Fault::TooLarge { width, height });
    };

    // MS-RDPNSC 2.2.2 gives ColorLossLevel the range 1 to 7, and the shift it
    // names has to stay inside the chroma byte it scales. The field is one
    // unchecked byte of the stream header: a level of 17 or more shifted by
    // more bits than the i16 below has, which is a panic in a debug build and
    // a masked shift in a release one, on one PDU from the server.
    if color_loss_level > MAX_COLOR_LOSS_LEVEL {
        return Err(Fault::ColorLossLevel {
            level: color_loss_level,
        });
    }
    if color_loss_level < 1 {
        color_loss_level = 1;
    }
    let shift = color_loss_level - 1;
    let remaining = &data[pos..];
    let total_plane_len = luma_len
        .saturating_add(orange_len)
        .saturating_add(green_len)
        .saturating_add(alpha_len);
    if total_plane_len > remaining.len() {
        return Err(Fault::PlanesPastData);
    }

    let temp_width = (width + 7) & !7;
    let temp_height = (height + 1) & !1;
    let (y_orig_size, co_orig_size, cg_orig_size) = if chroma_subsampling_level > 0 {
        let c_size = (temp_width >> 1) * (temp_height >> 1);
        (temp_width * height, c_size, c_size)
    } else {
        let size = width * height;
        (size, size, size)
    };
    let a_orig_size = width * height;

    let mut off = 0;
    let y_plane = nsc_decompress_plane(&remaining[off..off + luma_len], y_orig_size);
    off += luma_len;
    let co_plane = nsc_decompress_plane(&remaining[off..off + orange_len], co_orig_size);
    off += orange_len;
    let cg_plane = nsc_decompress_plane(&remaining[off..off + green_len], cg_orig_size);
    off += green_len;
    let a_plane = if alpha_len > 0 {
        Some(nsc_decompress_plane(
            &remaining[off..off + alpha_len],
            a_orig_size,
        ))
    } else {
        None
    };

    let mut pixels = vec![0u8; pixel_bytes];
    let y_row_width = if chroma_subsampling_level > 0 {
        temp_width
    } else {
        width
    };
    let co_row_width = if chroma_subsampling_level > 0 {
        temp_width >> 1
    } else {
        width
    };

    for py in 0..height {
        let y_row_off = py * y_row_width;
        let mut co_idx = if chroma_subsampling_level > 0 {
            (py >> 1) * co_row_width
        } else {
            py * co_row_width
        };
        let mut cg_idx = co_idx;
        let out_base = py * width;

        for px in 0..width {
            let y_val = i16::from(y_plane.get(y_row_off + px).copied().unwrap_or(0));
            // The chroma sample is scaled back up inside its own byte and
            // read as the signed value MS-RDPNSC 3.1.8.2.2 treats it as; the
            // shift is at most 6, so nothing but the bits it drops is lost.
            let co_val = co_plane
                .get(co_idx)
                .map(|v| i16::from((*v << shift).cast_signed()))
                .unwrap_or(0);
            let cg_val = cg_plane
                .get(cg_idx)
                .map(|v| i16::from((*v << shift).cast_signed()))
                .unwrap_or(0);
            if chroma_subsampling_level == 0 || px % 2 == 1 {
                co_idx += 1;
                cg_idx += 1;
            }

            let off = (out_base + px) * 4;
            pixels[off] = clamp_i16_to_u8(y_val - co_val - cg_val);
            pixels[off + 1] = clamp_i16_to_u8(y_val + cg_val);
            pixels[off + 2] = clamp_i16_to_u8(y_val + co_val - cg_val);
            pixels[off + 3] = a_plane
                .as_ref()
                .and_then(|a| a.get(out_base + px))
                .copied()
                .unwrap_or(0xFF);
        }
    }

    Ok(pixels)
}

pub(super) fn nsc_decompress_plane(input: &[u8], original_size: usize) -> Vec<u8> {
    if input.is_empty() {
        return vec![0xFF; original_size];
    }
    if input.len() >= original_size {
        let mut out = vec![0u8; original_size];
        out.copy_from_slice(&input[..original_size]);
        return out;
    }
    nrle_decode(input, original_size)
}

pub(super) fn nrle_decode(input: &[u8], original_size: usize) -> Vec<u8> {
    let mut output = vec![0u8; original_size];
    let mut left = original_size;
    let mut in_pos = 0usize;
    let mut out_pos = 0usize;

    while left > 4 && in_pos < input.len() && out_pos < original_size {
        let value = input[in_pos];
        in_pos += 1;

        if left == 5 {
            output[out_pos] = value;
            out_pos += 1;
            left -= 1;
        } else if in_pos < input.len() && value == input[in_pos] {
            in_pos += 1;
            let mut run_len = 0usize;
            if in_pos < input.len() {
                if input[in_pos] < 0xFF {
                    run_len = input[in_pos] as usize + 2;
                    in_pos += 1;
                } else {
                    in_pos += 1;
                    if in_pos + 4 <= input.len() {
                        run_len = u32::from_le_bytes([
                            input[in_pos],
                            input[in_pos + 1],
                            input[in_pos + 2],
                            input[in_pos + 3],
                        ]) as usize;
                        in_pos += 4;
                    }
                }
            }
            run_len = run_len.min(left).min(original_size - out_pos);
            if run_len > 0 {
                output[out_pos] = value;
                let mut wrote = 1usize;
                while wrote < run_len {
                    let step = wrote.min(run_len - wrote);
                    output.copy_within(out_pos..out_pos + step, out_pos + wrote);
                    wrote += step;
                }
                out_pos += run_len;
                left -= run_len;
            }
        } else {
            output[out_pos] = value;
            out_pos += 1;
            left -= 1;
        }
    }

    if left >= 4 && in_pos + 4 <= input.len() && out_pos + 4 <= output.len() {
        output[out_pos..out_pos + 4].copy_from_slice(&input[in_pos..in_pos + 4]);
    }

    output
}

pub(super) fn clamp_i16_to_u8(v: i16) -> u8 {
    // The clamp is the whole point, so the conversion after it cannot fail;
    // `unwrap_or` keeps that visible instead of a cast that would silently
    // wrap if the clamp ever changed.
    u8::try_from(v.clamp(0, 255)).unwrap_or(u8::MAX)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;

    /// An NSCodec stream (MS-RDPNSC 2.2.2): plane byte counts, ColorLossLevel,
    /// ChromaSubsamplingLevel, reserved, then the planes.
    fn nsc_stream(planes: [&[u8]; 4], color_loss: u8, subsampling: u8) -> Vec<u8> {
        let mut out = Vec::new();
        for p in planes {
            out.extend_from_slice(&(p.len() as u32).to_le_bytes());
        }
        out.extend_from_slice(&[color_loss, subsampling, 0, 0]);
        for p in planes {
            out.extend_from_slice(p);
        }
        out
    }

    #[test]
    fn nscodec_converts_raw_ycocg_planes_to_bgra() {
        // Y=100, Co=10, Cg=4: B = Y-Co-Cg, G = Y+Cg, R = Y+Co-Cg (MS-RDPNSC 3.1.8.2.2).
        let stream = nsc_stream([&[100], &[10], &[4], &[]], 1, 0);
        assert_eq!(decode_nscodec(&stream, 1, 1).unwrap(), [86, 104, 106, 0xFF]);
        // ColorLossLevel 3 shifts the chroma planes left by 2; 0 is treated as 1.
        let stream = nsc_stream([&[100], &[10], &[4], &[0x80]], 3, 0);
        assert_eq!(decode_nscodec(&stream, 1, 1).unwrap(), [44, 116, 124, 0x80]);
        let stream = nsc_stream([&[100], &[10], &[4], &[]], 0, 0);
        assert_eq!(decode_nscodec(&stream, 1, 1).unwrap(), [86, 104, 106, 0xFF]);
        // Chroma values are signed after the shift.
        let stream = nsc_stream([&[100], &[0xF6], &[0], &[]], 1, 0);
        assert_eq!(decode_nscodec(&stream, 1, 1).unwrap(), [110, 100, 90, 0xFF]);
        // Saturation.
        let stream = nsc_stream([&[250], &[0x7F], &[0x80], &[]], 1, 0);
        assert_eq!(
            decode_nscodec(&stream, 1, 1).unwrap(),
            [251, 122, 255, 0xFF]
        );
    }

    /// The chroma shift comes from ColorLossLevel, one unchecked byte of the
    /// stream header. A level past 8 shifts a chroma sample by more bits than
    /// the i16 the shift was done in has, which panics in a debug build and
    /// masks the shift in a release one, on one PDU from the server.
    #[test]
    fn nscodec_refuses_a_colour_loss_level_past_the_chroma_byte() {
        for level in [8u8, 17, 128, 255] {
            let stream = nsc_stream([&[100], &[10], &[4], &[]], level, 0);
            assert_eq!(
                decode_nscodec(&stream, 1, 1),
                Err(Fault::ColorLossLevel { level }),
                "ColorLossLevel {level} must be refused"
            );
        }
        // the largest level the field is defined for still decodes
        let stream = nsc_stream([&[100], &[10], &[4], &[]], 7, 0);
        assert!(decode_nscodec(&stream, 1, 1).is_ok());
    }

    #[test]
    fn nscodec_subsampled_planes_share_one_chroma_sample_per_2x2_block() {
        // 2x2 image, subsampling on: the luma plane is padded to a width of
        // 8 and chroma to 4x1.
        let mut luma = [0u8; 16];
        luma[0] = 10;
        luma[1] = 20;
        luma[8] = 30;
        luma[9] = 40;
        let co = [2u8, 0, 0, 0];
        let cg = [1u8, 0, 0, 0];
        let stream = nsc_stream([&luma, &co, &cg, &[]], 1, 1);
        let px = decode_nscodec(&stream, 2, 2).unwrap();
        assert_eq!(&px[..4], &[7, 11, 11, 0xFF]);
        assert_eq!(&px[4..8], &[17, 21, 21, 0xFF]);
        assert_eq!(&px[8..12], &[27, 31, 31, 0xFF]);
        assert_eq!(&px[12..16], &[37, 41, 41, 0xFF]);
    }

    #[test]
    fn nscodec_empty_planes_read_as_0xff_and_short_planes_as_zero() {
        // luma missing entirely -> 0xFF luma; chroma given raw for 1 of 2 pixels.
        let stream = nsc_stream([&[], &[0, 0], &[0, 0], &[]], 1, 0);
        let px = decode_nscodec(&stream, 2, 1).unwrap();
        assert_eq!(px, [255, 255, 255, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn nscodec_rejects_short_streams_and_overlong_plane_lengths() {
        assert_eq!(
            decode_nscodec(&[0; 19], 1, 1),
            Err(Fault::Short { len: 19 })
        );
        let mut stream = nsc_stream([&[100], &[0], &[0], &[]], 1, 0);
        stream[0] = 2; // luma claims 2 bytes, stream has 1 plane byte
        assert_eq!(decode_nscodec(&stream, 1, 1), Err(Fault::PlanesPastData));
        let mut stream = nsc_stream([&[100], &[0], &[0], &[]], 1, 0);
        stream[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        stream[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            decode_nscodec(&stream, 1, 1),
            Err(Fault::PlanesPastData),
            "saturating sum"
        );
    }

    /// Each refusal's line is the decoder's as it was, under this module's
    /// target, and all are one kind of a message's lines (BUG-006).
    #[test]
    fn a_refusal_says_its_line_within_the_messages_bound() {
        use crate::core::lines::LINES_A_KIND;
        crate::test_log::install();
        let mut lines = PerMessage::default();
        let faults = [
            Fault::Short { len: 4 },
            Fault::TooLarge {
                width: 4096,
                height: 2049,
            },
            Fault::ColorLossLevel { level: 8 },
            Fault::PlanesPastData,
        ];
        for fault in faults.iter().cycle().take(LINES_A_KIND as usize + 3) {
            fault.say(&mut lines);
        }
        lines.finish("bitmap");
        let written: Vec<String> = crate::test_log::records()
            .into_iter()
            .map(|(level, text)| {
                assert_eq!(level, log::Level::Warn, "{text}");
                text
            })
            .collect();
        assert_eq!(
            written[..4],
            [
                "[nscodec] data too short: 4",
                "[nscodec] 4096x2049 exceeds the bitmap size cap",
                "[nscodec] ColorLossLevel 8 is past 7, frame dropped",
                "[nscodec] plane lengths exceed data",
            ]
        );
        assert_eq!(written.len(), LINES_A_KIND as usize + 1);
        assert_eq!(
            written.last().map(String::as_str),
            Some("[bitmap] 3 more NSCodec picture refused lines in this message, not written")
        );
        assert!(crate::test_log::targets()
            .iter()
            .all(|t| t == "remo_core::client::nscodec"));
    }

    #[test]
    fn nscodec_refuses_dimensions_past_the_bitmap_cap() {
        // The dimensions come from the wire (TS_BITMAP_DATA_EX width and
        // height, u16 each) and size the pixel buffer; the same 32 MiB
        // cap flip_vertical applies must stop the allocation up front.
        let stream = nsc_stream([&[100], &[0], &[0], &[]], 1, 0);
        for (width, height) in [(65535, 65535), (4096, 2049)] {
            assert_eq!(
                decode_nscodec(&stream, width, height),
                Err(Fault::TooLarge { width, height })
            );
        }
        // Just under the cap is still decoded (the planes are short, so
        // the pixels are the 0xFF/zero fill, but the size is right).
        assert_eq!(
            decode_nscodec(&stream, 64, 64).map(|p| p.len()),
            Ok(64 * 64 * 4)
        );
    }

    #[test]
    fn nsc_planes_are_raw_when_long_enough_else_rle() {
        assert_eq!(nsc_decompress_plane(&[], 3), [0xFF, 0xFF, 0xFF]);
        assert_eq!(nsc_decompress_plane(&[1, 2, 3, 4], 3), [1, 2, 3]);
        assert_eq!(
            nsc_decompress_plane(&[7, 7, 2, 9, 9, 9, 9], 8),
            [7, 7, 7, 7, 9, 9, 9, 9]
        );
    }

    #[test]
    fn nrle_decodes_literals_short_runs_long_runs_and_the_raw_tail() {
        // MS-RDPNSC 3.1.8.2.1: the last four bytes of a plane are raw; the
        // rest is literal bytes and `value value count` runs.
        assert_eq!(
            nrle_decode(&[1, 2, 3, 4, 5, 6, 7, 8], 8),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert_eq!(
            nrle_decode(&[7, 7, 2, 9, 9, 9, 9], 8),
            [7, 7, 7, 7, 9, 9, 9, 9]
        );
        let mut long = vec![5, 5, 0xFF];
        long.extend_from_slice(&6u32.to_le_bytes());
        long.extend_from_slice(&[1, 2, 3, 4]);
        assert_eq!(nrle_decode(&long, 10), [5, 5, 5, 5, 5, 5, 1, 2, 3, 4]);
        // A run is clamped to the remaining output, raw tail included, and
        // the tail bytes that follow are then never read.
        assert_eq!(
            nrle_decode(&[7, 7, 200, 1, 2, 3, 4], 8),
            [7, 7, 7, 7, 7, 7, 7, 7]
        );
        // With exactly five bytes left the byte is a literal even if repeated.
        assert_eq!(nrle_decode(&[7, 7, 1, 2, 3, 4], 5), [7, 7, 1, 2, 3]);
        // A run cut before its count writes nothing and the byte after a
        // cut long count is read as a literal; truncated inputs leave
        // zeros and skip the tail.
        assert_eq!(nrle_decode(&[7, 7], 8), [0; 8]);
        assert_eq!(nrle_decode(&[7, 7, 0xFF, 1], 8), [1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            nrle_decode(&[1, 2, 3, 4, 5, 6], 8),
            [1, 2, 3, 4, 0, 0, 0, 0]
        );
        assert_eq!(nrle_decode(&[], 4), [0, 0, 0, 0]);
        assert_eq!(nrle_decode(&[1, 2, 3, 4], 4), [1, 2, 3, 4]);
        assert!(nrle_decode(&[1], 0).is_empty());
    }

    proptest! {
        #[test]
        fn nscodec_never_panics_on_arbitrary_streams(
            width in 0usize..12,
            height in 0usize..12,
            data in proptest::collection::vec(any::<u8>(), 0..160),
        ) {
            if let Ok(px) = decode_nscodec(&data, width, height) {
                prop_assert_eq!(px.len(), width * height * 4);
            }
        }

        #[test]
        fn nscodec_round_trips_raw_planes(
            width in 1usize..6,
            height in 1usize..6,
            seed in any::<u8>(),
        ) {
            let n = width * height;
            let luma: Vec<u8> = (0..n).map(|i| (i as u8).wrapping_add(seed)).collect();
            let stream = nsc_stream([&luma, &vec![0; n], &vec![0; n], &vec![0x7F; n]], 1, 0);
            let px = decode_nscodec(&stream, width, height).unwrap();
            for (i, y) in luma.iter().enumerate() {
                prop_assert_eq!(&px[i * 4..i * 4 + 4], &[*y, *y, *y, 0x7F]);
            }
        }

        #[test]
        fn nrle_output_is_always_original_size(
            input in proptest::collection::vec(any::<u8>(), 0..64),
            original_size in 0usize..512,
        ) {
            prop_assert_eq!(nrle_decode(&input, original_size).len(), original_size);
            prop_assert_eq!(nsc_decompress_plane(&input, original_size).len(), original_size);
        }
    }
}
