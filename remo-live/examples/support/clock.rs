//! The stage's clock: a strip of cells in the page a scene shows, counting
//! its frames, read back off a recording
//! (`docs/design/2026-11-17-the-test-suite.md`, layer 3).
//!
//! A picture compared at rest says nothing of when it came. The stage
//! draws, in the bar that stays at its top, a row of square cells, white or
//! black: two that never change at each end, and between them a count of
//! the frames it has drawn, as bits, with a parity bit after them. Whoever
//! has the screen's pixels reads the count off the row through the cells'
//! middles. Core's own run of a recording reads it after each PDU
//! ([`Line`]), which says which PDU first carried each count; the page
//! under a replay is asked the same row of its canvas at every animation
//! frame, which says when that count was there to see. The time between
//! the two is what the page took.
//!
//! The strip, left to right: white, black, the count's bits from the
//! highest down, their parity (white when an odd number of them is white),
//! black, white.

use remo_core::bitmap::Bitmap;

/// Where a strip is on the desktop and how it is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strip {
    /// Its left edge, in desktop pixels.
    pub x: usize,
    /// Its top edge.
    pub y: usize,
    /// The side of one cell.
    pub cell: usize,
    /// How many bits the count has.
    pub bits: usize,
}

/// The cells beside the count: two at each end, and the parity.
const OTHER_CELLS: usize = 5;

/// A cell at least this bright is white, and one at most [`BLACK`] is
/// black; a cell between them is no cell, and the strip is not read.
const WHITE: u8 = 160;
const BLACK: u8 = 96;

impl Strip {
    /// A strip as a command line names it: `X,Y,CELL,BITS`.
    ///
    /// # Errors
    ///
    /// What is wrong with the text, for the person who typed it.
    pub fn parse(text: &str) -> Result<Strip, String> {
        let numbers: Vec<usize> = text
            .split(',')
            .map(|n| n.trim().parse::<usize>())
            .collect::<Result<_, _>>()
            .map_err(|_| format!("{text}: a clock is X,Y,CELL,BITS, four numbers"))?;
        let [x, y, cell, bits] = numbers[..] else {
            return Err(format!("{text}: a clock is X,Y,CELL,BITS, four numbers"));
        };
        if cell == 0 || !(1..=32).contains(&bits) {
            return Err(format!(
                "{text}: a clock has cells of a pixel or more and 1 to 32 bits"
            ));
        }
        Ok(Strip { x, y, cell, bits })
    }

    /// How many cells it has.
    pub fn cells(&self) -> usize {
        self.bits + OTHER_CELLS
    }

    /// The pixel in the middle of cell `index`.
    pub fn middle(&self, index: usize) -> (usize, usize) {
        (
            self.x + index * self.cell + self.cell / 2,
            self.y + self.cell / 2,
        )
    }
}

/// The count a row of cell brightnesses says, or none: a cell neither
/// white nor black, an end that is not the strip's, or a parity that does
/// not hold, as while the desktop shows something else there.
pub fn count_of(cells: &[u8]) -> Option<u32> {
    let bits: Vec<bool> = cells
        .iter()
        .map(|&luma| {
            if luma >= WHITE {
                Some(true)
            } else if luma <= BLACK {
                Some(false)
            } else {
                None
            }
        })
        .collect::<Option<_>>()?;
    let n = bits.len();
    if n <= OTHER_CELLS || n > 32 + OTHER_CELLS {
        return None;
    }
    if [bits[0], bits[1], bits[n - 2], bits[n - 1]] != [true, false, false, true] {
        return None;
    }
    let count = &bits[2..n - 3];
    let odd = count.iter().filter(|&&b| b).count() % 2 == 1;
    if bits[n - 3] != odd {
        return None;
    }
    Some(count.iter().fold(0u32, |v, &b| (v << 1) | u32::from(b)))
}

/// The strip as a recording's bitmaps have painted it so far: the
/// brightness of each cell's middle pixel.
#[derive(Debug, Clone)]
pub struct Line {
    strip: Strip,
    cells: Vec<Option<u8>>,
}

impl Line {
    /// Nothing painted yet.
    pub fn new(strip: Strip) -> Line {
        Line {
            strip,
            cells: vec![None; strip.cells()],
        }
    }

    /// Take from `bitmap` the cells whose middle it paints.
    pub fn paint(&mut self, bitmap: &Bitmap) {
        let (Ok(left), Ok(top), Ok(width), Ok(height)) = (
            usize::try_from(bitmap.dest_left),
            usize::try_from(bitmap.dest_top),
            usize::try_from(bitmap.width),
            usize::try_from(bitmap.height),
        ) else {
            return;
        };
        let inside =
            |(x, y): (usize, usize)| x >= left && x < left + width && y >= top && y < top + height;
        if !(0..self.cells.len()).any(|i| inside(self.strip.middle(i))) {
            return;
        }
        // Converted only now: most bitmaps are nowhere near the strip.
        let rgba = bitmap.to_rgba();
        for (i, cell) in self.cells.iter_mut().enumerate() {
            let (x, y) = self.strip.middle(i);
            if !inside((x, y)) {
                continue;
            }
            let at = ((y - top) * width + (x - left)) * 4;
            if let Some(pixel) = rgba.get(at..at + 3) {
                // Its brightness, near enough: the cells are black or white.
                let sum = u16::from(pixel[0]) + 2 * u16::from(pixel[1]) + u16::from(pixel[2]);
                *cell = Some(u8::try_from(sum / 4).unwrap_or(u8::MAX));
            }
        }
    }

    /// The count the strip shows now, if it shows one.
    pub fn count(&self) -> Option<u32> {
        let cells: Vec<u8> = self.cells.iter().copied().collect::<Option<_>>()?;
        count_of(&cells)
    }
}
