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
    /// Kept as it is however many rectangles it takes ([`exact`](Self::exact)),
    /// never as the one that bounds them.
    exact: bool,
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

/// `rects` as fewer rectangles that hold the same pixels and no other:
/// those of one top and bottom that touch or overlap are joined along
/// their row, and then those of one left and right down their column. Top
/// row first, then left to right.
///
/// A bitmap codec paints a tile at a time, and what it painted is handed
/// to the frontend as these: a screen of 260 tiles is one rectangle. It
/// joins what lies as tiles lie and does not look for the fewest
/// rectangles of any shape.
pub(super) fn merged(mut rects: Vec<Rect>) -> Vec<Rect> {
    rects.retain(|&r| !is_empty(r));
    rects.sort_unstable_by_key(|&(left, top, _, bottom)| (top, bottom, left));
    let mut rows: Vec<Rect> = Vec::with_capacity(rects.len());
    for r in rects {
        match rows.last_mut() {
            Some(last) if (last.1, last.3) == (r.1, r.3) && r.0 <= last.2 => {
                last.2 = last.2.max(r.2);
            }
            _ => rows.push(r),
        }
    }
    rows.sort_unstable_by_key(|&(left, top, right, _)| (left, right, top));
    let mut out: Vec<Rect> = Vec::with_capacity(rows.len());
    for r in rows {
        match out.last_mut() {
            Some(last) if (last.0, last.2) == (r.0, r.2) && r.1 <= last.3 => {
                last.3 = last.3.max(r.3);
            }
            _ => out.push(r),
        }
    }
    out.sort_unstable_by_key(|&(left, top, _, _)| (top, left));
    out
}

impl Regions {
    /// An empty set kept exactly: never taken as the rectangle that bounds
    /// it, whatever its count, which its owner bounds itself (`len`). A
    /// kept picture's (`Surface::kept`): its pixels are put where it says,
    /// and a set that said more than it holds would put the picture over
    /// what core has painted since.
    pub(super) fn exact() -> Self {
        Self {
            rects: Vec::new(),
            exact: true,
        }
    }

    /// Whether the set holds no pixel.
    pub(super) fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// How many rectangles make up the set.
    pub(super) fn len(&self) -> usize {
        self.rects.len()
    }

    /// The rectangles that make up the set, which may overlap.
    pub(super) fn rects(&self) -> &[Rect] {
        &self.rects
    }

    /// The one rectangle that bounds the set, if it holds a pixel.
    pub(super) fn bounds(&self) -> Option<Rect> {
        self.rects
            .iter()
            .copied()
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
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

    /// Past [`MAX_RECTS`], the one rectangle that bounds them all, unless
    /// the set is kept exactly.
    fn bound(&mut self) {
        if self.exact || self.rects.len() <= MAX_RECTS {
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

    /// A whole screen painted a tile at a time is one rectangle to hand on:
    /// 260 tiles of a 1280 x 800 desktop, the last row's cut at the
    /// desktop's edge, in any order.
    #[test]
    fn a_screen_of_tiles_is_one_rectangle() {
        let mut tiles: Vec<Rect> = Vec::new();
        for y in (0..800).step_by(64) {
            for x in (0..1280).step_by(64) {
                tiles.push((x, y, x + 64, (y + 64).min(800)));
            }
        }
        assert_eq!(tiles.len(), 260);
        assert_eq!(merged(tiles.clone()), [(0, 0, 1280, 800)]);
        tiles.reverse();
        tiles.swap(3, 200);
        assert_eq!(merged(tiles), [(0, 0, 1280, 800)]);
    }

    /// What is merged covers the pixels it was given and no other: an L of
    /// three tiles stays two rectangles, tiles apart stay apart, one sent
    /// twice or under another's edge is counted once, and nothing is
    /// nothing. Top row first, then left to right.
    #[test]
    fn what_is_merged_is_the_same_pixels_in_fewer_rectangles() {
        assert_eq!(
            merged(vec![(0, 0, 64, 64), (64, 0, 128, 64), (0, 64, 64, 128)]),
            [(0, 0, 128, 64), (0, 64, 64, 128)],
            "an L"
        );
        assert_eq!(
            merged(vec![(128, 0, 192, 64), (0, 0, 64, 64)]),
            [(0, 0, 64, 64), (128, 0, 192, 64)],
            "a gap between two"
        );
        assert_eq!(
            merged(vec![(0, 0, 64, 64), (0, 0, 64, 64), (32, 0, 96, 64)]),
            [(0, 0, 96, 64)],
            "one twice, and one over its edge"
        );
        assert_eq!(
            merged(vec![(0, 0, 64, 64), (0, 64, 64, 96), (0, 32, 64, 80)]),
            [(0, 0, 64, 96)],
            "down a column, one over the others' edges"
        );
        // A rectangle of another height beside them is not theirs to join.
        assert_eq!(
            merged(vec![(0, 0, 64, 64), (64, 0, 128, 32)]),
            [(0, 0, 64, 64), (64, 0, 128, 32)]
        );
        assert_eq!(merged(vec![]), []);
        assert_eq!(
            merged(vec![(5, 5, 5, 9), (7, 3, 2, 8)]),
            [],
            "none holds a pixel"
        );
    }

    proptest! {
        /// Merged rectangles hold exactly the pixels they were made of, and
        /// are no more than they were.
        #[test]
        fn merging_keeps_every_pixel_and_adds_none(
            rects in proptest::collection::vec((0i32..12, 0i32..12, 1i32..6, 1i32..6), 0..24),
            on_a_grid in any::<bool>(),
        ) {
            // On a grid of 4, as tiles lie, or anywhere.
            let rects: Vec<Rect> = rects
                .into_iter()
                .map(|(x, y, w, h)| {
                    if on_a_grid {
                        (x / 4 * 4, y / 4 * 4, x / 4 * 4 + 4, y / 4 * 4 + 4)
                    } else {
                        (x, y, x + w, y + h)
                    }
                })
                .collect();
            let out = merged(rects.clone());
            prop_assert!(out.len() <= rects.len());
            let covers = |set: &[Rect], x: i32, y: i32| {
                set.iter().any(|r| r.0 <= x && x < r.2 && r.1 <= y && y < r.3)
            };
            for y in 0..20 {
                for x in 0..20 {
                    prop_assert_eq!(covers(&out, x, y), covers(&rects, x, y), "({}, {})", x, y);
                }
            }
        }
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
