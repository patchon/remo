//! Two pictures of one screen compared, pixel by pixel: the test suite's
//! verdict on a hold (`docs/design/2026-11-17-the-test-suite.md`, 5).
//!
//! Shared by the `picture_compare` example, which is the program, and
//! `tests/picture_compare.rs`.
//!
//! Without a bound the two have to be equal. With one, a pixel that is not
//! equal may still pass, for the one reason two correct clients differ:
//! H.264 is coded with its colour at half resolution, a decoder's samples
//! are exact (ITU-T H.264), and what is left to each client is the
//! conversion to RGB and how the colour is brought up to full resolution.
//! So such a pixel passes when its luma is the reference's to within a few
//! levels and each of its two chroma values lies within what the
//! reference's own pixels around it span: a value brought up from its
//! neighbours' is never outside theirs. Luma is held at every pixel, since
//! it is coded at every pixel: a picture one pixel out of place fails at
//! each of its edges. Luma and chroma are MS-RDPEGFX 3.3.8.3.1's,
//! full-range BT.709.

/// A picture: `width` x `height` pixels of four bytes each, the first
/// three compared and the fourth not looked at.
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    /// Its width in pixels.
    pub width: usize,
    /// Its height in pixels.
    pub height: usize,
    /// Its pixels, row after row.
    pub pixels: &'a [u8],
}

/// How far a pixel may be from the reference's and pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bound {
    /// Levels of luma.
    pub luma: i32,
    /// Levels of chroma outside what the reference's pixels around it span.
    pub chroma: i32,
}

/// A rectangle of pixels: left, top, right and bottom, the last two
/// exclusive.
pub type Area = (usize, usize, usize, usize);

/// What a comparison found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Verdict {
    /// Pixels that are not equal.
    pub differ: usize,
    /// Of those, the ones no bound lets pass.
    pub failed: usize,
    /// The rectangle that holds every pixel that is not equal.
    pub differ_in: Option<Area>,
    /// The rectangle that holds every pixel that failed.
    pub failed_in: Option<Area>,
    /// The furthest any unequal pixel's luma is from the reference's.
    pub worst_luma: i32,
    /// The furthest any unequal pixel's chroma lies outside what the
    /// reference's pixels around it span.
    pub worst_chroma: i32,
}

impl Verdict {
    /// Whether the picture passes.
    pub fn passed(&self) -> bool {
        self.failed == 0
    }
}

/// In [`compare`]'s marks: the pixel is the reference's.
pub const EQUAL: u8 = 0;
/// In [`compare`]'s marks: not equal, and within the bound.
pub const WITHIN: u8 = 1;
/// In [`compare`]'s marks: not equal, and no bound lets it pass.
pub const FAILED: u8 = 2;

/// Luma and the two chroma values of a pixel, each times 2^16: full-range
/// BT.709 (MS-RDPEGFX 3.3.8.3.1; ITU-R BT.709-5 section 4), chroma about 0.
fn yuv(p: &[u8]) -> [i32; 3] {
    let (r, g, b) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
    [
        13933 * r + 46871 * g + 4732 * b,
        -7509 * r - 25259 * g + 32768 * b,
        32768 * r - 29763 * g - 3005 * b,
    ]
}

fn grow(area: &mut Option<Area>, x: usize, y: usize) {
    let a = area.get_or_insert((x, y, x + 1, y + 1));
    *a = (a.0.min(x), a.1.min(y), a.2.max(x + 1), a.3.max(y + 1));
}

/// How far `value` lies outside `low..=high`.
fn outside(value: i32, low: i32, high: i32) -> i32 {
    (low - value).max(value - high).max(0)
}

/// Compare `ours` with `reference`, which have to be one size. `bound` is
/// the H.264 bound, or `None` where the two have to be equal. `marks`,
/// when given, is filled with a byte a pixel: [`EQUAL`], [`WITHIN`] or
/// [`FAILED`].
///
/// # Errors
///
/// Pictures of two sizes, or one whose bytes are not its size.
pub fn compare(
    ours: Picture<'_>,
    reference: Picture<'_>,
    bound: Option<Bound>,
    mut marks: Option<&mut Vec<u8>>,
) -> Result<Verdict, String> {
    let (width, height) = shared_size(ours, reference)?;
    if let Some(marks) = marks.as_deref_mut() {
        marks.clear();
        marks.resize(width * height, EQUAL);
    }
    let at = |picture: &Picture<'_>, x: usize, y: usize| {
        let i = (y * width + x) * 4;
        [
            picture.pixels[i],
            picture.pixels[i + 1],
            picture.pixels[i + 2],
        ]
    };
    let mut verdict = Verdict::default();
    for y in 0..height {
        let row = y * width * 4;
        // Most rows of most pictures are equal: one comparison a row.
        let (mine, theirs) = (
            ours.pixels[row..row + width * 4].as_chunks::<4>().0,
            reference.pixels[row..row + width * 4].as_chunks::<4>().0,
        );
        if mine.iter().zip(theirs).all(|(a, b)| a[..3] == b[..3]) {
            continue;
        }
        for x in 0..width {
            let (mine, theirs) = (at(&ours, x, y), at(&reference, x, y));
            if mine == theirs {
                continue;
            }
            verdict.differ += 1;
            grow(&mut verdict.differ_in, x, y);
            // What the reference's pixels around this one span in chroma.
            let mut low = [i32::MAX; 2];
            let mut high = [i32::MIN; 2];
            for ny in y.saturating_sub(1)..(y + 2).min(height) {
                for nx in x.saturating_sub(1)..(x + 2).min(width) {
                    let [_, u, v] = yuv(&at(&reference, nx, ny));
                    for (i, value) in [u, v].into_iter().enumerate() {
                        low[i] = low[i].min(value);
                        high[i] = high[i].max(value);
                    }
                }
            }
            let ([y_mine, u, v], [y_theirs, ..]) = (yuv(&mine), yuv(&theirs));
            // Rounded to whole levels, away from passing.
            let levels = |scaled: i32| (scaled + 65535) >> 16;
            let luma = levels((y_mine - y_theirs).abs());
            let chroma = levels(outside(u, low[0], high[0]).max(outside(v, low[1], high[1])));
            verdict.worst_luma = verdict.worst_luma.max(luma);
            verdict.worst_chroma = verdict.worst_chroma.max(chroma);
            let within = bound.is_some_and(|bound| luma <= bound.luma && chroma <= bound.chroma);
            if !within {
                verdict.failed += 1;
                grow(&mut verdict.failed_in, x, y);
            }
            if let Some(marks) = marks.as_deref_mut() {
                marks[y * width + x] = if within { WITHIN } else { FAILED };
            }
        }
    }
    Ok(verdict)
}

/// The tile a lossy codec of the graphics channel codes (RemoteFX's and
/// Progressive's 64 x 64, MS-RDPRFX 3.1.8.1.1), and the square the screen
/// check holds a colour's bias and a tile's place to.
pub const SCREEN_TILE: usize = 64;
/// The square the screen check holds a mean error of luma to.
pub const SCREEN_BLOCK: usize = 16;

/// How far a canvas may be from the guest's own screenshot of the screen
/// the server encoded, and pass: what a lossy codec does to a picture and
/// a fault does not (`docs/design/2026-11-17-the-test-suite.md`, 29).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    /// Levels any channel of any pixel may be off.
    pub pixel: i32,
    /// The mean levels of luma a block of [`SCREEN_BLOCK`] may be off.
    pub block_luma: f64,
    /// The mean signed levels a channel of a tile of [`SCREEN_TILE`] may be
    /// off: a codec's error lies either side of the truth, colours off lie
    /// one side.
    pub tile_bias: f64,
    /// The mean step of luma between a pixel of the screen and its right and
    /// lower neighbours, together, from which a tile's own detail says where
    /// it lies.
    pub detail: f64,
}

/// The reach set from the lab's six guests that give a screenshot
/// (2026-11-19): their codecs' loss at most 74 levels a pixel, 6.2 a block
/// and 4.1 a tile's bias.
pub const CODEC_REACH: Reach = Reach {
    pixel: 128,
    block_luma: 12.0,
    tile_bias: 6.0,
    detail: 8.0,
};

/// What is wrong with a canvas against the screen, where.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    /// A pixel one of whose channels is `levels` from the screen's.
    Pixel { x: usize, y: usize, levels: i32 },
    /// A block whose luma is a mean of `mean` levels off.
    Block { x: usize, y: usize, mean: f64 },
    /// A tile whose `channel` (0 red, 1 green, 2 blue) is a mean of `mean`
    /// levels off, signed: colours off.
    Bias {
        x: usize,
        y: usize,
        channel: usize,
        mean: f64,
    },
    /// A tile that the canvas moved by (`dx`, `dy`) fits better: the mean
    /// error of luma `here` at its place and `moved` so.
    Shift {
        x: usize,
        y: usize,
        dx: i32,
        dy: i32,
        here: f64,
        moved: f64,
    },
}

/// What the screen check found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScreenVerdict {
    /// The tiles of [`SCREEN_TILE`] the picture has.
    pub tiles: usize,
    /// Of those, the ones the canvas has pixel for pixel.
    pub exact_tiles: usize,
    /// The most levels any channel of any pixel is off.
    pub worst_pixel: i32,
    /// The most a block's luma is off, as a mean.
    pub worst_block: f64,
    /// The most a tile's channel is off one way, as a mean.
    pub worst_bias: f64,
    /// Every fault, pixels first, then blocks, then tiles.
    pub faults: Vec<Fault>,
}

impl ScreenVerdict {
    /// Whether the canvas passes.
    pub fn passed(&self) -> bool {
        self.faults.is_empty()
    }
}

/// The size two pictures share, or why they share none.
fn shared_size(ours: Picture<'_>, reference: Picture<'_>) -> Result<(usize, usize), String> {
    let (width, height) = (ours.width, ours.height);
    if (width, height) != (reference.width, reference.height) {
        return Err(format!(
            "a picture of {width}x{height} against one of {}x{}",
            reference.width, reference.height
        ));
    }
    let bytes = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .ok_or("a picture too large to count")?;
    if ours.pixels.len() != bytes || reference.pixels.len() != bytes {
        return Err(format!(
            "{} and {} bytes for two pictures of {width}x{height}, which take {bytes}",
            ours.pixels.len(),
            reference.pixels.len()
        ));
    }
    Ok((width, height))
}

/// Levels of luma times 2^16 in a mean of whole levels.
fn mean_levels(sum: i64, count: usize) -> f64 {
    // A picture's sums stay far below 2^53, where an f64 is exact.
    #[expect(
        clippy::cast_precision_loss,
        reason = "sums of a picture's luma, far below 2^53"
    )]
    let mean = sum as f64 / count.max(1) as f64 / 65536.0;
    mean
}

/// Compare a canvas with the guest's own screenshot of the screen it shows,
/// which have to be one size, by `reach`. `marks`, when given, is filled
/// with a byte a pixel: [`EQUAL`], [`WITHIN`] for a pixel that differs and
/// passes, [`FAILED`] for one that is a fault or lies in a block or tile
/// that is.
///
/// # Errors
///
/// Pictures of two sizes, or one whose bytes are not its size.
pub fn compare_to_screen(
    ours: Picture<'_>,
    screen: Picture<'_>,
    reach: Reach,
    marks: Option<&mut Vec<u8>>,
) -> Result<ScreenVerdict, String> {
    let (width, height) = shared_size(ours, screen)?;
    let pixel = |picture: &Picture<'_>, i: usize| {
        let at = i * 4;
        [
            picture.pixels[at],
            picture.pixels[at + 1],
            picture.pixels[at + 2],
        ]
    };
    let luma_of = |picture: &Picture<'_>| -> Vec<i64> {
        (0..width * height)
            .map(|i| i64::from(yuv(&pixel(picture, i))[0]))
            .collect()
    };
    let (mine, theirs) = (luma_of(&ours), luma_of(&screen));
    let differs = |i: usize| pixel(&ours, i) != pixel(&screen, i);
    let mut verdict = ScreenVerdict::default();
    let mut failed = vec![false; width * height];

    for (i, fault) in failed.iter_mut().enumerate() {
        let (a, b) = (pixel(&ours, i), pixel(&screen, i));
        let levels = (0..3)
            .map(|k| (i32::from(a[k]) - i32::from(b[k])).abs())
            .max()
            .unwrap_or(0);
        verdict.worst_pixel = verdict.worst_pixel.max(levels);
        if levels > reach.pixel {
            verdict.faults.push(Fault::Pixel {
                x: i % width,
                y: i / width,
                levels,
            });
            *fault = true;
        }
    }

    // The pixels of a square of `side` at (x0, y0), cut to the picture.
    let square = |x0: usize, y0: usize, side: usize| {
        (y0..(y0 + side).min(height))
            .flat_map(move |y| (x0..(x0 + side).min(width)).map(move |x| y * width + x))
    };
    let fail_square = |failed: &mut Vec<bool>, x0: usize, y0: usize, side: usize| {
        for i in square(x0, y0, side) {
            failed[i] |= differs(i);
        }
    };

    for y0 in (0..height).step_by(SCREEN_BLOCK) {
        for x0 in (0..width).step_by(SCREEN_BLOCK) {
            let (sum, count) = square(x0, y0, SCREEN_BLOCK).fold((0i64, 0usize), |(s, n), i| {
                (s + (mine[i] - theirs[i]).abs(), n + 1)
            });
            let mean = mean_levels(sum, count);
            verdict.worst_block = verdict.worst_block.max(mean);
            if mean > reach.block_luma {
                verdict.faults.push(Fault::Block { x: x0, y: y0, mean });
                fail_square(&mut failed, x0, y0, SCREEN_BLOCK);
            }
        }
    }

    for y0 in (0..height).step_by(SCREEN_TILE) {
        for x0 in (0..width).step_by(SCREEN_TILE) {
            verdict.tiles += 1;
            if !square(x0, y0, SCREEN_TILE).any(differs) {
                verdict.exact_tiles += 1;
                continue;
            }
            let mut sums = [0i64; 3];
            let mut count = 0usize;
            for i in square(x0, y0, SCREEN_TILE) {
                let (a, b) = (pixel(&ours, i), pixel(&screen, i));
                for (k, sum) in sums.iter_mut().enumerate() {
                    *sum += i64::from(a[k]) - i64::from(b[k]);
                }
                count += 1;
            }
            let biased = sums
                .iter()
                .enumerate()
                .map(|(channel, &sum)| (channel, mean_levels(sum * 65536, count)))
                .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
            if let Some((channel, mean)) = biased {
                verdict.worst_bias = verdict.worst_bias.max(mean.abs());
                if mean.abs() > reach.tile_bias {
                    verdict.faults.push(Fault::Bias {
                        x: x0,
                        y: y0,
                        channel,
                        mean,
                    });
                    fail_square(&mut failed, x0, y0, SCREEN_TILE);
                }
            }
            // The tile's own detail, on the screen: where it has some, the
            // canvas moved a pixel any way must fit it worse than in place.
            let (mut steps, mut stepped) = (0i64, 0usize);
            for i in square(x0, y0, SCREEN_TILE) {
                let (x, y) = (i % width, i / width);
                if x + 1 < width && y + 1 < height {
                    steps +=
                        (theirs[i + 1] - theirs[i]).abs() + (theirs[i + width] - theirs[i]).abs();
                    stepped += 1;
                }
            }
            if mean_levels(steps, stepped) < reach.detail {
                continue;
            }
            let inside = |x: usize, y: usize| x >= 1 && y >= 1 && x + 1 < width && y + 1 < height;
            let error_moved = |dx: i32, dy: i32| {
                let (mut sum, mut n) = (0i64, 0usize);
                for i in square(x0, y0, SCREEN_TILE) {
                    let (x, y) = (i % width, i / width);
                    if inside(x, y) {
                        let (mx, my) = (
                            x.wrapping_add_signed(dx as isize),
                            y.wrapping_add_signed(dy as isize),
                        );
                        sum += (mine[my * width + mx] - theirs[i]).abs();
                        n += 1;
                    }
                }
                mean_levels(sum, n)
            };
            let here = error_moved(0, 0);
            let best = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .into_iter()
                .map(|(dx, dy)| (dx, dy, error_moved(dx, dy)))
                .min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((dx, dy, moved)) = best {
                if moved < here / 2.0 && here - moved >= 1.0 {
                    verdict.faults.push(Fault::Shift {
                        x: x0,
                        y: y0,
                        dx,
                        dy,
                        here,
                        moved,
                    });
                    fail_square(&mut failed, x0, y0, SCREEN_TILE);
                }
            }
        }
    }

    if let Some(marks) = marks {
        marks.clear();
        marks.extend((0..width * height).map(|i| {
            if failed[i] {
                FAILED
            } else if differs(i) {
                WITHIN
            } else {
                EQUAL
            }
        }));
    }
    Ok(verdict)
}

/// `bgrx`, four bytes a pixel as FreeRDP's buffer has them (blue first),
/// with red first, as a canvas has them.
pub fn rgb_first(bgrx: &[u8]) -> Vec<u8> {
    let mut rgbx = bgrx.to_vec();
    for pixel in rgbx.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    rgbx
}
