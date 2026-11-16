//! Interleaved RLE and plane decompression for bitmap updates.
//!
//! This is the decoder for the compression the legacy Bitmap Update path uses
//! (MS-RDPBCGR 3.1.9.2; the 32-bpp plane form is the Planar Codec, MS-RDPEGDI
//! 2.2.2.5.1). Every byte
//! it reads is the server's, so it is written to be total: malformed or
//! truncated input stops the run and leaves the rest of the tile at zero
//! rather than erroring or panicking. A tile refused or cut short is
//! reported as a `Fault` rather than logged, so that the caller writes it
//! under the line bound of the message it came in (CLAUDE.md, Logging
//! conventions; BUG-006).

use crate::core::lines::{log_per_message, PerMessage};

/// Largest tile the decompressor will allocate, in bytes.
///
/// Both dimensions arrive as u16 fields of the bitmap update (MS-RDPBCGR
/// 2.2.9.1.1.3.1.2.2), so a server can ask for 65535x65535 pixels: 17 GB
/// at 32 bpp. 32 MiB holds a 4096x2048 BGRA tile, well past the largest
/// bitmap update a server sends, so anything bigger is treated as hostile.
const MAX_TILE_BYTES: usize = 32 * 1024 * 1024;

/// Byte length of a `width` x `height` tile at `bytes_per_pixel`, or `None`
/// when the product overflows `usize` (it does on wasm32 for 24 and 32 bpp)
/// or exceeds `MAX_TILE_BYTES`.
fn tile_len(width: usize, height: usize, bytes_per_pixel: usize) -> Option<usize> {
    width
        .checked_mul(bytes_per_pixel)?
        .checked_mul(height)
        .filter(|&total| total <= MAX_TILE_BYTES)
}

/// Process one colour plane for the 32-bpp plane-encoded decompressor.
/// The plane walk follows grdp's `processPlane`.
/// `j` is the byte offset within each BGRA pixel (0=B, 1=G, 2=R, 3=A).
fn process_plane(input: &mut &[u8], width: usize, height: usize, output: &mut [u8], j: usize) {
    let total = width * height * 4;
    let mut lastline: usize = 0; // 0 = sentinel "no previous row"

    for indexh in 0..height {
        let thisline = j + total - (indexh + 1) * width * 4;
        let mut color: u8 = 0; // delta (non-first rows) or absolute value (first row)
        let mut indexw: usize = 0;
        let mut i = thisline;

        while indexw < width {
            if input.is_empty() {
                return;
            }
            let code = input[0] as usize;
            *input = &input[1..];

            let mut replen = code & 0xf;
            let mut collen = (code >> 4) & 0xf;
            let revcode = (replen << 4) | collen;
            if (16..=47).contains(&revcode) {
                replen = revcode;
                collen = 0;
            }

            if lastline == 0 {
                // First row: absolute pixel values
                while collen > 0 && indexw < width {
                    if input.is_empty() {
                        return;
                    }
                    color = input[0];
                    *input = &input[1..];
                    output[i] = color;
                    i += 4;
                    indexw += 1;
                    collen -= 1;
                }
                while replen > 0 && indexw < width {
                    output[i] = color;
                    i += 4;
                    indexw += 1;
                    replen -= 1;
                }
            } else {
                // Subsequent rows: delta from previous row
                while collen > 0 && indexw < width {
                    if input.is_empty() {
                        return;
                    }
                    let x = input[0];
                    *input = &input[1..];
                    // Signed delta encoded as: if odd → -(x>>1)-1; if even → x>>1
                    color = if x & 1 != 0 {
                        0u8.wrapping_sub((x >> 1).wrapping_add(1))
                    } else {
                        x >> 1
                    };
                    output[i] = output[indexw * 4 + lastline].wrapping_add(color);
                    i += 4;
                    indexw += 1;
                    collen -= 1;
                }
                while replen > 0 && indexw < width {
                    // Repeat the same delta for consecutive previous-row pixels
                    output[i] = output[indexw * 4 + lastline].wrapping_add(color);
                    i += 4;
                    indexw += 1;
                    replen -= 1;
                }
            }
        }

        lastline = thisline;
    }
}

/// One raw plane of the 32-bpp form: `width` x `height` samples, bottom row
/// first as the RLE planes are, into byte `j` of each BGRA pixel. A plane cut
/// short leaves the rest of the tile as it was.
fn raw_plane(input: &mut &[u8], width: usize, height: usize, output: &mut [u8], j: usize) {
    let total = width * height * 4;
    for indexh in 0..height {
        if input.len() < width {
            *input = &[];
            return;
        }
        let (row, rest) = input.split_at(width);
        *input = rest;
        let line = total - (indexh + 1) * width * 4;
        for (x, &sample) in row.iter().enumerate() {
            output[line + x * 4 + j] = sample;
        }
    }
}

/// Why a tile was refused or ended before its last pixel, as
/// [`decode_tile`] reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// `width` x `height` at `bpp` would pass [`MAX_TILE_BYTES`]: nothing
    /// is decoded.
    TooLarge {
        bpp: usize,
        width: usize,
        height: usize,
    },
    /// The order `code`, whose header ends at byte `at` of the stream, is
    /// none MS-RDPBCGR 3.1.9 defines, so the rest cannot be read: the tile
    /// is as decoded so far (CH-15).
    UndefinedOrder { code: u8, at: usize },
}

impl Fault {
    /// Write this fault's line, as one of the message's that `lines` holds
    /// to its bound.
    pub(crate) fn say(self, lines: &mut PerMessage) {
        match self {
            Fault::TooLarge {
                bpp: 32,
                width,
                height,
            } => log_per_message!(
                lines,
                Warn,
                "RLE tile too large",
                "[rle] planar tile {width}x{height} exceeds {MAX_TILE_BYTES} bytes, dropping"
            ),
            Fault::TooLarge { bpp, width, height } => log_per_message!(
                lines,
                Warn,
                "RLE tile too large",
                "[rle] {bpp} bpp tile {width}x{height} exceeds {MAX_TILE_BYTES} bytes, dropping"
            ),
            Fault::UndefinedOrder { code, at } => log_per_message!(
                lines,
                Warn,
                "RLE stream with an undefined order",
                "[rle] undefined order code 0x{code:02x} at byte {at}, keeping the tile as \
                 decoded so far"
            ),
        }
    }
}

/// Said once a process: a server that sends YCoCg planes sends them in
/// every tile.
static YCOCG_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Decompress a 32-bpp plane-encoded bitmap, the Planar Codec (MS-RDPEGDI
/// 2.2.2.5.1), after grdp's `decompress4` for RLE planes.
///
/// The format header (MS-RDPEGDI 2.2.2.5.1, the Planar Codec) holds the
/// colour loss level in its low three bits, chroma subsampling in 0x08, RLE
/// in 0x10 and no-alpha in 0x20. Raw planes (RLE clear) follow in the same
/// order as RLE ones, then a pad byte. A colour loss level or subsampling
/// means YCoCg planes, which are not decoded (CH-38).
fn decompress_32bpp(input: &[u8], width: usize, height: usize) -> (Vec<u8>, Option<Fault>) {
    let Some(total) = tile_len(width, height, 4) else {
        let fault = Fault::TooLarge {
            bpp: 32,
            width,
            height,
        };
        return (vec![], Some(fault));
    };
    if total == 0 || input.is_empty() {
        return (vec![0u8; total], None);
    }

    let flags = input[0];
    let colour_loss = flags & 0x07;
    let subsampled = flags & 0x08 != 0;
    let rle = flags & 0x10 != 0;
    let no_alpha = flags & 0x20 != 0;

    if colour_loss != 0 || subsampled {
        if !YCOCG_SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            log::warn!(
                "[rle] planar tile in YCoCg (colour loss level {colour_loss}, subsampled {subsampled}) \
                 is not decoded, drawn black (said once)"
            );
        }
        return (vec![0u8; total], None);
    }
    let plane = if rle { process_plane } else { raw_plane };

    let mut out = vec![0u8; total];
    let mut data = &input[1..];

    if no_alpha {
        // No alpha plane in stream; fill alpha channel with 0xFF
        for i in (3..total).step_by(4) {
            out[i] = 0xFF;
        }
    } else {
        plane(&mut data, width, height, &mut out, 3); // Alpha
    }
    plane(&mut data, width, height, &mut out, 2); // Red
    plane(&mut data, width, height, &mut out, 1); // Green
    plane(&mut data, width, height, &mut out, 0); // Blue

    (out, None)
}

/// Decompress an RDP RLE-compressed bitmap tile into `width` x `height` pixels
/// at `bpp` bits each.
///
/// For bpp=32 uses plane-encoded decompression (MS-RDPBCGR §3.1.9.1.4).
/// For bpp=8/15/16/24 uses the scanline-based RLE algorithm (§3.1.9.2).
/// Output is in top-down, left-to-right order (first byte = top-left pixel),
/// which is the order [`Bitmap::data`] wants; the wire order for an
/// *uncompressed* tile is bottom-up, and that flip is the caller's job.
///
/// `input` is untrusted, so this never fails loudly. It returns an empty `Vec`
/// when `bpp` is not one of the supported depths, or when `width * height`
/// would allocate more than 32 MiB (a server may claim 65535x65535); it
/// returns a fully sized but partly zero tile when the compressed data runs
/// out early or an opcode does not decode. It writes no line for either:
/// `decode_tile` gives the reason, which the bitmap path writes as one of a
/// message's bounded lines (BUG-006).
///
/// [`Bitmap::data`]: crate::bitmap::Bitmap::data
pub fn decompress(input: &[u8], width: usize, height: usize, bpp: usize) -> Vec<u8> {
    decode_tile(input, width, height, bpp).0
}

/// [`decompress`], and why the tile is empty or ended early when a fault
/// of the server's stream is the reason. An unsupported `bpp` or a tile of
/// no pixels is empty with no fault.
pub(crate) fn decode_tile(
    input: &[u8],
    width: usize,
    height: usize,
    bpp: usize,
) -> (Vec<u8>, Option<Fault>) {
    if bpp == 32 {
        return decompress_32bpp(input, width, height);
    }

    let bpp_bytes: usize = match bpp {
        8 => 1,
        15 | 16 => 2,
        24 => 3,
        _ => return (vec![], None),
    };
    let Some(total) = tile_len(width, height, bpp_bytes) else {
        let fault = Fault::TooLarge { bpp, width, height };
        return (vec![], Some(fault));
    };
    if total == 0 {
        return (vec![], None);
    }
    let stride = width * bpp_bytes;

    let mut out = vec![0u8; total];

    let mut pos: usize = 0;
    // Scanline tracking (same as grdp decompress1/2/3):
    //   x = column; starts at width to force first line advance before any output.
    //   h = rows remaining (counts down from height to 0).
    //   line = byte offset of current row in out[].
    //   prevline = byte offset of previous row (value 0 = sentinel "no previous row").
    let mut x: usize = width;
    let mut h: usize = height;
    let mut line: usize = 0;
    let mut prevline: usize = 0;

    let mut mix = vec![0xFFu8; bpp_bytes];
    let mut colour1 = vec![0u8; bpp_bytes];
    let mut colour2 = vec![0u8; bpp_bytes];

    // RleDecompress's fInsertFgPel and fFirstLine (MS-RDPBCGR 3.1.9): a
    // background run that follows another starts with a foreground pixel,
    // except that the rule is forgotten once, when the cursor first leaves
    // the first scanline (CH-16).
    let mut insert_fg = false;
    let mut first_line = true;
    let mut insertmix = false;
    let mut bicolour = false;

    while pos < input.len() {
        // Row 0 is done once a second row has begun or its last pixel is
        // written; `h == height` only before the first pixel.
        if first_line && (prevline != 0 || (h + 1 == height && x >= width)) {
            first_line = false;
            insert_fg = false;
        }
        // A Special FgBg order's own mask; 0 means every eighth pixel
        // reads one from the stream.
        let mut fom_mask: u8 = 0;
        let byte = input[pos];
        let code = usize::from(byte);
        pos += 1;

        let mut opcode = code >> 4;
        let offset: usize;
        let mut count: usize;

        match opcode {
            0xC..=0xE => {
                opcode -= 6;
                count = code & 0xF;
                offset = 16;
            }
            0xF => {
                opcode = code & 0xF;
                if opcode < 9 {
                    if pos + 1 >= input.len() {
                        break;
                    }
                    let lo = input[pos] as usize;
                    let hi = input[pos + 1] as usize;
                    pos += 2;
                    count = lo | (hi << 8);
                } else if opcode < 0xB {
                    count = 8;
                } else {
                    count = 1;
                }
                offset = 0;
            }
            _ => {
                opcode >>= 1;
                count = code & 0x1F;
                offset = 32;
            }
        }

        let isfillormix = opcode == 2 || opcode == 7;
        if offset != 0 {
            if count == 0 {
                if pos >= input.len() {
                    break;
                }
                if isfillormix {
                    count = input[pos] as usize + 1;
                } else {
                    count = input[pos] as usize + offset;
                }
                pos += 1;
            } else if isfillormix {
                count <<= 3;
            }
        }

        // Read opcode-specific preliminary data
        match opcode {
            0 => {
                insertmix = insert_fg;
            }
            3 => {
                if pos + bpp_bytes > input.len() {
                    break;
                }
                colour2[..bpp_bytes].copy_from_slice(&input[pos..pos + bpp_bytes]);
                pos += bpp_bytes;
            }
            6 => {
                if pos + bpp_bytes > input.len() {
                    break;
                }
                mix[..bpp_bytes].copy_from_slice(&input[pos..pos + bpp_bytes]);
                pos += bpp_bytes;
                opcode = 1;
            }
            7 => {
                if pos + bpp_bytes > input.len() {
                    break;
                }
                mix[..bpp_bytes].copy_from_slice(&input[pos..pos + bpp_bytes]);
                pos += bpp_bytes;
                opcode = 2;
            }
            8 => {
                if pos + bpp_bytes * 2 > input.len() {
                    break;
                }
                colour1[..bpp_bytes].copy_from_slice(&input[pos..pos + bpp_bytes]);
                pos += bpp_bytes;
                colour2[..bpp_bytes].copy_from_slice(&input[pos..pos + bpp_bytes]);
                pos += bpp_bytes;
            }
            9 => {
                opcode = 2;
                fom_mask = 3;
            }
            0xA => {
                opcode = 2;
                fom_mask = 5;
            }
            _ => {}
        }

        insert_fg = opcode == 0;
        let mut mixmask: u8 = 0;
        let mut mask: u8 = 0;

        // Output body: process `count` pixels, advancing scanlines as needed
        while count > 0 {
            if x >= width {
                if h == 0 {
                    return (out, None);
                }
                x = 0;
                h -= 1;
                prevline = line;
                line = h * stride;
            }

            match opcode {
                0 => {
                    // Fill: copy from previous scanline (or zero if none)
                    if insertmix {
                        // Insert one mix pixel before the fill run
                        let base = line + x * bpp_bytes;
                        if prevline == 0 {
                            out[base..base + bpp_bytes].copy_from_slice(&mix[..bpp_bytes]);
                        } else {
                            let pbase = prevline + x * bpp_bytes;
                            for i in 0..bpp_bytes {
                                out[base + i] = out[pbase + i] ^ mix[i];
                            }
                        }
                        insertmix = false;
                        count -= 1;
                        x += 1;
                        // Fall through: write fill pixels for remaining count
                        // (no line-advance check here, matching grdp behaviour)
                    }
                    let n = count.min(width - x);
                    if n > 0 {
                        let base = line + x * bpp_bytes;
                        if prevline == 0 {
                            out[base..base + n * bpp_bytes].fill(0);
                        } else {
                            let pbase = prevline + x * bpp_bytes;
                            out.copy_within(pbase..pbase + n * bpp_bytes, base);
                        }
                        count -= n;
                        x += n;
                    }
                }
                1 => {
                    // Mix: XOR previous scanline with mix value (or write mix if no prev row)
                    let n = count.min(width - x);
                    let base = line + x * bpp_bytes;
                    let bytes = n * bpp_bytes;
                    if prevline == 0 {
                        for px in out[base..base + bytes].chunks_exact_mut(bpp_bytes) {
                            px.copy_from_slice(&mix[..bpp_bytes]);
                        }
                    } else {
                        // Take the previous row's pixels first, then XOR the
                        // mix over them in place. Reading and writing `out`
                        // in one expression made every byte carry an
                        // `i % bpp_bytes` -- a division -- to pick its mix
                        // byte; over a run that pattern simply repeats.
                        let pbase = prevline + x * bpp_bytes;
                        out.copy_within(pbase..pbase + bytes, base);
                        for px in out[base..base + bytes].chunks_exact_mut(bpp_bytes) {
                            for (b, m) in px.iter_mut().zip(&mix[..bpp_bytes]) {
                                *b ^= *m;
                            }
                        }
                    }
                    count -= n;
                    x += n;
                }
                2 => {
                    // FillOrMix: per-pixel bitmask selects Fill (0) or Mix (1)
                    while count > 0 && x < width {
                        mixmask <<= 1;
                        if mixmask == 0 {
                            if fom_mask != 0 {
                                mask = fom_mask;
                            } else {
                                if pos >= input.len() {
                                    return (out, None);
                                }
                                mask = input[pos];
                                pos += 1;
                            }
                            mixmask = 1;
                        }
                        let base = line + x * bpp_bytes;
                        if mask & mixmask != 0 {
                            if prevline == 0 {
                                out[base..base + bpp_bytes].copy_from_slice(&mix[..bpp_bytes]);
                            } else {
                                let pbase = prevline + x * bpp_bytes;
                                for i in 0..bpp_bytes {
                                    out[base + i] = out[pbase + i] ^ mix[i];
                                }
                            }
                        } else if prevline == 0 {
                            out[base..base + bpp_bytes].fill(0);
                        } else {
                            let pbase = prevline + x * bpp_bytes;
                            out.copy_within(pbase..pbase + bpp_bytes, base);
                        }
                        count -= 1;
                        x += 1;
                    }
                }
                3 => {
                    // Colour: fill with colour2
                    let n = count.min(width - x);
                    let base = line + x * bpp_bytes;
                    for px in out[base..base + n * bpp_bytes].chunks_exact_mut(bpp_bytes) {
                        px.copy_from_slice(&colour2[..bpp_bytes]);
                    }
                    count -= n;
                    x += n;
                }
                4 => {
                    // Copy: literal pixels from input. The run is contiguous
                    // on both sides, so it moves as one slice rather than one
                    // pixel at a time -- the same bytes, one bounds check and
                    // one memcpy for the run instead of two and one per pixel.
                    let room = count.min(width - x);
                    // The stream is the server's: a run may name more pixels
                    // than it carries, and the whole ones it does carry are
                    // still written before the tile is abandoned, exactly as
                    // the per-pixel form did.
                    let avail = input.len().saturating_sub(pos) / bpp_bytes;
                    let n = room.min(avail);
                    if n > 0 {
                        let base = line + x * bpp_bytes;
                        let bytes = n * bpp_bytes;
                        out[base..base + bytes].copy_from_slice(&input[pos..pos + bytes]);
                        pos += bytes;
                        count -= n;
                        x += n;
                    }
                    if n < room {
                        return (out, None);
                    }
                }
                8 => {
                    // Bicolour: alternate colour1 and colour2
                    while count > 0 && x < width {
                        let base = line + x * bpp_bytes;
                        if bicolour {
                            out[base..base + bpp_bytes].copy_from_slice(&colour2[..bpp_bytes]);
                            bicolour = false;
                        } else {
                            out[base..base + bpp_bytes].copy_from_slice(&colour1[..bpp_bytes]);
                            bicolour = true;
                            count += 1;
                        }
                        count -= 1;
                        x += 1;
                    }
                }
                0xD => {
                    // White
                    let n = count.min(width - x);
                    let base = line + x * bpp_bytes;
                    out[base..base + n * bpp_bytes].fill(0xFF);
                    count -= n;
                    x += n;
                }
                0xE => {
                    // Black
                    let n = count.min(width - x);
                    let base = line + x * bpp_bytes;
                    out[base..base + n * bpp_bytes].fill(0x00);
                    count -= n;
                    x += n;
                }
                _ => {
                    // MS-RDPBCGR 3.1.9 defines no such order, so the rest of
                    // the stream cannot be read (CH-15).
                    let fault = Fault::UndefinedOrder {
                        code: byte,
                        at: pos.saturating_sub(1),
                    };
                    return (out, Some(fault));
                }
            }
        }
    }

    (out, None)
}

// `pub(crate)`: the graphics channel's tests of a Planar WireToSurface use the
// same encoder, and a file is one module (clippy's `duplicate_mod`).
#[cfg(test)]
#[path = "../../tests/core_codecs_support/rle_encode.rs"]
pub(crate) mod rle_encode;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_log;

    use super::rle_encode as enc;
    use enc::Order;

    fn decode(orders: &[Order], w: usize, h: usize, bpp: usize) -> Vec<u8> {
        decompress(&enc::encode(orders), w, h, bpp)
    }

    fn expect(orders: &[Order], w: usize, h: usize, bpp_bytes: usize) -> Vec<u8> {
        enc::model(orders, w, h, bpp_bytes)
    }

    #[test]
    fn process_plane_first_row_is_absolute_later_rows_are_deltas() {
        // 2x2 plane into the blue byte (j = 0) of a BGRA buffer: bottom row
        // first. Bottom row raw [10, 20]; top row deltas +2 (x=4) and -1 (x=1).
        let mut out = vec![0u8; 16];
        let mut input: &[u8] = &[0x20, 10, 20, 0x20, 4, 1];
        process_plane(&mut input, 2, 2, &mut out, 0);
        assert!(input.is_empty());
        assert_eq!(out[8], 10);
        assert_eq!(out[12], 20);
        assert_eq!(out[0], 12);
        assert_eq!(out[4], 19);
    }

    #[test]
    fn process_plane_repeats_and_long_repeats() {
        // Row of 6: code 0x13 = one raw value then 3 repeats, then 0x02
        // (revcode 0x20 = 32 repeats, clipped to the row) of the last value.
        let mut out = vec![0u8; 24];
        let mut input: &[u8] = &[0x13, 7, 0x02, 0xEE];
        process_plane(&mut input, 6, 1, &mut out, 3);
        assert_eq!(input, &[0xEE]);
        let alpha: Vec<u8> = out.iter().skip(3).step_by(4).copied().collect();
        assert_eq!(alpha, [7, 7, 7, 7, 7, 7]);
    }

    #[test]
    fn process_plane_returns_early_when_input_runs_out() {
        let mut out = vec![0xAAu8; 16];
        let mut input: &[u8] = &[0x20, 1];
        process_plane(&mut input, 2, 2, &mut out, 0);
        assert!(input.is_empty());
        // Only the first value landed; nothing else was touched.
        assert_eq!(out[8], 1);
        assert_eq!(out[12], 0xAA);
        let mut input: &[u8] = &[];
        process_plane(&mut input, 2, 2, &mut out, 1);
        assert_eq!(out[9], 0xAA);
    }

    #[test]
    fn decompress_32bpp_without_input_is_zeroed() {
        assert_eq!(decompress_32bpp(&[], 1, 2).0, [0u8; 8]);
        assert!(decompress_32bpp(&[0x10], 0, 5).0.is_empty());
    }

    /// Without the RLE bit the planes are raw, alpha (unless NA), red,
    /// green, blue, each bottom row first as the RLE planes are, then a
    /// pad byte (CH-38; they decoded as a zero tile).
    #[test]
    fn decompress_32bpp_reads_raw_planes_when_the_rle_bit_is_clear() {
        assert_eq!(
            decompress_32bpp(&[0x00, 0xA1, 0xB2, 0xC3, 0xD4, 0x00], 1, 1).0,
            [0xD4, 0xC3, 0xB2, 0xA1]
        );
        // 2x1 wide, 2 high, no alpha: each plane is bottom row, top row.
        let input = [0x20, 3, 4, 1, 2, 13, 14, 11, 12, 23, 24, 21, 22, 0x00];
        assert_eq!(
            decompress_32bpp(&input, 2, 2).0,
            [21, 11, 1, 0xFF, 22, 12, 2, 0xFF, 23, 13, 3, 0xFF, 24, 14, 4, 0xFF]
        );
        // Cut short: what arrived lands, the rest stays zero.
        assert_eq!(decompress_32bpp(&[0x20, 1], 1, 1).0, [0, 0, 1, 0xFF]);
    }

    /// A colour loss level or chroma subsampling means YCoCg planes, which
    /// are not decoded: the tile stays zero rather than drawn as RGB.
    #[test]
    fn decompress_32bpp_refuses_ycocg_planes() {
        for header in [0x01, 0x03, 0x08, 0x13, 0x18] {
            assert_eq!(
                decompress_32bpp(&[header, 0xA1, 0xB2, 0xC3, 0xD4, 0x00], 1, 1).0,
                [0, 0, 0, 0],
                "header {header:#04x}"
            );
        }
    }

    #[test]
    fn decompress_32bpp_orders_planes_alpha_red_green_blue() {
        // One pixel, each plane a single raw value.
        let input = [0x10, 0x10, 0xA1, 0x10, 0xB2, 0x10, 0xC3, 0x10, 0xD4];
        assert_eq!(decompress_32bpp(&input, 1, 1).0, [0xD4, 0xC3, 0xB2, 0xA1]);
        let input = [0x30, 0x10, 0xB2, 0x10, 0xC3, 0x10, 0xD4];
        assert_eq!(decompress_32bpp(&input, 1, 1).0, [0xD4, 0xC3, 0xB2, 0xFF]);
    }

    #[test]
    fn decompress_routes_by_depth() {
        assert_eq!(
            decompress(&[0x30, 0x10, 1, 0x10, 2, 0x10, 3], 1, 1, 32),
            [3, 2, 1, 0xFF]
        );
        assert_eq!(decompress(&[0x81, 0x77], 1, 1, 8), [0x77]);
        assert_eq!(decompress(&[0x81, 1, 2], 1, 1, 15), [1, 2]);
        assert_eq!(decompress(&[0x81, 1, 2], 1, 1, 16), [1, 2]);
        assert_eq!(decompress(&[0x81, 1, 2, 3], 1, 1, 24), [1, 2, 3]);
        assert!(decompress(&[0x81, 1], 1, 1, 12).is_empty());
        assert!(decompress(&[0x81, 1], 0, 1, 8).is_empty());
        assert!(decompress(&[0x81, 1], 32 * 1024 * 1024 + 1, 1, 8).is_empty());
    }

    #[test]
    fn empty_stream_yields_a_zeroed_tile() {
        assert_eq!(decompress(&[], 3, 2, 8), [0u8; 6]);
    }

    #[test]
    fn rows_are_written_bottom_up() {
        let orders = [
            Order::Copy(vec![vec![1], vec![2]]),
            Order::Copy(vec![vec![3], vec![4]]),
        ];
        assert_eq!(decode(&orders, 2, 2, 8), [3, 4, 1, 2]);
    }

    #[test]
    fn fill_copies_the_row_below_and_zero_on_the_first_row() {
        let orders = [
            Order::Fill(2),
            Order::Copy(vec![vec![5], vec![6]]),
            Order::Fill(2),
        ];
        assert_eq!(decode(&orders, 2, 3, 8), [5, 6, 5, 6, 0, 0]);
        assert_eq!(decode(&orders, 2, 3, 8), expect(&orders, 2, 3, 1));
    }

    #[test]
    fn a_fill_after_a_fill_inserts_a_foreground_pixel() {
        // Second row: Fill(1), Fill(2) -> the second run starts with prev ^ mix.
        let orders = [
            Order::Copy(vec![vec![1], vec![2], vec![3]]),
            Order::SetMix(vec![0xF0], 0),
            Order::Fill(1),
            Order::Fill(2),
        ];
        let out = decode(
            &orders[..1]
                .iter()
                .chain(&orders[2..])
                .cloned()
                .collect::<Vec<_>>(),
            3,
            2,
            8,
        );
        assert_eq!(out, [1, 2 ^ 0xFF, 3, 1, 2, 3]);
        assert_eq!(
            out,
            expect(
                &[orders[0].clone(), orders[2].clone(), orders[3].clone()],
                3,
                2,
                1
            )
        );
    }

    #[test]
    fn a_fill_after_a_fill_at_the_end_of_the_first_row_does_not_insert() {
        // Fill(3) completes row 0; Fill(3) then starts row 1 with no mix pixel.
        let orders = [Order::Fill(3), Order::Fill(3)];
        assert_eq!(decode(&orders, 3, 2, 8), [0u8; 6]);
        assert_eq!(decode(&orders, 3, 2, 8), expect(&orders, 3, 2, 1));
        // Mid-row on the first row it still inserts (the mix value itself).
        let orders = [Order::Fill(1), Order::Fill(2)];
        assert_eq!(decode(&orders, 3, 1, 8), [0, 0xFF, 0]);
    }

    #[test]
    fn mix_xors_the_row_below_with_the_foreground() {
        let orders = [
            Order::Copy(vec![vec![0x0F, 0xF0], vec![0x11, 0x22]]),
            Order::Mix(1),
            Order::SetMix(vec![0x01, 0x02], 1),
        ];
        let out = decode(&orders, 2, 2, 16);
        assert_eq!(
            out,
            [
                0x0F ^ 0xFF,
                0xF0 ^ 0xFF,
                0x11 ^ 0x01,
                0x22 ^ 0x02,
                0x0F,
                0xF0,
                0x11,
                0x22
            ]
        );
        assert_eq!(out, expect(&orders, 2, 2, 2));
        // First row: mix with nothing below writes the foreground itself.
        assert_eq!(decode(&[Order::Mix(2)], 2, 1, 8), [0xFF, 0xFF]);
    }

    #[test]
    fn fom_selects_fill_or_mix_per_bit() {
        let orders = [
            Order::Copy(vec![vec![1], vec![2], vec![3], vec![4]]),
            Order::SetMix(vec![0x10], 0),
            Order::Fom(vec![true, false, false, true]),
        ];
        let out = decode(
            &[
                orders[0].clone(),
                Order::FomSet(vec![0x10], vec![true, false, false, true]),
            ],
            4,
            2,
            8,
        );
        assert_eq!(out, [0x11, 2, 3, 0x14, 1, 2, 3, 4]);
        // First row, no row below: bits pick mix or zero.
        assert_eq!(
            decode(&[Order::Fom(vec![true, false, true])], 3, 1, 8),
            [0xFF, 0, 0xFF]
        );
        // A mask byte spans eight pixels; the ninth reads a new one.
        let bits: Vec<bool> = (0..9).map(|i| i == 8).collect();
        assert_eq!(
            decode(&[Order::Fom(bits.clone())], 9, 1, 8),
            expect(&[Order::Fom(bits)], 9, 1, 1)
        );
        // Special FgBg orders carry their own mask.
        assert_eq!(
            decode(&[Order::Special1], 8, 1, 8),
            [0xFF, 0xFF, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            decode(&[Order::Special2], 8, 1, 8),
            [0xFF, 0, 0xFF, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn colour_copy_white_black_and_bicolour() {
        let orders = [
            Order::Colour(vec![9, 8], 2),
            Order::White,
            Order::Black,
            Order::Bicolour(vec![1, 1], vec![2, 2], 2),
        ];
        let out = decode(&orders, 4, 2, 16);
        assert_eq!(out, [1, 1, 2, 2, 1, 1, 2, 2, 9, 8, 9, 8, 0xFF, 0xFF, 0, 0]);
        assert_eq!(out, expect(&orders, 4, 2, 2));
    }

    #[test]
    fn bicolour_continues_a_pair_across_rows() {
        let orders = [Order::Bicolour(vec![1], vec![2], 3)];
        assert_eq!(decode(&orders, 3, 2, 8), [2, 1, 2, 1, 2, 1]);
        assert_eq!(decode(&orders, 3, 2, 8), expect(&orders, 3, 2, 1));
    }

    #[test]
    fn extended_and_mega_counts_decode() {
        let orders = [Order::Colour(vec![3], 40), Order::Fill(300), Order::Mix(2)];
        let out = decode(&orders, 20, 20, 8);
        assert_eq!(out, expect(&orders, 20, 20, 1));
        // 40 coloured pixels, then 300 copies of the row below (all 3s).
        assert_eq!(out.iter().filter(|&&b| b == 3).count(), 340);
        // A run longer than the tile stops at the last pixel.
        let orders = [Order::Colour(vec![3], 500)];
        assert_eq!(decode(&orders, 4, 4, 8), [3u8; 16]);
    }

    #[test]
    fn an_undefined_order_ends_the_tile_with_one_fault() {
        // CH-15: MS-RDPBCGR 3.1.9 defines no order for these codes, and the
        // decoder used to skip one pixel per pixel of the run with a warning
        // each (`F5 FF FF` was 65,535 lines). It is a malformed stream: one
        // fault, and the tile as decoded so far. The decoder writes no line
        // of its own: the bitmap path writes the fault's, as one of its
        // message's bounded lines (BUG-006).
        for (order, at) in [
            (&[0xA1u8][..], 2),
            (&[0xF5, 0xFF, 0xFF], 4),
            (&[0xFB], 2),
            (&[0xFC], 2),
            (&[0xFF], 2),
        ] {
            test_log::install();
            let mut stream = vec![0x81, 7];
            stream.extend_from_slice(order);
            stream.extend_from_slice(&[0x81, 8]);
            let fault = Fault::UndefinedOrder { code: order[0], at };
            assert_eq!(
                decode_tile(&stream, 6, 1, 8),
                (vec![7, 0, 0, 0, 0, 0], Some(fault)),
                "{order:02x?}"
            );
            assert_eq!(decompress(&stream, 6, 1, 8), [7, 0, 0, 0, 0, 0]);
            assert_eq!(test_log::records(), [], "{order:02x?}");
        }
    }

    #[test]
    fn a_tile_past_the_cap_is_refused_with_its_fault() {
        test_log::install();
        for (bpp, width) in [(32, MAX_TILE_BYTES / 4 + 1), (8, MAX_TILE_BYTES + 1)] {
            let fault = Fault::TooLarge {
                bpp,
                width,
                height: 1,
            };
            assert_eq!(decode_tile(&[0x10], width, 1, bpp), (vec![], Some(fault)));
        }
        // An unsupported depth or an empty tile is no fault of the stream.
        assert_eq!(decode_tile(&[0x81, 7], 1, 1, 12), (vec![], None));
        assert_eq!(decode_tile(&[0x81, 7], 0, 1, 8), (vec![], None));
        assert_eq!(decode_tile(&[0x81, 7], 1, 1, 8), (vec![7], None));
        assert_eq!(test_log::records(), []);
    }

    /// Each fault's line is the decoder's as it was, under this module's
    /// target, and a message writes the first `LINES_A_KIND` of a kind.
    #[test]
    fn a_fault_says_its_line_within_the_messages_bound() {
        use crate::core::lines::LINES_A_KIND;
        test_log::install();
        let mut lines = PerMessage::default();
        for _ in 0..=LINES_A_KIND {
            Fault::TooLarge {
                bpp: 32,
                width: 65535,
                height: 65535,
            }
            .say(&mut lines);
        }
        Fault::TooLarge {
            bpp: 16,
            width: 4096,
            height: 4097,
        }
        .say(&mut lines);
        Fault::UndefinedOrder { code: 0xFB, at: 2 }.say(&mut lines);
        lines.finish("bitmap");
        let written = test_log::records();
        assert_eq!(written.len(), 18, "{written:?}");
        assert_eq!(
            written[0],
            (
                log::Level::Warn,
                "[rle] planar tile 65535x65535 exceeds 33554432 bytes, dropping".to_owned()
            )
        );
        assert_eq!(
            written[16].1,
            "[rle] undefined order code 0xfb at byte 2, keeping the tile as decoded so far"
        );
        assert_eq!(
            written[17],
            (
                log::Level::Warn,
                "[bitmap] 2 more RLE tile too large lines in this message, not written".to_owned()
            ),
            "the 17th and the 16-bpp one were counted"
        );
        assert!(test_log::targets()
            .iter()
            .all(|t| t == "remo_core::core::rle"));
    }

    #[test]
    fn a_background_run_after_the_first_line_inserts_no_foreground_pixel() {
        // CH-16: RleDecompress (MS-RDPBCGR 3.1.9) clears fInsertFgPel when
        // the cursor first leaves the first scanline, so a run crossing from
        // row 0 into row 1 followed by another run inserts nothing there.
        assert_eq!(decompress(&[0x03, 0x01], 2, 2, 8), [0, 0, 0, 0]);
        // Within the first line the insertion still happens: the second run
        // starts with the foreground (mix) pixel.
        assert_eq!(decompress(&[0x01, 0x02], 4, 1, 8), [0, 0xFF, 0, 0]);
    }

    #[test]
    fn truncated_streams_return_what_was_decoded() {
        // Copy with fewer pixels than announced.
        assert_eq!(decompress(&[0x83, 1, 2], 3, 1, 8), [1, 2, 0]);
        // The same at 16 bpp, where the stream stops in the middle of a
        // pixel: the whole ones are kept and the half one is not a pixel.
        assert_eq!(decompress(&[0x83, 1, 2, 3], 3, 1, 16), [1, 2, 0, 0, 0, 0]);
        // Extended count byte missing.
        assert_eq!(decompress(&[0x81, 5, 0x60], 2, 1, 8), [5, 0]);
        // Mega count with only one length byte.
        assert_eq!(decompress(&[0x81, 5, 0xF4, 0x01], 2, 1, 8), [5, 0]);
        // Colour, set-mix, fom-set and bicolour missing their pixel values.
        assert_eq!(decompress(&[0x61], 1, 1, 16), [0, 0]);
        assert_eq!(decompress(&[0xC1, 0xAA], 1, 1, 16), [0, 0]);
        assert_eq!(decompress(&[0xD1, 0xAA], 1, 1, 16), [0, 0]);
        assert_eq!(decompress(&[0xE1, 1, 1, 2], 2, 1, 16), [0, 0, 0, 0]);
        // Foreground/background mask byte missing.
        assert_eq!(
            decompress(&[0x81, 5, 0x41], 9, 1, 8),
            [5, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn planar_round_trip_against_the_encoder() {
        let (w, h) = (5, 3);
        let bgra = enc::synthetic_pixels(w * h * 4, 1);
        assert_eq!(
            decompress(&enc::encode_planar(&bgra, w, h, false), w, h, 32),
            bgra
        );
    }

    #[test]
    fn rle_decompress_32bpp_rejects_huge_dimensions() {
        assert!(decompress(&[0x10], 65535, 65535, 32).is_empty());
    }

    #[test]
    fn tile_len_caps_and_checks_overflow() {
        assert_eq!(tile_len(2, 3, 4), Some(24));
        assert_eq!(tile_len(0, 65535, 4), Some(0));
        assert_eq!(tile_len(MAX_TILE_BYTES / 4, 1, 4), Some(MAX_TILE_BYTES));
        assert_eq!(tile_len(MAX_TILE_BYTES / 4 + 1, 1, 4), None);
        assert_eq!(tile_len(65535, 65535, 4), None);
        assert_eq!(tile_len(usize::MAX, 2, 4), None);
        assert_eq!(tile_len(usize::MAX / 2, usize::MAX / 2, 1), None);
    }
}
