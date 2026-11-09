//! High-DPI: how a window measured in window coordinates (a browser's CSS
//! pixels) becomes a desktop in device pixels, and the scale
//! that keeps that desktop legible.
//!
//! On a Retina display a window of 1280x800 window coordinates covers
//! 2560x1600 device pixels. Asking the server for 1280x800 and letting the
//! compositor stretch it gives the soft picture the browser used to show;
//! asking for 2560x1600 with a 200% `DesktopScaleFactor` gives a picture as
//! sharp as the display and the same apparent size, which is what the browser
//! does now. On an ordinary display the ratio is exactly one and nothing here
//! changes a byte on the wire.

use crate::DisplayScale;

/// The largest denominator [`PixelRatio::from_f64`] gives a ratio. A
/// browser's ratio is the platform's scale times the page zoom, each usually
/// a fraction of small whole numbers (5/4, 3/2, 2/3, 11/10), and their
/// products fit well under this.
const MAX_DENOMINATOR: u32 = 1000;

/// Device pixels per window coordinate, kept as a fraction so a size
/// converts exactly and without a float cast. A browser reports one as a
/// float, `devicePixelRatio`, which [`from_f64`](Self::from_f64) turns into
/// the fraction; [`measure`](Self::measure) makes one from two widths, as
/// `from_f64` and the tests do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRatio {
    device: u32,
    window: u32,
}

impl PixelRatio {
    /// One device pixel per window coordinate: an ordinary display, or a
    /// window that was not given High-DPI.
    pub const ONE: Self = Self {
        device: 1,
        window: 1,
    };

    /// The ratio of a window `window_width` coordinates wide whose drawable
    /// is `drawable_width` pixels wide. One when either is zero, which a
    /// minimised window can report.
    pub fn measure(window_width: u32, drawable_width: u32) -> Self {
        if window_width == 0 || drawable_width == 0 {
            return Self::ONE;
        }
        let common = gcd(window_width, drawable_width);
        Self {
            device: drawable_width / common,
            window: window_width / common,
        }
    }

    /// The ratio a float stands for, such as a browser's `devicePixelRatio`:
    /// the nearest fraction whose denominator is at most 1000, in lowest
    /// terms, so that sizes convert with the same exact integer arithmetic
    /// as a [`measure`](Self::measure)d ratio.
    ///
    /// A browser reports its ratio as a float, the platform's scale times
    /// the page zoom, and a float is rarely the fraction it stands for: 2/3
    /// that went through an `f32` reads 0.6666666865348816. A fraction with
    /// a denominator up to 1000 comes back exactly from its `f64`, and from
    /// noise as small as that `f32`'s at the ratios displays have, because
    /// two such fractions are at least a millionth apart. Any other ratio is
    /// within half a thousandth of the one given: at most a pixel across
    /// 2000 window coordinates.
    ///
    /// `None` for NaN, an infinity, zero or a negative number, and for a
    /// ratio whose nearest such fraction is 0 or has a numerator past
    /// `u32::MAX`: none of those is a display.
    pub fn from_f64(ratio: f64) -> Option<Self> {
        if !ratio.is_finite() || ratio <= 0.0 {
            return None;
        }
        // Every denominator in turn, keeping the nearest. A tie keeps the
        // smaller denominator, and equal fractions compute to the same
        // float, so the one kept is in lowest terms. A thousand
        // multiplications, once per display measured.
        let (mut best, mut best_error) = ((0.0, 1), f64::INFINITY);
        for window in 1..=MAX_DENOMINATOR {
            let device = (ratio * f64::from(window)).round();
            let error = (device / f64::from(window) - ratio).abs();
            if error < best_error {
                (best, best_error) = ((device, window), error);
            }
        }
        let (device, window) = best;
        if !(1.0..=f64::from(u32::MAX)).contains(&device) {
            return None;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a whole number in 1..=u32::MAX, checked on the line above"
        )]
        let device = device as u32;
        Some(Self::measure(window, device))
    }

    /// The desktop, in device pixels, that fills a window of `window`
    /// coordinates: rounded to the nearest pixel and held to what a session
    /// size can be, `1..=u16::MAX`.
    pub fn device_size(self, window: (u32, u32)) -> (u16, u16) {
        let axis = |v: u32| {
            let pixels = (u64::from(v) * u64::from(self.device) + u64::from(self.window) / 2)
                / u64::from(self.window);
            u16::try_from(pixels.clamp(1, u64::from(u16::MAX))).unwrap_or(u16::MAX)
        };
        (axis(window.0), axis(window.1))
    }

    /// A signed distance in window coordinates, such as one display's
    /// position relative to another, in device pixels: rounded to the
    /// nearest, a half away from zero, and wide enough never to overflow.
    pub(crate) fn device_offset(self, v: i32) -> i64 {
        let (num, den) = (
            i64::from(v) * i64::from(self.device),
            i64::from(self.window),
        );
        let rounded = (num.abs() + den / 2) / den;
        if num < 0 {
            -rounded
        } else {
            rounded
        }
    }

    /// The pointer pixel a position `v` in window coordinates falls in, such
    /// as a browser pointer event's CSS position from a canvas's edge: `v`
    /// times the ratio, floored, since a pixel holds every position from its
    /// own edge to the next one's.
    ///
    /// Floored after the multiplication, not rounded to a whole window
    /// coordinate before it, which at a ratio of 2 would reach only the even
    /// pixels (the reason [`retarget_pointer`] leaves a position inside its
    /// own window untouched). NaN is 0, and a position past what an `i32`
    /// holds either way is held at its end.
    ///
    /// [`retarget_pointer`]: super::monitors::retarget_pointer
    pub fn pointer_pixel(self, v: f64) -> i32 {
        let px = (v * f64::from(self.device) / f64::from(self.window)).floor();
        if px.is_nan() {
            return 0;
        }
        #[allow(
            clippy::cast_possible_truncation,
            reason = "floored, so whole; a float-to-int `as` saturates at the i32 range, which \
                      is the rule here, and NaN has returned above"
        )]
        let px = px as i32;
        px
    }

    /// The window, in window coordinates, that a `desktop` of device pixels
    /// fills: what the window is set to when the server answers with a size.
    pub fn window_size(self, desktop: (u16, u16)) -> (u32, u32) {
        let axis = |v: u16| {
            let coords = (u64::from(v) * u64::from(self.window) + u64::from(self.device) / 2)
                / u64::from(self.device);
            u32::try_from(coords.max(1)).unwrap_or(u32::MAX)
        };
        (axis(desktop.0), axis(desktop.1))
    }

    /// `device` pixels as a length in window coordinates, not rounded: the
    /// length a browser gives a canvas of `device` pixels in CSS px, so that
    /// each of its pixels is one of the display's.
    ///
    /// [`window_size`](Self::window_size) rounds to whole window
    /// coordinates, as a window system's sizes are. A CSS length may have a
    /// fraction (CSS Values 4, `<length>`), and rounded, 1126 pixels at 110%
    /// would be stretched over 1024 CSS px rather than 1023.64 and resampled
    /// across their whole width. The quotient is the float nearest
    /// `device / ratio` wherever `device` times the ratio's denominator is
    /// below 2^53: for any `u32` at every ratio [`from_f64`](Self::from_f64)
    /// gives, whose denominators are at most 1000.
    pub fn window_extent(self, device: u32) -> f64 {
        f64::from(device) * f64::from(self.window) / f64::from(self.device)
    }

    /// A length in window coordinates as device pixels, such as a browser
    /// canvas's box from `getBoundingClientRect()`: times the ratio, rounded
    /// to the nearest, a half up, as [`device_size`](Self::device_size)
    /// rounds, so that the box of a canvas shown at its
    /// [`window_extent`](Self::window_extent) measures as the canvas's own
    /// pixels again.
    ///
    /// Not held to a session size as `device_size` is: a box of no length is
    /// a pointer space of none, not of one pixel. NaN and a negative length,
    /// which no box has, are 0 as well, and a length past what a `u32` holds
    /// is held at its end.
    pub fn device_extent(self, window: f64) -> u32 {
        let pixels = (window * f64::from(self.device) / f64::from(self.window)).round();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "rounded, so whole; a float-to-int `as` saturates at the u32 range, taking \
                      a negative length to 0 and NaN to 0, which is the rule here"
        )]
        let pixels = pixels as u32;
        pixels
    }

    /// The `DesktopScaleFactor` that makes a desktop of this many more pixels
    /// read at the same size, or `None` for a ratio that rounds or clamps to
    /// 100%: every ratio below one is clamped up to 100%, as
    /// [`DisplayScale::from_ratio`] clamps into 100..=500, and a ratio above
    /// five gives the 500% ceiling.
    ///
    /// `None` rather than a 100% scale so an ordinary display's login block
    /// is the one it always was: the scale lives in Client Core Data's
    /// optional tail (MS-RDPBCGR 2.2.1.3.2), which is left off entirely when
    /// there is nothing to put in it. The browser's login takes its scale
    /// from here too (`login_scale` in `remo-wasm`).
    pub fn desktop_scale(self) -> Option<DisplayScale> {
        DisplayScale::from_ratio(f64::from(self.device) / f64::from(self.window))
            .filter(|scale| scale.desktop() != 100)
    }

    /// The scale to ask a running session's desktop for, when it has `now`:
    /// [`desktop_scale`](Self::desktop_scale), except that a desktop scaled
    /// for a denser display is asked for 100% outright once the window is on
    /// an ordinary one. No scale goes out as 0 and 0, which MS-RDPEDISP
    /// 2.2.2.2.1 has the server ignore, leaving the old scale in place. A
    /// desktop that never had one still asks with none, as it always did.
    pub fn scale_to_ask(self, now: Option<DisplayScale>) -> Option<DisplayScale> {
        self.desktop_scale().or_else(|| {
            now.filter(|scale| scale.desktop() != 100)
                .and_then(|_| DisplayScale::new(100, 100))
        })
    }
}

impl PixelRatio {
    /// How long `v` device pixels of a pointer image are once
    /// [`window_cursor`](Self::window_cursor) has shrunk them: rounded to
    /// the nearest, never below one, and unchanged at a ratio of one or less,
    /// which it does not enlarge.
    pub(crate) fn window_length(self, v: u32) -> u32 {
        if self.device <= self.window {
            return v;
        }
        let scaled = (u64::from(v) * u64::from(self.window) + u64::from(self.device) / 2)
            / u64::from(self.device);
        u32::try_from(scaled.max(1)).unwrap_or(1)
    }

    /// A pointer image the server drew in device pixels, as a cursor shown in
    /// window coordinates wants it, which is how a CSS `cursor` image shows
    /// one. Returns the RGBA bytes, the width, the height and the hotspot.
    ///
    /// A cursor image's pixels are shown as window coordinates, so unshrunk
    /// at a 200% scale grd's 64x64 pointer comes out twice the size of the
    /// system cursor. Shrinking it gives the size back and costs sharpness: on a
    /// Retina display the pointer is drawn at half the display's resolution,
    /// as it was before High-DPI, unless the cursor can carry the server's
    /// image beside this one, as [`cursor_pair`](Self::cursor_pair) gives
    /// it for the page's `image-set`. Each output pixel is the
    /// alpha-weighted mean of the source pixels it covers, so an antialiased
    /// edge keeps its colour rather than darkening toward whatever a
    /// transparent pixel's RGB holds. At a ratio of one or less, or for bytes
    /// that are not a `width` x `height` image, the input comes back
    /// unchanged but for the hotspot, which is held to the image's last
    /// pixel on every path.
    pub fn window_cursor(
        self,
        rgba: &[u8],
        width: u32,
        height: u32,
        hot: (u32, u32),
    ) -> (Vec<u8>, u32, u32, (u32, u32)) {
        if !self.shrinks(rgba, width, height) {
            return (rgba.to_vec(), width, height, hot_within(hot, width, height));
        }
        let (out_w, out_h) = (self.window_length(width), self.window_length(height));
        // The source span output index `i` of `out` covers, never empty.
        let span = |i: u32, out: u32, src: u32| {
            let lo = u64::from(i) * u64::from(src) / u64::from(out);
            let hi = (u64::from(i + 1) * u64::from(src) / u64::from(out)).max(lo + 1);
            lo..hi.min(u64::from(src))
        };
        let row = u64::from(width) * 4;
        let mut out = Vec::with_capacity(
            usize::try_from(u64::from(out_w) * u64::from(out_h) * 4).unwrap_or(0),
        );
        for oy in 0..out_h {
            for ox in 0..out_w {
                let (mut alpha, mut count, mut colour) = (0u64, 0u64, [0u64; 3]);
                for sy in span(oy, out_h, height) {
                    for sx in span(ox, out_w, width) {
                        let at = usize::try_from(sy * row + sx * 4).unwrap_or(usize::MAX);
                        let Some(px) = rgba.get(at..at.saturating_add(4)) else {
                            continue;
                        };
                        let a = u64::from(px[3]);
                        for (sum, &c) in colour.iter_mut().zip(&px[..3]) {
                            *sum += u64::from(c) * a;
                        }
                        alpha += a;
                        count += 1;
                    }
                }
                let byte = |v: u64| u8::try_from(v).unwrap_or(u8::MAX);
                for sum in colour {
                    out.push(byte((sum + alpha / 2).checked_div(alpha).unwrap_or(0)));
                }
                out.push(byte((alpha + count / 2) / count.max(1)));
            }
        }
        let shrink_hot = |v: u32| {
            let scaled = u64::from(v) * u64::from(self.window) / u64::from(self.device);
            u32::try_from(scaled).unwrap_or(0)
        };
        let hot = hot_within((shrink_hot(hot.0), shrink_hot(hot.1)), out_w, out_h);
        (out, out_w, out_h, hot)
    }
}

/// A cursor's hotspot held to its image's last pixel, where
/// [`CursorPair::hot`] says it lies. A server's pointer PDU does not bound
/// it (CH-49), and the page hands a CSS `cursor` one inside its image
/// (BR-7). One copy (audit 2026-10-22, REF-005): the pointer cache holds
/// every image to it, and a cursor made at any ratio is held to it again
/// for its own size.
pub(crate) fn hot_within(hot: (u32, u32), width: u32, height: u32) -> (u32, u32) {
    (
        hot.0.min(width.saturating_sub(1)),
        hot.1.min(height.saturating_sub(1)),
    )
}

/// A cursor image's pixels: `width * height * 4` bytes of RGBA, top row
/// first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorPixels {
    /// The RGBA bytes.
    pub rgba: Vec<u8>,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// A pointer image as a cursor that carries two resolutions takes it
/// ([`PixelRatio::cursor_pair`]): the image in window coordinates with its
/// hotspot, and the server's own pixels for a display of the ratio's
/// density.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorPair {
    /// The image in window coordinates,
    /// [`window_cursor`](PixelRatio::window_cursor)'s.
    pub base: CursorPixels,
    /// The hotspot on `base`, in window coordinates, `window_cursor`'s.
    pub hot: (u32, u32),
    /// The server's image, padded to the ratio times `base`, or `None` when
    /// `base` was not shrunk and so is the server's image already.
    pub sharp: Option<CursorPixels>,
}

impl PixelRatio {
    /// [`window_cursor`](Self::window_cursor)'s image, and beside it the
    /// server's own, for a cursor that carries both: the page's CSS
    /// `image-set` does, and a High-DPI display shows the second at the
    /// panel's resolution, at the size of the first (measured on macOS
    /// 2026-10-03, in Chrome and Safari and with a native macOS cursor given
    /// both images: grd's 64x64 pointer at 200% as its own pixels, 32 points
    /// across, where the shrunk one alone was drawn at half the panel's
    /// resolution).
    ///
    /// The sharp image is there exactly when the base was shrunk: a ratio
    /// above one, and bytes that are a `width` x `height` image. It is the
    /// server's image with transparent pixels added on the right and at the
    /// bottom, up to the ratio times the base rounded up, which at a ratio
    /// of 2 is exactly twice the base. A native macOS cursor takes each image
    /// as a picture of the base's size in points and resampled one that was
    /// not that size times the panel's scale: a 33x33 image beside the 17x17
    /// base a 33x33 pointer shrinks to lost the sharpness it was there for,
    /// and Chrome resampled a 2x image of odd size too (both measured
    /// 2026-10-03). Where the ratio times the base falls short of the image,
    /// which a whole ratio above 2 can give by rounding the base down, the
    /// image is kept whole rather than cut to it.
    ///
    /// The hotspot is the base's, in window coordinates, the unit CSS
    /// `cursor` takes it in for both images. On the sharp image it falls at the ratio times
    /// that, so a hotspot the server put on an odd device pixel is shown up
    /// to one device pixel above or to the left of it at a ratio of 2: grd's
    /// (21, 13) is (10, 6) on the base and device pixel (20, 12).
    pub fn cursor_pair(self, rgba: &[u8], width: u32, height: u32, hot: (u32, u32)) -> CursorPair {
        let shrunk = self.shrinks(rgba, width, height);
        let (base, base_w, base_h, hot) = self.window_cursor(rgba, width, height, hot);
        let padded = |base: u32, image: u32| {
            let up = (u64::from(base) * u64::from(self.device)).div_ceil(u64::from(self.window));
            u32::try_from(up).map_or(image, |up| up.max(image))
        };
        let sharp = shrunk.then(|| {
            pad(
                rgba,
                (width, height),
                (padded(base_w, width), padded(base_h, height)),
            )
        });
        CursorPair {
            base: CursorPixels {
                rgba: base,
                width: base_w,
                height: base_h,
            },
            hot,
            sharp,
        }
    }

    /// Whether [`window_cursor`](Self::window_cursor) shrinks `rgba`: at a
    /// ratio above one, and only bytes that are a `width` x `height` image.
    fn shrinks(self, rgba: &[u8], width: u32, height: u32) -> bool {
        let expected = u64::from(width) * u64::from(height) * 4;
        self.device > self.window && u64::try_from(rgba.len()).ok() == Some(expected)
    }
}

/// `rgba`, an image of `size`, with transparent pixels added on the right and
/// at the bottom to make it `to`, which is no smaller either way. The image
/// as it is when `to` is too large to hold, which takes a ratio no display
/// has.
fn pad(rgba: &[u8], size: (u32, u32), to: (u32, u32)) -> CursorPixels {
    let bytes = |w: u32, h: u32| {
        u64::from(w)
            .checked_mul(u64::from(h))
            .and_then(|n| n.checked_mul(4))
            .and_then(|n| usize::try_from(n).ok())
    };
    let (Some(len), Some(row), Some(to_row)) =
        (bytes(to.0, to.1), bytes(size.0, 1), bytes(to.0, 1))
    else {
        return CursorPixels {
            rgba: rgba.to_vec(),
            width: size.0,
            height: size.1,
        };
    };
    let mut out = vec![0; len];
    // An image no pixel wide has no rows to copy, and `chunks_exact` takes
    // no length of 0.
    if row > 0 {
        for (from, into) in rgba.chunks_exact(row).zip(out.chunks_exact_mut(to_row)) {
            if let Some(into) = into.get_mut(..row) {
                into.copy_from_slice(from);
            }
        }
    }
    CursorPixels {
        rgba: out,
        width: to.0,
        height: to.1,
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::{gcd, CursorPixels, PixelRatio, MAX_DENOMINATOR};
    use crate::DisplayScale;
    use proptest::prelude::*;

    // ---- from_f64 --------------------------------------------------------

    #[test]
    fn a_browsers_ratio_is_the_fraction_it_stands_for() {
        // devicePixelRatio as the page reads it: the platform's scale, times
        // the page zoom.
        for (ratio, window, device) in [
            (1.0, 1, 1),
            (1.25, 4, 5),
            (1.5, 2, 3),
            (1.75, 4, 7),
            (2.0, 1, 2),
            (2.25, 4, 9),
            (2.5, 2, 5),
            (3.0, 1, 3),
            (0.5, 2, 1),
            (1.1, 10, 11),
            (0.9, 10, 9),
        ] {
            assert_eq!(
                PixelRatio::from_f64(ratio),
                Some(PixelRatio::measure(window, device)),
                "{ratio}"
            );
        }
    }

    #[test]
    fn a_ratio_that_went_through_a_narrower_float_is_still_its_fraction() {
        // 2/3 held as an f32 reads back as 0.6666666865348816, 1.1 as
        // 1.100000023841858: close to the fraction, not equal to it.
        assert_eq!(
            PixelRatio::from_f64(f64::from(2.0f32 / 3.0)),
            Some(PixelRatio::measure(3, 2))
        );
        assert_eq!(
            PixelRatio::from_f64(f64::from(1.1f32)),
            Some(PixelRatio::measure(10, 11))
        );
    }

    #[test]
    fn what_is_not_a_ratio_is_refused() {
        // A page that could not measure, and ratios no fraction here can
        // stand for: nearer 0 than 1/1000, or past what a u32 holds.
        for ratio in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            0.0,
            -0.0,
            -1.5,
            1e-9,
            1e12,
        ] {
            assert_eq!(PixelRatio::from_f64(ratio), None, "{ratio}");
        }
    }

    #[test]
    fn a_ratio_from_a_float_sizes_like_a_measured_one() {
        let ratio = PixelRatio::from_f64(1.25).unwrap();
        assert_eq!(ratio.device_size((1280, 800)), (1600, 1000));
        assert_eq!(ratio.window_size((1600, 1000)), (1280, 800));
        assert_eq!(ratio.desktop_scale(), DisplayScale::new(125, 100));
        assert_eq!(PixelRatio::from_f64(1.0), Some(PixelRatio::ONE));
        assert_eq!(PixelRatio::ONE.desktop_scale(), None);
    }

    proptest! {
        /// Every fraction with a denominator the constructor allows comes
        /// back exactly from its float, reduced as `measure` reduces it.
        #[test]
        fn a_fraction_comes_back_from_its_float(
            window in 1u32..=MAX_DENOMINATOR,
            device in 1u32..100_000,
        ) {
            let ratio = f64::from(device) / f64::from(window);
            prop_assert_eq!(
                PixelRatio::from_f64(ratio),
                Some(PixelRatio::measure(window, device))
            );
        }

        /// Any other ratio becomes the nearest such fraction, in lowest
        /// terms, which is never further than half a thousandth from it.
        /// Nearest as found by trying every denominator in exact integer
        /// arithmetic, not by the floats `from_f64` itself compares.
        #[test]
        fn any_ratio_is_the_nearest_bounded_fraction(ratio in 0.001f64..1000.0) {
            let r = PixelRatio::from_f64(ratio).unwrap();
            prop_assert!(r.window >= 1 && r.window <= MAX_DENOMINATOR);
            prop_assert_eq!(gcd(r.device, r.window), 1);
            let value = f64::from(r.device) / f64::from(r.window);
            prop_assert!((value - ratio).abs() <= 0.5 / f64::from(MAX_DENOMINATOR) + 1e-12);
            let best = nearest(ratio);
            prop_assert!(
                no_further(dyadic(ratio), (r.device, r.window), best),
                "{}/{} for {} where {}/{} is nearer",
                r.device, r.window, ratio, best.0, best.1
            );
        }
    }

    #[test]
    fn the_exact_search_finds_what_the_float_one_should() {
        // The property's own oracle, checked on ratios with a known answer.
        assert_eq!(nearest(1.25), (5, 4));
        assert_eq!(nearest(f64::from(2.0f32 / 3.0)), (2, 3));
        assert_eq!(nearest(0.001), (1, 1000));
        let third = dyadic(4.0 / 3.0);
        assert!(no_further(third, (4, 3), (4, 3)));
        assert!(!no_further(third, (1333, 1000), (4, 3)));
        assert!(no_further(third, (4, 3), (1333, 1000)));
    }

    /// `ratio`, a positive normal float below 2^52, as the exact fraction
    /// `m / 2^k` every such float is.
    fn dyadic(ratio: f64) -> (u128, u32) {
        let bits = ratio.to_bits();
        let exponent = u32::try_from(bits >> 52).unwrap();
        assert!((1..1075).contains(&exponent), "{ratio}");
        (
            u128::from(bits & ((1 << 52) - 1) | 1 << 52),
            1075 - exponent,
        )
    }

    /// How far `device / window` is from `m / 2^k`, in units of
    /// `1 / (window * 2^k)`.
    fn distance((m, k): (u128, u32), device: u32, window: u32) -> u128 {
        (u128::from(device) << k).abs_diff(m * u128::from(window))
    }

    /// The fraction `(device, window)` with `window` up to 1000 nearest
    /// `ratio`, trying the two numerators either side of it for every
    /// denominator. A tie keeps the smaller denominator, as `from_f64` does.
    fn nearest(ratio: f64) -> (u32, u32) {
        let exact @ (m, k) = dyadic(ratio);
        let mut best: Option<(u32, u32, u128)> = None;
        for window in 1..=MAX_DENOMINATOR {
            let below = u32::try_from((m * u128::from(window)) >> k).unwrap();
            for device in [below, below + 1].into_iter().filter(|&d| d > 0) {
                let d = distance(exact, device, window);
                if best.is_none_or(|(_, w, bd)| d * u128::from(w) < bd * u128::from(window)) {
                    best = Some((device, window, d));
                }
            }
        }
        let (device, window, _) = best.unwrap();
        (device, window)
    }

    /// Whether fraction `a` is no further from `m / 2^k` than `b` is, give
    /// or take `m / 2^(k + 48)`: the ratio over 2^48, above the few ulps
    /// `from_f64`'s floats can misjudge two distances by, and far below the
    /// millionth any two fractions with denominators up to 1000 are apart.
    fn no_further(exact @ (m, _): (u128, u32), a: (u32, u32), b: (u32, u32)) -> bool {
        let (da, db) = (distance(exact, a.0, a.1), distance(exact, b.0, b.1));
        let (qa, qb) = (u128::from(a.1), u128::from(b.1));
        // da / qa <= db / qb + m / 2^48, each side times qa * qb * 2^48.
        let ours = da.checked_mul(qb).and_then(|v| v.checked_mul(1 << 48));
        let theirs = db * qa * (1 << 48) + m * qa * qb;
        ours.is_some_and(|ours| ours <= theirs)
    }

    // ---- pointer_pixel ---------------------------------------------------

    #[test]
    fn a_css_position_is_the_pointer_pixel_it_falls_in() {
        let retina = PixelRatio::measure(1, 2);
        assert_eq!(retina.pointer_pixel(10.5), 21, "an odd pixel");
        assert_eq!(retina.pointer_pixel(10.0), 20);
        assert_eq!(retina.pointer_pixel(10.75), 21, "floored, not rounded");
        assert_eq!(retina.pointer_pixel(-0.25), -1, "left of the edge");
        assert_eq!(PixelRatio::measure(2, 3).pointer_pixel(1.0), 1);
        assert_eq!(PixelRatio::ONE.pointer_pixel(3.99), 3);
    }

    #[test]
    fn a_position_that_is_no_number_is_0_and_one_too_far_saturates() {
        let retina = PixelRatio::measure(1, 2);
        assert_eq!(retina.pointer_pixel(f64::NAN), 0);
        assert_eq!(retina.pointer_pixel(f64::INFINITY), i32::MAX);
        assert_eq!(retina.pointer_pixel(1e300), i32::MAX);
        assert_eq!(retina.pointer_pixel(f64::NEG_INFINITY), i32::MIN);
        assert_eq!(retina.pointer_pixel(-1e300), i32::MIN);
    }

    #[test]
    fn a_window_moved_to_the_retina_panel_asks_for_its_scale() {
        let retina = PixelRatio::measure(1280, 2560);
        assert_eq!(retina.scale_to_ask(None), DisplayScale::new(200, 100));
        assert_eq!(
            retina.scale_to_ask(DisplayScale::new(200, 100)),
            DisplayScale::new(200, 100)
        );
    }

    #[test]
    fn a_window_moved_off_it_asks_for_100_percent_outright() {
        // No scale is 0 and 0 on the wire, which asks the server to ignore
        // the pair (MS-RDPEDISP 2.2.2.2.1) and so to keep the 200% it has.
        assert_eq!(
            PixelRatio::ONE.scale_to_ask(DisplayScale::new(200, 100)),
            DisplayScale::new(100, 100)
        );
    }

    #[test]
    fn an_ordinary_display_still_says_nothing() {
        // The bytes it always sent: nothing to undo, so no scale.
        assert_eq!(PixelRatio::ONE.scale_to_ask(None), None);
        assert_eq!(
            PixelRatio::ONE.scale_to_ask(DisplayScale::new(100, 100)),
            None
        );
    }

    #[test]
    fn an_offset_in_window_coordinates_scales_either_way() {
        let retina = PixelRatio::measure(1280, 2560);
        assert_eq!(retina.device_offset(-204), -408);
        assert_eq!(retina.device_offset(1512), 3024);
        assert_eq!(PixelRatio::ONE.device_offset(-1920), -1920);
        // 1.5x rounds to the nearest pixel, away from zero at a half.
        let odd = PixelRatio::measure(2, 3);
        assert_eq!(odd.device_offset(3), 5);
        assert_eq!(odd.device_offset(-3), -5);
        assert_eq!(retina.device_offset(i32::MIN), i64::from(i32::MIN) * 2);
    }

    #[test]
    fn a_retina_window_is_twice_its_size_in_device_pixels() {
        let ratio = PixelRatio::measure(1280, 2560);
        assert_eq!(ratio.device_size((1280, 800)), (2560, 1600));
        assert_eq!(ratio.window_size((2560, 1600)), (1280, 800));
        assert_eq!(ratio.desktop_scale(), DisplayScale::new(200, 100));
    }

    #[test]
    fn an_ordinary_display_changes_nothing() {
        // No scale at all, not a 100% one: the login block for an ordinary
        // display stays byte-identical to what it was (MS-RDPBCGR 2.2.1.3.2
        // optional tail left off), as the browser does.
        for ratio in [PixelRatio::ONE, PixelRatio::measure(1280, 1280)] {
            assert_eq!(ratio.device_size((1301, 777)), (1301, 777));
            assert_eq!(ratio.window_size((1301, 777)), (1301, 777));
            assert_eq!(ratio.desktop_scale(), None);
        }
    }

    #[test]
    fn a_ratio_outside_the_scale_range_clamps() {
        // CH-67: below one clamps up to 100%, which is no scale at all;
        // above five stops at MS-RDPEDISP 2.2.2.2.1's 500%.
        assert_eq!(PixelRatio::measure(2, 1).desktop_scale(), None);
        assert_eq!(
            PixelRatio::measure(1, 6).desktop_scale(),
            DisplayScale::new(500, 100)
        );
    }

    #[test]
    fn a_ratio_that_cannot_be_measured_is_one() {
        // A minimised window can report a zero size.
        assert_eq!(PixelRatio::measure(0, 2560), PixelRatio::ONE);
        assert_eq!(PixelRatio::measure(1280, 0), PixelRatio::ONE);
    }

    #[test]
    fn a_fractional_ratio_rounds_to_the_nearest_pixel() {
        // A 150% Windows or GNOME display.
        let ratio = PixelRatio::measure(1000, 1500);
        assert_eq!(ratio.device_size((1301, 777)), (1952, 1166));
        assert_eq!(ratio.window_size((1952, 1166)), (1301, 777));
        assert_eq!(ratio.desktop_scale(), DisplayScale::new(150, 100));
    }

    #[test]
    fn device_sizes_stay_inside_what_a_session_can_carry() {
        let ratio = PixelRatio::measure(1280, 2560);
        assert_eq!(ratio.device_size((60_000, 0)), (u16::MAX, 1));
        assert_eq!(PixelRatio::ONE.window_size((0, 0)), (1, 1));
    }

    // ---- window_extent and device_extent ---------------------------------

    // The exact value is the test here and below: the same arithmetic on
    // both sides, or a whole number. `allow` rather than `expect`, since
    // clippy 1.98 (the gate's oldest toolchain, `make ci`) lints a float
    // `assert_eq!` and 1.99 does not, so an `expect` is unfulfilled on one
    // of the two toolchains the gate runs on.
    #[allow(clippy::float_cmp)]
    #[test]
    fn a_desktop_shown_at_110_percent_keeps_its_fraction() {
        // 1126 device pixels at 11/10 are 1023.636... CSS px, where
        // window_size rounds to 1024 and the picture would be stretched by
        // 0.36 px across its width.
        let ratio = PixelRatio::measure(10, 11);
        assert_eq!(ratio.window_extent(1126), 11_260.0 / 11.0);
        assert!((ratio.window_extent(1126) - 1023.636).abs() < 1e-3);
        assert_eq!(ratio.window_size((1126, 844)), (1024, 767));
    }

    // Exact whole numbers compared exactly (the `allow`'s reason is above).
    #[allow(clippy::float_cmp)]
    #[test]
    fn a_whole_extent_is_exact() {
        // A 2x display at a 2/3 page zoom: 2560 device pixels are 1920 CSS
        // px, not a float near it.
        assert_eq!(PixelRatio::measure(3, 4).window_extent(2560), 1920.0);
        assert_eq!(PixelRatio::ONE.window_extent(1301), 1301.0);
        assert_eq!(PixelRatio::ONE.window_extent(0), 0.0);
    }

    #[test]
    fn a_box_is_its_device_pixels_to_the_nearest_a_half_up() {
        let ratio = PixelRatio::measure(10, 11);
        assert_eq!(ratio.device_extent(11_260.0 / 11.0), 1126);
        let retina = PixelRatio::measure(1, 2);
        assert_eq!(retina.device_extent(1023.25), 2047, "2046.5, a half up");
        assert_eq!(retina.device_extent(1023.2), 2046);
        assert_eq!(PixelRatio::ONE.device_extent(2.5), 3);
        assert_eq!(PixelRatio::ONE.device_extent(2.499), 2);
    }

    #[test]
    fn a_box_of_no_length_is_no_pixels_where_a_session_size_is_one() {
        // device_size holds a side to 1, since no session is 0 pixels wide;
        // a box of 0 is a canvas not laid out, whose pointer space is empty.
        assert_eq!(PixelRatio::ONE.device_extent(0.0), 0);
        assert_eq!(PixelRatio::ONE.device_size((0, 0)), (1, 1));
        let quarter = PixelRatio::measure(4, 1);
        assert_eq!(quarter.device_extent(1.0), 0, "a quarter of a pixel");
        assert_eq!(quarter.device_size((1, 1)), (1, 1));
    }

    #[test]
    fn a_length_that_is_no_box_is_0_and_one_too_long_saturates() {
        let retina = PixelRatio::measure(1, 2);
        assert_eq!(retina.device_extent(f64::NAN), 0);
        assert_eq!(retina.device_extent(-1.0), 0);
        assert_eq!(retina.device_extent(-0.2), 0);
        assert_eq!(retina.device_extent(f64::NEG_INFINITY), 0);
        assert_eq!(retina.device_extent(f64::INFINITY), u32::MAX);
        assert_eq!(retina.device_extent(1e300), u32::MAX);
    }

    /// Ratios as `from_f64` gives them for the floats a browser reports:
    /// every whole percent up to 1000%, and the page zooms that are no whole
    /// percent (1/3 and 2/3 among them) at the display scales a desk has.
    fn grid() -> impl Strategy<Value = PixelRatio> {
        let zooms = vec![
            0.25,
            1.0 / 3.0,
            0.5,
            2.0 / 3.0,
            0.75,
            0.8,
            0.9,
            1.0,
            1.1,
            1.25,
            1.5,
            1.75,
            2.0,
            2.5,
            3.0,
            4.0,
            5.0,
        ];
        let scales = vec![1.0, 1.25, 1.5, 2.0, 3.0];
        prop_oneof![
            (1u32..=1000).prop_map(|percent| f64::from(percent) / 100.0),
            (
                proptest::sample::select(zooms),
                proptest::sample::select(scales)
            )
                .prop_map(|(zoom, scale)| zoom * scale),
        ]
        .prop_map(|ratio| PixelRatio::from_f64(ratio).unwrap())
    }

    proptest! {
        /// A canvas of `v` device pixels, shown at its window extent and
        /// measured back as a box, is `v` pixels again: the pointer space
        /// taken from the box is the canvas's own.
        #[test]
        fn a_device_length_shown_and_measured_back_is_itself(ratio in grid()) {
            for v in 0..=u32::from(u16::MAX) {
                prop_assert_eq!(ratio.device_extent(ratio.window_extent(v)), v, "{:?}", ratio);
            }
        }

        /// `window_size` is the extent rounded to whole window coordinates,
        /// a half up, and held to at least one: the same length, rounded
        /// for a window system that has no fractions.
        #[test]
        fn a_window_size_is_the_extent_rounded(ratio in grid()) {
            for d in 0..=u16::MAX {
                let extent = ratio.window_extent(u32::from(d));
                let size = ratio.window_size((d, d)).0;
                let rounded = extent.round().max(1.0);
                // Both are whole numbers, so they are the same or a pixel
                // or more apart: the exact compare is the test.
                #[expect(clippy::float_cmp, reason = "a whole number against a whole number")]
                let same = f64::from(size) == rounded;
                prop_assert!(same, "{} at {:?}: {} against {}", d, ratio, size, rounded);
            }
        }

        /// A whole number of window coordinates is the device pixels
        /// `device_size` gives it, wherever that is not held: at least half
        /// a pixel, which `device_size` would otherwise make 1, and below
        /// the `u16` end it stops at.
        #[test]
        fn a_whole_box_is_the_device_size_of_its_length(
            (ratio, v) in grid().prop_flat_map(|ratio| {
                let past = u64::from(u16::MAX) * u64::from(ratio.window) / u64::from(ratio.device) + 2;
                (Just(ratio), 0..=u32::try_from(past).unwrap_or(u32::MAX))
            }),
        ) {
            let size = ratio.device_size((v, v)).0;
            prop_assume!(2 * u64::from(v) * u64::from(ratio.device) >= u64::from(ratio.window));
            prop_assume!(size < u16::MAX);
            prop_assert_eq!(ratio.device_extent(f64::from(v)), u32::from(size));
        }
    }

    fn solid(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
        px.repeat((w * h) as usize)
    }

    #[test]
    fn a_retina_cursor_is_shrunk_to_window_coordinates() {
        // Measured against grd at 200%: a 64x64 pointer, hotspot (16, 14).
        // A cursor image's pixels are shown as window coordinates, so
        // unshrunk it came out twice the size of the system's own.
        let ratio = PixelRatio::measure(1280, 2560);
        let (rgba, w, h, hot) =
            ratio.window_cursor(&solid(64, 64, [9, 8, 7, 255]), 64, 64, (16, 14));
        assert_eq!((w, h, hot), (32, 32, (8, 7)));
        assert_eq!(rgba, solid(32, 32, [9, 8, 7, 255]));
    }

    #[test]
    fn an_ordinary_display_keeps_the_cursor_as_sent() {
        let image = solid(3, 2, [1, 2, 3, 4]);
        assert_eq!(
            PixelRatio::ONE.window_cursor(&image, 3, 2, (2, 1)),
            (image.clone(), 3, 2, (2, 1))
        );
    }

    #[test]
    fn a_shrunk_cursor_edge_keeps_its_colour() {
        // One opaque pixel among three transparent ones becomes a quarter
        // alpha of that colour, not a darker one: transparent pixels carry
        // no colour, whatever their RGB bytes hold.
        let ratio = PixelRatio::measure(1280, 2560);
        let mut image = solid(2, 2, [0, 0, 0, 0]);
        image[..4].copy_from_slice(&[200, 100, 50, 255]);
        let (rgba, w, h, _) = ratio.window_cursor(&image, 2, 2, (0, 0));
        assert_eq!((w, h), (1, 1));
        assert_eq!(rgba, vec![200, 100, 50, 64]);
    }

    proptest! {
        /// Whatever the server sends, the shrunk cursor is a whole image with
        /// its hotspot on it.
        #[test]
        fn a_shrunk_cursor_is_well_formed(
            w in 1u32..96,
            h in 1u32..96,
            hx in 0u32..96,
            hy in 0u32..96,
            num in 1u32..4,
            den in 1u32..4,
        ) {
            let ratio = PixelRatio::measure(den * 100, num * 100);
            let (rgba, sw, sh, (sx, sy)) =
                ratio.window_cursor(&solid(w, h, [5, 6, 7, 200]), w, h, (hx.min(w - 1), hy.min(h - 1)));
            prop_assert_eq!(rgba.len(), (sw * sh * 4) as usize);
            prop_assert!(sw >= 1 && sh >= 1);
            prop_assert!(sx < sw && sy < sh);
        }
    }

    // ---- cursor_pair -----------------------------------------------------

    /// A `w` x `h` image whose every pixel differs from its neighbours, so a
    /// pixel moved or resampled shows.
    fn numbered(w: u32, h: u32) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                let [lo, hi, ..] = i.to_le_bytes();
                [lo, hi, 7, 255]
            })
            .collect()
    }

    /// Pixel (`x`, `y`) of a `width`-wide RGBA image.
    fn pixel(rgba: &[u8], width: u32, x: u32, y: u32) -> &[u8] {
        let at = ((y * width + x) * 4) as usize;
        &rgba[at..at + 4]
    }

    fn retina() -> PixelRatio {
        PixelRatio::measure(1280, 2560)
    }

    #[test]
    fn a_retina_pointer_carries_the_servers_own_pixels() {
        // grd's pointer at 200%: 64x64, here with a hotspot on an odd
        // device pixel, which the base can only hold to within one.
        let image = numbered(64, 64);
        let pair = retina().cursor_pair(&image, 64, 64, (21, 13));
        let (rgba, width, height, hot) = retina().window_cursor(&image, 64, 64, (21, 13));
        assert_eq!(
            pair.base,
            CursorPixels {
                rgba,
                width,
                height
            }
        );
        assert_eq!((width, height, pair.hot), (32, 32, hot));
        assert_eq!(hot, (10, 6));
        assert_eq!(
            pair.sharp,
            Some(CursorPixels {
                rgba: image,
                width: 64,
                height: 64
            }),
            "the server's own pixels, untouched, at twice the base"
        );
    }

    #[test]
    fn an_odd_pointer_is_padded_to_twice_its_base() {
        // A 33x33 pointer shrinks to 17x17; beside that base macOS
        // resampled a 33x33 image, so it goes as 34x34.
        let image = numbered(33, 20);
        let pair = retina().cursor_pair(&image, 33, 20, (0, 0));
        assert_eq!((pair.base.width, pair.base.height), (17, 10));
        let sharp = pair.sharp.expect("a shrunk pointer has a sharp image");
        assert_eq!((sharp.width, sharp.height), (34, 20));
        assert_eq!(sharp.rgba.len(), 34 * 20 * 4);
        for y in 0..20 {
            for x in 0..34 {
                let expected = if x < 33 {
                    pixel(&image, 33, x, y)
                } else {
                    &[0, 0, 0, 0][..]
                };
                assert_eq!(pixel(&sharp.rgba, 34, x, y), expected, "({x}, {y})");
            }
        }
    }

    #[test]
    fn a_pointer_not_shrunk_has_no_sharp_image() {
        let image = numbered(3, 2);
        // An ordinary display shows the server's pixels as they are.
        let pair = PixelRatio::ONE.cursor_pair(&image, 3, 2, (2, 1));
        assert_eq!(pair.sharp, None);
        assert_eq!(pair.base.rgba, image);
        // So does a ratio below one, which window_cursor does not enlarge.
        let below = PixelRatio::measure(2560, 1280).cursor_pair(&image, 3, 2, (2, 1));
        assert_eq!(below.sharp, None);
        // Bytes that are not a 3x2 image come back as they are, and with
        // nothing beside them.
        let short = retina().cursor_pair(&image[..20], 3, 2, (0, 0));
        assert_eq!(short.sharp, None);
        assert_eq!(short.base.rgba, &image[..20]);
    }

    #[test]
    fn a_whole_ratio_over_two_keeps_the_image_whole() {
        // At 3 a 64-wide pointer shrinks to 21, and three times that is 63:
        // the image is kept whole rather than cut to it.
        let three = PixelRatio::measure(100, 300);
        let pair = three.cursor_pair(&numbered(64, 65), 64, 65, (0, 0));
        assert_eq!((pair.base.width, pair.base.height), (21, 22));
        let sharp = pair.sharp.expect("a shrunk pointer has a sharp image");
        assert_eq!((sharp.width, sharp.height), (64, 66));
    }

    proptest! {
        /// The pair is window_cursor's image with the server's beside it,
        /// for every image a ratio shrinks, and only for those.
        #[test]
        fn a_pair_is_the_shrunk_image_and_the_servers(
            w in 0u32..80,
            h in 0u32..80,
            hx in 0u32..80,
            hy in 0u32..80,
            num in 1u32..5,
            den in 1u32..5,
            whole in any::<bool>(),
        ) {
            let ratio = PixelRatio::measure(den * 100, num * 100);
            let mut image = numbered(w, h);
            if !whole {
                image.push(0);
            }
            let hot = (hx.min(w.saturating_sub(1)), hy.min(h.saturating_sub(1)));
            let pair = ratio.cursor_pair(&image, w, h, hot);
            let (rgba, width, height, shown_hot) = ratio.window_cursor(&image, w, h, hot);
            prop_assert_eq!(&pair.base, &CursorPixels { rgba, width, height });
            prop_assert_eq!(pair.hot, shown_hot);

            let shrunk = ratio.device > ratio.window && whole;
            prop_assert_eq!(pair.sharp.is_some(), shrunk);
            let Some(sharp) = pair.sharp else {
                return Ok(());
            };
            prop_assert!(pair.hot.0 < width && pair.hot.1 < height, "the hotspot is on the base");
            // The ratio times the base, rounded up, unless that would cut
            // the image.
            let padded = |base: u32, image: u32| {
                (base * ratio.device).div_ceil(ratio.window).max(image)
            };
            prop_assert_eq!((sharp.width, sharp.height), (padded(width, w), padded(height, h)));
            prop_assert_eq!(sharp.rgba.len(), (sharp.width * sharp.height * 4) as usize);
            for y in 0..sharp.height {
                for x in 0..sharp.width {
                    let expected = if x < w && y < h {
                        pixel(&image, w, x, y)
                    } else {
                        &[0, 0, 0, 0][..]
                    };
                    prop_assert_eq!(pixel(&sharp.rgba, sharp.width, x, y), expected);
                }
            }
        }

        /// At 2, the ratio of every High-DPI panel in the two-display setup, the sharp
        /// image is exactly twice the base, which is what keeps macOS from
        /// resampling it.
        #[test]
        fn a_retina_pair_is_exactly_twice_its_base(w in 1u32..300, h in 1u32..300) {
            let pair = retina().cursor_pair(&numbered(w, h), w, h, (0, 0));
            let sharp = pair.sharp.expect("a shrunk pointer has a sharp image");
            prop_assert_eq!(
                (sharp.width, sharp.height),
                (2 * pair.base.width, 2 * pair.base.height)
            );
        }
    }

    proptest! {
        /// What a window asks for, drawn back at the same ratio, is the
        /// window it came from: the server's answer to a request sizes the
        /// window, and a round trip that drifted would resize it again.
        #[test]
        fn a_retina_round_trip_returns_the_window(w in 1u32..32_767, h in 1u32..32_767) {
            let ratio = PixelRatio::measure(1280, 2560);
            let (dw, dh) = ratio.device_size((w, h));
            prop_assert_eq!(ratio.window_size((dw, dh)), (w, h));
        }
    }

    // ---- hotspots ------------------------------------------------------

    #[test]
    fn a_hotspot_off_the_image_is_held_to_it_at_every_ratio() {
        // CH-49: at a ratio of one or less, or for bytes that are not the
        // image, the server's hotspot came back unchanged, off `base`.
        let image = [0u8; 32 * 32 * 4];
        let pair = PixelRatio::ONE.cursor_pair(&image, 32, 32, (65535, 65535));
        assert_eq!(pair.hot, (31, 31));
        let (_, _, _, hot) = PixelRatio::ONE.window_cursor(&image, 32, 32, (40, 3));
        assert_eq!(hot, (31, 3));
        // Bytes that are not a 32x32 image are not shrunk, and still held.
        let retina = PixelRatio::measure(1800, 3600);
        let (_, _, _, hot) = retina.window_cursor(&image[..8], 32, 32, (99, 99));
        assert_eq!(hot, (31, 31));
        // An empty image has no pixel to hold it to but the origin.
        let (_, _, _, hot) = PixelRatio::ONE.window_cursor(&[], 0, 0, (5, 5));
        assert_eq!(hot, (0, 0));
    }

    proptest! {
        #[test]
        fn the_hotspot_lies_on_the_base_image(
            side in 1u32..40,
            hot in (any::<u32>(), any::<u32>()),
            device in 1u32..400,
            window in 1u32..400,
            whole in any::<bool>(),
        ) {
            let ratio = PixelRatio::measure(window, device);
            let len = if whole { side * side * 4 } else { 4 };
            let image = vec![0u8; usize::try_from(len).unwrap()];
            let pair = ratio.cursor_pair(&image, side, side, hot);
            prop_assert!(pair.hot.0 < pair.base.width.max(1));
            prop_assert!(pair.hot.1 < pair.base.height.max(1));
        }
    }
}
