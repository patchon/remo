//! The surface commands a fast-path SURFCMDS update carries.
//!
//! `parse_surface_commands` walks the SET_SURFACE_BITS, STREAM_SURFACE_BITS
//! and FRAME_MARKER commands of one update, and `parse_surface_bits_cmd`
//! turns one bits command into a `Bitmap`: raw pixels for codecId 0, the
//! NSCodec decoder for codecId 1, nothing for anything else. The flip and
//! the size cap come from `bitmap_update`, which the slow path shares. Each
//! command's line goes through the PDU's `UpdateBudget`, which holds the
//! lines of one fast-path PDU to their bound (BUG-006).

use crate::bitmap::{Bitmap, BitmapCodecs};
use crate::client::bitmap_update::{flip_vertical, UpdateBudget};
use crate::client::nscodec::decode_nscodec;
use crate::core::io::*;
use crate::core::lines::log_per_message;

pub(crate) const CMDTYPE_SET_SURFACE_BITS: u16 = 0x0001;
pub(crate) const CMDTYPE_FRAME_MARKER: u16 = 0x0004;
pub(crate) const CMDTYPE_STREAM_SURFACE_BITS: u16 = 0x0006;
pub(crate) const SURFCMD_FRAMEACTION_END: u16 = 0x0001;

/// The surfaceCommands of one TS_FP_SURFCMDS update (MS-RDPBCGR
/// 2.2.9.1.2.1.10): the bitmaps they paint and the frame ids their END
/// markers name, up to the first command that cannot be walked over.
pub(super) fn parse_surface_commands(
    data: &[u8],
    budget: &mut UpdateBudget,
) -> (Vec<Bitmap>, Vec<u32>) {
    let mut pos = 0;
    let mut bitmaps = Vec::new();
    let mut frame_ids = Vec::new();

    while pos + 2 <= data.len() {
        let cmd_type = read_u16_le(data, &mut pos);
        match cmd_type {
            CMDTYPE_SET_SURFACE_BITS | CMDTYPE_STREAM_SURFACE_BITS => {
                // A command whose length checks is skipped when refused, so
                // a FRAME_MARKER after it is still read and acknowledged
                // (CH-34); only a malformed one ends the walk.
                match parse_surface_bits_cmd(data, &mut pos, budget) {
                    SurfaceBits::Bitmap(bitmap) => bitmaps.push(bitmap),
                    SurfaceBits::Refused => {}
                    SurfaceBits::Malformed => break,
                }
            }
            CMDTYPE_FRAME_MARKER => {
                if pos + 6 > data.len() {
                    break;
                }
                let frame_action = read_u16_le(data, &mut pos);
                let frame_id = read_u32_le(data, &mut pos);
                if frame_action == SURFCMD_FRAMEACTION_END {
                    frame_ids.push(frame_id);
                }
            }
            _ => {
                log_per_message!(
                    budget.lines(),
                    Warn,
                    "unknown surface command",
                    "[surface] unknown command type=0x{:04x}",
                    cmd_type
                );
                break;
            }
        }
    }

    (bitmaps, frame_ids)
}

/// What one surface bits command (MS-RDPBCGR 2.2.9.2.1) parses to.
pub(super) enum SurfaceBits {
    /// Its header or length is malformed, which leaves nothing to walk on
    /// from.
    Malformed,
    /// Well formed but refused (an unknown codec, a decode that failed,
    /// pixels that do not fill the rect), with `pos` past it.
    Refused,
    /// The bitmap it carries, with `pos` past it.
    Bitmap(Bitmap),
}

impl SurfaceBits {
    /// The bitmap, for a test that expects one.
    #[cfg(test)]
    fn bitmap(self) -> Option<Bitmap> {
        match self {
            Self::Bitmap(bitmap) => Some(bitmap),
            Self::Malformed | Self::Refused => None,
        }
    }
}

/// One surface bits command (MS-RDPBCGR 2.2.9.2.1).
pub(super) fn parse_surface_bits_cmd(
    data: &[u8],
    pos: &mut usize,
    budget: &mut UpdateBudget,
) -> SurfaceBits {
    if *pos + 20 > data.len() {
        return SurfaceBits::Malformed;
    }

    // MS-RDPBCGR 2.2.9.2.1: destRect is four UINT16 and the extents are
    // UINT16 too, so they stay unsigned here and widen where they are used.
    // destRight and destBottom are read past and not used (see below).
    let dest_left = read_u16_le(data, pos);
    let dest_top = read_u16_le(data, pos);
    *pos += 4;

    let bpp = read_u8(data, pos);
    let flags = read_u8(data, pos);
    *pos += 1; // reserved
    let codec_id = read_u8(data, pos);
    let width = read_u16_le(data, pos);
    let height = read_u16_le(data, pos);
    let bitmap_len = read_u32_le(data, pos) as usize;

    // TS_BITMAP_DATA_EX (2.2.9.2.1.1): with EX_COMPRESSED_BITMAP_HEADER_PRESENT
    // the 24-byte exBitmapDataHeader comes before bitmapData, a field of its
    // own: bitmapDataLength is "the size in bytes of the bitmapData field"
    // alone.
    if flags & 0x01 != 0 && take(data, pos, 24).is_none() {
        return SurfaceBits::Malformed;
    }

    let Some(bitmap_data) = take(data, pos, bitmap_len) else {
        log_per_message!(
            budget.lines(),
            Warn,
            "surface command past its update",
            "[surface] bitmap_len={} exceeds remaining={}",
            bitmap_len,
            data.len().saturating_sub(*pos)
        );
        return SurfaceBits::Malformed;
    };

    // Charged before the decode, by what it decodes to: NSCodec's BGRA,
    // or the raw pixels at their own depth (BUG-010).
    let charge = match codec_id {
        0 => Some(usize::from(bpp).div_ceil(8)),
        1 => Some(4),
        _ => None,
    };
    if charge.is_some_and(|bytes_per_pixel| !budget.take(width, height, bytes_per_pixel)) {
        return SurfaceBits::Refused;
    }

    let (raw, out_bpp) = match codec_id {
        0 => (None, bpp),
        1 => match decode_nscodec(bitmap_data, usize::from(width), usize::from(height)) {
            Ok(decoded) => (Some(decoded), 32u8),
            Err(fault) => {
                fault.say(budget.lines());
                return SurfaceBits::Refused;
            }
        },
        _ => {
            log_per_message!(
                budget.lines(),
                Warn,
                "surface command of a codec not decoded",
                "[surface] unsupported codec_id={}",
                codec_id
            );
            return SurfaceBits::Refused;
        }
    };

    let pixels = match flip_vertical(
        raw.as_deref().unwrap_or(bitmap_data),
        usize::from(width),
        usize::from(height),
        usize::from(out_bpp),
    ) {
        Ok(pixels) => pixels,
        Err(fault) => {
            fault.say(budget.lines());
            return SurfaceBits::Refused;
        }
    };
    if pixels.is_empty() {
        // A rect of no pixels: nothing to paint (BR-1).
        return SurfaceBits::Refused;
    }

    budget.painted(if codec_id == 1 {
        BitmapCodecs::NSCODEC
    } else {
        BitmapCodecs::UNCOMPRESSED
    });
    // destRight and destBottom "SHOULD be ignored, as the width of the
    // encoded bitmap image is specified in the Extended Bitmap Data"
    // (2.2.9.2.1), so the bitmap is painted whole at destLeft and destTop,
    // and the `Bitmap`'s inclusive right and bottom are its extents', as a
    // TS_BITMAP_DATA's are what it paints (2.2.9.1.1.3.1.2.2, BUG-053).
    // FreeRDP cuts the command to the exclusive destRect instead
    // (`intersect_rect` in libfreerdp/gdi/gdi.c).
    SurfaceBits::Bitmap(Bitmap {
        dest_left: i32::from(dest_left),
        dest_top: i32::from(dest_top),
        dest_right: i32::from(dest_left) + i32::from(width) - 1,
        dest_bottom: i32::from(dest_top) + i32::from(height) - 1,
        width: i32::from(width),
        height: i32::from(height),
        bits_per_pixel: i32::from(out_bpp),
        data: pixels,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::client::bitmap_update::tests::{seq, TWO_BY_TWO_32BPP};
    use crate::client::fastpath::tests::fp_update;
    use crate::client::fastpath::{
        parse_fastpath_updates, FragmentChain, FASTPATH_UPDATETYPE_SURFCMDS,
    };
    use crate::client::tests::u16s;
    use proptest::prelude::*;

    /// A TS_SURFCMD_SET_SURF_BITS (2.2.9.2.1) with TS_BITMAP_DATA_EX.
    pub(crate) fn surface_bits(
        cmd: u16,
        codec_id: u8,
        ext: bool,
        width: u16,
        height: u16,
        data: &[u8],
    ) -> Vec<u8> {
        let mut out = u16s(&[cmd, 0, 0, width, height]);
        out.push(32); // bpp
        out.push(if ext { 0x01 } else { 0x00 }); // flags EX_COMPRESSED_BITMAP_HEADER_PRESENT
        out.push(0); // reserved
        out.push(codec_id);
        out.extend_from_slice(&u16s(&[width, height]));
        // bitmapDataLength counts bitmapData alone, not the header before
        // it (2.2.9.2.1.1).
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        if ext {
            out.extend_from_slice(&[0xCC; 24]);
        }
        out.extend_from_slice(data);
        out
    }

    pub(crate) fn frame_marker(action: u16, frame_id: u32) -> Vec<u8> {
        let mut out = u16s(&[CMDTYPE_FRAME_MARKER, action]);
        out.extend_from_slice(&frame_id.to_le_bytes());
        out
    }

    #[test]
    fn surface_commands_yield_uncompressed_bitmaps_and_end_frame_ids() {
        let mut data = frame_marker(0x0000, 41); // BEGIN: no ack
        data.extend_from_slice(&surface_bits(
            CMDTYPE_SET_SURFACE_BITS,
            0,
            false,
            2,
            2,
            &TWO_BY_TWO_32BPP,
        ));
        data.extend_from_slice(&surface_bits(
            CMDTYPE_STREAM_SURFACE_BITS,
            0,
            true,
            1,
            1,
            &[1, 2, 3, 4],
        ));
        data.extend_from_slice(&frame_marker(SURFCMD_FRAMEACTION_END, 41));
        let (bitmaps, frame_ids) = parse_surface_commands(&data, &mut UpdateBudget::new());
        assert_eq!(frame_ids, [41]);
        assert_eq!(bitmaps.len(), 2);
        assert_eq!(
            (
                bitmaps[0].width,
                bitmaps[0].height,
                bitmaps[0].bits_per_pixel
            ),
            (2, 2, 32)
        );
        assert_eq!(
            bitmaps[0].data,
            [9, 10, 11, 12, 13, 14, 15, 16, 1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert_eq!(bitmaps[1].data, [1, 2, 3, 4]);

        let pdu = fp_update(FASTPATH_UPDATETYPE_SURFCMDS, 0, 0, &data);
        let r = parse_fastpath_updates(
            &pdu,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        assert_eq!(r.frame_ids, [41]);
        assert_eq!(r.bitmaps.len(), 2);
    }

    #[test]
    fn surface_commands_stop_at_unknown_or_truncated_commands() {
        let mut data = frame_marker(SURFCMD_FRAMEACTION_END, 1);
        data.extend_from_slice(&u16s(&[0x0007])); // unknown
        data.extend_from_slice(&frame_marker(SURFCMD_FRAMEACTION_END, 2));
        assert_eq!(
            parse_surface_commands(&data, &mut UpdateBudget::new()).1,
            [1]
        );

        let data = frame_marker(SURFCMD_FRAMEACTION_END, 1);
        assert!(parse_surface_commands(&data[..7], &mut UpdateBudget::new())
            .1
            .is_empty());
        assert!(parse_surface_commands(&[0x04], &mut UpdateBudget::new())
            .1
            .is_empty());

        // A surface bits command that does not parse ends the walk.
        let mut data = surface_bits(CMDTYPE_SET_SURFACE_BITS, 0, false, 1, 1, &[1, 2, 3, 4]);
        data[18..22].copy_from_slice(&100u32.to_le_bytes()); // bitmapDataLength past the end
        data.extend_from_slice(&frame_marker(SURFCMD_FRAMEACTION_END, 9));
        let (bitmaps, ids) = parse_surface_commands(&data, &mut UpdateBudget::new());
        assert!(bitmaps.is_empty() && ids.is_empty());
    }

    /// destRight and destBottom "SHOULD be ignored, as the width of the
    /// encoded bitmap image is specified in the Extended Bitmap Data"
    /// (MS-RDPBCGR 2.2.9.2.1; TS_BITMAP_DATA_EX, 2.2.9.2.1.1), so a 2x1
    /// command at (5, 7) paints 2x1 there whatever they say: wider,
    /// narrower, empty or inverted. The `Bitmap`'s destination is what it
    /// paints, as a TS_BITMAP_DATA's is (BUG-053); it was the wire's right
    /// and bottom less one, so a destRight of 0 made a right edge of -1.
    #[test]
    fn surface_bits_paint_their_extents_whatever_dest_right_and_bottom_say() {
        let full = surface_bits(CMDTYPE_SET_SURFACE_BITS, 0, false, 2, 1, &seq(1, 8));
        // The first destRect is the one that agrees with the extents.
        for wire in [
            [5, 7, 7, 8],
            [5, 7, 9, 12],
            [5, 7, 6, 8],
            [5, 7, 5, 7],
            [5, 7, 0, 0],
            [5, 7, 2, 3],
        ] {
            let mut body = full[2..].to_vec();
            body[..8].copy_from_slice(&u16s(&wire));
            let bmp = parse_surface_bits_cmd(&body, &mut 0, &mut UpdateBudget::new())
                .bitmap()
                .unwrap();
            assert_eq!(
                (bmp.dest_left, bmp.dest_top, bmp.dest_right, bmp.dest_bottom),
                (5, 7, 6, 7),
                "destRect {wire:?}"
            );
            assert_eq!((bmp.width, bmp.height), (2, 1), "destRect {wire:?}");
            assert_eq!(bmp.data, seq(1, 8), "destRect {wire:?}");
        }
    }

    /// BUG-010: NSCodec commands with empty planes decode to whole tiles,
    /// so they share the PDU's budget, and a FRAME_MARKER after the ones
    /// the budget skipped is still read and acknowledged (CH-34).
    #[test]
    fn surface_commands_are_held_to_the_pdus_budget_and_markers_still_read() {
        let nscodec = surface_bits(CMDTYPE_SET_SURFACE_BITS, 1, false, 4, 4, &[0; 20]);
        let mut data = [nscodec.clone(), nscodec.clone(), nscodec].concat();
        data.extend_from_slice(&frame_marker(SURFCMD_FRAMEACTION_END, 7));
        let mut budget = UpdateBudget::with(2 * 4 * 4 * 4);
        let (bitmaps, frame_ids) = parse_surface_commands(&data, &mut budget);
        assert_eq!(bitmaps.len(), 2);
        assert_eq!(frame_ids, [7]);
        assert_eq!(budget.dropped(), 1);
    }

    /// MS-RDPBCGR 2.2.9.2.1.1: bitmapDataLength is "the size in bytes of
    /// the bitmapData field", and the 24-byte exBitmapDataHeader that
    /// EX_COMPRESSED_BITMAP_HEADER_PRESENT announces is a field of its own
    /// before it, as FreeRDP's update_write_surfcmd_bitmap_ex writes them.
    /// Built field by field here, not by `surface_bits`, whose length was
    /// the misreading (release review 2026-11-06, R1-64): the header was
    /// taken out of bitmapDataLength, so this 2x2 command was refused and
    /// the walk lost the END marker after it, which then went
    /// unacknowledged.
    #[test]
    fn an_extended_header_is_not_counted_in_the_bitmap_data_length() {
        let mut data = u16s(&[CMDTYPE_SET_SURFACE_BITS, 0, 0, 2, 2]); // destRect
        data.push(32); // bpp
        data.push(0x01); // flags: EX_COMPRESSED_BITMAP_HEADER_PRESENT
        data.push(0); // reserved
        data.push(0); // codecID: raw
        data.extend_from_slice(&u16s(&[2, 2])); // width, height
        data.extend_from_slice(&16u32.to_le_bytes()); // bitmapDataLength
        data.extend_from_slice(&[0xCC; 24]); // exBitmapDataHeader
        data.extend_from_slice(&TWO_BY_TWO_32BPP); // bitmapData
        data.extend_from_slice(&frame_marker(SURFCMD_FRAMEACTION_END, 3));
        let (bitmaps, frame_ids) = parse_surface_commands(&data, &mut UpdateBudget::new());
        assert_eq!(frame_ids, [3], "the END marker after the command");
        assert_eq!(bitmaps.len(), 1);
        assert_eq!((bitmaps[0].width, bitmaps[0].height), (2, 2));
        assert_eq!(
            bitmaps[0].data,
            [9, 10, 11, 12, 13, 14, 15, 16, 1, 2, 3, 4, 5, 6, 7, 8]
        );
    }

    #[test]
    fn surface_bits_rejects_short_ext_headers_and_unknown_codecs() {
        let full = surface_bits(CMDTYPE_SET_SURFACE_BITS, 0, true, 1, 1, &[1, 2, 3, 4]);
        let body = &full[2..];
        assert!(matches!(
            parse_surface_bits_cmd(body, &mut 0, &mut UpdateBudget::new()),
            SurfaceBits::Bitmap(_)
        ));
        assert!(matches!(
            parse_surface_bits_cmd(&body[..19], &mut 0, &mut UpdateBudget::new()),
            SurfaceBits::Malformed
        ));
        // A bitmapDataLength that counts the header as well, as this parser
        // once read it (R1-64), runs the header's 24 bytes past the command.
        let mut counted_twice = full.clone();
        counted_twice[18..22].copy_from_slice(&(4u32 + 24).to_le_bytes());
        assert!(matches!(
            parse_surface_bits_cmd(&counted_twice[2..], &mut 0, &mut UpdateBudget::new()),
            SurfaceBits::Malformed
        ));
        // The header cut short: 23 of its 24 bytes.
        let mut cut = full.clone();
        cut.truncate(2 + 20 + 23);
        assert!(matches!(
            parse_surface_bits_cmd(&cut[2..], &mut 0, &mut UpdateBudget::new()),
            SurfaceBits::Malformed
        ));

        // An unknown codec is refused but its length is known: skipped.
        let unknown = surface_bits(CMDTYPE_SET_SURFACE_BITS, 3, false, 1, 1, &[1, 2, 3, 4]);
        let mut pos = 0;
        assert!(matches!(
            parse_surface_bits_cmd(&unknown[2..], &mut pos, &mut UpdateBudget::new()),
            SurfaceBits::Refused
        ));
        assert_eq!(pos, unknown.len() - 2);
    }

    #[test]
    fn a_bitmap_data_length_near_u32_max_is_refused() {
        // CH-2: `*pos + bitmapDataLength` wrapped on wasm32 and the slice
        // panicked; both the plain and the extended-header forms.
        for ext in [false, true] {
            let mut cmd = surface_bits(CMDTYPE_SET_SURFACE_BITS, 0, ext, 1, 1, &[1, 2, 3, 4]);
            cmd[18..22].copy_from_slice(&u32::MAX.to_le_bytes());
            assert!(matches!(
                parse_surface_bits_cmd(&cmd[2..], &mut 0, &mut UpdateBudget::new()),
                SurfaceBits::Malformed
            ));
            cmd[18..22].copy_from_slice(&(u32::MAX - 3).to_le_bytes());
            assert!(matches!(
                parse_surface_bits_cmd(&cmd[2..], &mut 0, &mut UpdateBudget::new()),
                SurfaceBits::Malformed
            ));
        }
    }

    #[test]
    fn a_refused_command_does_not_hide_the_frame_marker_after_it() {
        // CH-34: an unknown codec, or pixels that do not fill the rect,
        // once ended the walk and the END marker was never acknowledged.
        let mut data = surface_bits(CMDTYPE_SET_SURFACE_BITS, 9, false, 1, 1, &[1, 2, 3, 4]);
        data.extend_from_slice(&surface_bits(
            CMDTYPE_SET_SURFACE_BITS,
            0,
            false,
            8192,
            8192,
            &[0xAB; 18],
        ));
        data.extend_from_slice(&surface_bits(
            CMDTYPE_SET_SURFACE_BITS,
            0,
            false,
            1,
            1,
            &[1, 2, 3, 4],
        ));
        data.extend_from_slice(&frame_marker(SURFCMD_FRAMEACTION_END, 5));
        let (bitmaps, ids) = parse_surface_commands(&data, &mut UpdateBudget::new());
        assert_eq!(ids, [5]);
        // The 8192x8192 rect over 18 bytes is dropped, not padded (BR-1).
        assert_eq!(bitmaps.len(), 1);
        assert_eq!(bitmaps[0].data, [1, 2, 3, 4]);
    }

    proptest! {
        #[test]
        fn surface_commands_never_panic_on_arbitrary_bytes(
            data in proptest::collection::vec(any::<u8>(), 0..128),
        ) {
            // Every codecId the bytes name is taken as it comes, NSCodec's
            // included: its decoder refuses a rectangle past the bitmap
            // size cap before it allocates.
            let (bitmaps, ids) = parse_surface_commands(&data, &mut UpdateBudget::new());
            prop_assert!(bitmaps.len() + ids.len() <= data.len() / 2 + 1);
        }

        /// Any destRect over any small raw command: the bitmap handed on
        /// paints its extents at destLeft and destTop, and its destination
        /// says exactly that.
        #[test]
        fn a_surface_bits_destination_is_what_it_paints(
            dest in proptest::array::uniform4(any::<u16>()),
            width in 1u16..8,
            height in 1u16..8,
        ) {
            let pixels = vec![0xAB; usize::from(width) * usize::from(height) * 4];
            let full = surface_bits(CMDTYPE_SET_SURFACE_BITS, 0, false, width, height, &pixels);
            let mut body = full[2..].to_vec();
            body[..8].copy_from_slice(&u16s(&dest));
            let bmp = parse_surface_bits_cmd(&body, &mut 0, &mut UpdateBudget::new());
            let bmp = bmp.bitmap().unwrap();
            prop_assert_eq!((bmp.dest_left, bmp.dest_top), (i32::from(dest[0]), i32::from(dest[1])));
            prop_assert_eq!((bmp.width, bmp.height), (i32::from(width), i32::from(height)));
            prop_assert_eq!(bmp.dest_right - bmp.dest_left + 1, bmp.width);
            prop_assert_eq!(bmp.dest_bottom - bmp.dest_top + 1, bmp.height);
        }

        #[test]
        fn a_surface_bits_command_truncated_anywhere_never_panics(
            width in 1u16..8,
            height in 1u16..8,
            ext in any::<bool>(),
            data in proptest::collection::vec(any::<u8>(), 0..64),
            cut in 0usize..200,
        ) {
            let mut cmd = surface_bits(CMDTYPE_SET_SURFACE_BITS, 0, ext, width, height, &data);
            cmd.extend_from_slice(&frame_marker(SURFCMD_FRAMEACTION_END, 1));
            let cut = cut.min(cmd.len());
            let (bitmaps, ids) = parse_surface_commands(&cmd[..cut], &mut UpdateBudget::new());
            if cut == cmd.len() {
                let fills = data.len() >= usize::from(width) * usize::from(height) * 4;
                prop_assert_eq!(bitmaps.len(), usize::from(fills));
                prop_assert_eq!(ids, vec![1]);
            } else {
                prop_assert!(ids.is_empty());
            }
        }
    }
}
