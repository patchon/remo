//! The device-independent bitmap of `CF_DIB` (8) and `CF_DIBV5` (17): the one
//! reader and the one writer of one in the tree
//! (docs/design/2026-10-17-clipboard-images.md, "Reading a DIB").
//!
//! A clipboard DIB is [MS-WMF]'s DeviceIndependentBitmap without a file
//! header (MS-WMF 2.2.2.9): a BitmapInfoHeader (2.2.2.3), BitmapV4Header
//! (2.2.2.4) or BitmapV5Header (2.2.2.5), then, for BI_BITFIELDS after a
//! BitmapInfoHeader, three or four colour masks, then a colour table, then
//! the bits. This client reads 24 and 32 bits per pixel, BI_RGB and
//! BI_BITFIELDS, bottom-up and top-down, and refuses everything else as
//! [`DibError::Unsupported`].
//!
//! Untrusted bytes: nothing here indexes or slices without checking first,
//! every size is computed in `u64` with checked arithmetic, and the one
//! allocation, the RGBA buffer, is made once, at its size, after every
//! bound has been checked, the caller's cap among them.

use std::fmt;

/// BitmapInfoHeader's size (MS-WMF 2.2.2.3).
const INFO_HEADER: u32 = 40;
/// BitmapV4Header's size (MS-WMF 2.2.2.4).
const V4_HEADER: u32 = 108;
/// BitmapV5Header's size (MS-WMF 2.2.2.5).
const V5_HEADER: u32 = 124;
/// Compression BI_RGB: uncompressed, no masks (MS-WMF 2.1.1.7).
const BI_RGB: u32 = 0;
/// Compression BI_BITFIELDS: uncompressed, with colour masks (2.1.1.7).
const BI_BITFIELDS: u32 = 3;

/// A decoded image: RGBA, four bytes a pixel, the top row first.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct RgbaImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<u8>,
}

/// Its pixels are clipboard content: it prints its size alone.
impl fmt::Debug for RgbaImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "RgbaImage({}x{}, {} bytes)",
            self.width,
            self.height,
            self.pixels.len()
        )
    }
}

/// Why a DIB was not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DibError {
    /// Not a DIB this client reads, or not a well-formed one: the field at
    /// fault, never a byte of the bits.
    Unsupported(Refusal),
    /// Well formed, but its RGBA, `width × height × 4`, is past the cap.
    TooLarge {
        /// The RGBA's size in bytes, saturated at `usize::MAX`.
        bytes: usize,
    },
}

/// The field a DIB was refused for, with its value: header fields, which say
/// what kind of bitmap it is and how large, never its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Shorter than its header, or than its header says the rest is.
    Short { needed: u64, have: usize },
    /// `biSize`: not 40, 108 or 124 (12, BitmapCoreHeader, MS-WMF 2.2.2.2,
    /// and the undocumented 52 and 56 included).
    HeaderSize(u32),
    /// `biPlanes`, which MS-WMF 2.2.2.3 has be 1.
    Planes(u16),
    /// `biWidth`, not positive.
    Width(i32),
    /// `biHeight`, zero or `i32::MIN`, which has no magnitude in an `i32`.
    Height(i32),
    /// `biBitCount` (MS-WMF 2.1.1.3): not 24 or 32.
    BitCount(u16),
    /// `biCompression` (MS-WMF 2.1.1.7): not BI_RGB, nor BI_BITFIELDS at 32
    /// bits per pixel.
    Compression(u32),
    /// A colour mask that is not one whole byte of the pixel.
    Mask(u32),
}

/// What a log line says of a refusal: the field and its value.
impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Short { needed, have } => write!(f, "{have} bytes where {needed} are needed"),
            Refusal::HeaderSize(v) => write!(f, "biSize {v}"),
            Refusal::Planes(v) => write!(f, "biPlanes {v}"),
            Refusal::Width(v) => write!(f, "biWidth {v}"),
            Refusal::Height(v) => write!(f, "biHeight {v}"),
            Refusal::BitCount(v) => write!(f, "biBitCount {v}"),
            Refusal::Compression(v) => write!(f, "biCompression {v}"),
            Refusal::Mask(v) => write!(f, "colour mask {v:#010x}"),
        }
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes
        .get(at..)?
        .first_chunk::<2>()
        .map(|b| u16::from_le_bytes(*b))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..)?
        .first_chunk::<4>()
        .map(|b| u32::from_le_bytes(*b))
}

fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    bytes
        .get(at..)?
        .first_chunk::<4>()
        .map(|b| i32::from_le_bytes(*b))
}

fn short(needed: u64, bytes: &[u8]) -> DibError {
    DibError::Unsupported(Refusal::Short {
        needed,
        have: bytes.len(),
    })
}

/// Where a colour channel sits in a 32-bit pixel: its mask must be one whole
/// byte, `0xFF` shifted by 0, 8, 16 or 24, the shift returned.
fn byte_of(mask: u32) -> Result<u32, DibError> {
    match mask {
        0x0000_00FF => Ok(0),
        0x0000_FF00 => Ok(8),
        0x00FF_0000 => Ok(16),
        0xFF00_0000 => Ok(24),
        other => Err(DibError::Unsupported(Refusal::Mask(other))),
    }
}

/// How a pixel's bytes become RGBA.
enum Layout {
    /// 24 bpp BI_RGB: `B G R` (MS-WMF 2.1.1.3).
    Bgr,
    /// 32 bpp BI_RGB: `B G R x`, the fourth byte unused (2.1.1.3), so
    /// opaque.
    Bgrx,
    /// 32 bpp BI_BITFIELDS: the shifts of red, green, blue and, when there
    /// is an alpha mask, alpha.
    Masks {
        red: u32,
        green: u32,
        blue: u32,
        alpha: Option<u32>,
    },
}

/// Reads a `CF_DIB` or `CF_DIBV5` into RGBA, top row first, refusing one
/// whose RGBA would be past `cap` bytes before anything is allocated for it.
///
/// Alpha comes from the alpha mask where there is one, and is 255 for BI_RGB
/// and masks without alpha; and an image whose every alpha byte is 0 is made
/// opaque, since applications write 0 there for an opaque image (inferred;
/// the design's open question 2).
pub(crate) fn parse_dib(bytes: &[u8], cap: usize) -> Result<RgbaImage, DibError> {
    // biSize (MS-WMF 2.2.2.3, 2.2.2.4, 2.2.2.5): which header this is.
    let header = u32_at(bytes, 0).ok_or_else(|| short(4, bytes))?;
    if !matches!(header, INFO_HEADER | V4_HEADER | V5_HEADER) {
        return Err(DibError::Unsupported(Refusal::HeaderSize(header)));
    }
    if bytes.len() < header as usize {
        return Err(short(u64::from(header), bytes));
    }
    // The BitmapInfoHeader's fields, which the V4 and V5 headers start with.
    // The header's length was checked above, so each read is there; a
    // failed one is still an error rather than a panic.
    let field = || short(u64::from(header), bytes);
    let width = i32_at(bytes, 4).ok_or_else(field)?; // biWidth
    let height = i32_at(bytes, 8).ok_or_else(field)?; // biHeight: negative is top-down
    let planes = u16_at(bytes, 12).ok_or_else(field)?; // biPlanes: 1
    let bit_count = u16_at(bytes, 14).ok_or_else(field)?; // biBitCount (2.1.1.3)
    let compression = u32_at(bytes, 16).ok_or_else(field)?; // biCompression (2.1.1.7)
    let colors_used = u32_at(bytes, 32).ok_or_else(field)?; // biClrUsed

    if planes != 1 {
        return Err(DibError::Unsupported(Refusal::Planes(planes)));
    }
    if width <= 0 {
        return Err(DibError::Unsupported(Refusal::Width(width)));
    }
    if height == 0 || height == i32::MIN {
        return Err(DibError::Unsupported(Refusal::Height(height)));
    }
    if !matches!(bit_count, 24 | 32) {
        return Err(DibError::Unsupported(Refusal::BitCount(bit_count)));
    }
    let bitfields = match compression {
        BI_RGB => false,
        BI_BITFIELDS if bit_count == 32 => true,
        other => return Err(DibError::Unsupported(Refusal::Compression(other))),
    };

    let width = width.unsigned_abs();
    let rows = height.unsigned_abs();
    let top_down = height < 0;
    // Each row is padded to a whole DWORD (MS-WMF 2.2.2.9).
    let stride = (u64::from(width) * u64::from(bit_count))
        .div_ceil(32)
        .saturating_mul(4);
    let bits_len = stride.saturating_mul(u64::from(rows));

    // The masks: in the header for V4 and V5 (RedMask, GreenMask, BlueMask,
    // AlphaMask at offsets 40 to 55, MS-WMF 2.2.2.4); after a 40-byte header
    // with BI_BITFIELDS, three DWORDs (2.2.2.9's Colors), and a fourth taken
    // as alpha when the data has room for it before the bits and it is one
    // whole byte none of the three uses. "Room" alone took a padded
    // buffer's first pixel for the mask (audit 2026-10-22, BUG-005): the
    // picture shifted a pixel, or was refused with that pixel's value in
    // the log line. The two layouts cannot always be told apart: a padded
    // three-mask DIB whose first pixel is 0xFF000000 under the usual masks
    // still reads as four.
    let table = u64::from(colors_used).saturating_mul(4);
    let mut offset = u64::from(header);
    let masks = if !bitfields {
        None
    } else if header == INFO_HEADER {
        let three = [
            u32_at(bytes, 40).ok_or_else(|| short(52, bytes))?,
            u32_at(bytes, 44).ok_or_else(|| short(52, bytes))?,
            u32_at(bytes, 48).ok_or_else(|| short(52, bytes))?,
        ];
        offset += 12;
        let room = (bytes.len() as u64).saturating_sub(offset + table);
        let fourth = u32_at(bytes, 52).filter(|&mask| {
            room >= bits_len.saturating_add(4)
                && byte_of(mask).is_ok()
                && mask & (three[0] | three[1] | three[2]) == 0
        });
        let alpha = fourth.unwrap_or(0);
        if fourth.is_some() {
            offset += 4;
        }
        Some([three[0], three[1], three[2], alpha])
    } else {
        Some([
            u32_at(bytes, 40).ok_or_else(field)?,
            u32_at(bytes, 44).ok_or_else(field)?,
            u32_at(bytes, 48).ok_or_else(field)?,
            u32_at(bytes, 52).ok_or_else(field)?,
        ])
    };
    let layout = match (masks, bit_count) {
        (Some([red, green, blue, alpha]), _) => Layout::Masks {
            red: byte_of(red)?,
            green: byte_of(green)?,
            blue: byte_of(blue)?,
            alpha: if alpha == 0 {
                None
            } else {
                Some(byte_of(alpha)?)
            },
        },
        (None, 24) => Layout::Bgr,
        (None, _) => Layout::Bgrx,
    };

    // A colour table of biClrUsed entries, legal but meaningless at 24 and
    // 32 bpp, is skipped; then the bits, which must all be there.
    let start = offset.saturating_add(table);
    let needed = start.saturating_add(bits_len);
    if (bytes.len() as u64) < needed {
        return Err(short(needed, bytes));
    }
    let out_len = u64::from(width)
        .saturating_mul(u64::from(rows))
        .saturating_mul(4);
    let out_len = usize::try_from(out_len).unwrap_or(usize::MAX);
    if out_len > cap {
        return Err(DibError::TooLarge { bytes: out_len });
    }
    // Every length below fits: `needed` is at most `bytes.len()`.
    let (Ok(start), Ok(stride), Ok(bits_len)) = (
        usize::try_from(start),
        usize::try_from(stride),
        usize::try_from(bits_len),
    ) else {
        return Err(short(needed, bytes));
    };
    let bits = bytes
        .get(start..)
        .and_then(|rest| rest.get(..bits_len))
        .ok_or_else(|| short(needed, bytes))?;

    let row_bytes = usize::try_from(u64::from(bit_count / 8) * u64::from(width))
        .map_err(|_| short(needed, bytes))?;
    let mut pixels = Vec::with_capacity(out_len);
    let mut any_alpha = false;
    // `stride` is at least 3 bytes, a 24-bit pixel's, since width > 0.
    let source_rows = bits.chunks_exact(stride.max(1));
    let mut push_row = |row: &[u8]| {
        let row = row.get(..row_bytes).unwrap_or(&[]);
        match layout {
            Layout::Bgr => {
                for [b, g, r] in row.as_chunks::<3>().0 {
                    pixels.extend_from_slice(&[*r, *g, *b, 0xFF]);
                }
            }
            Layout::Bgrx => {
                for [b, g, r, _] in row.as_chunks::<4>().0 {
                    pixels.extend_from_slice(&[*r, *g, *b, 0xFF]);
                }
            }
            Layout::Masks {
                red,
                green,
                blue,
                alpha,
            } => {
                for pixel in row.as_chunks::<4>().0 {
                    let v = u32::from_le_bytes(*pixel);
                    let channel = |shift: u32| (v >> shift).to_le_bytes()[0];
                    let a = alpha.map_or(0xFF, channel);
                    any_alpha |= alpha.is_some() && a != 0;
                    pixels.extend_from_slice(&[channel(red), channel(green), channel(blue), a]);
                }
            }
        }
    };
    if top_down {
        source_rows.for_each(&mut push_row);
    } else {
        source_rows.rev().for_each(&mut push_row);
    }
    if matches!(layout, Layout::Masks { alpha: Some(_), .. }) && !any_alpha {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[3] = 0xFF;
        }
    }
    Ok(RgbaImage {
        width,
        height: rows,
        pixels,
    })
}

/// The `CF_DIB` this client offers for `width × height` RGBA pixels, top row
/// first: a BitmapInfoHeader (MS-WMF 2.2.2.3) for 32 bpp BI_RGB, bottom-up,
/// then the rows, bottom row first, each pixel `B G R 00`. MS-WMF 2.1.1.3 has
/// the fourth byte of a 32 bpp BI_RGB pixel unused, so the alpha is not
/// carried, and it is written 0, as GDI's `GetDIBits` leaves it (inferred).
/// Rows of 32 bpp need no padding.
///
/// `rgba` is `width × height × 4` bytes, which the offer is built to hold;
/// rows past `height` or a short last row are not written.
pub(crate) fn build_dib(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row = (width as usize).saturating_mul(4);
    let rows = rgba.chunks_exact(row.max(1)).take(height as usize);
    let size_image = u32::try_from(rgba.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(40usize.saturating_add(rgba.len()));
    out.extend_from_slice(&INFO_HEADER.to_le_bytes()); // biSize
    out.extend_from_slice(&i32::try_from(width).unwrap_or(i32::MAX).to_le_bytes()); // biWidth
    out.extend_from_slice(&i32::try_from(height).unwrap_or(i32::MAX).to_le_bytes()); // biHeight: bottom-up
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    out.extend_from_slice(&BI_RGB.to_le_bytes()); // biCompression
    out.extend_from_slice(&size_image.to_le_bytes()); // biSizeImage
    out.extend_from_slice(&[0; 16]); // resolutions, biClrUsed, biClrImportant
    for row in rows.rev() {
        for [r, g, b, _] in row.as_chunks::<4>().0 {
            out.extend_from_slice(&[*b, *g, *r, 0]);
        }
    }
    out
}

/// The `CF_DIBV5` this client offers for `width × height` RGBA pixels, top
/// row first (docs/design/2026-10-25-clipboard-image-formats.md, 1): a
/// BitmapV5Header (MS-WMF 2.2.2.5) for 32 bpp BI_BITFIELDS with the masks
/// red `0x00FF0000`, green `0x0000FF00`, blue `0x000000FF` and alpha
/// `0xFF000000`, the sRGB colour space (`LCS_sRGB`, 2.1.1.14) with
/// `LCS_GM_IMAGES` as the intent (2.1.1.11) and no profile, bottom-up, then
/// the rows, bottom row first, each pixel `B G R A` with the alpha as the
/// frontend gave it, not premultiplied. Where [`build_dib`]'s fourth byte is
/// unused, this carries the alpha a Windows application reads
/// (gnome-remote-desktop ignores a `CF_DIBV5` entry, so it costs grd
/// nothing). Rows of 32 bpp need no padding.
///
/// `rgba` is `width × height × 4` bytes, which the offer is built to hold;
/// rows past `height` or a short last row are not written.
pub(crate) fn build_dibv5(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row = (width as usize).saturating_mul(4);
    let rows = rgba.chunks_exact(row.max(1)).take(height as usize);
    let size_image = u32::try_from(rgba.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity((V5_HEADER as usize).saturating_add(rgba.len()));
    out.extend_from_slice(&V5_HEADER.to_le_bytes()); // bV5Size
    out.extend_from_slice(&i32::try_from(width).unwrap_or(i32::MAX).to_le_bytes()); // bV5Width
    out.extend_from_slice(&i32::try_from(height).unwrap_or(i32::MAX).to_le_bytes()); // bV5Height: bottom-up
    out.extend_from_slice(&1u16.to_le_bytes()); // bV5Planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bV5BitCount
    out.extend_from_slice(&BI_BITFIELDS.to_le_bytes()); // bV5Compression
    out.extend_from_slice(&size_image.to_le_bytes()); // bV5SizeImage
    out.extend_from_slice(&[0; 16]); // resolutions, bV5ClrUsed, bV5ClrImportant
    for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000] {
        out.extend_from_slice(&mask.to_le_bytes()); // bV5RedMask .. bV5AlphaMask
    }
    out.extend_from_slice(&LCS_SRGB.to_le_bytes()); // bV5CSType
    out.extend_from_slice(&[0; 48]); // bV5Endpoints and the three gammas, unused for sRGB
    out.extend_from_slice(&LCS_GM_IMAGES.to_le_bytes()); // bV5Intent
    out.extend_from_slice(&[0; 12]); // bV5ProfileData, bV5ProfileSize, bV5Reserved
    for row in rows.rev() {
        for [r, g, b, a] in row.as_chunks::<4>().0 {
            out.extend_from_slice(&[*b, *g, *r, *a]);
        }
    }
    out
}

/// `LCS_sRGB` (MS-WMF 2.1.1.14): the colour space a `CF_DIBV5` this client
/// writes names, the four characters `sRGB` as a little-endian DWORD.
const LCS_SRGB: u32 = 0x7352_4742;
/// `LCS_GM_IMAGES` (MS-WMF 2.1.1.11): the rendering intent for a picture.
const LCS_GM_IMAGES: u32 = 4;

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// A BitmapInfoHeader with these fields, the rest 0.
    fn info(width: i32, height: i32, bit_count: u16, compression: u32) -> Vec<u8> {
        header(INFO_HEADER, width, height, bit_count, compression, 0)
    }

    fn header(
        size: u32,
        width: i32,
        height: i32,
        bit_count: u16,
        compression: u32,
        colors_used: u32,
    ) -> Vec<u8> {
        let mut h = size.to_le_bytes().to_vec();
        h.extend_from_slice(&width.to_le_bytes());
        h.extend_from_slice(&height.to_le_bytes());
        h.extend_from_slice(&1u16.to_le_bytes());
        h.extend_from_slice(&bit_count.to_le_bytes());
        h.extend_from_slice(&compression.to_le_bytes());
        h.extend_from_slice(&[0; 12]);
        h.extend_from_slice(&colors_used.to_le_bytes());
        h.extend_from_slice(&[0; 4]);
        h.resize(size as usize, 0);
        h
    }

    /// A V4 or V5 header with BI_BITFIELDS and these masks.
    fn with_masks(size: u32, width: i32, height: i32, masks: [u32; 4]) -> Vec<u8> {
        let mut h = header(size, width, height, 32, BI_BITFIELDS, 0);
        for (i, mask) in masks.iter().enumerate() {
            h[40 + 4 * i..44 + 4 * i].copy_from_slice(&mask.to_le_bytes());
        }
        h
    }

    const CAP: usize = 1 << 20;

    fn rgba(dib: &[u8]) -> (u32, u32, Vec<u8>) {
        let image = parse_dib(dib, CAP).unwrap();
        (image.width, image.height, image.pixels)
    }

    fn refused(dib: &[u8]) -> Refusal {
        match parse_dib(dib, CAP) {
            Err(DibError::Unsupported(r)) => r,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    /// 24 bpp with an odd width: three pixels of three bytes, padded to 12
    /// a row, bottom row first.
    #[test]
    fn a_24_bpp_dib_with_padded_rows_is_read_bottom_up() {
        let mut dib = info(3, 2, 24, BI_RGB);
        // Bottom row: blue, green, red, nine bytes padded to 12.
        dib.extend_from_slice(&[0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0xFF, 0xEE, 0xEE, 0xEE]);
        // Top row: white, black, grey.
        dib.extend_from_slice(&[
            0xFF, 0xFF, 0xFF, 0, 0, 0, 0x80, 0x80, 0x80, 0xEE, 0xEE, 0xEE,
        ]);
        let (w, h, px) = rgba(&dib);
        assert_eq!((w, h), (3, 2));
        assert_eq!(
            px,
            [
                0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0xFF, 0x80, 0x80, 0x80, 0xFF, // top
                0, 0, 0xFF, 0xFF, 0, 0xFF, 0, 0xFF, 0xFF, 0, 0, 0xFF, // bottom
            ]
        );
    }

    #[test]
    fn a_32_bpp_bi_rgb_dib_is_read_both_ways_up_and_opaque() {
        let rows = [[1, 2, 3, 0x40], [4, 5, 6, 0x00]];
        let mut up = info(1, 2, 32, BI_RGB);
        up.extend(rows.iter().flatten());
        assert_eq!(rgba(&up).2, [6, 5, 4, 0xFF, 3, 2, 1, 0xFF]);
        let mut down = info(1, -2, 32, BI_RGB);
        down.extend(rows.iter().flatten());
        assert_eq!(rgba(&down), (1, 2, vec![3, 2, 1, 0xFF, 6, 5, 4, 0xFF]));
    }

    /// BI_BITFIELDS after a BitmapInfoHeader: three masks, opaque; or four
    /// when the data has room for the fourth before the bits.
    #[test]
    fn bitfields_after_an_info_header_take_three_masks_or_four() {
        let pixel = 0x8011_2233u32.to_le_bytes();
        let mut three = info(1, 1, 32, BI_BITFIELDS);
        for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF] {
            three.extend_from_slice(&mask.to_le_bytes());
        }
        let mut four = three.clone();
        three.extend_from_slice(&pixel);
        assert_eq!(rgba(&three).2, [0x11, 0x22, 0x33, 0xFF]);
        four.extend_from_slice(&0xFF00_0000u32.to_le_bytes());
        four.extend_from_slice(&pixel);
        assert_eq!(rgba(&four).2, [0x11, 0x22, 0x33, 0x80]);
        // Masks in another order are read by where they point.
        let mut swapped = info(1, 1, 32, BI_BITFIELDS);
        for mask in [0x0000_00FFu32, 0x0000_FF00, 0x00FF_0000] {
            swapped.extend_from_slice(&mask.to_le_bytes());
        }
        swapped.extend_from_slice(&pixel);
        assert_eq!(rgba(&swapped).2, [0x33, 0x22, 0x11, 0xFF]);
    }

    /// BUG-005: a three-mask DIB after a 40-byte header whose buffer runs
    /// on past its bits (padding a sender rounded up) had its first pixel
    /// read as a fourth, alpha, mask: the picture shifted by a pixel, or
    /// refused with that pixel's value in the log line. A fourth DWORD is
    /// a mask only when it is one whole byte that none of the three uses.
    #[test]
    fn trailing_bytes_after_three_masks_are_not_a_fourth() {
        let mut dib = info(2, 1, 32, BI_BITFIELDS);
        for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF] {
            dib.extend_from_slice(&mask.to_le_bytes());
        }
        for first in [0x0011_2233u32, 0] {
            let mut padded = dib.clone();
            padded.extend_from_slice(&first.to_le_bytes());
            padded.extend_from_slice(&0x0044_5566u32.to_le_bytes());
            padded.extend_from_slice(&[0xEE; 4]);
            let [b, g, r, _] = first.to_le_bytes();
            assert_eq!(
                rgba(&padded).2,
                [r, g, b, 0xFF, 0x44, 0x55, 0x66, 0xFF],
                "first pixel {first:#010x}"
            );
        }
    }

    #[test]
    fn v4_and_v5_headers_carry_their_alpha_mask() {
        let masks = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000];
        for size in [V4_HEADER, V5_HEADER] {
            let mut dib = with_masks(size, 2, -1, masks);
            dib.extend_from_slice(&0x7F01_0203u32.to_le_bytes());
            dib.extend_from_slice(&0x0004_0506u32.to_le_bytes());
            assert_eq!(
                rgba(&dib),
                (2, 1, vec![1, 2, 3, 0x7F, 4, 5, 6, 0x00]),
                "biSize {size}"
            );
        }
    }

    /// The CF_DIBV5 this client offers reads back as its pixels, alpha kept
    /// (docs/design/2026-10-25-clipboard-image-formats.md, 1): a
    /// BitmapV5Header with the four masks and sRGB, rows bottom-up, B G R A.
    #[test]
    fn a_built_dibv5_reads_back_with_its_alpha() {
        let pixels = [0x10, 0x20, 0x30, 0x40, 0x11, 0x21, 0x31, 0x41];
        let dib = build_dibv5(2, 1, &pixels);
        assert_eq!(dib.len(), 124 + 8);
        assert_eq!(&dib[..4], &124u32.to_le_bytes(), "biSize");
        assert_eq!(&dib[12..16], &[1, 0, 32, 0], "planes, bit count");
        assert_eq!(&dib[16..20], &BI_BITFIELDS.to_le_bytes());
        assert_eq!(
            &dib[40..56],
            &[0, 0, 0xFF, 0, 0, 0xFF, 0, 0, 0xFF, 0, 0, 0, 0, 0, 0, 0xFF],
            "the masks, red, green, blue, alpha"
        );
        assert_eq!(&dib[56..60], b"BGRs", "bV5CSType LCS_sRGB");
        assert_eq!(
            &dib[108..112],
            &4u32.to_le_bytes(),
            "bV5Intent LCS_GM_IMAGES"
        );
        assert_eq!(
            &dib[124..],
            &[0x30, 0x20, 0x10, 0x40, 0x31, 0x21, 0x11, 0x41]
        );
        assert_eq!(rgba(&dib), (2, 1, pixels.to_vec()));
    }

    /// Applications write 0 in every alpha byte of an opaque image, so an
    /// image whose alpha is 0 throughout is taken as opaque.
    #[test]
    fn an_all_zero_alpha_is_opaque() {
        let mut dib = with_masks(V5_HEADER, 2, 1, [0xFF << 16, 0xFF << 8, 0xFF, 0xFF << 24]);
        dib.extend_from_slice(&0x0001_0203u32.to_le_bytes());
        dib.extend_from_slice(&0x0004_0506u32.to_le_bytes());
        assert_eq!(rgba(&dib).2, [1, 2, 3, 0xFF, 4, 5, 6, 0xFF]);
    }

    #[test]
    fn a_colour_table_is_skipped() {
        let mut dib = header(INFO_HEADER, 1, 1, 24, BI_RGB, 2);
        dib.extend_from_slice(&[0xAA; 8]); // two RGBQUADs
        dib.extend_from_slice(&[3, 2, 1, 0]);
        assert_eq!(rgba(&dib).2, [1, 2, 3, 0xFF]);
    }

    /// Each refusal names its field and value; none names a pixel.
    #[test]
    fn what_this_client_does_not_read_is_unsupported() {
        let bits = [0u8; 64];
        let with_bits = |mut h: Vec<u8>| {
            h.extend_from_slice(&bits);
            h
        };
        for size in [12u32, 52, 56, 0, 41] {
            let mut dib = info(1, 1, 32, BI_RGB);
            dib[..4].copy_from_slice(&size.to_le_bytes());
            assert_eq!(refused(&with_bits(dib)), Refusal::HeaderSize(size));
        }
        let mut planes = info(1, 1, 32, BI_RGB);
        planes[12] = 2;
        assert_eq!(refused(&with_bits(planes)), Refusal::Planes(2));
        for width in [0, -1] {
            assert_eq!(
                refused(&with_bits(info(width, 1, 32, BI_RGB))),
                Refusal::Width(width)
            );
        }
        for height in [0, i32::MIN] {
            assert_eq!(
                refused(&with_bits(info(1, height, 32, BI_RGB))),
                Refusal::Height(height)
            );
        }
        for bpp in [0u16, 1, 4, 8, 16, 48] {
            assert_eq!(
                refused(&with_bits(info(1, 1, bpp, BI_RGB))),
                Refusal::BitCount(bpp)
            );
        }
        // BI_RLE8, BI_RLE4, BI_JPEG, BI_PNG; BI_BITFIELDS at 24 bpp.
        for compression in [1u32, 2, 4, 5, 0x0B] {
            assert_eq!(
                refused(&with_bits(info(1, 1, 32, compression))),
                Refusal::Compression(compression)
            );
        }
        assert_eq!(
            refused(&with_bits(info(1, 1, 24, BI_BITFIELDS))),
            Refusal::Compression(BI_BITFIELDS)
        );
        let masks = [0x00FF_0000, 0x0000_FF00, 0x0000_00F0, 0];
        assert_eq!(
            refused(&with_bits(with_masks(V4_HEADER, 1, 1, masks))),
            Refusal::Mask(0xF0)
        );
        assert_eq!(
            Refusal::BitCount(16).to_string(),
            "biBitCount 16",
            "a log line names the field"
        );
        assert_eq!(Refusal::Compression(1).to_string(), "biCompression 1");
    }

    #[test]
    fn a_dib_short_of_its_header_or_its_bits_is_unsupported() {
        assert!(matches!(
            refused(&[40, 0, 0]),
            Refusal::Short { needed: 4, have: 3 }
        ));
        assert!(matches!(
            refused(&info(1, 1, 32, BI_RGB)[..39]),
            Refusal::Short { needed: 40, .. }
        ));
        let mut dib = info(2, 2, 32, BI_RGB);
        dib.extend_from_slice(&[0; 15]);
        assert_eq!(
            refused(&dib),
            Refusal::Short {
                needed: 56,
                have: 55
            }
        );
        // An info header with BI_BITFIELDS owes its three masks after the
        // 40 bytes: 44 bytes are short of the 52 (TEST-006: the masks' arm
        // no test had reached).
        let mut masks = info(1, 1, 32, BI_BITFIELDS);
        masks.extend_from_slice(&[0; 4]);
        assert_eq!(
            refused(&masks),
            Refusal::Short {
                needed: 52,
                have: 44
            }
        );
        // A huge colour table is bounded by the data, not allocated.
        let mut table = header(INFO_HEADER, 1, 1, 32, BI_RGB, u32::MAX);
        table.extend_from_slice(&[0; 4]);
        assert!(matches!(refused(&table), Refusal::Short { .. }));
    }

    /// Past the cap is TooLarge with the RGBA's size, checked before the
    /// buffer is made.
    #[test]
    fn an_image_past_the_cap_is_too_large() {
        let mut dib = info(4, 4, 32, BI_RGB);
        dib.extend_from_slice(&[0; 64]);
        assert!(parse_dib(&dib, 64).is_ok());
        assert_eq!(parse_dib(&dib, 63), Err(DibError::TooLarge { bytes: 64 }));
        // At 24 bpp the RGBA is a third larger than the bits.
        let mut dib = info(4, 4, 24, BI_RGB);
        dib.extend_from_slice(&[0; 48]);
        assert_eq!(parse_dib(&dib, 48), Err(DibError::TooLarge { bytes: 64 }));
    }

    /// The design's 2 × 2 image (docs/design/2026-10-17-clipboard-images.md,
    /// "The DIB we build"), in literal bytes.
    #[test]
    fn the_dib_this_client_offers_is_the_designs_bytes() {
        let rgba = [
            0x10, 0x20, 0x30, 0x40, 0x11, 0x21, 0x31, 0x41, // top row
            0x12, 0x22, 0x32, 0x42, 0x13, 0x23, 0x33, 0x43, // bottom row
        ];
        let mut expected = vec![
            0x28, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00,
            0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00,
        ];
        expected.extend_from_slice(&[0; 16]);
        expected.extend_from_slice(&[
            0x32, 0x22, 0x12, 0x00, 0x33, 0x23, 0x13, 0x00, // bottom row first
            0x30, 0x20, 0x10, 0x00, 0x31, 0x21, 0x11, 0x00,
        ]);
        assert_eq!(build_dib(2, 2, &rgba), expected);
    }

    #[test]
    fn an_image_prints_its_size_alone() {
        let image = RgbaImage {
            width: 2,
            height: 1,
            pixels: vec![0x41; 8],
        };
        assert_eq!(format!("{image:?}"), "RgbaImage(2x1, 8 bytes)");
    }

    proptest! {
        /// Untrusted bytes: a DIB comes from the server, and a parse never
        /// panics, and never allocates past the cap: the one buffer it makes
        /// is the RGBA, made at its size once every bound held.
        #[test]
        fn parsing_arbitrary_bytes_never_panics_or_passes_the_cap(
            data in proptest::collection::vec(any::<u8>(), 0..512),
            cap in 0usize..4096,
        ) {
            if let Ok(image) = parse_dib(&data, cap) {
                prop_assert!(image.pixels.len() <= cap);
                prop_assert!(image.pixels.capacity() <= cap);
                prop_assert_eq!(
                    image.pixels.len() as u64,
                    u64::from(image.width) * u64::from(image.height) * 4
                );
            }
        }

        /// The same over a well-formed header of any kind, so that the
        /// checks past the header are what is exercised.
        #[test]
        fn parsing_arbitrary_bits_behind_a_header_never_panics(
            size in proptest::sample::select(vec![INFO_HEADER, V4_HEADER, V5_HEADER]),
            width in -4i32..9,
            height in -9i32..9,
            bit_count in proptest::sample::select(vec![24u16, 32, 16]),
            compression in 0u32..5,
            colors in 0u32..4,
            rest in proptest::collection::vec(any::<u8>(), 0..400),
            cap in 0usize..400,
        ) {
            let mut data = header(size, width, height, bit_count, compression, colors);
            data.extend_from_slice(&rest);
            if let Ok(image) = parse_dib(&data, cap) {
                prop_assert!(image.pixels.capacity() <= cap);
            }
        }

        /// What this client offers, it reads back: the same pixels, opaque,
        /// since a 32 bpp BI_RGB pixel carries no alpha.
        #[test]
        fn a_built_dib_reads_back_as_its_pixels(
            (width, height, pixels) in (1u32..9, 1u32..9).prop_flat_map(|(w, h)| (
                Just(w),
                Just(h),
                proptest::collection::vec(any::<u8>(), (w * h * 4) as usize),
            )),
        ) {
            let dib = build_dib(width, height, &pixels);
            prop_assert_eq!(dib.len(), 40 + pixels.len());
            let image = parse_dib(&dib, pixels.len()).unwrap();
            let opaque: Vec<u8> = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|[r, g, b, _]| [*r, *g, *b, 0xFF])
                .collect();
            prop_assert_eq!((image.width, image.height), (width, height));
            prop_assert_eq!(image.pixels, opaque);
        }

        /// What this client offers as CF_DIBV5, it reads back: the same
        /// pixels, alpha and all, but for an image whose every alpha is 0,
        /// which reads as opaque by the rule above.
        #[test]
        fn a_built_dibv5_reads_back_as_its_pixels(
            (width, height, pixels) in (1u32..9, 1u32..9).prop_flat_map(|(w, h)| (
                Just(w),
                Just(h),
                proptest::collection::vec(any::<u8>(), (w * h * 4) as usize),
            )),
        ) {
            let dib = build_dibv5(width, height, &pixels);
            prop_assert_eq!(dib.len(), 124 + pixels.len());
            let image = parse_dib(&dib, pixels.len()).unwrap();
            let chunks = pixels.as_chunks::<4>().0;
            let expected: Vec<u8> = if chunks.iter().any(|p| p[3] != 0) {
                pixels.clone()
            } else {
                chunks.iter().flat_map(|[r, g, b, _]| [*r, *g, *b, 0xFF]).collect()
            };
            prop_assert_eq!((image.width, image.height), (width, height));
            prop_assert_eq!(image.pixels, expected);
        }
    }
}
