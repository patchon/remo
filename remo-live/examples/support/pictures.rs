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

/// `bgrx`, four bytes a pixel as FreeRDP's buffer has them (blue first),
/// with red first, as a canvas has them.
pub fn rgb_first(bgrx: &[u8]) -> Vec<u8> {
    let mut rgbx = bgrx.to_vec();
    for pixel in rgbx.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    rgbx
}
