//! The server's pointer images as the page's CSS cursors: the step every
//! owner of a [`PointerCache`] shares, so that `cursor_pair` is called in
//! one place in the wasm (R9 of
//! `docs/design/2026-10-02-page-geometry-onto-core.md`).
//!
//! Its owners keep their own caches and their own ratios, which is what
//! [`PointerCache::show`] picks a ratio from, and hand it [`maker`]; what is
//! made, and how it is counted, is here. Pure, like `desk.rs`, so `cargo
//! test` sees it; the classes in `lib.rs` hand the page [`cursor_fields`],
//! [`sharp_fields`] and the pixels.
//!
//! [`PointerCache`]: remo_core::display::pointer::PointerCache
//! [`PointerCache::show`]: remo_core::display::pointer::PointerCache::show

use crate::events::JsScalar;
use remo_core::display::dpi::{CursorPixels, PixelRatio};
use remo_core::display::pointer::PointerImage;

/// A cursor for one of the server's pointer images: the image as one view
/// shows it, in CSS px, which is how a CSS `cursor` image is shown, and the
/// server's own pixels beside it for a display dense enough to show them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cursor {
    /// Changes only when a cursor is made, so the page turns the pixels into
    /// data URLs once per key.
    pub key: u32,
    /// `width * height * 4` bytes of RGBA, top row first.
    pub rgba: Vec<u8>,
    /// Width in CSS px.
    pub width: u32,
    /// Height in CSS px.
    pub height: u32,
    /// The hotspot, inside the image.
    pub hot: (u32, u32),
    /// The server's image, padded to the ratio times this one
    /// ([`PixelRatio::cursor_pair`]), or `None` when this one was not
    /// shrunk and so is the server's image already. The page offers it in
    /// an `image-set` at [`sharp_fields`]' `resolution`, so that a High-DPI
    /// display shows the pointer at its own resolution rather than at the
    /// shrunk image's.
    pub sharp: Option<CursorPixels>,
}

/// The image `onPointerUpdate` handed the page, as it was sent: `rgba` is
/// the `width` x `height` image in pixels of the monitor the server drew it
/// for, which it does not say (MS-RDPBCGR 2.2.9.1.1.4).
///
/// # Errors
///
/// Starting with `who`, the method the page called: `rgba` is not `width *
/// height * 4` bytes, or the image is empty. A hotspot outside the image is
/// no error: it is held to the image's last column and row.
pub fn pointer_image(
    who: &str,
    hot: (u32, u32),
    width: u32,
    height: u32,
    rgba: Vec<u8>,
) -> Result<PointerImage, String> {
    let expected = u64::from(width) * u64::from(height) * 4;
    if expected == 0 || u64::try_from(rgba.len()).ok() != Some(expected) {
        return Err(format!(
            "{who}: `rgba` is {} bytes, not the {expected} of a {width}x{height} image",
            rgba.len()
        ));
    }
    // The hotspot goes as the server sent it: core's pointer cache, which
    // every image this makes goes into, holds it to the image's last pixel,
    // and core's cursor step holds the cursor's to its own (BR-7; one copy
    // of the rule, audit 2026-10-22).
    Ok(PointerImage {
        rgba,
        width,
        height,
        hot,
    })
}

/// What [`PointerCache::show`] makes a cursor with: the image shrunk by the
/// ratio it picked ([`PixelRatio::window_cursor`]), since a CSS cursor shows
/// one image pixel per CSS px, so grd's 64x64 pointer at 200% is 32 CSS px,
/// and with it the server's own pixels, both from core's
/// [`PixelRatio::cursor_pair`].
///
/// Each cursor made takes the next key of `made`, its owner's counter, so
/// keys count per owner as they did when each owner made its own: a key the
/// page holds a data URL for is never another cursor of the same owner,
/// across a redirect's cleared images included.
///
/// [`PointerCache::show`]: remo_core::display::pointer::PointerCache::show
pub fn maker(made: &mut u32) -> impl FnOnce(&PointerImage, PixelRatio) -> Option<Cursor> + '_ {
    |image, ratio| {
        let pair = ratio.cursor_pair(&image.rgba, image.width, image.height, image.hot);
        *made = made.wrapping_add(1);
        Some(Cursor {
            key: *made,
            rgba: pair.base.rgba,
            width: pair.base.width,
            height: pair.base.height,
            hot: pair.hot,
            sharp: pair.sharp,
        })
    }
}

/// The keys of a cursor the page is handed but `rgba`, a byte array the
/// page owns, and `sharp`, [`sharp_fields`]' object or `null`: `{ key,
/// width, height, hotX, hotY }`. Listed here rather than spelled in each
/// class for the reason [`h264_fields`](crate::events::h264_fields) gives:
/// `cargo test` pins what the page reads.
pub fn cursor_fields(cursor: &Cursor) -> [(&'static str, JsScalar); 5] {
    [
        ("key", JsScalar::Number(f64::from(cursor.key))),
        ("width", JsScalar::Number(f64::from(cursor.width))),
        ("height", JsScalar::Number(f64::from(cursor.height))),
        ("hotX", JsScalar::Number(f64::from(cursor.hot.0))),
        ("hotY", JsScalar::Number(f64::from(cursor.hot.1))),
    ]
}

/// The keys of a cursor's `sharp` but its `rgba`, a byte array the page
/// owns: `{ width, height, resolution }`, or `None` for a `sharp` of `null`
/// when the cursor carries none. `resolution` is the sharp image's width
/// over the cursor's, the `x` the page gives it in `image-set`, which is
/// the image's natural resolution (CSS Images 4, 2.4) and so sizes it to
/// the cursor's width in CSS px (CSS UI 4, 5.1.1, the default sizing
/// algorithm): the ratio itself where the padding made the image the ratio
/// times the cursor, which it does at 2, and the width's own share where a
/// ratio's rounding did not. Listed here for the reason [`cursor_fields`]
/// is.
pub fn sharp_fields(cursor: &Cursor) -> Option<[(&'static str, JsScalar); 3]> {
    let sharp = cursor.sharp.as_ref()?;
    Some([
        ("width", JsScalar::Number(f64::from(sharp.width))),
        ("height", JsScalar::Number(f64::from(sharp.height))),
        (
            "resolution",
            JsScalar::Number(f64::from(sharp.width) / f64::from(cursor.width)),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::{cursor_fields, maker, pointer_image, sharp_fields, Cursor};
    use crate::events::JsScalar::Number;
    use remo_core::display::dpi::{CursorPixels, PixelRatio};
    use remo_core::display::pointer::PointerImage;

    fn image(side: u32) -> remo_core::display::pointer::PointerImage {
        pointer_image(
            "test",
            (0, 0),
            side,
            side,
            vec![255; (side * side * 4) as usize],
        )
        .expect("an image of the size it claims")
    }

    /// Two owners, two counters: the Desk's keys and a canvas's each start
    /// at 1 and go on from their own last, so neither skips a key because
    /// the other made a cursor.
    #[test]
    fn each_owner_counts_its_own_keys() {
        let (mut desk, mut canvas) = (0u32, 0u32);
        let key = |made: &mut u32| maker(made)(&image(32), PixelRatio::ONE).map(|c| c.key);
        assert_eq!(key(&mut desk), Some(1));
        assert_eq!(key(&mut canvas), Some(1));
        assert_eq!(key(&mut desk), Some(2));
        assert_eq!((desk, canvas), (2, 1));
    }

    /// A hotspot outside the image is the server's mistake, which core's
    /// parser does not bound; a CSS `cursor` is handed one inside, at both
    /// ratios (BR-7), by core's rule and not a copy here.
    #[test]
    fn a_hotspot_outside_the_image_is_held_to_its_last_pixel() {
        let sent = pointer_image("test", (40, 40), 32, 32, vec![255; 32 * 32 * 4])
            .expect("an image of the size it claims");
        let mut cache = remo_core::display::pointer::PointerCache::default();
        assert!(cache.insert(0, sent.clone()));
        for ratio in [PixelRatio::ONE, retina()] {
            let made = cache
                .show(0, ratio, &[ratio], |held: &PointerImage, r| {
                    assert_eq!(held.hot, (31, 31), "the cache holds it to the image");
                    maker(&mut 0)(held, r)
                })
                .expect("a cursor");
            assert!(
                made.hot.0 < made.width && made.hot.1 < made.height,
                "{:?} outside {}x{}",
                made.hot,
                made.width,
                made.height
            );
        }
        for ratio in [PixelRatio::ONE, retina()] {
            let made = maker(&mut 0)(&sent, ratio).expect("a cursor");
            assert!(
                made.hot.0 < made.width && made.hot.1 < made.height,
                "{:?}",
                made.hot
            );
        }
        let edge =
            pointer_image("test", (31, 0), 32, 32, vec![255; 32 * 32 * 4]).expect("an image");
        assert_eq!(edge.hot, (31, 0), "a hotspot inside is kept");
    }

    #[test]
    fn a_cursor_is_the_image_core_shrinks_by_the_ratio_given() {
        let made = maker(&mut 0)(&image(64), retina()).expect("a cursor");
        assert_eq!((made.width, made.height, made.key), (32, 32, 1));
    }

    fn retina() -> PixelRatio {
        PixelRatio::from_f64(2.0).expect("a ratio")
    }

    /// A `width` x `height` image whose every pixel differs from its
    /// neighbours, so the server's own pixels are told apart from a
    /// resampled copy.
    fn numbered(width: u32, height: u32) -> PointerImage {
        let rgba = (0..width * height)
            .flat_map(|i| {
                let [lo, hi, ..] = i.to_le_bytes();
                [lo, hi, 7, 255]
            })
            .collect();
        pointer_image("test", (21, 13), width, height, rgba).expect("an image")
    }

    /// grd's 64x64 pointer at 200%: the 32 CSS px a cursor is shown at, and
    /// beside it the server's own pixels, which a 2x display shows at its
    /// own resolution rather than the shrunk image's half of it.
    #[test]
    fn at_2_a_64_pixel_pointer_carries_the_servers_own_pixels_at_2x() {
        let sent = numbered(64, 64);
        let made = maker(&mut 0)(&sent, retina()).expect("a cursor");
        assert_eq!((made.width, made.height, made.hot), (32, 32, (10, 6)));
        assert_eq!(
            made.sharp,
            Some(CursorPixels {
                rgba: sent.rgba,
                width: 64,
                height: 64,
            }),
            "the server's pixels, untouched"
        );
        assert_eq!(
            sharp_fields(&made),
            Some([
                ("width", Number(64.0)),
                ("height", Number(64.0)),
                ("resolution", Number(2.0)),
            ])
        );
    }

    /// A 33x33 pointer shrinks to 17x17, and goes beside it as 34x34, which
    /// is 17 CSS px at 2x: Chrome resampled an odd 2x image (the CSS cursor
    /// spike of 2026-10-03).
    #[test]
    fn an_odd_pointer_goes_padded_to_twice_its_cursor() {
        let made = maker(&mut 0)(&numbered(33, 33), retina()).expect("a cursor");
        assert_eq!((made.width, made.height), (17, 17));
        assert_eq!(
            sharp_fields(&made),
            Some([
                ("width", Number(34.0)),
                ("height", Number(34.0)),
                ("resolution", Number(2.0)),
            ])
        );
    }

    /// At 2 the padding makes the sharp image exactly twice its cursor, so a
    /// resolution of 2 holds whatever it is computed from. At 1.5 grd's
    /// 64x64 pointer shrinks to 43x43, and core pads it to 65x65, the ratio
    /// times 43 rounded up: offered at 2x it would be shown 32.5 CSS px
    /// across beside the 43 the plain cursor is, and at the display's 1.5x
    /// 43.3. Only 65/43 shows it at the cursor's 43 CSS px.
    #[test]
    fn at_1_5_the_resolution_shows_the_sharp_image_at_the_cursors_width() {
        let ratio = PixelRatio::from_f64(1.5).expect("a ratio");
        let made = maker(&mut 0)(&numbered(64, 64), ratio).expect("a cursor");
        assert_eq!((made.width, made.height), (43, 43));
        assert_eq!(
            sharp_fields(&made),
            Some([
                ("width", Number(65.0)),
                ("height", Number(65.0)),
                ("resolution", Number(65.0 / 43.0)),
            ])
        );
    }

    /// The resolution is the width's share, CLAUDE.md's rule ("r the width
    /// ratio"), and not the height's, which a rounded side makes another
    /// number: at 3 a 64x65 pointer shrinks to 21x22, and core keeps the 64
    /// columns whole where three times 21 is 63, so the width's share is
    /// 64/21 and the height's 66/22, which is 3.
    #[test]
    fn the_resolution_is_the_widths_share_where_the_heights_differs() {
        let three = PixelRatio::from_f64(3.0).expect("a ratio");
        let made = maker(&mut 0)(&numbered(64, 65), three).expect("a cursor");
        assert_eq!((made.width, made.height), (21, 22));
        assert_eq!(
            sharp_fields(&made),
            Some([
                ("width", Number(64.0)),
                ("height", Number(66.0)),
                ("resolution", Number(64.0 / 21.0)),
            ])
        );
    }

    /// A cursor that was not shrunk is the server's image already, so it has
    /// nothing sharper to carry: at a ratio of 1, and below it, where core
    /// does not enlarge.
    #[test]
    fn a_pointer_not_shrunk_has_no_sharp_image() {
        let below = PixelRatio::from_f64(0.8).expect("a ratio");
        for ratio in [PixelRatio::ONE, below] {
            let made = maker(&mut 0)(&numbered(32, 32), ratio).expect("a cursor");
            assert_eq!((made.width, made.height), (32, 32), "{ratio:?}");
            assert_eq!(made.sharp, None, "{ratio:?}");
            assert_eq!(sharp_fields(&made), None, "{ratio:?}");
        }
    }

    #[test]
    fn pixels_that_are_not_the_image_they_claim_name_rgba_and_who_asked() {
        for (width, height, bytes) in [(32, 32, 32 * 32 * 4 - 1), (32, 32, 0), (0, 0, 0)] {
            let err = pointer_image("Who.pointer_update", (0, 0), width, height, vec![0; bytes])
                .expect_err("refused");
            assert!(err.starts_with("Who.pointer_update: `rgba` is"), "{err}");
        }
    }

    /// The keys but `rgba`, which is a byte array the page owns.
    #[test]
    fn a_cursor_goes_to_the_page_as_its_key_size_and_hotspot() {
        let cursor = Cursor {
            key: 7,
            rgba: vec![0; 32 * 16 * 4],
            width: 32,
            height: 16,
            hot: (5, 10),
            sharp: None,
        };
        assert_eq!(
            cursor_fields(&cursor),
            [
                ("key", Number(7.0)),
                ("width", Number(32.0)),
                ("height", Number(16.0)),
                ("hotX", Number(5.0)),
                ("hotY", Number(10.0)),
            ]
        );
    }
}
