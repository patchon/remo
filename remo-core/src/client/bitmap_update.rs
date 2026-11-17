//! The bitmap rectangles a server paints the desktop with.
//!
//! `parse_bitmap_update` reads a TS_UPDATE_BITMAP_DATA body, reached from the
//! slow path as an Update PDU and from the fast path as
//! FASTPATH_UPDATETYPE_BITMAP, `flip_bitmap_data` turns the bottom-up,
//! padded rows of an uncompressed rectangle the right way up, and `painted`
//! says what of a rect's bitmap lies inside its destination, which is all
//! that is handed on. The surface
//! commands share the flip, as `flip_vertical` for their packed rows, and the
//! size cap.

use crate::bitmap::{Bitmap, BitmapCodecs, Painted};
use crate::core::io::*;
use crate::core::lines::{log_per_message, PerMessage};
use crate::core::rle;

pub(super) const BITMAP_COMPRESSION: u16 = 0x0001;
pub(super) const NO_BITMAP_COMPRESSION_HDR: u16 = 0x0400;

/// The fixed part of one TS_BITMAP_DATA: nine `UINT16` fields.
const TS_BITMAP_DATA_HEADER: usize = 18;

/// Largest pixel buffer a single bitmap or surface command may ask for.
/// Dimensions arrive from the peer as u16 pairs, so without a cap one PDU
/// can request a 16 GiB allocation (and overflow `usize` on wasm32).
pub(super) const MAX_BITMAP_BYTES: usize = 32 * 1024 * 1024;

/// The pixel bytes the bitmap rects of one message may decode to, together:
/// one repaint of the largest desktop this client asks for, 8192 x 8192 at
/// 32 bpp (8192 is the side `nearest_legal_size` and grd hold a monitor
/// to). `MAX_BITMAP_BYTES` bounds one rect, but nothing bounded how many: a
/// 32 KB fast-path PDU of 1,819 zero-length RLE rects of 4096 x 2048 asked
/// for 57 GiB, and a reassembled 4 MiB SURFCMDS chain of NSCodec commands
/// with empty planes more (audit 2026-10-22, BUG-010).
pub(super) const MAX_UPDATE_BYTES: usize = 8192 * 8192 * 4;

/// What is left of [`MAX_UPDATE_BYTES`] for one message of the server's:
/// every bitmap update and surface command of a fast-path PDU shares one,
/// and so does every slow-path Update PDU of one I/O channel indication,
/// which carries as many as fit (MS-RDPBCGR 2.2.8.1.1.1.1): a budget an
/// Update PDU let 40-byte PDUs of one zero-length RLE rect of 4096 x 2048
/// ask some 38 GiB of one 64 KiB indication, all of it held before the
/// first was handed out (Q2-08 of docs/audit/2026-11-06-release-review/).
/// Each rect is charged with its decoded size before it is decoded, so the
/// allocation never happens; a rect past the budget is skipped, its bytes
/// still walked over, and [`finish`] says once how many were lost. A rect
/// past `MAX_BITMAP_BYTES` is not charged, since its decoder refuses it
/// unallocated. The NSCodec path's peak is twice its charge, the decode and
/// then the flip.
///
/// The message is also the one whose lines are bounded (CLAUDE.md, Logging
/// conventions; BUG-006): a line written for a rect, a surface command or
/// an update of it goes through [`lines`], and [`finish`] counts the rest.
///
/// [`finish`]: UpdateBudget::finish
/// [`lines`]: UpdateBudget::lines
pub(crate) struct UpdateBudget {
    left: usize,
    dropped: usize,
    lines: PerMessage,
    /// Whether the message painted anything, and the codecs of what it
    /// painted ([`picture`](Self::picture)).
    painted: bool,
    codecs: BitmapCodecs,
}

impl UpdateBudget {
    pub(crate) fn new() -> Self {
        Self::with(MAX_UPDATE_BYTES)
    }

    /// A budget of `bytes`, for tests that need it small.
    pub(crate) fn with(bytes: usize) -> Self {
        Self {
            left: bytes,
            dropped: 0,
            lines: PerMessage::default(),
            painted: false,
            codecs: BitmapCodecs::default(),
        }
    }

    /// A rect of the message, decoded in `codec`, goes on to the frontend.
    pub(super) fn painted(&mut self, codec: BitmapCodecs) {
        self.painted = true;
        self.codecs.insert(codec);
    }

    /// The message as the one picture it is, once it has painted anything:
    /// the legacy path names no frame a frontend could count by, so a
    /// message of the server's is the unit ([`Painted`]).
    pub(crate) fn picture(&self) -> Option<Painted> {
        self.painted.then(|| Painted::one(self.codecs))
    }

    /// How many lines of each kind this message has written so far, which
    /// every line for one of its elements is admitted by.
    pub(crate) fn lines(&mut self) -> &mut PerMessage {
        &mut self.lines
    }

    /// Charge a `width` x `height` rect at `bytes_per_pixel` before it is
    /// decoded: `true` when it may be.
    pub(super) fn take(&mut self, width: u16, height: u16, bytes_per_pixel: usize) -> bool {
        let bytes = usize::from(width)
            .checked_mul(usize::from(height))
            .and_then(|n| n.checked_mul(bytes_per_pixel));
        match bytes {
            Some(bytes) if bytes > MAX_BITMAP_BYTES => true,
            Some(bytes) if bytes <= self.left => {
                self.left -= bytes;
                true
            }
            _ => {
                self.dropped += 1;
                false
            }
        }
    }

    /// The end of the message: one warning if the budget bit, naming how
    /// many rects it cost, and one line for each kind of line past its
    /// bound, counting the ones not written.
    pub(crate) fn finish(mut self) {
        if self.dropped > 0 {
            log::warn!(
                "[bitmap] {} rects of one message dropped: they would decode past the {} bytes \
                 one message may",
                self.dropped,
                MAX_UPDATE_BYTES
            );
        }
        self.lines.finish("bitmap");
    }

    #[cfg(test)]
    pub(crate) fn dropped(&self) -> usize {
        self.dropped
    }
}

/// The rects of a TS_UPDATE_BITMAP_DATA (MS-RDPBCGR 2.2.9.1.1.3.1.2.1)
/// from its numberRectangles at `pos` on, each a TS_BITMAP_DATA
/// (2.2.9.1.1.3.1.2.2), as far as the bytes hold whole ones. A rect the
/// client cannot paint is skipped with a line under `budget`'s bound.
pub(super) fn parse_bitmap_update(
    data: &[u8],
    pos: &mut usize,
    budget: &mut UpdateBudget,
) -> Vec<Bitmap> {
    if *pos + 2 > data.len() {
        return vec![];
    }
    let n_rects = read_u16_le(data, pos) as usize;
    // `numberRectangles` is the server's word; reserve only what the bytes
    // that arrived can hold (CH-33).
    let room = data.len().saturating_sub(*pos) / TS_BITMAP_DATA_HEADER;
    let mut bitmaps = Vec::with_capacity(n_rects.min(room));

    for _ in 0..n_rects {
        if *pos + TS_BITMAP_DATA_HEADER > data.len() {
            break;
        }
        // MS-RDPBCGR 2.2.9.1.1.3.1.2.2: every field of TS_BITMAP_DATA is a
        // UINT16, so the rect and the extents keep their own type here and
        // widen where they are used -- as pixel counts for the decoders,
        // as the signed coordinates `Bitmap` carries for the frontend.
        let dest_left = read_u16_le(data, pos);
        let dest_top = read_u16_le(data, pos);
        let dest_right = read_u16_le(data, pos);
        let dest_bottom = read_u16_le(data, pos);
        let width = read_u16_le(data, pos);
        let height = read_u16_le(data, pos);
        let bpp = read_u16_le(data, pos);
        let flags = read_u16_le(data, pos);
        let bitmap_len = read_u16_le(data, pos) as usize;

        // `*pos <= data.len()` after the header check above.
        if bitmap_len > data.len() - *pos {
            log_per_message!(
                budget.lines(),
                Warn,
                "bitmap rect past its update",
                "[bitmap] bitmap_len={} exceeds remaining data, breaking",
                bitmap_len
            );
            break;
        }
        let raw = &data[*pos..*pos + bitmap_len];
        *pos += bitmap_len;
        let dest = Dest {
            left: dest_left,
            top: dest_top,
            right: dest_right,
            bottom: dest_bottom,
        };
        let (shown, dest_fault) = painted(dest, width, height);
        if shown.is_empty() {
            // An inverted destination, said here and never decoded, or a
            // bitmap of no pixels, which decodes to nothing (BR-1).
            if let Some(fault) = dest_fault {
                fault.say(budget.lines());
            }
            continue;
        }
        let bytes_per_pixel = usize::from(bpp).div_ceil(8);
        if !budget.take(width, height, bytes_per_pixel) {
            continue;
        }

        // A compressed bitmap of 32 bits a pixel is RDP 6.0's planar codec,
        // one of fewer Interleaved RLE (MS-RDPBCGR 2.2.9.1.1.3.1.2.2).
        let codec = match (flags & BITMAP_COMPRESSION != 0, bpp) {
            (false, _) => BitmapCodecs::UNCOMPRESSED,
            (true, 32) => BitmapCodecs::PLANAR,
            (true, _) => BitmapCodecs::RLE,
        };
        let pixel_data = if flags & BITMAP_COMPRESSION != 0 {
            let compressed = if flags & NO_BITMAP_COMPRESSION_HDR == 0 && raw.len() >= 8 {
                // Parse TS_CD_HEADER: cbCompFirstRowSize(2) + cbCompMainBodySize(2) +
                //                     cbScanWidth(2) + cbUncompressedSize(2)
                let cb_main = u16::from_le_bytes([raw[2], raw[3]]) as usize;
                let end = 8 + cb_main.min(raw.len() - 8);
                &raw[8..end]
            } else {
                raw
            };
            let (pixels, fault) = rle::decode_tile(
                compressed,
                usize::from(width),
                usize::from(height),
                usize::from(bpp),
            );
            if let Some(fault) = fault {
                fault.say(budget.lines());
            }
            pixels
        } else {
            // Bottom-up rows, each padded to four bytes (2.2.9.1.1.3.1.2.2).
            match flip_bitmap_data(
                raw,
                usize::from(width),
                usize::from(height),
                usize::from(bpp),
            ) {
                Ok(pixels) => pixels,
                Err(fault) => {
                    fault.say(budget.lines());
                    continue;
                }
            }
        };
        if pixel_data.is_empty() {
            // An RLE tile refused, its fault said above, one of a depth
            // not decoded, or no pixels at all: nothing to paint, and no
            // buffer sized by the header alone (BR-1).
            continue;
        }
        // Both decoders give the whole bitmap top row first, `width`
        // pixels a row; the frontend gets what of it is painted (BUG-053).
        let pixel_data = top_left(
            pixel_data,
            usize::from(width) * bytes_per_pixel,
            usize::from(shown.width) * bytes_per_pixel,
            usize::from(shown.height),
        );
        if let Some(fault) = dest_fault {
            fault.say(budget.lines());
        }

        budget.painted(codec);
        bitmaps.push(Bitmap {
            dest_left: i32::from(dest_left),
            dest_top: i32::from(dest_top),
            // What is painted lies inside the destination, so its right
            // and bottom are at most destRight's and destBottom's.
            dest_right: i32::from(dest_left) + i32::from(shown.width) - 1,
            dest_bottom: i32::from(dest_top) + i32::from(shown.height) - 1,
            width: i32::from(shown.width),
            height: i32::from(shown.height),
            bits_per_pixel: i32::from(bpp),
            data: pixel_data,
        });
    }

    bitmaps
}

/// A TS_BITMAP_DATA's destination rectangle as the wire gives it
/// (MS-RDPBCGR 2.2.9.1.1.3.1.2.2): destLeft, destTop, and destRight and
/// destBottom, which are inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Dest {
    pub(super) left: u16,
    pub(super) top: u16,
    pub(super) right: u16,
    pub(super) bottom: u16,
}

/// A size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Extent {
    pub(super) width: u16,
    pub(super) height: u16,
}

impl Extent {
    const NONE: Extent = Extent {
        width: 0,
        height: 0,
    };

    /// No pixel.
    pub(super) fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// What of a TS_BITMAP_DATA's bitmap is painted, and the fault of its
/// destination when it is not simply the destination.
///
/// MS-RDPBCGR 2.2.9.1.1.3.1.2.2 gives a rect two sizes: the destination
/// rectangle, destLeft to destRight and destTop to destBottom with the
/// right and bottom "inclusive", and the width and height of the bitmap,
/// which a server may round up so its compressor has whole blocks (xrdp
/// sends a multiple of four). The bitmap's top-left pixel is the
/// destination's, and what is painted is what of the bitmap lies inside
/// the destination: the top-left `min(destination, bitmap)` pixels each
/// way. FreeRDP 3.32.2 paints the destination's size from the bitmap's
/// corner (`gdi_Bitmap_Paint`, libfreerdp/gdi/graphics.c, after
/// `Bitmap_SetRectangle` in `gdi_bitmap_update`), and rdesktop
/// (`process_bitmap_data`, `ui_paint_bitmap`) the destination's size,
/// which Xlib's `XPutImage` cuts to the image.
///
/// The server sends all six numbers, so:
/// - a destination whose right is left of its left or whose bottom is
///   above its top holds no pixel: nothing is painted, and the fault is
///   [`DestFault::Inverted`]. FreeRDP paints nothing of it either.
/// - a destination larger than the bitmap names pixels that were not
///   sent: the bitmap is painted, and the fault is
///   [`DestFault::PastBitmap`]. FreeRDP refuses such a rect and the update
///   with it (`adjust_src_coordinates`, libfreerdp/gdi/bitmap.c); a
///   picture of what was sent is the better repaint.
/// - a bitmap of no pixels paints nothing and is no fault of the
///   destination.
pub(super) fn painted(dest: Dest, width: u16, height: u16) -> (Extent, Option<DestFault>) {
    if dest.right < dest.left || dest.bottom < dest.top {
        return (Extent::NONE, Some(DestFault::Inverted(dest)));
    }
    let bitmap = Extent { width, height };
    if bitmap.is_empty() {
        return (Extent::NONE, None);
    }
    // destRight 65535 under destLeft 0 is 65,536 wide, one past a u16; the
    // bitmap is at most 65,535, so saturating changes no minimum.
    let shown = Extent {
        width: (dest.right - dest.left).saturating_add(1).min(width),
        height: (dest.bottom - dest.top).saturating_add(1).min(height),
    };
    let dest_width = u32::from(dest.right - dest.left) + 1;
    let dest_height = u32::from(dest.bottom - dest.top) + 1;
    let fault = (dest_width > u32::from(width) || dest_height > u32::from(height)).then_some(
        DestFault::PastBitmap {
            dest_width,
            dest_height,
            bitmap,
            shown,
        },
    );
    (shown, fault)
}

/// Why [`painted`] did not paint a rect's destination as it is. Returned
/// rather than logged, so that the caller writes it under the line bound
/// of the message the rect came in (BUG-006).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DestFault {
    /// destRight is left of destLeft or destBottom above destTop: nothing
    /// is painted.
    Inverted(Dest),
    /// The destination, up to 65,536 pixels each way, is larger than the
    /// bitmap on an axis: `shown`, the bitmap, is painted.
    PastBitmap {
        dest_width: u32,
        dest_height: u32,
        bitmap: Extent,
        shown: Extent,
    },
}

impl DestFault {
    /// Write this fault's line, as one of the message's that `lines` holds
    /// to its bound, each fault its own kind.
    pub(super) fn say(self, lines: &mut PerMessage) {
        match self {
            DestFault::Inverted(dest) => log_per_message!(
                lines,
                Warn,
                "bitmap rect with an inverted destination",
                "[bitmap] destination {},{} to {},{} is inverted, dropping",
                dest.left,
                dest.top,
                dest.right,
                dest.bottom
            ),
            DestFault::PastBitmap {
                dest_width,
                dest_height,
                bitmap,
                shown,
            } => log_per_message!(
                lines,
                Warn,
                "bitmap rect smaller than its destination",
                "[bitmap] destination {dest_width}x{dest_height} is larger than its {}x{} bitmap, \
                 painting {}x{}",
                bitmap.width,
                bitmap.height,
                shown.width,
                shown.height
            ),
        }
    }
}

/// The first `keep` bytes of each of the first `rows` rows of `pixels`,
/// whose rows are `stride` bytes, packed top row first: a decoded bitmap
/// cut to what [`painted`] paints, in place. A bitmap painted whole is
/// handed back as it is.
fn top_left(mut pixels: Vec<u8>, stride: usize, keep: usize, rows: usize) -> Vec<u8> {
    // A decoder's picture holds every row of the bitmap; held to what
    // `pixels` holds all the same, no range below passes its end.
    let keep = keep.min(stride);
    let rows = rows.min(pixels.len().checked_div(stride).unwrap_or(0));
    if keep < stride {
        for row in 1..rows {
            // Each row moves up to where the kept rows before it end,
            // never past where it starts.
            let from = row * stride;
            pixels.copy_within(from..from + keep, row * keep);
        }
    }
    pixels.truncate(keep * rows);
    pixels
}

/// Why [`flip_rows`] refused a rect: nothing of it is painted. Returned
/// rather than logged, so that the caller writes it under the line bound
/// of the message the rect came in (BUG-006).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FlipFault {
    /// The rect's `total` bytes would pass [`MAX_BITMAP_BYTES`].
    TooLarge { total: usize },
    /// `have` bytes cannot fill every row of the rect.
    Short {
        have: usize,
        width: usize,
        height: usize,
        bpp: usize,
    },
}

impl FlipFault {
    /// Write this refusal's line, as one of the message's that `lines`
    /// holds to its bound. Both refusals are one kind, whichever path the
    /// rect came by.
    pub(super) fn say(self, lines: &mut PerMessage) {
        const KIND: &str = "uncompressed rect refused";
        match self {
            FlipFault::TooLarge { total } => log_per_message!(
                lines,
                Warn,
                KIND,
                "flip_vertical: suspiciously large total={total}, skipping"
            ),
            FlipFault::Short {
                have,
                width,
                height,
                bpp,
            } => log_per_message!(
                lines,
                Warn,
                KIND,
                "[bitmap] {have} bytes cannot fill a {width}x{height} {bpp}-bpp rect, dropping"
            ),
        }
    }
}

/// A TS_BITMAP_DATA's uncompressed bitmapDataStream top row first, its row
/// padding dropped. MS-RDPBCGR 2.2.9.1.1.3.1.2.2: "Uncompressed bitmap
/// data is formatted as a bottom-up, left-to-right series of pixels. Each
/// pixel is a whole number of bytes. Each row contains a multiple of four
/// bytes (including up to three bytes of padding, as necessary)."
/// bitmapLength counts that padding, so `data` must hold every padded row,
/// the last one's included (BUG-052). Refused as [`flip_rows`] refuses.
pub(super) fn flip_bitmap_data(
    data: &[u8],
    width: usize,
    height: usize,
    bpp: usize,
) -> Result<Vec<u8>, FlipFault> {
    flip_rows(data, width, height, bpp, Rows::Padded)
}

/// Bottom-up rows with nothing between them top row first: a Surface Bits
/// command's uncompressed TS_BITMAP_DATA_EX (MS-RDPBCGR 2.2.9.2.1.1, which
/// states no padding) and the NSCodec decoder's output. Refused as
/// [`flip_rows`] refuses.
pub(super) fn flip_vertical(
    data: &[u8],
    width: usize,
    height: usize,
    bpp: usize,
) -> Result<Vec<u8>, FlipFault> {
    flip_rows(data, width, height, bpp, Rows::Packed)
}

/// How the rows of an uncompressed bitmap lie in what the server sent.
#[derive(Debug, Clone, Copy)]
enum Rows {
    /// Each row starts where the one before ends.
    Packed,
    /// Each row is padded to a multiple of four bytes (MS-RDPBCGR
    /// 2.2.9.1.1.3.1.2.2).
    Padded,
}

impl Rows {
    /// The bytes from one row's start to the next's, for a row of `pixels`
    /// bytes of pixels; `None` past `usize`.
    fn stride(self, pixels: usize) -> Option<usize> {
        match self {
            Rows::Packed => Some(pixels),
            Rows::Padded => pixels.checked_next_multiple_of(4),
        }
    }
}

/// The `height` bottom-up rows of `data`, each `width` pixels at `bpp` and
/// laid out as `rows` says, top row first and packed, or the fault when
/// the pixels would pass [`MAX_BITMAP_BYTES`] or `data` does not hold every
/// row: the output is never sized by the header beyond what `data` fills
/// (BR-1). Bytes past the last row are ignored; a rect of no pixels is
/// empty.
fn flip_rows(
    data: &[u8],
    width: usize,
    height: usize,
    bpp: usize,
    rows: Rows,
) -> Result<Vec<u8>, FlipFault> {
    let row = width.saturating_mul(bpp.div_ceil(8));
    let total = row.saturating_mul(height);
    if total > MAX_BITMAP_BYTES {
        return Err(FlipFault::TooLarge { total });
    }
    if total == 0 {
        return Ok(vec![]);
    }
    // Every row as sent, the last one's padding included. A span past
    // `usize` is more than any `data` holds, so short too.
    let sent = rows.stride(row).and_then(|stride| {
        let span = stride.checked_mul(height)?;
        Some((stride, data.get(..span)?))
    });
    let Some((stride, sent)) = sent else {
        return Err(FlipFault::Short {
            have: data.len(),
            width,
            height,
            bpp,
        });
    };
    // A row at a time, each one copy: collected byte by byte from a
    // flattened iterator, a 1280x800 32-bpp picture took 3.1 ms to make
    // where it now takes 0.3 (PERF-002, benches/legacy_bitmap.rs).
    let mut out = Vec::with_capacity(total);
    for one in sent.rchunks_exact(stride) {
        // Every chunk is `stride` long, never shorter than `row`.
        out.extend_from_slice(one.get(..row).unwrap_or_default());
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::client::tests::u16s;
    use proptest::prelude::*;

    /// One TS_BITMAP_DATA (MS-RDPBCGR 2.2.9.1.1.3.1.2.2).
    pub(crate) fn rect(width: u16, height: u16, bpp: u16, flags: u16, data: &[u8]) -> Vec<u8> {
        let mut r = u16s(&[
            10,
            20,
            10 + width - 1,
            20 + height - 1,
            width,
            height,
            bpp,
            flags,
            data.len() as u16,
        ]);
        r.extend_from_slice(data);
        r
    }

    /// A TS_UPDATE_BITMAP_DATA body: numberRectangles then the rects.
    pub(crate) fn bitmap_update(rects: &[Vec<u8>]) -> Vec<u8> {
        let mut body = u16s(&[rects.len() as u16]);
        for r in rects {
            body.extend_from_slice(r);
        }
        body
    }

    pub(crate) const TWO_BY_TWO_32BPP: [u8; 16] = [
        1, 2, 3, 4, 5, 6, 7, 8, // bottom row (stored first)
        9, 10, 11, 12, 13, 14, 15, 16, // top row
    ];

    #[test]
    fn uncompressed_bitmaps_are_flipped_top_down() {
        let data = bitmap_update(&[rect(2, 2, 32, 0, &TWO_BY_TWO_32BPP)]);
        let mut pos = 0;
        let bitmaps = parse_bitmap_update(&data, &mut pos, &mut UpdateBudget::new());
        assert_eq!(pos, data.len());
        assert_eq!(bitmaps.len(), 1);
        let b = &bitmaps[0];
        assert_eq!(
            (b.dest_left, b.dest_top, b.dest_right, b.dest_bottom),
            (10, 20, 11, 21)
        );
        assert_eq!((b.width, b.height, b.bits_per_pixel), (2, 2, 32));
        assert_eq!(
            b.data,
            [9, 10, 11, 12, 13, 14, 15, 16, 1, 2, 3, 4, 5, 6, 7, 8]
        );
    }

    #[test]
    fn a_flag_outside_the_spec_does_not_skip_the_flip() {
        // CH-40: TS_BITMAP_DATA's flags are BITMAP_COMPRESSION and
        // NO_BITMAP_COMPRESSION_HDR (MS-RDPBCGR 2.2.9.1.1.3.1.2.2). 0x8000
        // is none of them and once passed the rect on raw, unflipped and
        // unchecked; an unknown bit is now ignored.
        let data = bitmap_update(&[rect(2, 2, 32, 0x8000, &TWO_BY_TWO_32BPP)]);
        let bitmaps = parse_bitmap_update(&data, &mut 0, &mut UpdateBudget::new());
        assert_eq!(
            bitmaps[0].data,
            [9, 10, 11, 12, 13, 14, 15, 16, 1, 2, 3, 4, 5, 6, 7, 8]
        );
    }

    #[test]
    fn an_uncompressed_rect_its_data_does_not_fill_is_dropped() {
        // BR-1: the header's size is the server's word; 18 bytes under an
        // 8192x8192 header must not become a buffer of that size (the
        // flip's 32 MiB cap stopped this one, not the one below it).
        let big = rect(8192, 8192, 32, 0, &[0xAB; 18]);
        let capped = rect(4096, 2048, 32, 0, &[0xAB; 18]);
        let short = rect(2, 2, 32, 0, &TWO_BY_TWO_32BPP[..15]);
        let good = rect(2, 2, 32, 0, &TWO_BY_TWO_32BPP);
        let data = bitmap_update(&[big, capped, short, good]);
        let mut pos = 0;
        let bitmaps = parse_bitmap_update(&data, &mut pos, &mut UpdateBudget::new());
        assert_eq!(pos, data.len());
        assert_eq!(bitmaps.len(), 1);
        assert_eq!(bitmaps[0].data.len(), 16);
    }

    /// An uncompressed bitmapDataStream laid out as MS-RDPBCGR
    /// 2.2.9.1.1.3.1.2.2 says: `rows`, top row first and each `width` whole
    /// pixels, sent bottom-up, each followed by `pad` up to a multiple of
    /// four bytes.
    pub(crate) fn padded_stream(rows: &[Vec<u8>], pad: u8) -> Vec<u8> {
        rows.iter()
            .rev()
            .flat_map(|row| {
                let mut sent = row.clone();
                sent.resize(row.len().next_multiple_of(4), pad);
                sent
            })
            .collect()
    }

    /// `n` bytes counting up from `from`: a row of pixels no two alike.
    pub(crate) fn seq(from: usize, n: usize) -> Vec<u8> {
        (from..from + n).map(|b| b as u8).collect()
    }

    /// BUG-052: 2.2.9.1.1.3.1.2.2 says of an uncompressed bitmapDataStream
    /// "Each row contains a multiple of four bytes (including up to three
    /// bytes of padding, as necessary)". The flip stepped a row by its
    /// pixels alone, so in a rect whose row of pixels is not a multiple of
    /// four bytes every row after the bottom one started in the padding
    /// before it. Each shape is three rows written out by hand, the padding
    /// 0xEE so a skew shows; 32 bpp never pads.
    #[test]
    fn uncompressed_rows_are_read_past_their_padding() {
        // (width, bpp, bytes of pixels a row, bytes of padding a row)
        let shapes = [
            (1, 8, 1, 3),
            (2, 8, 2, 2),
            (3, 8, 3, 1),
            (5, 8, 5, 3),
            (1, 15, 2, 2),
            (3, 15, 6, 2),
            (1, 16, 2, 2),
            (3, 16, 6, 2),
            (1, 24, 3, 1),
            (2, 24, 6, 2),
            (3, 24, 9, 3),
            (5, 24, 15, 1),
            (1, 32, 4, 0),
            (3, 32, 12, 0),
        ];
        for (width, bpp, row, pad) in shapes {
            let (bottom, middle, top) = (seq(1, row), seq(1 + row, row), seq(1 + 2 * row, row));
            let padding = vec![0xEE; pad];
            let stream = [&bottom[..], &padding, &middle, &padding, &top, &padding].concat();
            let data = bitmap_update(&[rect(width, 3, bpp, 0, &stream)]);
            let mut pos = 0;
            let bitmaps = parse_bitmap_update(&data, &mut pos, &mut UpdateBudget::new());
            assert_eq!(pos, data.len());
            assert_eq!(bitmaps.len(), 1, "{width} wide at {bpp} bpp");
            assert_eq!(
                bitmaps[0].data,
                [top, middle, bottom].concat(),
                "{width} wide at {bpp} bpp"
            );
        }
    }

    /// bitmapLength counts the whole bitmapDataStream (2.2.9.1.1.3.1.2.2),
    /// so a 3x2 rect at 16 bpp is 16 bytes: two rows of 6 and 2 of padding.
    /// Its 12 bytes of pixels alone, or the last row's padding cut short,
    /// cannot be placed row by row, and are refused as any short rect is.
    #[test]
    fn an_uncompressed_rect_without_its_row_padding_is_refused() {
        crate::test_log::install();
        let unpadded = rect(3, 2, 16, 0, &seq(1, 12));
        let cut = rect(
            3,
            2,
            16,
            0,
            &[seq(1, 6), vec![0xEE; 2], seq(7, 6), vec![0xEE]].concat(),
        );
        let whole = rect(3, 2, 16, 0, &padded_stream(&[seq(7, 6), seq(1, 6)], 0xEE));
        let data = bitmap_update(&[unpadded, cut, whole]);
        let mut pos = 0;
        let bitmaps = parse_bitmap_update(&data, &mut pos, &mut UpdateBudget::new());
        assert_eq!(pos, data.len());
        assert_eq!(bitmaps.len(), 1);
        assert_eq!(bitmaps[0].data, [seq(7, 6), seq(1, 6)].concat());
        assert_eq!(
            crate::test_log::records_above_trace(),
            [
                (
                    log::Level::Warn,
                    "[bitmap] 12 bytes cannot fill a 3x2 16-bpp rect, dropping".to_owned()
                ),
                (
                    log::Level::Warn,
                    "[bitmap] 15 bytes cannot fill a 3x2 16-bpp rect, dropping".to_owned()
                ),
            ]
        );
    }

    /// One TS_BITMAP_DATA (MS-RDPBCGR 2.2.9.1.1.3.1.2.2) whose destination
    /// rectangle, `[destLeft, destTop, destRight, destBottom]` with the
    /// right and bottom inclusive, is `dest` whatever the bitmap's size.
    pub(crate) fn rect_at(
        dest: [u16; 4],
        width: u16,
        height: u16,
        bpp: u16,
        flags: u16,
        data: &[u8],
    ) -> Vec<u8> {
        let mut r = u16s(&dest);
        r.extend_from_slice(&u16s(&[width, height, bpp, flags, data.len() as u16]));
        r.extend_from_slice(data);
        r
    }

    /// The bytes a frontend paints of `bitmap`: its rows, `width` pixels of
    /// `bytes` each, top row first.
    fn rows_of(bitmap: &Bitmap, bytes: usize) -> Vec<Vec<u8>> {
        bitmap
            .data
            .chunks(usize::try_from(bitmap.width).unwrap() * bytes)
            .map(<[u8]>::to_vec)
            .collect()
    }

    /// BUG-053: a TS_BITMAP_DATA's destination rectangle is destLeft to
    /// destRight and destTop to destBottom, both inclusive, and its width
    /// and height are the bitmap's (MS-RDPBCGR 2.2.9.1.1.3.1.2.2), which a
    /// server may round up: xrdp makes the width a multiple of four. The
    /// rect was handed on at the bitmap's size, so up to three columns of
    /// padding were painted past the destination. Each depth's 4x3 bitmap
    /// here is under a destination 1, 2 or 3 wide and 2 high, every pixel
    /// outside it 0xEE, which no pixel inside it is.
    #[test]
    fn a_bitmap_is_painted_inside_its_destination_alone() {
        for (bpp, bytes) in [(8u16, 1usize), (15, 2), (16, 2), (24, 3), (32, 4)] {
            for dest_width in 1..=3u16 {
                let inside = usize::from(dest_width) * bytes;
                // Top row first; 4 pixels make a row a multiple of four
                // bytes at every depth, so no row padding.
                let rows: Vec<Vec<u8>> = (0..3)
                    .map(|r| {
                        let mut row = if r < 2 {
                            seq(1 + r * 16, inside)
                        } else {
                            vec![]
                        };
                        row.resize(4 * bytes, 0xEE);
                        row
                    })
                    .collect();
                let dest = [10, 20, 10 + dest_width - 1, 21];
                let data =
                    bitmap_update(&[rect_at(dest, 4, 3, bpp, 0, &padded_stream(&rows, 0xEE))]);
                let mut pos = 0;
                let bitmaps = parse_bitmap_update(&data, &mut pos, &mut UpdateBudget::new());
                assert_eq!(pos, data.len());
                let b = &bitmaps[0];
                let shape = format!("{dest_width}x2 of 4x3 at {bpp} bpp");
                assert_eq!(
                    (b.dest_left, b.dest_top, b.dest_right, b.dest_bottom),
                    (10, 20, 10 + i32::from(dest_width) - 1, 21),
                    "{shape}"
                );
                assert_eq!((b.width, b.height), (i32::from(dest_width), 2), "{shape}");
                assert_eq!(
                    rows_of(b, bytes),
                    [rows[0][..inside].to_vec(), rows[1][..inside].to_vec()],
                    "{shape}"
                );
            }
        }
    }

    /// The same cut for an RLE tile (MS-RDPBCGR 2.2.9.1.1.3.1.2.4): a 4x2
    /// 16-bpp tile of one colour-image order (3.1.9), bottom row first,
    /// under a 3x2 destination.
    #[test]
    fn a_compressed_bitmap_is_painted_inside_its_destination_alone() {
        let px = |v: u16| v.to_le_bytes().to_vec();
        let bottom = [px(0x0101), px(0x0202), px(0x0303), px(0xEEEE)].concat();
        let top = [px(0x0404), px(0x0505), px(0x0606), px(0xEEEE)].concat();
        let stream = [vec![0x88], bottom.clone(), top.clone()].concat();
        let flags = BITMAP_COMPRESSION | NO_BITMAP_COMPRESSION_HDR;
        let data = bitmap_update(&[rect_at([0, 0, 2, 1], 4, 2, 16, flags, &stream)]);
        let bitmaps = parse_bitmap_update(&data, &mut 0, &mut UpdateBudget::new());
        let b = &bitmaps[0];
        assert_eq!(
            (b.width, b.height, b.dest_right, b.dest_bottom),
            (3, 2, 2, 1)
        );
        assert_eq!(b.data, [&top[..6], &bottom[..6]].concat());
    }

    /// A destination larger than its bitmap names pixels the server did
    /// not send. What the bitmap has is painted at the destination's
    /// corner, the rect's destination made the bitmap's, and one warning
    /// says so; FreeRDP refuses such a rect, ending the update
    /// (`adjust_src_coordinates` in libfreerdp/gdi/bitmap.c).
    #[test]
    fn a_destination_larger_than_its_bitmap_paints_the_bitmap() {
        crate::test_log::install();
        let data = bitmap_update(&[rect_at([5, 6, 10, 9], 2, 2, 32, 0, &TWO_BY_TWO_32BPP)]);
        let mut pos = 0;
        let bitmaps = parse_bitmap_update(&data, &mut pos, &mut UpdateBudget::new());
        assert_eq!(pos, data.len());
        let b = &bitmaps[0];
        assert_eq!(
            (b.dest_left, b.dest_top, b.dest_right, b.dest_bottom),
            (5, 6, 6, 7)
        );
        assert_eq!((b.width, b.height), (2, 2));
        assert_eq!(
            b.data,
            [9, 10, 11, 12, 13, 14, 15, 16, 1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert_eq!(
            crate::test_log::records_above_trace(),
            [(
                log::Level::Warn,
                "[bitmap] destination 6x4 is larger than its 2x2 bitmap, painting 2x2".to_owned()
            )]
        );
    }

    /// A destination whose right is left of its left, or whose bottom is
    /// above its top, holds no pixel: the rect is dropped undecoded, its
    /// bytes walked over, with one warning, and the rect after it is
    /// painted. destRight 65535 under destLeft 0 is a destination 65,536
    /// wide, the widest there is, which the bitmap's 2 columns cut.
    #[test]
    fn an_inverted_destination_is_dropped() {
        crate::test_log::install();
        let left_of = rect_at([11, 20, 10, 21], 2, 2, 32, 0, &TWO_BY_TWO_32BPP);
        let above = rect_at([10, 21, 11, 20], 2, 2, 32, 0, &TWO_BY_TWO_32BPP);
        let widest = rect_at([0, 0, u16::MAX, 1], 2, 2, 32, 0, &TWO_BY_TWO_32BPP);
        let data = bitmap_update(&[left_of, above, widest]);
        let mut pos = 0;
        let bitmaps = parse_bitmap_update(&data, &mut pos, &mut UpdateBudget::new());
        assert_eq!(pos, data.len());
        assert_eq!(bitmaps.len(), 1);
        assert_eq!((bitmaps[0].width, bitmaps[0].dest_right), (2, 1));
        assert_eq!(
            crate::test_log::records_above_trace(),
            [
                (
                    log::Level::Warn,
                    "[bitmap] destination 11,20 to 10,21 is inverted, dropping".to_owned()
                ),
                (
                    log::Level::Warn,
                    "[bitmap] destination 10,21 to 11,20 is inverted, dropping".to_owned()
                ),
                (
                    log::Level::Warn,
                    "[bitmap] destination 65536x2 is larger than its 2x2 bitmap, painting 2x2"
                        .to_owned()
                ),
            ]
        );
    }

    /// The rule alone (MS-RDPBCGR 2.2.9.1.1.3.1.2.2, inclusive right and
    /// bottom): the top-left `min(destination, bitmap)` each way.
    #[test]
    fn painted_is_what_of_the_bitmap_lies_inside_its_destination() {
        let d = |left, top, right, bottom| Dest {
            left,
            top,
            right,
            bottom,
        };
        let e = |width, height| Extent { width, height };
        let past = |dest_width, dest_height, bitmap, shown| {
            Some(DestFault::PastBitmap {
                dest_width,
                dest_height,
                bitmap,
                shown,
            })
        };
        // The destination is the bitmap, or inside it: padding columns as
        // xrdp sends them, and a padding row.
        assert_eq!(painted(d(10, 20, 12, 21), 3, 2), (e(3, 2), None));
        assert_eq!(painted(d(10, 20, 12, 21), 4, 2), (e(3, 2), None));
        assert_eq!(painted(d(10, 20, 12, 21), 4, 3), (e(3, 2), None));
        assert_eq!(painted(d(7, 7, 7, 7), 64, 64), (e(1, 1), None));
        // Larger on either axis or both: the bitmap, said.
        assert_eq!(
            painted(d(0, 0, 9, 0), 4, 1),
            (e(4, 1), past(10, 1, e(4, 1), e(4, 1)))
        );
        assert_eq!(
            painted(d(0, 0, 2, 5), 4, 2),
            (e(3, 2), past(3, 6, e(4, 2), e(3, 2)))
        );
        // The wire's extremes: a destination 65,536 wide is one past any
        // bitmap; one at 65535 is a pixel wide.
        assert_eq!(
            painted(d(0, 0, u16::MAX, u16::MAX), u16::MAX, u16::MAX),
            (
                e(u16::MAX, u16::MAX),
                past(65_536, 65_536, e(u16::MAX, u16::MAX), e(u16::MAX, u16::MAX))
            )
        );
        assert_eq!(
            painted(d(u16::MAX, u16::MAX, u16::MAX, u16::MAX), 64, 64),
            (e(1, 1), None)
        );
        // Inverted either way: nothing.
        for dest in [d(1, 0, 0, 0), d(0, 1, 0, 0), d(u16::MAX, 0, 0, 0)] {
            assert_eq!(
                painted(dest, 4, 4),
                (Extent::NONE, Some(DestFault::Inverted(dest)))
            );
        }
        // A bitmap of no pixels: nothing, and the destination's no fault.
        assert_eq!(painted(d(0, 0, 3, 3), 0, 4), (Extent::NONE, None));
        assert_eq!(painted(d(0, 0, 3, 3), 4, 0), (Extent::NONE, None));
    }

    #[test]
    fn top_left_keeps_the_corner_in_place() {
        let pixels: Vec<u8> = (0..12).collect(); // three rows of four
        assert_eq!(top_left(pixels.clone(), 4, 4, 3), pixels);
        assert_eq!(top_left(pixels.clone(), 4, 3, 2), [0, 1, 2, 4, 5, 6]);
        assert_eq!(top_left(pixels.clone(), 4, 1, 3), [0, 4, 8]);
        assert_eq!(top_left(pixels.clone(), 4, 4, 1), [0, 1, 2, 3]);
        // More rows or bytes than the picture holds take what it holds.
        assert_eq!(top_left(pixels.clone(), 4, 2, 5), [0, 1, 4, 5, 8, 9]);
        assert_eq!(top_left(pixels.clone(), 4, 9, 1), [0, 1, 2, 3]);
        assert!(top_left(pixels, 0, 0, 3).is_empty());
    }

    /// Both destination lines are lines for an element of a message, so
    /// one Bitmap Update writes at most sixteen of each (CLAUDE.md, Logging
    /// conventions; BUG-006).
    #[test]
    fn one_bitmap_update_writes_at_most_sixteen_destination_lines_of_a_kind() {
        crate::test_log::install();
        let inverted = rect_at([1, 0, 0, 0], 1, 1, 32, 0, &[1, 2, 3, 4]);
        let larger = rect_at([0, 0, 1, 0], 1, 1, 32, 0, &[1, 2, 3, 4]);
        let rects: Vec<Vec<u8>> = [inverted, larger]
            .iter()
            .flat_map(|r| std::iter::repeat_n(r.clone(), 40))
            .collect();
        let mut budget = UpdateBudget::new();
        let bitmaps = parse_bitmap_update(&bitmap_update(&rects), &mut 0, &mut budget);
        assert_eq!(bitmaps.len(), 40);
        budget.finish();
        assert_bounded(&[
            Kind {
                starts: "[bitmap] destination 1,0 to 0,0 is inverted",
                target: "remo_core::client::bitmap_update",
                level: log::Level::Warn,
                name: "bitmap rect with an inverted destination",
                sent: 40,
            },
            Kind {
                starts: "[bitmap] destination 2x1 is larger than its 1x1 bitmap",
                target: "remo_core::client::bitmap_update",
                level: log::Level::Warn,
                name: "bitmap rect smaller than its destination",
                sent: 40,
            },
        ]);
    }

    #[test]
    fn the_rect_count_reserves_no_more_than_the_data_can_hold() {
        // CH-33: `numberRectangles` FF FF once reserved 65,535 `Bitmap`s
        // before a single rect was read.
        let bitmaps = parse_bitmap_update(&[0xFF, 0xFF], &mut 0, &mut UpdateBudget::new());
        assert_eq!(bitmaps.capacity(), 0);
        let mut data = bitmap_update(&[rect(1, 1, 32, 0, &[1, 2, 3, 4])]);
        data[..2].copy_from_slice(&u16::MAX.to_le_bytes());
        let bitmaps = parse_bitmap_update(&data, &mut 0, &mut UpdateBudget::new());
        assert_eq!(bitmaps.len(), 1);
        assert!(bitmaps.capacity() <= 1);
    }

    #[test]
    fn compressed_bitmaps_go_through_rle_with_or_without_the_cd_header() {
        // A 16-bpp 2x1 RLE stream: a foreground run of 2 pixels.
        let body = [0x02, 0xFF, 0xFF];
        let expected = rle::decompress(&body, 2, 1, 16);
        assert_eq!(expected.len(), 4);

        let mut with_header = u16s(&[0, body.len() as u16, 4, 4]); // TS_CD_HEADER
        with_header.extend_from_slice(&body);
        with_header.push(0xEE); // trailing byte outside cbCompMainBodySize
        let data = bitmap_update(&[rect(2, 1, 16, BITMAP_COMPRESSION, &with_header)]);
        assert_eq!(
            parse_bitmap_update(&data, &mut 0, &mut UpdateBudget::new())[0].data,
            expected
        );

        let data = bitmap_update(&[rect(
            2,
            1,
            16,
            BITMAP_COMPRESSION | NO_BITMAP_COMPRESSION_HDR,
            &body,
        )]);
        assert_eq!(
            parse_bitmap_update(&data, &mut 0, &mut UpdateBudget::new())[0].data,
            expected
        );

        // A CD header that claims more body than there is is clamped.
        let mut long_header = u16s(&[0, 200, 4, 4]);
        long_header.extend_from_slice(&body);
        let data = bitmap_update(&[rect(2, 1, 16, BITMAP_COMPRESSION, &long_header)]);
        assert_eq!(
            parse_bitmap_update(&data, &mut 0, &mut UpdateBudget::new())[0].data,
            expected
        );

        // Fewer than 8 bytes cannot hold a CD header: the raw bytes are the stream.
        let data = bitmap_update(&[rect(2, 1, 16, BITMAP_COMPRESSION, &body)]);
        assert_eq!(
            parse_bitmap_update(&data, &mut 0, &mut UpdateBudget::new())[0].data,
            expected
        );
    }

    /// BUG-010: the rects of one PDU are held to one decoded-bytes budget,
    /// charged before each decode; past it the rest are skipped, their
    /// bytes still walked over, and one warning says how many.
    #[test]
    fn a_pdus_rects_are_held_to_a_decoded_bytes_budget() {
        crate::test_log::install();
        // Zero-length RLE streams, which decode to a whole zeroed tile.
        let empty = rect(
            4,
            4,
            32,
            BITMAP_COMPRESSION | NO_BITMAP_COMPRESSION_HDR,
            &[],
        );
        let data = bitmap_update(&[empty.clone(), empty.clone(), empty]);
        let mut budget = UpdateBudget::with(2 * 4 * 4 * 4);
        let mut pos = 0;
        let bitmaps = parse_bitmap_update(&data, &mut pos, &mut budget);
        assert_eq!(bitmaps.len(), 2);
        assert_eq!(pos, data.len(), "the skipped rect is walked over");
        assert_eq!(budget.dropped(), 1);
        budget.finish();
        let warned: Vec<_> = crate::test_log::records_above_trace()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .collect();
        assert_eq!(warned.len(), 1, "{warned:?}");
        assert!(warned[0]
            .1
            .starts_with("[bitmap] 1 rects of one message dropped"));
    }

    /// A kind of line the legacy path writes once for each element of a
    /// PDU that has it (CLAUDE.md, Logging conventions; BUG-006).
    pub(crate) struct Kind {
        /// How its lines start.
        pub(crate) starts: &'static str,
        /// The module whose code writes them.
        pub(crate) target: &'static str,
        pub(crate) level: log::Level,
        /// Its name in the line that counts the rest.
        pub(crate) name: &'static str,
        /// How many elements of the PDU have it.
        pub(crate) sent: usize,
    }

    /// What this thread wrote since `test_log::install` above `trace`, each
    /// line with its target and level: `trace` is per-PDU detail by the
    /// Logging conventions, and the card's Details never takes it.
    fn written() -> Vec<(String, log::Level, String)> {
        crate::test_log::targets()
            .into_iter()
            .zip(crate::test_log::records())
            .map(|(target, (level, text))| (target, level, text))
            .filter(|(_, level, _)| *level < log::Level::Trace)
            .collect()
    }

    /// One PDU's lines held to the rule: each kind's first
    /// `LINES_A_KIND`, under the target and at the level its code writes
    /// them, then, after every element's line, one line a kind counting
    /// the rest at that target and level, and nothing else.
    pub(crate) fn assert_bounded(kinds: &[Kind]) {
        use crate::core::lines::LINES_A_KIND;
        let written = written();
        let is_count = |text: &str| text.ends_with(" lines in this message, not written");
        let first_count = written
            .iter()
            .position(|(_, _, text)| is_count(text))
            .unwrap_or(written.len());
        let (lines, counts) = written.split_at(first_count);
        let of_kind = |kind: &Kind| -> Vec<&(String, log::Level, String)> {
            lines
                .iter()
                .filter(|(_, _, text)| text.starts_with(kind.starts))
                .collect()
        };
        let seen: Vec<(&str, usize)> = kinds.iter().map(|k| (k.name, of_kind(k).len())).collect();
        let want: Vec<(&str, usize)> = kinds
            .iter()
            .map(|k| (k.name, k.sent.min(LINES_A_KIND as usize)))
            .collect();
        assert_eq!(seen, want, "the lines of each kind in one PDU");
        for kind in kinds {
            for (target, level, text) in of_kind(kind) {
                assert_eq!(
                    (target.as_str(), *level),
                    (kind.target, kind.level),
                    "{text}"
                );
            }
            let more = kind.sent.saturating_sub(LINES_A_KIND as usize);
            let want: Vec<(String, log::Level, String)> = if more > 0 {
                vec![(
                    kind.target.to_owned(),
                    kind.level,
                    format!(
                        "[bitmap] {more} more {} lines in this message, not written",
                        kind.name
                    ),
                )]
            } else {
                vec![]
            };
            let said: Vec<_> = counts
                .iter()
                .filter(|(_, _, text)| text.contains(&format!(" more {} lines ", kind.name)))
                .cloned()
                .collect();
            assert_eq!(said, want, "the count of {}", kind.name);
        }
        let lines_of_kinds: usize = kinds.iter().map(|k| of_kind(k).len()).sum();
        assert_eq!(lines.len(), lines_of_kinds, "nothing else: {lines:?}");
        assert!(
            counts.iter().all(|(_, _, text)| is_count(text)),
            "{counts:?}"
        );
    }

    /// Rects this client cannot paint, `each` of every kind, which is
    /// refused with a line of its own: pixels that do not fill an
    /// uncompressed rect, an RLE tile past the decoder's cap, and an RLE
    /// stream with an order MS-RDPBCGR 3.1.9 does not define (painted as
    /// decoded so far).
    pub(crate) fn refused_rects(each: usize) -> (Vec<Vec<u8>>, [Kind; 3]) {
        let short = rect(2, 2, 32, 0, &TWO_BY_TWO_32BPP[..15]);
        let rle = BITMAP_COMPRESSION | NO_BITMAP_COMPRESSION_HDR;
        // 16 KiB past 32 MiB at 16 bpp: past the decoder's cap, and so not
        // charged to the budget (`UpdateBudget::take`).
        let too_large = rect(4096, 4097, 16, rle, &[]);
        let undefined = rect(1, 1, 8, rle, &[0xFB]);
        let rects = [short, too_large, undefined]
            .iter()
            .flat_map(|r| std::iter::repeat_n(r.clone(), each))
            .collect();
        let kinds = [
            Kind {
                starts: "[bitmap] 15 bytes cannot fill a 2x2 32-bpp rect",
                target: "remo_core::client::bitmap_update",
                level: log::Level::Warn,
                name: "uncompressed rect refused",
                sent: each,
            },
            Kind {
                starts: "[rle] 16 bpp tile 4096x4097 exceeds",
                target: "remo_core::core::rle",
                level: log::Level::Warn,
                name: "RLE tile too large",
                sent: each,
            },
            Kind {
                starts: "[rle] undefined order code 0xfb at byte 0",
                target: "remo_core::core::rle",
                level: log::Level::Warn,
                name: "RLE stream with an undefined order",
                sent: each,
            },
        ];
        (rects, kinds)
    }

    /// BUG-006's leftover: a slow-path Bitmap Update (MS-RDPBCGR
    /// 2.2.9.1.1.3.1.2) is one message of numberRectangles TS_BITMAP_DATA
    /// (2.2.9.1.1.3.1.2.1), as many as its length holds, and wrote a
    /// warning for every rect refused.
    #[test]
    fn one_bitmap_update_writes_at_most_sixteen_lines_of_a_kind() {
        crate::test_log::install();
        let (rects, kinds) = refused_rects(40);
        let data = bitmap_update(&rects);
        let mut budget = UpdateBudget::new();
        let bitmaps = parse_bitmap_update(&data, &mut 0, &mut budget);
        assert_eq!(bitmaps.len(), 40, "a tile decoded so far is painted");
        budget.finish();
        assert_bounded(&kinds);

        // The next PDU starts over.
        crate::test_log::install();
        let mut budget = UpdateBudget::new();
        parse_bitmap_update(&data, &mut 0, &mut budget);
        budget.finish();
        assert_bounded(&kinds);
    }

    #[test]
    fn the_update_budget_is_one_repaint_of_the_largest_desktop() {
        assert_eq!(MAX_UPDATE_BYTES, 8192 * 8192 * 4);
        // A rect past the per-rect cap is not charged: its decoder refuses
        // it unallocated, and the budget stays for the rects after it.
        let mut budget = UpdateBudget::with(64);
        assert!(budget.take(4096, 2049, 4));
        assert!(budget.take(4, 4, 4));
        assert!(!budget.take(1, 1, 1));
    }

    #[test]
    fn bitmap_update_stops_at_a_truncated_rect_or_overlong_bitmap() {
        let good = rect(1, 1, 32, 0, &[1, 2, 3, 4]);
        let mut data = bitmap_update(&[good.clone(), good.clone()]);
        data.truncate(2 + good.len() + 17);
        assert_eq!(
            parse_bitmap_update(&data, &mut 0, &mut UpdateBudget::new()).len(),
            1
        );

        let mut data = bitmap_update(&[good.clone(), good]);
        let overlong = 2 + 16;
        data[overlong..overlong + 2].copy_from_slice(&u16::MAX.to_le_bytes());
        assert_eq!(
            parse_bitmap_update(&data, &mut 0, &mut UpdateBudget::new()).len(),
            0
        );

        assert!(parse_bitmap_update(&[], &mut 0, &mut UpdateBudget::new()).is_empty());
        assert!(parse_bitmap_update(&[0], &mut 0, &mut UpdateBudget::new()).is_empty());
        assert!(parse_bitmap_update(&[0, 0], &mut 0, &mut UpdateBudget::new()).is_empty());
        let mut pos = 5;
        assert!(parse_bitmap_update(&[0, 0, 0], &mut pos, &mut UpdateBudget::new()).is_empty());
        assert_eq!(pos, 5);
    }

    #[test]
    fn flip_vertical_reverses_rows_for_any_depth() {
        assert_eq!(
            flip_vertical(&[1, 2, 3, 4, 5, 6], 1, 3, 16),
            Ok(vec![5, 6, 3, 4, 1, 2])
        );
        assert_eq!(
            flip_vertical(&[1, 2, 3, 4, 5, 6], 2, 1, 24),
            Ok(vec![1, 2, 3, 4, 5, 6])
        );
        assert_eq!(flip_vertical(&[1, 2, 3, 4], 2, 2, 8), Ok(vec![3, 4, 1, 2]));
        // 15 bpp rounds up to 2 bytes per pixel
        assert_eq!(flip_vertical(&[1, 2, 3, 4], 1, 2, 15), Ok(vec![3, 4, 1, 2]));
        // input that does not fill every row is refused, not padded (BR-1)
        assert_eq!(
            flip_vertical(&[1, 2], 1, 2, 16),
            Err(FlipFault::Short {
                have: 2,
                width: 1,
                height: 2,
                bpp: 16
            })
        );
        // trailing bytes past the last row are ignored
        assert_eq!(
            flip_vertical(&[1, 2, 3, 4, 5], 1, 2, 16),
            Ok(vec![3, 4, 1, 2])
        );
        assert_eq!(flip_vertical(&[], 0, 0, 32), Ok(vec![]));
    }

    #[test]
    fn flip_vertical_refuses_more_than_32_mib() {
        let full = vec![0; 4096 * 2049 * 4];
        assert_eq!(
            flip_vertical(&full, 65535, 65535, 32),
            Err(FlipFault::TooLarge {
                total: 65535 * 65535 * 4
            })
        );
        // exactly 32 MiB is still accepted; one row more is not
        assert_eq!(
            flip_vertical(&full, 4096, 2049, 32),
            Err(FlipFault::TooLarge {
                total: 4096 * 2049 * 4
            })
        );
        assert_eq!(
            flip_vertical(&full, 4096, 2048, 32).map(|p| p.len()),
            Ok(4096 * 2048 * 4)
        );
    }

    /// Each refusal's line is the flip's as it was, under this module's
    /// target whichever path called it, and both are one kind of a
    /// message's lines (BUG-006).
    #[test]
    fn a_flip_refusal_says_its_line_within_the_messages_bound() {
        use crate::core::lines::LINES_A_KIND;
        crate::test_log::install();
        let mut lines = PerMessage::default();
        let faults = [
            FlipFault::TooLarge { total: 1 << 30 },
            FlipFault::Short {
                have: 15,
                width: 2,
                height: 2,
                bpp: 32,
            },
        ];
        for fault in faults.iter().cycle().take(LINES_A_KIND as usize + 2) {
            fault.say(&mut lines);
        }
        lines.finish("bitmap");
        let written = crate::test_log::records();
        assert_eq!(
            written[..2],
            [
                (
                    log::Level::Warn,
                    "flip_vertical: suspiciously large total=1073741824, skipping".to_owned()
                ),
                (
                    log::Level::Warn,
                    "[bitmap] 15 bytes cannot fill a 2x2 32-bpp rect, dropping".to_owned()
                ),
            ]
        );
        assert_eq!(written.len(), LINES_A_KIND as usize + 1);
        assert_eq!(
            written.last().map(|(_, text)| text.as_str()),
            Some("[bitmap] 2 more uncompressed rect refused lines in this message, not written")
        );
        assert!(crate::test_log::targets()
            .iter()
            .all(|t| t == "remo_core::client::bitmap_update"));
    }

    /// A rect whose bitmap data is arbitrary but whose dimensions keep every
    /// decoder allocation small.
    pub(crate) fn small_rect() -> impl Strategy<Value = Vec<u8>> {
        (
            1u16..8,
            1u16..8,
            prop_oneof![Just(8u16), Just(15), Just(16), Just(24), Just(32)],
            any::<u16>(),
            proptest::collection::vec(any::<u8>(), 0..64),
        )
            .prop_map(|(w, h, bpp, flags, data)| rect(w, h, bpp, flags, &data))
    }

    proptest! {
        #[test]
        fn bitmap_update_never_panics_and_never_over_reads(
            rects in proptest::collection::vec(small_rect(), 0..4),
            cut in 0usize..600,
        ) {
            let data = bitmap_update(&rects);
            let cut = cut.min(data.len());
            let mut pos = 0;
            let bitmaps = parse_bitmap_update(&data[..cut], &mut pos, &mut UpdateBudget::new());
            prop_assert!(bitmaps.len() <= rects.len());
            prop_assert!(pos <= cut.max(2));
            if cut == data.len() {
                prop_assert_eq!(pos, data.len());
            }
            // Every rect handed on holds the pixels its header names.
            for b in &bitmaps {
                let row = usize::try_from(b.width).unwrap() * usize::try_from(b.bits_per_pixel).unwrap().div_ceil(8);
                prop_assert!(b.data.len() >= row * usize::try_from(b.height).unwrap());
                prop_assert!(!b.data.is_empty());
            }
        }

        #[test]
        fn flip_vertical_is_an_involution(
            width in 0usize..8,
            height in 0usize..8,
            bpp in prop_oneof![Just(8usize), Just(15), Just(16), Just(24), Just(32)],
            seed in any::<u8>(),
        ) {
            let stride = width * bpp.div_ceil(8);
            let data: Vec<u8> = (0..stride * height).map(|i| (i as u8).wrapping_mul(seed)).collect();
            let flipped = flip_vertical(&data, width, height, bpp).unwrap();
            prop_assert_eq!(flipped.len(), data.len());
            prop_assert_eq!(flip_vertical(&flipped, width, height, bpp), Ok(data));
        }

        /// parse(build(x)) == x for an uncompressed rect (BUG-052): any
        /// depth, width and height, any pixels and any padding bytes, laid
        /// out as 2.2.9.1.1.3.1.2.2 lays them out, read back top row first
        /// with the padding gone.
        #[test]
        fn uncompressed_rects_read_back_whatever_their_padding(
            width in 1u16..10,
            height in 1u16..6,
            bpp in prop_oneof![Just(8u16), Just(15), Just(16), Just(24), Just(32)],
            pixels in proptest::collection::vec(any::<u8>(), 9 * 4 * 5),
            pad in any::<u8>(),
        ) {
            let row = usize::from(width) * usize::from(bpp).div_ceil(8);
            let rows: Vec<Vec<u8>> = pixels
                .chunks_exact(row)
                .take(usize::from(height))
                .map(<[u8]>::to_vec)
                .collect();
            let data = bitmap_update(&[rect(width, height, bpp, 0, &padded_stream(&rows, pad))]);
            let bitmaps = parse_bitmap_update(&data, &mut 0, &mut UpdateBudget::new());
            prop_assert_eq!(bitmaps.len(), 1);
            prop_assert_eq!(&bitmaps[0].data, &rows.concat());
        }

        /// Any uncompressed TS_BITMAP_DATA, its header and its bytes the
        /// server's: no panic, the rect walked over whole, and a rect handed
        /// on is exactly its pixels, read from a bitmapDataStream that held
        /// every padded row.
        #[test]
        fn arbitrary_uncompressed_rects_never_panic(
            width in prop_oneof![0u16..10, any::<u16>()],
            height in prop_oneof![0u16..10, any::<u16>()],
            bpp in prop_oneof![Just(8u16), Just(15), Just(16), Just(24), Just(32), any::<u16>()],
            stream in proptest::collection::vec(any::<u8>(), 0..400),
        ) {
            // The destination is the bitmap's own size (BUG-053), which
            // for a bitmap 0 wide or high wraps to 65,536.
            let dest = [0, 0, width.wrapping_sub(1), height.wrapping_sub(1)];
            let data = bitmap_update(&[rect_at(dest, width, height, bpp, 0, &stream)]);
            let mut pos = 0;
            let bitmaps = parse_bitmap_update(&data, &mut pos, &mut UpdateBudget::new());
            prop_assert_eq!(pos, data.len());
            prop_assert!(bitmaps.len() <= 1);
            for b in &bitmaps {
                let row = usize::from(width) * usize::from(bpp).div_ceil(8);
                prop_assert_eq!(b.data.len(), row * usize::from(height));
                prop_assert!(stream.len() >= row.next_multiple_of(4) * usize::from(height));
            }
        }

        /// BUG-053: any destination over any small bitmap, its corners the
        /// server's: no panic, the rect walked over whole, and a rect handed
        /// on is the top-left corner of the picture the bitmap holds, never
        /// larger than the bitmap or the destination, its destination
        /// exactly what it paints.
        #[test]
        fn arbitrary_destinations_never_paint_past_the_bitmap(
            dest in proptest::array::uniform4(prop_oneof![0u16..12, any::<u16>()]),
            width in 1u16..10,
            height in 1u16..6,
            bpp in prop_oneof![Just(8u16), Just(15), Just(16), Just(24), Just(32)],
            compressed in any::<bool>(),
            stream in proptest::collection::vec(any::<u8>(), 0..400),
        ) {
            let flags = if compressed { BITMAP_COMPRESSION | NO_BITMAP_COMPRESSION_HDR } else { 0 };
            let [left, top, right, bottom] = dest;
            let data = bitmap_update(&[rect_at(dest, width, height, bpp, flags, &stream)]);
            let mut pos = 0;
            let bitmaps = parse_bitmap_update(&data, &mut pos, &mut UpdateBudget::new());
            prop_assert_eq!(pos, data.len());
            prop_assert!(bitmaps.len() <= 1);
            // The whole picture, as a destination of the bitmap's own size
            // paints it.
            let own = [0, 0, width - 1, height - 1];
            let whole = parse_bitmap_update(
                &bitmap_update(&[rect_at(own, width, height, bpp, flags, &stream)]),
                &mut 0,
                &mut UpdateBudget::new(),
            );
            for b in &bitmaps {
                prop_assert!(right >= left && bottom >= top);
                prop_assert_eq!((b.dest_left, b.dest_top), (i32::from(left), i32::from(top)));
                prop_assert_eq!(b.dest_right - b.dest_left + 1, b.width);
                prop_assert_eq!(b.dest_bottom - b.dest_top + 1, b.height);
                prop_assert!(b.width <= i32::from(width) && b.height <= i32::from(height));
                prop_assert!(b.width <= i32::from(right) - i32::from(left) + 1);
                prop_assert!(b.height <= i32::from(bottom) - i32::from(top) + 1);
                let bytes = usize::from(bpp).div_ceil(8);
                let w = usize::try_from(b.width).unwrap() * bytes;
                let corner: Vec<u8> = whole[0]
                    .data
                    .chunks(usize::from(width) * bytes)
                    .take(usize::try_from(b.height).unwrap())
                    .flat_map(|row| row[..w].to_vec())
                    .collect();
                prop_assert_eq!(&b.data, &corner);
            }
        }
    }
}
