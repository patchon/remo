//! Test-side encoders for the two bitmap codecs `core::rle::decompress`
//! decodes: Interleaved RLE for 8/15/16/24 bpp (MS-RDPBCGR 2.2.9.1.1.3.1.2.4
//! and 3.1.9) and the 32-bpp planar path. A pixel-walker model gives the
//! expected output of an order list, so tests can round-trip through the
//! real decoder and compare. Shared by the unit tests in `src/core/rle.rs`,
//! the integration tests and `benches/rle.rs` through `#[path]`.
#![allow(dead_code)]
// shared by several targets that each use a subset

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

/// One Interleaved RLE order. Pixel values are `bpp_bytes` long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Regular Background Run: copy `count` pixels from the previous row.
    Fill(usize),
    /// Regular Foreground Run: previous row XOR the current foreground.
    Mix(usize),
    /// Set Foreground then Foreground Run.
    SetMix(Vec<u8>, usize),
    /// Foreground/Background image: one bit per pixel, 1 = foreground.
    Fom(Vec<bool>),
    /// Set Foreground then Foreground/Background image.
    FomSet(Vec<u8>, Vec<bool>),
    /// Color Run: `count` pixels of one colour.
    Colour(Vec<u8>, usize),
    /// Color Image: literal pixels.
    Copy(Vec<Vec<u8>>),
    /// Dithered Run: `pairs` pairs of the two colours.
    Bicolour(Vec<u8>, Vec<u8>, usize),
    /// Special FgBg 1: eight pixels with mask 0x03.
    Special1,
    /// Special FgBg 2: eight pixels with mask 0x05.
    Special2,
    /// White pixel.
    White,
    /// Black pixel.
    Black,
}

fn push_count_regular(out: &mut Vec<u8>, base: u8, count: usize, mega: u8) {
    if (1..=31).contains(&count) {
        out.push(base | count as u8);
    } else if (32..=287).contains(&count) {
        out.push(base);
        out.push((count - 32) as u8);
    } else {
        out.push(mega);
        out.extend_from_slice(&(count as u16).to_le_bytes());
    }
}

fn push_count_lite(out: &mut Vec<u8>, base: u8, count: usize, mega: u8) {
    if (1..=15).contains(&count) {
        out.push(base | count as u8);
    } else if (16..=271).contains(&count) {
        out.push(base);
        out.push((count - 16) as u8);
    } else {
        out.push(mega);
        out.extend_from_slice(&(count as u16).to_le_bytes());
    }
}

fn push_fom_count(out: &mut Vec<u8>, base: u8, shift_max: usize, count: usize, mega: u8) {
    if count.is_multiple_of(8) && (1..=shift_max).contains(&(count / 8)) {
        out.push(base | (count / 8) as u8);
    } else if (1..=256).contains(&count) {
        out.push(base);
        out.push((count - 1) as u8);
    } else {
        out.push(mega);
        out.extend_from_slice(&(count as u16).to_le_bytes());
    }
}

fn push_masks(out: &mut Vec<u8>, bits: &[bool]) {
    for chunk in bits.chunks(8) {
        let mut mask = 0u8;
        for (i, &bit) in chunk.iter().enumerate() {
            if bit {
                mask |= 1 << i;
            }
        }
        out.push(mask);
    }
}

/// Encode an order list as an Interleaved RLE stream.
pub fn encode(orders: &[Order]) -> Vec<u8> {
    let mut out = Vec::new();
    for order in orders {
        match order {
            Order::Fill(n) => push_count_regular(&mut out, 0x00, *n, 0xF0),
            Order::Mix(n) => push_count_regular(&mut out, 0x20, *n, 0xF1),
            Order::Fom(bits) => {
                push_fom_count(&mut out, 0x40, 31, bits.len(), 0xF2);
                push_masks(&mut out, bits);
            }
            Order::Colour(c, n) => {
                push_count_regular(&mut out, 0x60, *n, 0xF3);
                out.extend_from_slice(c);
            }
            Order::Copy(px) => {
                push_count_regular(&mut out, 0x80, px.len(), 0xF4);
                for p in px {
                    out.extend_from_slice(p);
                }
            }
            Order::SetMix(mix, n) => {
                push_count_lite(&mut out, 0xC0, *n, 0xF6);
                out.extend_from_slice(mix);
            }
            Order::FomSet(mix, bits) => {
                push_fom_count(&mut out, 0xD0, 15, bits.len(), 0xF7);
                out.extend_from_slice(mix);
                push_masks(&mut out, bits);
            }
            Order::Bicolour(c1, c2, pairs) => {
                push_count_lite(&mut out, 0xE0, *pairs, 0xF8);
                out.extend_from_slice(c1);
                out.extend_from_slice(c2);
            }
            Order::Special1 => out.push(0xF9),
            Order::Special2 => out.push(0xFA),
            Order::White => out.push(0xFD),
            Order::Black => out.push(0xFE),
        }
    }
    out
}

/// Pixel walker that applies orders the way the spec describes them: rows
/// arrive bottom-up, every order continues across row ends, the row before
/// the first is all zero, and a Background Run that directly follows another
/// one starts with an implicit foreground pixel.
pub struct Model {
    width: usize,
    height: usize,
    bpp: usize,
    out: Vec<u8>,
    row: usize,
    x: usize,
    mix: Vec<u8>,
    bicolour: bool,
    last_was_fill: bool,
    first_line: bool,
}

#[derive(Clone, Copy)]
enum Px<'a> {
    Prev,
    PrevXorMix,
    Const(&'a [u8]),
}

impl Model {
    pub fn new(width: usize, height: usize, bpp_bytes: usize) -> Self {
        Model {
            width,
            height,
            bpp: bpp_bytes,
            out: vec![0; width * height * bpp_bytes],
            row: 0,
            x: 0,
            mix: vec![0xFF; bpp_bytes],
            bicolour: false,
            last_was_fill: false,
            first_line: true,
        }
    }

    fn offset(&self, row: usize, x: usize) -> usize {
        (self.height - 1 - row) * self.width * self.bpp + x * self.bpp
    }

    /// Write one pixel at the cursor; returns false once the image is full.
    fn put(&mut self, px: Px) -> bool {
        if self.x >= self.width {
            if self.row + 1 >= self.height {
                return false;
            }
            self.row += 1;
            self.x = 0;
        }
        if self.height == 0 || self.width == 0 {
            return false;
        }
        let dst = self.offset(self.row, self.x);
        let prev: Vec<u8> = if self.row == 0 {
            vec![0; self.bpp]
        } else {
            let src = self.offset(self.row - 1, self.x);
            self.out[src..src + self.bpp].to_vec()
        };
        let value: Vec<u8> = match px {
            Px::Prev => prev,
            Px::PrevXorMix => prev.iter().zip(&self.mix).map(|(a, b)| a ^ b).collect(),
            Px::Const(c) => c.to_vec(),
        };
        self.out[dst..dst + self.bpp].copy_from_slice(&value);
        self.x += 1;
        true
    }

    fn fom(&mut self, bits: &[bool]) {
        for &bit in bits {
            let px = if bit { Px::PrevXorMix } else { Px::Prev };
            if !self.put(px) {
                return;
            }
        }
    }

    pub fn apply(&mut self, order: &Order) {
        let is_fill = matches!(order, Order::Fill(_));
        // RleDecompress (MS-RDPBCGR 3.1.9) forgets fInsertFgPel when the
        // cursor first leaves the first scanline.
        if self.first_line && (self.row > 0 || self.x >= self.width) {
            self.first_line = false;
            self.last_was_fill = false;
        }
        match order {
            Order::Fill(n) => {
                let mut n = *n;
                if self.last_was_fill {
                    self.put(Px::PrevXorMix);
                    n -= 1;
                }
                for _ in 0..n {
                    if !self.put(Px::Prev) {
                        break;
                    }
                }
            }
            Order::Mix(n) => {
                for _ in 0..*n {
                    if !self.put(Px::PrevXorMix) {
                        break;
                    }
                }
            }
            Order::SetMix(mix, n) => {
                self.mix = mix.clone();
                for _ in 0..*n {
                    if !self.put(Px::PrevXorMix) {
                        break;
                    }
                }
            }
            Order::Fom(bits) => self.fom(bits),
            Order::FomSet(mix, bits) => {
                self.mix = mix.clone();
                self.fom(bits);
            }
            Order::Colour(c, n) => {
                for _ in 0..*n {
                    if !self.put(Px::Const(c)) {
                        break;
                    }
                }
            }
            Order::Copy(px) => {
                for p in px {
                    if !self.put(Px::Const(p)) {
                        break;
                    }
                }
            }
            Order::Bicolour(c1, c2, pairs) => {
                for _ in 0..*pairs {
                    if !self.bicolour && !self.put(Px::Const(c1)) {
                        break;
                    }
                    self.bicolour = true;
                    if !self.put(Px::Const(c2)) {
                        break;
                    }
                    self.bicolour = false;
                }
            }
            Order::Special1 => {
                let bits = [true, true, false, false, false, false, false, false];
                self.fom(&bits);
            }
            Order::Special2 => {
                let bits = [true, false, true, false, false, false, false, false];
                self.fom(&bits);
            }
            Order::White => {
                let white = vec![0xFF; self.bpp];
                self.put(Px::Const(&white));
            }
            Order::Black => {
                let black = vec![0x00; self.bpp];
                self.put(Px::Const(&black));
            }
        }
        self.last_was_fill = is_fill;
    }

    /// Expected top-down output after all orders.
    pub fn finish(self) -> Vec<u8> {
        self.out
    }
}

/// Expected decoder output for `orders` on a `width` x `height` tile.
pub fn model(orders: &[Order], width: usize, height: usize, bpp_bytes: usize) -> Vec<u8> {
    let mut m = Model::new(width, height, bpp_bytes);
    for o in orders {
        m.apply(o);
    }
    m.finish()
}

/// Encode a top-down image as one Color Image order per row, the plainest
/// stream every decoder must accept.
pub fn encode_copy_rows(pixels: &[u8], width: usize, height: usize, bpp_bytes: usize) -> Vec<u8> {
    let stride = width * bpp_bytes;
    let mut orders = Vec::with_capacity(height);
    for row in (0..height).rev() {
        let line = &pixels[row * stride..(row + 1) * stride];
        orders.push(Order::Copy(
            line.chunks(bpp_bytes).map(<[u8]>::to_vec).collect(),
        ));
    }
    encode(&orders)
}

/// Planar flag byte: RLE-coded planes.
pub const PLANAR_RLE: u8 = 0x10;
/// Planar flag byte: no alpha plane in the stream.
pub const PLANAR_NO_ALPHA: u8 = 0x20;

/// Encode one plane of already transformed row values (bottom row first) as
/// RLE segments: `collen` raw values followed by `replen` repeats of the last
/// one. Repeat counts of 1 and 2 are not expressible with raw values in the
/// same segment (those code bytes mean a long repeat), so they become raw.
fn encode_plane_rows(rows: &[Vec<u8>], out: &mut Vec<u8>) {
    for row in rows {
        let mut i = 0;
        while i < row.len() {
            // Longest raw block, at most 15 values, ending where a repeat of
            // at least 3 begins.
            let mut raw_end = i;
            while raw_end < row.len() && raw_end - i < 15 {
                raw_end += 1;
                let value = row[raw_end - 1];
                let mut rep = 0;
                while raw_end + rep < row.len() && row[raw_end + rep] == value {
                    rep += 1;
                }
                if rep >= 3 {
                    break;
                }
            }
            let value = row[raw_end - 1];
            let mut rep = 0;
            while raw_end + rep < row.len() && row[raw_end + rep] == value && rep < 47 {
                rep += 1;
            }
            if rep < 3 {
                rep = 0;
            }
            let collen = raw_end - i;
            if rep >= 16 {
                // Long repeat needs collen 0: flush the raw values first.
                out.push((collen as u8) << 4);
                out.extend_from_slice(&row[i..raw_end]);
                out.push(((rep as u8 & 0x0F) << 4) | (rep as u8 >> 4));
            } else {
                out.push(((collen as u8) << 4) | rep as u8);
                out.extend_from_slice(&row[i..raw_end]);
            }
            i = raw_end + rep;
        }
    }
}

/// Delta byte for a value change between rows: even = positive half, odd =
/// negative half minus one, the inverse of the decoder's mapping.
fn plane_delta(prev: u8, cur: u8) -> u8 {
    let d = i32::from(cur.wrapping_sub(prev) as i8);
    if d >= 0 {
        (2 * d) as u8
    } else {
        (-2 * d - 1) as u8
    }
}

/// Encode a top-down BGRA image with the planar codec: flags byte, then the
/// A (unless `no_alpha`), R, G and B planes, each bottom-up with the first
/// row absolute and later rows as deltas from the row below.
pub fn encode_planar(bgra: &[u8], width: usize, height: usize, no_alpha: bool) -> Vec<u8> {
    let mut out = vec![PLANAR_RLE | if no_alpha { PLANAR_NO_ALPHA } else { 0 }];
    let stride = width * 4;
    let planes: &[usize] = if no_alpha { &[2, 1, 0] } else { &[3, 2, 1, 0] };
    for &j in planes {
        let mut rows = Vec::with_capacity(height);
        let mut prev: Option<Vec<u8>> = None;
        for row in (0..height).rev() {
            let line = &bgra[row * stride..(row + 1) * stride];
            let values: Vec<u8> = (0..width).map(|x| line[x * 4 + j]).collect();
            let coded = match &prev {
                None => values.clone(),
                Some(p) => values
                    .iter()
                    .zip(p)
                    .map(|(&c, &pv)| plane_delta(pv, c))
                    .collect(),
            };
            rows.push(coded);
            prev = Some(values);
        }
        encode_plane_rows(&rows, &mut out);
    }
    out
}

/// Deterministic pseudo-random pixel bytes with runs, so the planar encoder
/// produces both raw and repeat segments.
pub fn synthetic_pixels(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let r = (state >> 33) as u32;
        let run = 1 + (r >> 8) as usize % 6;
        out.extend(std::iter::repeat_n((r >> 16) as u8, run));
    }
    out.truncate(len);
    out
}
