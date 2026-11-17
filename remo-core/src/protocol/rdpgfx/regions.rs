//! The part of a surface whose pixels are the frontend's, not core's.
//!
//! Core links no H.264 decoder: a picture in AVC420 or AVC444 goes to the
//! frontend, which paints the rectangles its stream names (MS-RDPEGFX
//! 2.2.4.4's regionRects), and core's buffer for the surface never holds
//! them. A Windows server codes a video's rectangle this way and draws the
//! desktop around it, on the same surface, in codecs core decodes, with
//! fills, copies and cache entries of that surface between them (seen
//! 2026-11-17 on Windows Server 2025, SC-19 of
//! docs/audit/2026-11-16-server-compatibility.md). So what core does not
//! hold is a region of the surface, not the surface: [`Regions`] is that
//! region, grown by each picture's rectangles and shrunk by whatever core
//! paints over them, and a copy or a cache entry is taken from the buffer
//! only where the two do not meet.
//!
//! Kept as a short list of rectangles. Past [`MAX_RECTS`] the list becomes
//! the one rectangle that bounds it, which says core holds less than it
//! does: a copy out of the difference then draws nothing, where taking
//! pixels core does not hold would draw black.

/// The most rectangles kept before they are taken as the one that bounds
/// them. A video's rectangle with a few overlays cut out of it is a handful.
pub(super) const MAX_RECTS: usize = 64;

/// A rectangle of a surface: left, top, right, bottom, the last two
/// exclusive, in the surface's pixels.
pub(super) type Rect = (i32, i32, i32, i32);

/// A set of a surface's pixels, as rectangles that may overlap.
#[derive(Clone, Debug, Default)]
pub(super) struct Regions {
    rects: Vec<Rect>,
}

fn is_empty(r: Rect) -> bool {
    r.2 <= r.0 || r.3 <= r.1
}

fn contains(outer: Rect, inner: Rect) -> bool {
    outer.0 <= inner.0 && outer.1 <= inner.1 && outer.2 >= inner.2 && outer.3 >= inner.3
}

fn meet(a: Rect, b: Rect) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

impl Regions {
    /// Whether the set holds no pixel.
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// Add `rect`'s pixels.
    pub(super) fn add(&mut self, rect: Rect) {
        if is_empty(rect) || self.rects.iter().any(|&r| contains(r, rect)) {
            return;
        }
        self.rects.retain(|&r| !contains(rect, r));
        self.rects.push(rect);
        self.bound();
    }

    /// Take `rect`'s pixels out.
    pub(super) fn subtract(&mut self, rect: Rect) {
        if is_empty(rect) || !self.meets(rect) {
            return;
        }
        let mut kept = Vec::with_capacity(self.rects.len() + 3);
        for &r in &self.rects {
            if !meet(r, rect) {
                kept.push(r);
                continue;
            }
            // What of `r` lies above, below, left and right of `rect`: the
            // two bands across its whole width, then the two beside it.
            let (top, bottom) = (r.1.max(rect.1), r.3.min(rect.3));
            let pieces = [
                (r.0, r.1, r.2, rect.1.min(r.3)),
                (r.0, rect.3.max(r.1), r.2, r.3),
                (r.0, top, rect.0.min(r.2), bottom),
                (rect.2.max(r.0), top, r.2, bottom),
            ];
            kept.extend(pieces.into_iter().filter(|&p| !is_empty(p)));
        }
        self.rects = kept;
        self.bound();
    }

    /// Whether any pixel of `rect` is in the set.
    pub(super) fn meets(&self, rect: Rect) -> bool {
        !is_empty(rect) && self.rects.iter().any(|&r| meet(r, rect))
    }

    /// Whether one of the set's rectangles holds all of `rect`: the whole
    /// of a surface lost to a picture that names the whole.
    pub(super) fn holds_whole(&self, rect: Rect) -> bool {
        self.rects.iter().any(|&r| contains(r, rect))
    }

    /// Past [`MAX_RECTS`], the one rectangle that bounds them all.
    fn bound(&mut self) {
        if self.rects.len() <= MAX_RECTS {
            return;
        }
        let all = self
            .rects
            .iter()
            .fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |b, r| {
                (b.0.min(r.0), b.1.min(r.1), b.2.max(r.2), b.3.max(r.3))
            });
        self.rects = vec![all];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_videos_rectangle_is_added_once_and_an_overlay_is_cut_out_of_it() {
        let mut set = Regions::default();
        assert!(set.is_empty() && !set.meets((0, 0, 10, 10)));
        set.add((96, 160, 1056, 736));
        set.add((96, 160, 1056, 736));
        set.add((200, 200, 300, 300));
        assert_eq!(set.rects.len(), 1, "the same rectangle and one inside it");
        assert!(set.meets((0, 0, 97, 161)));
        assert!(!set.meets((0, 0, 96, 800)), "beside it");
        assert!(set.holds_whole((100, 170, 200, 180)));
        assert!(!set.holds_whole((0, 0, 1280, 800)));
        // A bitmap over its corner: that corner is core's again.
        set.subtract((1000, 700, 1100, 800));
        assert!(!set.meets((1000, 700, 1056, 736)));
        assert!(set.meets((999, 699, 1001, 701)));
        assert!(set.meets((96, 160, 97, 161)));
        // One painted over whole leaves nothing.
        set.subtract((0, 0, 1280, 800));
        assert!(set.is_empty());
        // Empty rectangles are nothing either way.
        set.add((5, 5, 5, 9));
        set.add((9, 9, 4, 4));
        assert!(set.is_empty());
        set.add((0, 0, 4, 4));
        set.subtract((2, 2, 2, 9));
        assert!(set.holds_whole((0, 0, 4, 4)));
    }

    #[test]
    fn a_larger_rectangle_takes_the_ones_inside_it_and_many_become_their_bounds() {
        let mut set = Regions::default();
        set.add((10, 10, 20, 20));
        set.add((30, 30, 40, 40));
        set.add((0, 0, 100, 100));
        assert_eq!(set.rects, [(0, 0, 100, 100)]);
        let mut set = Regions::default();
        for i in 0..=i32::try_from(MAX_RECTS).unwrap() {
            set.add((i * 10, 0, i * 10 + 4, 4));
        }
        assert_eq!(set.rects, [(0, 0, 644, 4)], "the one that bounds them");
    }

    /// A model of the set as a grid of pixels, small enough to hold whole.
    const SIDE: i32 = 24;

    fn rect() -> impl Strategy<Value = Rect> {
        (0..SIDE, 0..SIDE, 0..=SIDE, 0..=SIDE).prop_map(|(a, b, c, d)| (a, b, c, d))
    }

    proptest! {
        /// Against a pixel grid: while the list stays under its bound the
        /// set is exactly the pixels added and not taken out since, and it
        /// never holds fewer than those.
        #[test]
        fn the_set_is_the_pixels_added_less_the_ones_taken_out(
            steps in proptest::collection::vec((any::<bool>(), rect()), 0..40),
            probe in rect(),
        ) {
            let mut set = Regions::default();
            let mut grid = vec![false; (SIDE * SIDE) as usize];
            let mut exact = true;
            for (add, r) in steps {
                if add { set.add(r) } else { set.subtract(r) }
                for y in r.1.max(0)..r.3.min(SIDE) {
                    for x in r.0.max(0)..r.2.min(SIDE) {
                        grid[(y * SIDE + x) as usize] = add;
                    }
                }
                prop_assert!(set.rects.len() <= MAX_RECTS);
                // Once the list was bounded it may hold more than was added.
                exact &= set.rects.len() < MAX_RECTS;
            }
            let model = (probe.1.max(0)..probe.3.min(SIDE)).any(|y| {
                (probe.0.max(0)..probe.2.min(SIDE)).any(|x| grid[(y * SIDE + x) as usize])
            });
            if exact {
                prop_assert_eq!(set.meets(probe), model);
            } else {
                prop_assert!(set.meets(probe) || !model);
            }
            prop_assert_eq!(set.is_empty(), set.rects.is_empty());
        }
    }
}
