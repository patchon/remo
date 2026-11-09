//! The pointer images the server sent, kept as sent and sized when shown.
//!
//! A server with monitors of different scales sends each pointer image at
//! some scale and does not say which: RDP's pointer update has no field for
//! it (MS-RDPBCGR 2.2.9.1.1.4). A client showing one cursor over windows of
//! different ratios, in window coordinates, shrinks each image by a pixel
//! ratio, and has to pick the ratio itself. Measured 2026-09-25 against
//! gnome-remote-desktop with a 200% and a 100% monitor, the images come in
//! two kinds of mistake for the obvious choice, the ratio of the monitor the
//! pointer is on:
//!
//! - Late: the server draws for where it thinks the pointer is, a few
//!   milliseconds behind the client, so during a drag an image for the one
//!   monitor arrived while the pointer was on the other. Sized once on
//!   arrival and cached, it stayed wrong every time the server switched back
//!   to it; kept as sent and sized again when shown, it is wrong for those
//!   milliseconds only.
//! - Foreign: after a terminal's window was moved from the 100% monitor to the
//!   200% one, its pointer kept coming as 32x32, drawn at the old scale, while
//!   every other pointer there came as 64x64, and shrunk by 2 it was a 16x16
//!   speck. A session's pointers nearly all have one size once scaled (32
//!   here), so an image that misses that size at its monitor's ratio but
//!   lands on it exactly at another monitor's ratio was drawn for that other
//!   monitor, and is shown at its ratio ([`ratio_for`]). That size is learnt
//!   from the images themselves, as the one that explains the most of them
//!   at one monitor's ratio or another (`PointerCache::usual_width`). A
//!   lone image does not say which it is: a session's first pointer was a
//!   32x32 image with the pointer on the 200% monitor, and the next
//!   session's a 64x64 one, which is why the tie goes to RDP's classic 32.

use super::dpi::{hot_within, PixelRatio};
use std::cmp::Reverse;
use std::collections::HashMap;

/// The largest pointer a server may send a client that has not set
/// LARGE_POINTER_FLAG_96x96 (MS-RDPBCGR 2.2.9.1.1.4.4, TS_COLORPOINTERATTRIBUTE),
/// which is to say the size a pointer was before high-DPI displays: what an
/// ambiguous image is taken to be meant as, once shown.
const CLASSIC_WIDTH: u32 = 32;

/// The pointer cache the client advertises, `colorPointerCacheSize` and
/// `pointerCacheSize` of the Pointer Capability Set (MS-RDPBCGR 2.2.7.1.5):
/// the server addresses slots `0..POINTER_CACHE_SIZE` (2.2.9.1.1.4.4's
/// `cacheIndex`), and [`PointerCache`] keeps nothing past them (CH-7).
pub const POINTER_CACHE_SIZE: u16 = 20;

/// One pointer image as the server sent it, in RGBA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointerImage {
    /// `width * height * 4` bytes, top row first.
    pub rgba: Vec<u8>,
    /// Width in the server's pixels.
    pub width: u32,
    /// Height in the server's pixels.
    pub height: u32,
    /// The hotspot, in the server's pixels. [`PointerCache::insert`] holds it
    /// to the image's last pixel.
    pub hot: (u32, u32),
}

/// The ratio to show a `width`-pixel pointer at, when it is on a monitor of
/// ratio `at`, the session's monitors have `ratios`, and its pointers are
/// usually `usual` wide once shown.
///
/// `at`, unless the image is not `usual` wide at `at` and is exactly that at
/// another ratio: then it was drawn for a monitor of that ratio. Exactly,
/// give or take the rounding of a pixel, so a pointer of a size of its own
/// is left alone. With no usual size yet, `at`.
pub fn ratio_for(
    width: u32,
    at: PixelRatio,
    ratios: &[PixelRatio],
    usual: Option<u32>,
) -> PixelRatio {
    let Some(usual) = usual else {
        return at;
    };
    let fits = |r: PixelRatio| r.window_length(width).abs_diff(usual) <= 1;
    if fits(at) {
        return at;
    }
    ratios.iter().copied().find(|&r| fits(r)).unwrap_or(at)
}

/// The server's pointer images by cache index, and for each the cursor last
/// made from it with the ratio it was made for. Generic over the cursor so
/// the rules can be tested without a window system.
#[derive(Debug)]
pub struct PointerCache<C> {
    /// At most [`POINTER_CACHE_SIZE`] entries.
    entries: HashMap<u16, (PointerImage, Option<(PixelRatio, C)>)>,
    /// Whether an index past the cache has been warned of: once a cache.
    warned: bool,
}

impl<C> Default for PointerCache<C> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            warned: false,
        }
    }
}

impl<C> PointerCache<C> {
    /// Keep `image` as pointer `idx`, replacing whatever was there and the
    /// cursor made from it, with its hotspot held to its last pixel. An
    /// index past [`POINTER_CACHE_SIZE`] names no slot of the cache the
    /// client advertised: the image is dropped, with one warning a cache,
    /// and `false` returned.
    pub fn insert(&mut self, idx: u16, mut image: PointerImage) -> bool {
        if idx >= POINTER_CACHE_SIZE {
            if !std::mem::replace(&mut self.warned, true) {
                log::warn!(
                    "pointer cache index {idx} is past the {POINTER_CACHE_SIZE} slots advertised, \
                     dropping it and any like it"
                );
            }
            return false;
        }
        image.hot = hot_within(image.hot, image.width, image.height);
        self.entries.insert(idx, (image, None));
        true
    }

    /// The widths of the images held, one per image.
    fn sent_widths(&self) -> impl Iterator<Item = u32> + '_ {
        self.entries.values().map(|(image, _)| image.width)
    }

    /// Whether the server has sent pointer `idx`.
    pub fn contains(&self, idx: u16) -> bool {
        self.entries.contains_key(&idx)
    }

    /// The width the session's pointers have once shown, on monitors of
    /// `ratios`: of the widths an image sent would have at one of them, the
    /// one the most images have at one of them. On a tie, the one nearer 32,
    /// the classic pointer size (`CLASSIC_WIDTH`), and then the larger, so
    /// that the choice does not depend on the map's order. `None` before any
    /// image.
    ///
    /// Counted over the images held, at most [`POINTER_CACHE_SIZE`], so the
    /// work is bounded whatever the server has sent before (CH-8).
    pub(crate) fn usual_width(&self, ratios: &[PixelRatio]) -> Option<u32> {
        let widths: Vec<u32> = self.sent_widths().collect();
        let mut candidates: Vec<u32> = widths
            .iter()
            .flat_map(|&width| ratios.iter().map(move |r| r.window_length(width)))
            .collect();
        candidates.sort_unstable();
        candidates.dedup();
        let explained = |shown: u32| -> usize {
            widths
                .iter()
                .filter(|&&width| {
                    ratios
                        .iter()
                        .any(|r| r.window_length(width).abs_diff(shown) <= 1)
                })
                .count()
        };
        candidates.into_iter().max_by_key(|&shown| {
            (
                explained(shown),
                Reverse(shown.abs_diff(CLASSIC_WIDTH)),
                shown,
            )
        })
    }

    /// The cursor for pointer `idx` on a monitor of ratio `at`, among
    /// monitors of `ratios`: the one already made if it was made for the
    /// ratio [`ratio_for`] picks, else a new one from `make`, given that
    /// ratio. `None` for a pointer never sent, or one `make` could not turn
    /// into a cursor, which then is not kept.
    pub fn show(
        &mut self,
        idx: u16,
        at: PixelRatio,
        ratios: &[PixelRatio],
        make: impl FnOnce(&PointerImage, PixelRatio) -> Option<C>,
    ) -> Option<&C> {
        let usual = self.usual_width(ratios);
        let (image, made) = self.entries.get_mut(&idx)?;
        let ratio = ratio_for(image.width, at, ratios, usual);
        if made.as_ref().is_none_or(|(r, _)| *r != ratio) {
            *made = make(image, ratio).map(|cursor| (ratio, cursor));
        }
        made.as_ref().map(|(_, cursor)| cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::{ratio_for, PointerCache, PointerImage, POINTER_CACHE_SIZE};
    use crate::display::dpi::PixelRatio;
    use std::cell::Cell;

    fn image(side: u32) -> PointerImage {
        PointerImage {
            rgba: vec![0; (side * side * 4) as usize],
            width: side,
            height: side,
            hot: (0, 0),
        }
    }

    fn retina() -> PixelRatio {
        PixelRatio::measure(1800, 3600)
    }

    /// The two-display setup: the laptop at 200% and the external display at 100%.
    fn desk() -> [PixelRatio; 2] {
        [retina(), PixelRatio::ONE]
    }

    /// A "cursor" that says what it was made from.
    fn made_from(image: &PointerImage, ratio: PixelRatio) -> Option<(u32, PixelRatio)> {
        Some((image.width, ratio))
    }

    // ---- ratio_for -------------------------------------------------------

    #[test]
    fn a_pointer_drawn_for_its_monitor_is_shown_at_its_monitors_ratio() {
        assert_eq!(ratio_for(64, retina(), &desk(), Some(32)), retina());
        assert_eq!(
            ratio_for(32, PixelRatio::ONE, &desk(), Some(32)),
            PixelRatio::ONE
        );
    }

    #[test]
    fn a_pointer_drawn_for_the_other_monitor_is_shown_at_that_ones_ratio() {
        // A terminal's pointer after its window moved to the laptop, measured
        // 2026-09-25: 32x32 there, where every other pointer is 64x64.
        assert_eq!(ratio_for(32, retina(), &desk(), Some(32)), PixelRatio::ONE);
        // And the mirror case, a 200% image on the 100% monitor.
        assert_eq!(ratio_for(64, PixelRatio::ONE, &desk(), Some(32)), retina());
    }

    #[test]
    fn a_pointer_of_a_size_of_its_own_is_left_alone() {
        // Neither ratio makes 48 into the usual 32: it is simply bigger.
        assert_eq!(
            ratio_for(48, PixelRatio::ONE, &desk(), Some(32)),
            PixelRatio::ONE
        );
        assert_eq!(ratio_for(48, retina(), &desk(), Some(32)), retina());
    }

    #[test]
    fn with_no_usual_size_or_one_monitor_the_pointers_monitor_decides() {
        assert_eq!(ratio_for(32, retina(), &desk(), None), retina());
        assert_eq!(ratio_for(32, retina(), &[retina()], Some(32)), retina());
    }

    // ---- PointerCache ----------------------------------------------------

    #[test]
    fn a_pointer_is_sized_for_the_ratio_it_is_shown_at() {
        let mut cache = PointerCache::default();
        cache.insert(3, image(32));
        // First pointer of the session: its monitor decides.
        assert_eq!(
            cache.show(3, PixelRatio::ONE, &desk(), made_from),
            Some(&(32, PixelRatio::ONE))
        );
        cache.insert(4, image(64));
        assert_eq!(
            cache.show(4, retina(), &desk(), made_from),
            Some(&(64, retina()))
        );
    }

    #[test]
    fn the_sessions_first_pointer_is_not_a_speck() {
        // Measured 2026-09-25: the session's first pointer was a 32x32 image
        // with the pointer on the 200% monitor, and was shown at 16.
        let mut cache = PointerCache::default();
        cache.insert(0, image(32));
        assert_eq!(
            cache.show(0, retina(), &desk(), made_from),
            Some(&(32, PixelRatio::ONE))
        );
    }

    #[test]
    fn nor_is_it_doubled() {
        // The next session's first pointer, measured 2026-09-25: a 64x64
        // image, shown at 64 until a second image said otherwise.
        for at in desk() {
            let mut cache = PointerCache::default();
            cache.insert(0, image(64));
            assert_eq!(
                cache.show(0, at, &desk(), made_from),
                Some(&(64, retina())),
                "with the pointer at {at:?}"
            );
        }
    }

    #[test]
    fn a_late_or_foreign_pointer_is_shown_at_the_usual_size() {
        // The usual size is learnt from the pointers shown so far.
        let mut cache = PointerCache::default();
        for (idx, side, at) in [
            (0, 64, retina()),
            (1, 32, PixelRatio::ONE),
            (2, 64, retina()),
        ] {
            cache.insert(idx, image(side));
            cache.show(idx, at, &desk(), made_from);
        }
        assert_eq!(cache.usual_width(&desk()), Some(32));
        // A 1x image with the pointer on the laptop: 32, not 16.
        cache.insert(6, image(32));
        assert_eq!(
            cache.show(6, retina(), &desk(), made_from),
            Some(&(32, PixelRatio::ONE))
        );
    }

    #[test]
    fn a_cursor_made_for_this_ratio_is_not_made_again() {
        let mut cache = PointerCache::default();
        cache.insert(3, image(64));
        let makes = Cell::new(0);
        let counted = |image: &PointerImage, ratio| {
            makes.set(makes.get() + 1);
            made_from(image, ratio)
        };
        cache.show(3, retina(), &desk(), counted);
        cache.show(3, retina(), &desk(), counted);
        assert_eq!(makes.get(), 1);
    }

    #[test]
    fn a_new_image_for_an_index_replaces_the_cursor_made_from_the_old() {
        let mut cache = PointerCache::default();
        cache.insert(3, image(64));
        cache.show(3, retina(), &desk(), made_from);
        cache.insert(3, image(128));
        assert_eq!(
            cache.show(3, retina(), &desk(), made_from),
            Some(&(128, retina()))
        );
    }

    #[test]
    fn a_pointer_never_sent_or_unmakeable_shows_nothing() {
        let mut cache: PointerCache<(u32, PixelRatio)> = PointerCache::default();
        assert_eq!(cache.show(9, retina(), &desk(), made_from), None);
        cache.insert(4, image(8));
        assert_eq!(cache.show(4, retina(), &[retina()], |_, _| None), None);
        // And nothing is kept for it: the next attempt makes it again.
        assert_eq!(
            cache.show(4, retina(), &[retina()], made_from),
            Some(&(8, retina()))
        );
        assert!(cache.contains(4) && !cache.contains(9));
    }

    #[test]
    fn the_usual_width_explains_the_most_images() {
        let mut cache: PointerCache<()> = PointerCache::default();
        assert_eq!(cache.usual_width(&desk()), None);
        // One 32x32 image: 16 at 200% or 32 at 100%, a tie, so the classic.
        cache.insert(0, image(32));
        assert_eq!(cache.usual_width(&desk()), Some(32));
        // 64x64 ones: 32 explains every image so far, 16 and 64 one kind each.
        cache.insert(1, image(64));
        cache.insert(2, image(64));
        assert_eq!(cache.usual_width(&desk()), Some(32));
        // A size of its own does not outvote them.
        cache.insert(3, image(48));
        assert_eq!(cache.usual_width(&desk()), Some(32));
        // One monitor, one ratio: the most common width, shrunk by it.
        assert_eq!(cache.usual_width(&[retina()]), Some(32));
        assert_eq!(cache.usual_width(&[]), None, "no monitor, no size");
    }

    #[test]
    fn the_cache_holds_no_index_past_the_one_the_client_advertised() {
        // CH-7: the client advertises pointerCacheSize 20 (MS-RDPBCGR
        // 2.2.7.1.5); an index past it addresses no slot of that cache, and
        // keeping it let a server hold 65,536 images of up to 16 MiB each.
        let mut cache: PointerCache<(u32, PixelRatio)> = PointerCache::default();
        let last = POINTER_CACHE_SIZE - 1;
        assert!(cache.insert(last, image(32)));
        assert!(!cache.insert(POINTER_CACHE_SIZE, image(32)));
        assert!(!cache.insert(u16::MAX, image(32)));
        assert!(cache.contains(last));
        assert!(!cache.contains(POINTER_CACHE_SIZE));
        assert_eq!(
            cache.show(POINTER_CACHE_SIZE, PixelRatio::ONE, &desk(), made_from),
            None
        );
    }

    #[test]
    fn the_capability_advertises_the_cache_size_the_cache_enforces() {
        let (caps, count) = crate::protocol::pdu::caps::build_all_capabilities(1024, 768, 0x409);
        let mut at = 0;
        let mut seen = None;
        for _ in 0..count {
            let kind = u16::from_le_bytes([caps[at], caps[at + 1]]);
            let len = usize::from(u16::from_le_bytes([caps[at + 2], caps[at + 3]]));
            if kind == crate::protocol::pdu::caps::CAPSTYPE_POINTER {
                // colorPointerFlag, colorPointerCacheSize, pointerCacheSize
                let field = |i: usize| u16::from_le_bytes([caps[at + i], caps[at + i + 1]]);
                seen = Some((field(6), field(8)));
            }
            at += len;
        }
        assert_eq!(seen, Some((POINTER_CACHE_SIZE, POINTER_CACHE_SIZE)));
    }

    #[test]
    fn widths_are_counted_over_the_images_held_only() {
        // CH-8: every width ever sent was counted and never forgotten, and
        // `show` rescanned them all, so a server streaming distinct widths
        // made each pointer update slower than the last.
        let mut cache: PointerCache<(u32, PixelRatio)> = PointerCache::default();
        for width in 1..=4000u32 {
            let idx = u16::try_from(width % u32::from(POINTER_CACHE_SIZE)).unwrap();
            cache.insert(
                idx,
                PointerImage {
                    rgba: Vec::new(),
                    width,
                    height: 1,
                    hot: (0, 0),
                },
            );
        }
        assert!(cache.sent_widths().count() <= usize::from(POINTER_CACHE_SIZE));
        // The widths held are the last twenty sent.
        assert!(cache.sent_widths().all(|w| w > 3980));
    }

    #[test]
    fn a_hotspot_off_the_image_is_held_to_its_last_pixel() {
        // CH-49: the hotspot is the server's, and nothing in its PDU bounds
        // it.
        let mut cache: PointerCache<(u32, PixelRatio)> = PointerCache::default();
        let mut far = image(32);
        far.hot = (65535, 40);
        cache.insert(0, far);
        let mut hot = None;
        cache.show(0, PixelRatio::ONE, &desk(), |image, ratio| {
            hot = Some(image.hot);
            made_from(image, ratio)
        });
        assert_eq!(hot, Some((31, 31)));
    }
}
