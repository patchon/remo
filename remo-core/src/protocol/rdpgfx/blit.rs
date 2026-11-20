//! Moving pixels into a `Surface` and out as `Bitmap` updates.
//!
//! The surface blits and the clip and extract helpers the handler's surface
//! commands share. The clipping rules and the sections they answer to are on
//! the functions themselves.

use super::{pixel_buffer_size, Surface};
use crate::bitmap::Bitmap;

/// Copy `h` rows of `w` BGRA pixels from `src` into the surface at (`x`, `y`).
///
/// The rect is clipped to the surface: rows outside it are skipped and the
/// columns past its right edge are dropped. Without the column clip a rect
/// that overhangs the right edge would keep writing into the start of the
/// next row, since the surface is one contiguous buffer, and a server could
/// smear pixels anywhere below the rect (MS-RDPEGFX 2.2.2.1 destRect and
/// 2.2.2.4 fillRects are supposed to lie within the surface, but nothing
/// makes a peer honour that).
pub(super) fn blit_into_surface(s: &mut Surface, x: i32, y: i32, w: usize, h: usize, src: &[u8]) {
    let surface_w = usize::from(s.width);
    let surface_h = usize::from(s.height);
    // A rect that starts left of the surface, past its right edge, or with no
    // columns has nothing inside the surface. `x` is signed only so that the
    // first case can be told apart from a huge one.
    let Ok(x) = usize::try_from(x) else {
        return;
    };
    if x >= surface_w || w == 0 {
        return;
    }
    let n = w.min(surface_w - x) * 4;
    let src_stride = w * 4;
    let dst_stride = surface_w * 4;
    // What core paints is the buffer's again, whatever picture of the
    // frontend's, kept or not, was there (`Surface::frontend`,
    // `Surface::kept`).
    let left = i32::try_from(x).unwrap_or(i32::MAX);
    s.paint_over((
        left,
        y,
        left.saturating_add(i32::try_from(w).unwrap_or(i32::MAX)),
        y.saturating_add(i32::try_from(h).unwrap_or(i32::MAX)),
    ));
    // Past the early returns: a blit that paints nothing allocates nothing.
    let data = s.pixels_mut();
    for row in 0..h {
        // A rect may start above the surface, so the row's destination is
        // computed signed: rows above it are skipped and the first row past
        // the bottom edge ends the blit.
        let Some(dy) = i32::try_from(row)
            .ok()
            .and_then(|r| y.checked_add(r))
            .and_then(|dy| usize::try_from(dy).ok())
        else {
            continue;
        };
        if dy >= surface_h {
            break;
        }
        // usize is 32 bits on wasm32, where a row offset into a surface as
        // wide as the protocol allows can overflow it; a row whose offset
        // does not fit, or does not lie in both buffers, is skipped.
        let Some(src_row) = row
            .checked_mul(src_stride)
            .and_then(|off| src.get(off..off.checked_add(n)?))
        else {
            continue;
        };
        let Some(dst_row) = dy
            .checked_mul(dst_stride)
            .and_then(|off| off.checked_add(x * 4))
            .and_then(|off| data.get_mut(off..off.checked_add(n)?))
        else {
            continue;
        };
        dst_row.copy_from_slice(src_row);
    }
}

/// A pixel count as the signed coordinate the rest of the client works in.
///
/// Every count that reaches this is bounded by a surface or by a destination
/// rect, both of which are u16 on the wire, so it is far inside i32. The
/// conversion saturates rather than wraps so that a count which somehow was
/// not cannot come out as a negative width.
fn signed(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

pub(super) fn make_bitmap(x: i32, y: i32, w: usize, h: usize, data: Vec<u8>) -> Bitmap {
    let (w, h) = (signed(w), signed(h));
    Bitmap {
        dest_left: x,
        dest_top: y,
        // MS-RDPBCGR 2.2.9.1.1.3.1.2.2: destRight and destBottom are
        // inclusive, so an empty rect is never built here.
        dest_right: x.saturating_add(w).saturating_sub(1),
        dest_bottom: y.saturating_add(h).saturating_sub(1),
        width: w,
        height: h,
        bits_per_pixel: 32,
        data,
    }
}

/// Clip an RDPGFX_RECT16 (MS-RDPEGFX 2.2.1.2, exclusive right and bottom) to
/// the surface and return it as `(x, y, w, h)` in surface pixels.
///
/// SOLID_FILL fillRects (2.2.2.4), the SURFACE_TO_SURFACE rectSrc (2.2.2.5)
/// and the SURFACE_TO_CACHE rectSrc (2.2.2.6) are supposed to lie within the
/// surface, but the spec never says so and the
/// corners arrive as unchecked u16: unclipped, a 65535x65535 rect sized a
/// 16 GiB buffer and overflowed the i32 product first (CP-05). Clipping bounds
/// every later size by the surface, which already passed the pixel buffer
/// budget.
pub(super) fn clip_rect_to_surface(
    s: &Surface,
    left: u16,
    top: u16,
    right: u16,
    bottom: u16,
) -> (usize, usize, usize, usize) {
    let (sw, sh) = (usize::from(s.width), usize::from(s.height));
    let x = usize::from(left).min(sw);
    let y = usize::from(top).min(sh);
    let right = usize::from(right).clamp(x, sw);
    let bottom = usize::from(bottom).clamp(y, sh);
    (x, y, right - x, bottom - y)
}

/// The part of `rect` (left, top, width, height, the origin signed) that
/// lies on the surface, as `(x, y, w, h)` in surface pixels, or `None` when
/// none does. A blit paints only that part (`blit_into_surface`), so it is
/// all a bitmap of the blit may show (CH-27).
pub(super) fn clip_to(
    s: &Surface,
    rect: (i32, i32, usize, usize),
) -> Option<(usize, usize, usize, usize)> {
    let (x, y, w, h) = rect;
    let span = |start: i32, len: usize, edge: u16| -> Option<(usize, usize)> {
        let end = i64::from(start).saturating_add(i64::try_from(len).unwrap_or(i64::MAX));
        let start = usize::try_from(start.max(0)).ok()?;
        let end = usize::try_from(end.clamp(0, i64::from(edge))).ok()?;
        (end > start).then(|| (start, end - start))
    };
    let (x, w) = span(x, w, s.width)?;
    let (y, h) = span(y, h, s.height)?;
    Some((x, y, w, h))
}

/// Paint the `w` x `h` rect at (`x`, `y`) of the surface with one BGRA
/// pixel, clipped as `blit_into_surface` clips, without staging a buffer.
pub(super) fn fill_surface(s: &mut Surface, x: i32, y: i32, w: usize, h: usize, pixel: [u8; 4]) {
    let Some((x, y, w, h)) = clip_to(s, (x, y, w, h)) else {
        return;
    };
    let stride = usize::from(s.width) * 4;
    // A fill is core's paint, as a blit is (`Surface::frontend`).
    s.paint_over(super::surface_rect(x, y, w, h));
    let data = s.pixels_mut();
    for row in y..y + h {
        let start = row * stride + x * 4;
        if let Some(line) = data.get_mut(start..start + w * 4) {
            for px in line.as_chunks_mut::<4>().0 {
                *px = pixel;
            }
        }
    }
}

/// Copy the `w` x `h` BGRA block at (`x`, `y`) out of a buffer `stride`
/// pixels wide into a tightly packed one, or `None` when the block is over
/// the pixel buffer budget. Rows the source does not hold stay zero.
///
/// Unlike `crop_bgra` this copy stands even when the block is the whole
/// buffer (CP-12): both callers read out of a surface the handler keeps
/// live for the next command, so the bytes cannot be moved out of it.
pub(super) fn extract_region(
    data: &[u8],
    stride: usize,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
) -> Option<Vec<u8>> {
    let mut out = vec![0u8; pixel_buffer_size(w, h, 4)?];
    if out.is_empty() {
        return Some(out);
    }
    let n = w * 4;
    // The source offset arithmetic is checked because usize is 32-bit on
    // wasm32; a row whose offset overflows or lies past the buffer stays zero.
    let src_row = |row: usize| -> Option<&[u8]> {
        let off = y
            .checked_add(row)?
            .checked_mul(stride)?
            .checked_add(x)?
            .checked_mul(4)?;
        data.get(off..off.checked_add(n)?)
    };
    for (row, dst) in out.chunks_exact_mut(n).enumerate() {
        if let Some(src) = src_row(row) {
            dst.copy_from_slice(src);
        }
    }
    Some(out)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::protocol::rdpgfx::tests::rect_of;

    // ── pure pixel helpers ───────────────────────────────────────────────────

    #[test]
    fn make_bitmap_uses_inclusive_right_and_bottom_edges() {
        let b = make_bitmap(10, 20, 3, 2, vec![0; 24]);
        assert_eq!(rect_of(&b), (10, 20, 12, 21, 3, 2));
        assert_eq!(b.bits_per_pixel, 32);
        assert_eq!(b.data.len(), 24);
    }

    #[test]
    fn extract_region_copies_the_rect_and_zero_fills_rows_past_the_buffer() {
        let data: Vec<u8> = (0..64).collect(); // 4x4 surface
        let region = extract_region(&data, 4, 1, 1, 2, 2).expect("fits the budget");
        let mut expected = data[20..28].to_vec();
        expected.extend_from_slice(&data[36..44]);
        assert_eq!(region, expected);
        let below = extract_region(&data, 4, 0, 3, 1, 2).expect("fits the budget");
        assert_eq!(&below[..4], &data[48..52]);
        assert_eq!(&below[4..], &[0; 4]);
    }

    #[test]
    fn extract_region_is_checked_for_empty_oversized_and_overflowing_rects() {
        let data = [7u8; 16];
        assert_eq!(extract_region(&data, 2, 0, 0, 0, 5), Some(Vec::new()));
        assert_eq!(extract_region(&data, 2, 0, 0, 5, 0), Some(Vec::new()));
        assert_eq!(extract_region(&data, 2, 0, 0, 65535, 65535), None);
        // a source offset that overflows usize is a zero row, not a panic
        let far = extract_region(&data, usize::MAX, 0, 1, 1, 1).expect("1x1 fits");
        assert_eq!(far, [0; 4]);
        let near = extract_region(&data, usize::MAX, 1, 0, 1, 1).expect("1x1 fits");
        assert_eq!(near, [7; 4]);
    }

    // ── properties over arbitrary rects (CH-56) ──────────────────────────────

    use proptest::prelude::*;

    /// A zeroed `w` x `h` surface, as CREATE_SURFACE makes one.
    fn blank(w: u16, h: u16) -> Surface {
        Surface {
            width: w,
            height: h,
            data: vec![0; usize::from(w) * usize::from(h) * 4],
            output_x: 0,
            output_y: 0,
            mapped: true,
            pixels_held: true,
            shown_at: None,
            shown_on: None,
            frontend_pictures: false,
            frontend: Default::default(),
            kept: Vec::new(),
            released: Vec::new(),
        }
    }

    /// Whether pixel (x, y) lies in the rect `(rx, ry, rw, rh)`.
    fn inside((x, y): (usize, usize), (rx, ry, rw, rh): (usize, usize, usize, usize)) -> bool {
        (rx..rx + rw).contains(&x) && (ry..ry + rh).contains(&y)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// A rect clipped from any RECT16 lies on the surface.
        #[test]
        fn clip_rect_to_surface_lies_on_the_surface(
            (sw, sh) in (1u16..32, 1u16..32),
            (l, t, r, b) in (any::<u16>(), any::<u16>(), any::<u16>(), any::<u16>()),
        ) {
            let s = blank(sw, sh);
            let (x, y, w, h) = clip_rect_to_surface(&s, l, t, r, b);
            prop_assert!(x + w <= usize::from(sw) && y + h <= usize::from(sh));
            prop_assert!(w <= usize::from(r.saturating_sub(l)));
            prop_assert!(h <= usize::from(b.saturating_sub(t)));
        }

        /// `clip_to` is the rect's intersection with the surface, worked
        /// out here in i64.
        #[test]
        fn clip_to_is_the_intersection(
            (sw, sh) in (1u16..32, 1u16..32),
            x in prop_oneof![-40i32..40, any::<i32>()],
            y in prop_oneof![-40i32..40, any::<i32>()],
            w in prop_oneof![0usize..48, any::<usize>()],
            h in prop_oneof![0usize..48, any::<usize>()],
        ) {
            let s = blank(sw, sh);
            let span = |start: i32, len: usize, edge: u16| {
                let end = (i64::from(start) + i64::try_from(len).unwrap_or(i64::MAX).min(1 << 40))
                    .min(i64::from(edge));
                let start = i64::from(start).max(0);
                (end > start).then(|| (start as usize, (end - start) as usize))
            };
            let want = span(x, w, sw).zip(span(y, h, sh)).map(|((x, w), (y, h))| (x, y, w, h));
            prop_assert_eq!(clip_to(&s, (x, y, w, h)), want);
        }

        /// A blit changes nothing outside its clipped rect, whatever the
        /// rect and however short its source.
        #[test]
        fn blit_into_surface_writes_only_inside_its_clipped_rect(
            (sw, sh) in (1u16..16, 1u16..16),
            x in -20i32..20,
            y in -20i32..20,
            (w, h) in (0usize..24, 0usize..24),
            short in 0usize..64,
        ) {
            let mut s = blank(sw, sh);
            let src = vec![0xAB; (w * h * 4).saturating_sub(short)];
            blit_into_surface(&mut s, x, y, w, h, &src);
            prop_assert_eq!(s.data.len(), usize::from(sw) * usize::from(sh) * 4);
            let clip = clip_to(&s, (x, y, w, h)).unwrap_or_default();
            for (i, px) in s.data.as_chunks::<4>().0.iter().enumerate() {
                let at = (i % usize::from(sw), i / usize::from(sw));
                prop_assert!(*px == [0; 4] || inside(at, clip), "pixel {:?} written", at);
            }
        }

        /// `extract_region` gives `w` x `h` pixels, each the source's where
        /// the source holds it and zero where it does not.
        #[test]
        fn extract_region_reads_the_source_or_zero(
            (stride, rows) in (1usize..16, 0usize..16),
            (x, y) in (0usize..20, 0usize..20),
            (w, h) in (0usize..20, 0usize..20),
        ) {
            let data: Vec<u8> = (0..stride * rows * 4).map(|i| (i % 251) as u8 + 1).collect();
            let out = extract_region(&data, stride, x, y, w, h).expect("small rects fit");
            prop_assert_eq!(out.len(), w * h * 4);
            for row in 0..h {
                let off = ((y + row) * stride + x) * 4;
                let want = data.get(off..off + w * 4);
                let got = &out[row * w * 4..(row + 1) * w * 4];
                match want {
                    Some(want) => prop_assert_eq!(got, want),
                    None => prop_assert!(got.iter().all(|&b| b == 0)),
                }
            }
        }
    }
}
