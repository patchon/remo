//! The inverse wavelet transforms of a Progressive tile: three levels of
//! the 5/3 lifting transform over one component's 4,096 coefficients, in
//! the two forms a region can name (MS-RDPEGFX 3.3.8.2.2).
//!
//! - The ordinary one is RemoteFX's (MS-RDPRFX 3.1.8.2.4): every band a
//!   square of 32, 16 or 8.
//! - Reduce-Extrapolate (RFX_DWT_REDUCE_EXTRAPOLATE, MS-RDPEGFX
//!   3.2.8.1.2.2) has one more low coefficient than high ones at each level:
//!   33 and 31, 17 and 16, 9 and 8.
//!
//! The specifications give the equations and leave the integer arithmetic
//! open: where sums are halved, how a level's last odd sample is mirrored,
//! where 16 bits wrap (their own example's dumps differ from the published
//! equations by one in places). What is written here is the arithmetic of
//! FreeRDP's portable decoder (`rfx_dwt.c`, `progressive.c`), value for
//! value, since that is what `make gfx_replay` holds this to on recordings
//! of real servers; each line says which rounding it is. One value is not:
//! Reduce-Extrapolate's first-level corner, which 16 bits lose, this
//! transform's or an encoder's ([`inverse_extrapolated`], SC-31).
//!
//! # Attribution
//!
//! The two transforms are written here in Rust after FreeRDP 3.33.1, whose
//! arithmetic they keep: `libfreerdp/codec/rfx_dwt.c` (Copyright 2011 Vic
//! Lee) for the ordinary one, and `libfreerdp/codec/progressive.c`
//! (Copyright 2014 Marc-Andre Moreau, Copyright 2019 Armin Novak, Copyright
//! 2019 Thincast Technologies GmbH) for Reduce-Extrapolate. FreeRDP is
//! licensed under the Apache License, Version 2.0; its text and these
//! notices are in `tools/adapted-notices/` and in the notices the proxy
//! serves (`static/third-party-notices.txt`, Adapted code).

/// The coefficients of one component of a 64 x 64 tile.
pub(super) const COEFFICIENTS: usize = 4096;

/// A sum as the 16-bit value it is stored as: the transforms run in
/// `INT16`, and a sum past it wraps as it does there, keeping its low 16
/// bits.
pub(super) fn store(value: i32) -> i16 {
    let bytes = value.to_le_bytes();
    i16::from_le_bytes([bytes[0], bytes[1]])
}

/// Half the sum of two samples, rounded up: `(a + b + 1) >> 1` as 32 bits
/// have it, in 16, where the sum itself does not fit.
fn half_up(a: i16, b: i16) -> i16 {
    (a | b).wrapping_sub((a ^ b) >> 1)
}

/// Half the sum of two samples, rounded down: `(a + b) >> 1` as 32 bits
/// have it, in 16.
fn half_down(a: i16, b: i16) -> i16 {
    (a & b).wrapping_add((a ^ b) >> 1)
}

/// Half the sum of two samples, rounded toward zero: `(a + b) / 2` as 32
/// bits have it, in 16. Rounded down, and one more where that went below a
/// negative odd sum.
fn half_toward_zero(a: i16, b: i16) -> i16 {
    let down = half_down(a, b);
    down.wrapping_add((down >> 15) & (a ^ b) & 1)
}

/// The ordinary inverse transform, in place: level 3 from the last 256
/// coefficients, level 2 from the last 1,024, level 1 from them all
/// (MS-RDPRFX 3.1.8.1.6 has the bands as HL1, LH1, HH1, HL2, LH2, HH2, HL3,
/// LH3, HH3, LL3, so each level's low band is where the level above left
/// its result).
pub(super) fn inverse(buffer: &mut [i16; COEFFICIENTS], scratch: &mut [i16; COEFFICIENTS]) {
    level::<8>(&mut buffer[3840..], scratch);
    level::<16>(&mut buffer[3072..], scratch);
    level::<32>(&mut buffer[..], scratch);
}

/// One level of the ordinary inverse transform over `4 * n * n`
/// coefficients, HL, LH, HH and LL each `n` square, giving `2n` square in
/// their place: along the rows first, then down the columns (MS-RDPRFX
/// 4.2.4.3's order).
///
/// Down the columns it goes a row of the tile at a time, each sample of a
/// row from the samples over and under it, and every sum in 16 bits
/// ([`half_up`], [`half_down`]), so that a row is one loop over slices of
/// one length with no sample depending on its neighbour: eight samples to
/// an instruction where the target has them, and memory in the order it
/// lies. A whole screen of tiles 30 times a second is this loop 3 million
/// times a second (SC-22 of docs/audit/2026-11-16-server-compatibility.md).
///
/// `N` is a constant, the level's own, so that every loop of it has a
/// length the compiler knows and none has a remainder to finish a sample at
/// a time (docs/design/2026-11-20-tiles-in-time-on-windows.md).
fn level<const N: usize>(buffer: &mut [i16], scratch: &mut [i16]) {
    let n = N;
    let (band, total) = (n * n, 2 * n);
    // LL with HL makes the low half's rows, LH with HH the high half's.
    let (hl, rest) = buffer.split_at(band);
    let (lh, rest) = rest.split_at(band);
    let (hh, ll) = rest.split_at(band);
    let (low, high) = scratch.split_at_mut(2 * band);
    let high = &mut high[..2 * band];
    rows::<N>(ll, hl, low);
    rows::<N>(lh, hh, high);
    let out = &mut buffer[..4 * band];
    // Even rows: the low sample less half the two high samples over and
    // under it, rounded up, the first mirrored at the top.
    for (k, ((dst, l), h)) in out
        .chunks_exact_mut(total)
        .step_by(2)
        .zip(low.chunks_exact(total))
        .zip(high.chunks_exact(total))
        .enumerate()
    {
        let above = if k > 0 {
            &high[(k - 1) * total..k * total]
        } else {
            h
        };
        for (((d, &l), &h), &a) in dst.iter_mut().zip(l).zip(h).zip(above) {
            *d = l.wrapping_sub(half_up(a, h));
        }
    }
    // Odd rows: twice the high sample and half the two even rows around
    // it, rounded down, the last mirrored at the bottom.
    for (k, h) in high.chunks_exact(total).enumerate() {
        let (before, after) = out.split_at_mut((2 * k + 1) * total);
        let here = &before[2 * k * total..];
        let (dst, rest) = after.split_at_mut(total);
        let below = if k < n - 1 { &rest[..total] } else { here };
        for (((d, &h), &a), &b) in dst.iter_mut().zip(h).zip(here).zip(below) {
            *d = h.wrapping_shl(1).wrapping_add(half_down(a, b));
        }
    }
}

/// The widest band a level has: level 1's, half a tile.
const WIDEST: usize = 32;

/// The rows of one half of a level: `low` and `high`, each `N` square,
/// into `N` rows of `2N`. A row's even samples first, each from its low
/// coefficient and the high ones before and after it, then its odd ones,
/// each from its high coefficient and the even samples before and after
/// it, laid in turn as they are made: loops with no sample depending on its
/// neighbour.
///
/// The first even sample has a high coefficient after it alone, and the
/// last odd sample an even sample before it alone, each taken whole, which
/// is half of it twice (`half_up(a, a)` and `half_down(a, a)` are `a`): so
/// each is given its one neighbour on both sides, and every sample of a row
/// is the loop's, `N` to a loop with nothing taken apart, whole vectors
/// where the target has them.
fn rows<const N: usize>(low: &[i16], high: &[i16], out: &mut [i16]) {
    const { assert!(1 <= N && N <= WIDEST) };
    for ((l, h), dst) in low
        .as_chunks::<N>()
        .0
        .iter()
        .zip(high.as_chunks::<N>().0)
        .zip(out.chunks_exact_mut(2 * N))
    {
        let mut before = [0i16; N];
        before[0] = h[0];
        before[1..].copy_from_slice(&h[..N - 1]);
        let mut even = [0i16; N];
        for (((e, &l), &before), &after) in even.iter_mut().zip(l).zip(&before).zip(h) {
            *e = l.wrapping_sub(half_up(before, after));
        }
        let mut next = [0i16; N];
        next[..N - 1].copy_from_slice(&even[1..]);
        next[N - 1] = even[N - 1];
        for (pair, ((&h, &here), &next)) in dst
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(h.iter().zip(&even).zip(&next))
        {
            pair[0] = here;
            pair[1] = h.wrapping_shl(1).wrapping_add(half_down(here, next));
        }
    }
}

/// How many low and how many high coefficients a line has at `level` (1 to
/// 3) of the Reduce-Extrapolate transform: 33 and 31, 17 and 16, 9 and 8
/// (MS-RDPEGFX 3.2.8.1.2.2, Figure 3).
const fn extrapolated(level: u32) -> (usize, usize) {
    let low = (64 >> level) + 1;
    let high = if level == 1 {
        31
    } else {
        (64 + (1 << (level - 1))) >> level
    };
    (low, high)
}

/// The Reduce-Extrapolate inverse transform, in place. The bands are in the
/// ordinary order with their own sizes (HL1 31 x 33, LH1 33 x 31, HH1 31 x
/// 31 and so on down to LL3, 9 x 9), so the levels begin at 3,807, 3,007
/// and 0.
///
/// The first level's corner is not FreeRDP's (SC-31 of
/// docs/audit/2026-11-16-server-compatibility.md). Its low band's last
/// coefficient is 4 x(63, 63) - 2 x(62, 63) - 2 x(63, 62) + x(62, 62), where
/// both dimensions' extrapolated 65th samples meet: up to nine times the
/// largest sample, past 16 bits for a dark corner among light samples, and
/// the corner came back light. Two things lose it, and each is undone:
///
/// - this transform's own 16 bits, where an encoder computed it whole: the
///   low band's last coefficient goes from each level to the next in 32
///   bits, as the level made it as its own last sample (each level's low
///   band, and what the level makes of it, end at the tile's last
///   coefficient);
/// - an encoder's 16 bits, which wrapped it before it was coded, as xrdp's
///   does (librfxcodec's `rfxencode_dwt_rem.c` keeps the 65th sample and the
///   band in `sint16`; on xrdp's tiles of the stage's picture it comes as
///   +28,832 for -36,704): of the first level's last low row's last sample,
///   half of it, only the value modulo 2^15 is then known, and it is taken
///   as the one of them a sample of that row can be ([`within_a_half`]).
///
/// Every other value of the transform is within 6.6 times the largest
/// sample (the sums of its weights over the tile's samples), and stays in 16
/// bits as FreeRDP has it.
pub(super) fn inverse_extrapolated(
    buffer: &mut [i16; COEFFICIENTS],
    scratch: &mut [i16; COEFFICIENTS],
) {
    let corner = i32::from(buffer[COEFFICIENTS - 1]);
    let corner = level_extrapolated::<{ extrapolated(3).0 }, { extrapolated(3).1 }, 16>(
        &mut buffer[3807..],
        scratch,
        corner,
    );
    let corner = level_extrapolated::<{ extrapolated(2).0 }, { extrapolated(2).1 }, 24>(
        &mut buffer[3007..],
        scratch,
        corner,
    );
    level_extrapolated::<{ extrapolated(1).0 }, { extrapolated(1).1 }, 32>(
        &mut buffer[..],
        scratch,
        corner,
    );
}

/// A sample of the first level's last low row, known only modulo 2^15: the
/// row is 2 x(63, x) - x(62, x), within three times the largest sample,
/// 12,288, and of the sample's values, 32,768 apart, exactly one is within
/// 16,384 of zero. Where the corner came whole, the sample is that one
/// already.
fn within_a_half(sample: i32) -> i32 {
    (sample + 16_384).rem_euclid(32_768) - 16_384
}

/// One level of the Reduce-Extrapolate inverse: HL (`high` wide, `low`
/// rows), LH (`low` wide, `high` rows), HH (`high` square) and LL (`low`
/// square) into `low + high` square in their place. Along the rows first,
/// then down the columns a row of the tile at a time, as the ordinary
/// transform goes and for its reason ([`level`]).
///
/// A line of it, along a row or down a column, is `low` low and `high`
/// high coefficients into `low + high` samples, with one or two more low
/// ones than high ([`extrapolated`]):
///
/// - the even samples: the first its low coefficient less the first high
///   one; each after it its low coefficient less half the two high ones
///   beside it; and one more than there are high ones, its low coefficient
///   less the last high one, or less half of it where there are two more
///   low ones (the 32nd high coefficient is taken as 0 there);
/// - the odd samples, one between each two even ones: half the two, and
///   twice the high coefficient;
/// - and where there are two more low ones, a last sample: half the last
///   even one and the last low coefficient (the 65th that would follow is
///   not written, MS-RDPEGFX 3.3.8.2.2).
///
/// Every sum is kept in 16 bits and every halving rounds toward zero, as
/// the C that this follows has them ([`half_toward_zero`]), but for the low
/// band's last coefficient, which comes whole as `corner` (the band holds
/// its low 16 bits), and the level's own last sample, which it answers
/// whole: what is made from half of either is made from the 32-bit sum
/// ([`inverse_extrapolated`]). A sum past 16 bits wraps here, where FreeRDP
/// 3.33.1 clamps it (`clampi16`); no sum of a picture's coefficients but
/// the corner passes them, so the two differ only for coefficients no tile
/// of a picture has.
///
/// `LOW` and `HIGH` are constants, the level's own ([`extrapolated`]), so
/// that every loop of it has a length the compiler knows, as [`level`]'s;
/// `LANES` is how many samples a line's even samples are worked in, whole
/// vectors of eight ([`line_extrapolated`]).
fn level_extrapolated<const LOW: usize, const HIGH: usize, const LANES: usize>(
    buffer: &mut [i16],
    scratch: &mut [i16],
    corner: i32,
) -> i32 {
    let (low, high) = (LOW, HIGH);
    let side = low + high;
    let (hl, rest) = buffer.split_at(high * low);
    let (lh, rest) = rest.split_at(low * high);
    let (hh, ll) = rest.split_at(high * high);
    // The low half's `low` rows, then the high half's `high` rows.
    let (l_rows, h_rows) = scratch.split_at_mut(low * side);
    let h_rows = &mut h_rows[..high * side];
    for ((l, h), dst) in ll
        .as_chunks::<LOW>()
        .0
        .iter()
        .zip(hl.as_chunks::<HIGH>().0)
        .zip(l_rows.chunks_exact_mut(side))
    {
        line_extrapolated::<LOW, HIGH, LANES>(l, h, dst);
    }
    for ((l, h), dst) in lh
        .as_chunks::<LOW>()
        .0
        .iter()
        .zip(hh.as_chunks::<HIGH>().0)
        .zip(h_rows.chunks_exact_mut(side))
    {
        line_extrapolated::<LOW, HIGH, LANES>(l, h, dst);
    }
    // With two more low coefficients than high ones, the last low row's last
    // sample is half its sample before and the corner: made again from the
    // corner whole, and taken where a sample can lie ([`within_a_half`]).
    if low == high + 2 {
        let at = low * side - 1;
        let half = (i32::from(l_rows[at - 1]) + corner) / 2;
        l_rows[at] = store(within_a_half(half));
    }
    let out = &mut buffer[..side * side];
    let l_row = |j: usize| &l_rows[j * side..(j + 1) * side];
    let h_row = |j: usize| &h_rows[j * side..(j + 1) * side];
    // The even rows: 0, 2, and so on to twice `high`.
    for (j, dst) in out
        .chunks_exact_mut(side)
        .step_by(2)
        .enumerate()
        .take(high + 1)
    {
        let l = l_row(j);
        if j == 0 {
            for ((d, &l), &h) in dst.iter_mut().zip(l).zip(h_row(0)) {
                *d = l.wrapping_sub(h);
            }
        } else if j < high {
            for (((d, &l), &before), &h) in dst.iter_mut().zip(l).zip(h_row(j - 1)).zip(h_row(j)) {
                *d = l.wrapping_sub(half_toward_zero(before, h));
            }
        } else if low == high + 1 {
            for ((d, &l), &h) in dst.iter_mut().zip(l).zip(h_row(high - 1)) {
                *d = l.wrapping_sub(h);
            }
        } else {
            for ((d, &l), &h) in dst.iter_mut().zip(l).zip(h_row(high - 1)) {
                *d = l.wrapping_sub(h / 2);
            }
        }
    }
    // The odd rows, each between two even ones.
    for j in 0..high {
        let (before, after) = out.split_at_mut((2 * j + 1) * side);
        let here = &before[2 * j * side..];
        let (dst, rest) = after.split_at_mut(side);
        for (((d, &h), &a), &b) in dst.iter_mut().zip(h_row(j)).zip(here).zip(&rest[..side]) {
            *d = half_toward_zero(a, b).wrapping_add(h.wrapping_shl(1));
        }
    }
    // The last row, where there are two more low rows than high ones.
    if low == high + 2 {
        let (before, last) = out.split_at_mut((2 * high + 1) * side);
        let here = &before[2 * high * side..];
        for ((d, &a), &l) in last[..side].iter_mut().zip(here).zip(l_row(high + 1)) {
            *d = half_toward_zero(a, l);
        }
    }
    // The last sample whole. With one more low row than high ones it is the
    // last low row's less the high one over it, and the odd sample over it
    // is made again, since it is half of it; with two more it is half the
    // sample over it and the last low row's, and nothing is made of it here.
    let at = side - 1;
    if low == high + 1 {
        let h = i32::from(h_row(high - 1)[at]);
        let last = i32::from(l_row(high)[at]) - h;
        let over = i32::from(out[(2 * high - 2) * side + at]);
        out[(2 * high - 1) * side + at] = store((over + last) / 2 + 2 * h);
        last
    } else {
        (i32::from(out[2 * high * side + at]) + i32::from(l_row(high + 1)[at])) / 2
    }
}

/// One line of the Reduce-Extrapolate inverse along a row: `l` and `h`
/// into `dst`, as [`level_extrapolated`] says a line goes, in whole
/// vectors of `LANES` samples: the even samples, then the odd ones laid in
/// turn with them as they are made.
///
/// Every sample of the line is its loop's, nothing taken apart, since what
/// sets each end apart is a neighbour the loop can be given:
///
/// - the first even sample has a high coefficient after it alone, taken
///   whole, which is half of it twice (`half_toward_zero(a, a)` is `a`);
/// - the even sample past the last high coefficient takes the last one
///   whole where there is one more low coefficient, so it is given that
///   one after it too, and half of it where there are two more, which is
///   the 32nd high coefficient taken as 0;
/// - with two more low coefficients the line's last sample is half the
///   last even one and the last low coefficient, an odd sample's sum with
///   a high coefficient of 0.
fn line_extrapolated<const LOW: usize, const HIGH: usize, const LANES: usize>(
    l: &[i16; LOW],
    h: &[i16; HIGH],
    dst: &mut [i16],
) {
    const { assert!(1 <= HIGH && HIGH < LANES && (LOW == HIGH + 1 || LOW == HIGH + 2)) };
    let Some(dst) = dst.get_mut(..LOW + HIGH) else {
        return;
    };
    let two_more = LOW == HIGH + 2;
    let mut low = [0i16; LANES];
    low[..=HIGH].copy_from_slice(&l[..=HIGH]);
    let mut before = [0i16; LANES];
    before[0] = h[0];
    before[1..=HIGH].copy_from_slice(h);
    let mut after = [0i16; LANES];
    after[..HIGH].copy_from_slice(h);
    after[HIGH] = if two_more { 0 } else { h[HIGH - 1] };
    let mut even = [0i16; LANES];
    for (((e, &l), &before), &after) in even.iter_mut().zip(&low).zip(&before).zip(&after) {
        *e = l.wrapping_sub(half_toward_zero(before, after));
    }
    let mut next = [0i16; LANES];
    next[..HIGH].copy_from_slice(&even[1..=HIGH]);
    next[HIGH] = if two_more { l[HIGH + 1] } else { 0 };
    for (pair, ((&here, &next), &h)) in dst
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(even.iter().zip(&next).zip(&after))
    {
        pair[0] = here;
        pair[1] = half_toward_zero(here, next).wrapping_add(h.wrapping_shl(1));
    }
    if !two_more {
        dst[2 * HIGH] = even[HIGH];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn tile() -> Box<[i16; COEFFICIENTS]> {
        Box::new([0; COEFFICIENTS])
    }

    #[test]
    fn the_low_band_alone_is_a_flat_tile_in_both_transforms() {
        // With every high band zero each level copies its low band out, so
        // a constant LL3 is that constant over the whole tile.
        let (mut buffer, mut scratch) = (tile(), tile());
        buffer[4032..].fill(100);
        inverse(&mut buffer, &mut scratch);
        assert!(buffer.iter().all(|&v| v == 100));

        let (mut buffer, mut scratch) = (tile(), tile());
        buffer[4015..].fill(100);
        inverse_extrapolated(&mut buffer, &mut scratch);
        assert!(buffer.iter().all(|&v| v == 100));
    }

    #[test]
    fn the_extrapolated_bands_fill_the_buffer_exactly() {
        let mut at = 0;
        let mut starts = Vec::new();
        for level in 1..=3 {
            let (low, high) = extrapolated(level);
            starts.push(at);
            at += high * low + low * high + high * high;
            if level == 3 {
                at += low * low;
            }
        }
        assert_eq!((starts, at), (vec![0, 3007, 3807], COEFFICIENTS));
        assert_eq!(
            [extrapolated(1), extrapolated(2), extrapolated(3)],
            [(33, 31), (17, 16), (9, 8)]
        );
    }

    #[test]
    fn one_high_coefficient_spreads_no_further_than_its_filter() {
        // A single HH1 coefficient in the middle of the tile touches a few
        // samples around its place and nothing else.
        let (mut buffer, mut scratch) = (tile(), tile());
        buffer[2048 + 16 * 32 + 16] = 64;
        inverse(&mut buffer, &mut scratch);
        let touched: Vec<_> = (0..COEFFICIENTS).filter(|&i| buffer[i] != 0).collect();
        assert!(!touched.is_empty());
        assert!(touched
            .iter()
            .all(|&i| (30..=36).contains(&(i / 64)) && (30..=36).contains(&(i % 64))));
    }

    /// One pass of the forward transform in real numbers over an odd count
    /// of samples, MS-RDPRFX 3.1.8.1.4's equations: H(n) = (X(2n+1) -
    /// (X(2n) + X(2n+2)) / 2) / 2 and L(n) = X(2n) + (H(n-1) + H(n)) / 2,
    /// mirrored at both ends (H(-1) is H(0), and past the last high
    /// coefficient is the last).
    fn forward_line(x: &[f64]) -> (Vec<f64>, Vec<f64>) {
        assert_eq!(x.len() % 2, 1);
        let highs = x.len() / 2;
        let h: Vec<f64> = (0..highs)
            .map(|n| (x[2 * n + 1] - f64::midpoint(x[2 * n], x[2 * n + 2])) / 2.0)
            .collect();
        let l = (0..=highs)
            .map(|n| x[2 * n] + f64::midpoint(h[n.saturating_sub(1)], h[n.min(highs - 1)]))
            .collect();
        (l, h)
    }

    /// One level of the Reduce-Extrapolate forward transform over a square
    /// of `side` samples, row-major (MS-RDPEGFX 3.2.8.1.2.2): at the first
    /// level a 65th sample extrapolated from the last two of each line,
    /// whose high coefficient is then zero and dropped; at the others an odd
    /// count with normal mirroring. Along the rows, then down the columns:
    /// (HL, LH, HH, LL), each row-major.
    fn forward_extrapolated_level(x: &[f64], side: usize, first: bool) -> [Vec<f64>; 4] {
        let line = |samples: &[f64]| {
            if first {
                let mut extended = samples.to_vec();
                extended.push(2.0 * samples[63] - samples[62]);
                let (l, mut h) = forward_line(&extended);
                let dropped = h.pop().unwrap_or_default();
                assert!(
                    dropped.abs() < 1e-9,
                    "the 32nd high coefficient is {dropped}"
                );
                (l, h)
            } else {
                forward_line(samples)
            }
        };
        // Along each row: its low and high halves.
        let (mut low, mut high) = (Vec::new(), Vec::new());
        for row in x.chunks_exact(side) {
            let (l, h) = line(row);
            low.push(l);
            high.push(h);
        }
        // Down each column of a half: (vertical low, vertical high), row-major.
        let columns = |half: &[Vec<f64>]| {
            let width = half[0].len();
            let (mut low, mut high) = (Vec::new(), Vec::new());
            for c in 0..width {
                let column: Vec<f64> = half.iter().map(|row| row[c]).collect();
                let (l, h) = line(&column);
                low.push(l);
                high.push(h);
            }
            (row_major(&low), row_major(&high))
        };
        let (ll, lh) = columns(&low);
        let (hl, hh) = columns(&high);
        [hl, lh, hh, ll]
    }

    /// Columns of one length laid out row after row.
    fn row_major(columns: &[Vec<f64>]) -> Vec<f64> {
        (0..columns[0].len())
            .flat_map(|r| columns.iter().map(move |c| c[r]))
            .collect()
    }

    /// A tile through the specification's forward transform, its
    /// coefficients rounded as an encoder stores them, laid out as a
    /// Reduce-Extrapolate tile's bands are. With `sixteen_bits` the first
    /// level's low band is kept in 16 bits before the next level is made of
    /// it, a value past them wrapping, as xrdp's encoder keeps it.
    fn forward_extrapolated(tile: &[f64], sixteen_bits: bool) -> Box<[i16; COEFFICIENTS]> {
        let mut out = Vec::with_capacity(COEFFICIENTS);
        let (mut x, mut side) = (tile.to_vec(), 64);
        let mut ll = Vec::new();
        for level in 1..=3 {
            let [hl, lh, hh, mut low] = forward_extrapolated_level(&x, side, level == 1);
            out.extend(hl.iter().chain(&lh).chain(&hh).map(|&v| v.round() as i16));
            if level == 1 && sixteen_bits {
                for v in &mut low {
                    *v = f64::from(store(v.round() as i32));
                }
            }
            side = extrapolated(level).0;
            x = low.clone();
            ll = low;
        }
        out.extend(ll.iter().map(|&v| v.round() as i16));
        Box::new(out.try_into().unwrap())
    }

    #[test]
    fn the_extrapolated_inverse_undoes_the_specifications_forward_transform_to_the_corner() {
        // The stage's diagonal lines of one pixel through a tile, as a
        // decoder holds samples (pixels times 32), one dark line passing
        // through the tile's last sample, (63, 63), where both dimensions'
        // extrapolated samples meet: there the first level's low band holds
        // 4 x(63, 63) - 2 x(62, 63) - 2 x(63, 62) + x(62, 62), nine times a
        // sample's range at most. At +-3200 that fits 16 bits; at the
        // codec's whole range, black -4096 and white 4064, it is -36,736,
        // which 16 bits wrap, in this transform where the encoder kept it
        // whole and in an encoder that kept it in 16 bits, as xrdp's does,
        // and the corner came back light where it was dark (SC-31 of
        // docs/audit/2026-11-16-server-compatibility.md, found by the guest
        // screenshot check). Every sample comes back, the corner too, from
        // both encoders, as coded and as xrdp quantizes it.
        for (dark, light, sixteen_bits) in [
            (-3200.0, 3200.0, false),
            (-4096.0, 4064.0, false),
            (-4096.0, 4064.0, true),
        ] {
            let samples: Vec<f64> = (0..COEFFICIENTS)
                .map(|i| {
                    if (i % 64 + 126 - i / 64) % 6 == 0 {
                        dark
                    } else {
                        light
                    }
                })
                .collect();
            let error =
                |buffer: &[i16; COEFFICIENTS], i: usize| (f64::from(buffer[i]) - samples[i]).abs();
            let (mut buffer, mut scratch) = (forward_extrapolated(&samples, sixteen_bits), tile());
            let coded = buffer.clone();
            inverse_extrapolated(&mut buffer, &mut scratch);
            let (worst, at) = (0..COEFFICIENTS)
                .map(|i| (error(&buffer, i), i))
                .fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a });
            assert!(
                worst <= 32.0,
                "at {dark}..{light}, {sixteen_bits}, the sample at ({}, {}) came back {worst} off, more than a level",
                at % 64,
                at / 64
            );

            // xrdp's quantization of the stage's tiles: each band's
            // coefficients to a multiple of 2^(quant - 1), quant 8, 8 and 9 at
            // the first level, 7 at the second and 6 at the third (MS-RDPRFX
            // 3.1.8.1.5).
            let mut buffer = coded;
            let bands = [
                (1023, 8),
                (1023, 8),
                (961, 9),
                (272, 7),
                (272, 7),
                (256, 7),
                (72, 6),
                (72, 6),
                (64, 6),
                (81, 6),
            ];
            let mut at = 0;
            for (count, quant) in bands {
                let step = f64::from(1 << (quant - 1));
                for v in &mut buffer[at..at + count] {
                    *v = ((f64::from(*v) / step).round() * step) as i16;
                }
                at += count;
            }
            inverse_extrapolated(&mut buffer, &mut scratch);
            let corner = error(&buffer, COEFFICIENTS - 1);
            assert!(
                corner <= 128.0,
                "at {dark}..{light}, {sixteen_bits}, the corner came back {corner} off, more than four levels"
            );
        }
    }

    /// One level of the ordinary inverse as it was first written, a sample
    /// at a time in 32 bits, down each column in turn: FreeRDP's
    /// `rfx_dwt.c` line for line, and what `make gfx_replay` held to
    /// FreeRDP's decoder on recordings of real servers. The transform that
    /// runs is held to it, value for value.
    fn level_a_sample_at_a_time(buffer: &mut [i16], scratch: &mut [i16], n: usize) {
        fn rows(low: &[i16], high: &[i16], out: &mut [i16], n: usize) {
            for ((l, h), dst) in low
                .chunks_exact(n)
                .zip(high.chunks_exact(n))
                .zip(out.chunks_exact_mut(2 * n))
            {
                for k in 0..n {
                    let before = i32::from(h[k.saturating_sub(1)]);
                    dst[2 * k] = store(i32::from(l[k]) - ((before + i32::from(h[k]) + 1) >> 1));
                }
                for k in 0..n {
                    let here = i32::from(dst[2 * k]);
                    let next = if k < n - 1 {
                        (here + i32::from(dst[2 * k + 2])) >> 1
                    } else {
                        here
                    };
                    dst[2 * k + 1] = store((i32::from(h[k]) << 1) + next);
                }
            }
        }
        let (band, total) = (n * n, 2 * n);
        let (hl, rest) = buffer.split_at(band);
        let (lh, rest) = rest.split_at(band);
        let (hh, ll) = rest.split_at(band);
        let (low, high) = scratch.split_at_mut(2 * band);
        rows(ll, hl, low, n);
        rows(lh, hh, high, n);
        for x in 0..total {
            for k in 0..n {
                let l = i32::from(low[k * total + x]);
                let h = i32::from(high[k * total + x]);
                let above = if k > 0 {
                    i32::from(high[(k - 1) * total + x])
                } else {
                    h
                };
                buffer[2 * k * total + x] = store(l - ((above + h + 1) >> 1));
            }
            for k in 0..n {
                let h = i32::from(high[k * total + x]);
                let here = i32::from(buffer[2 * k * total + x]);
                let below = if k < n - 1 {
                    i32::from(buffer[(2 * k + 2) * total + x])
                } else {
                    here
                };
                buffer[(2 * k + 1) * total + x] = store((h << 1) + ((here + below) >> 1));
            }
        }
    }

    fn inverse_a_sample_at_a_time(
        buffer: &mut [i16; COEFFICIENTS],
        scratch: &mut [i16; COEFFICIENTS],
    ) {
        level_a_sample_at_a_time(&mut buffer[3840..], scratch, 8);
        level_a_sample_at_a_time(&mut buffer[3072..], scratch, 16);
        level_a_sample_at_a_time(&mut buffer[..], scratch, 32);
    }

    /// One level of the Reduce-Extrapolate inverse as it was first written,
    /// a sample at a time in 32 bits through closures, down each column in
    /// turn: FreeRDP's `progressive.c` line for line but that a sum past 16
    /// bits wraps, where FreeRDP clamps it, and what `make gfx_replay` held
    /// to FreeRDP's decoder. The transform that runs is held to it, value
    /// for value.
    fn level_extrapolated_a_sample_at_a_time(buffer: &mut [i16], scratch: &mut [i16], level: u32) {
        fn line(
            l: impl Fn(usize) -> i16,
            h: impl Fn(usize) -> i16,
            mut put: impl FnMut(usize, i16),
            low: usize,
            high: usize,
        ) {
            let half = |a: i16, b: i16| (i32::from(a) + i32::from(b)) / 2;
            let mut h0 = h(0);
            let mut x0 = store(i32::from(l(0)) - i32::from(h0));
            let mut x2 = x0;
            let mut at = 0;
            for j in 0..high - 1 {
                let h1 = h(j + 1);
                x2 = store(i32::from(l(j + 1)) - half(h0, h1));
                put(at, x0);
                put(at + 1, store(half(x0, x2) + 2 * i32::from(h0)));
                at += 2;
                x0 = x2;
                h0 = h1;
            }
            if low <= high {
                put(at, x2);
                put(at + 1, store(i32::from(x2) + 2 * i32::from(h0)));
            } else if low == high + 1 {
                x0 = store(i32::from(l(high)) - i32::from(h0));
                put(at, x2);
                put(at + 1, store(half(x0, x2) + 2 * i32::from(h0)));
                put(at + 2, x0);
            } else {
                x0 = store(i32::from(l(high)) - i32::from(h0) / 2);
                put(at, x2);
                put(at + 1, store(half(x0, x2) + 2 * i32::from(h0)));
                put(at + 2, x0);
                put(at + 3, store(half(x0, l(high + 1))));
            }
        }
        let (low, high) = extrapolated(level);
        let side = low + high;
        let (hl, rest) = buffer.split_at(high * low);
        let (lh, rest) = rest.split_at(low * high);
        let (hh, ll) = rest.split_at(high * high);
        let (l_rows, h_rows) = scratch.split_at_mut(low * side);
        for ((l, h), dst) in ll
            .chunks_exact(low)
            .zip(hl.chunks_exact(high))
            .zip(l_rows.chunks_exact_mut(side))
        {
            line(|i| l[i], |i| h[i], |i, v| dst[i] = v, low, high);
        }
        for ((l, h), dst) in lh
            .chunks_exact(low)
            .zip(hh.chunks_exact(high))
            .zip(h_rows.chunks_exact_mut(side))
        {
            line(|i| l[i], |i| h[i], |i, v| dst[i] = v, low, high);
        }
        for x in 0..side {
            line(
                |i| l_rows[i * side + x],
                |i| h_rows[i * side + x],
                |i, v| buffer[i * side + x] = v,
                low,
                high,
            );
        }
    }

    fn inverse_extrapolated_a_sample_at_a_time(
        buffer: &mut [i16; COEFFICIENTS],
        scratch: &mut [i16; COEFFICIENTS],
    ) {
        level_extrapolated_a_sample_at_a_time(&mut buffer[3807..], scratch, 3);
        level_extrapolated_a_sample_at_a_time(&mut buffer[3007..], scratch, 2);
        level_extrapolated_a_sample_at_a_time(&mut buffer[..], scratch, 1);
    }

    /// FreeRDP's Reduce-Extrapolate inverse with the change SC-31 makes,
    /// made after each level: the low band's last coefficient taken whole
    /// from level to level, and what is made from half of it made again, the
    /// first level's last low row's last sample taken within 16,384 of zero.
    /// Answers level 3's corner and level 2's, whole, and that sample before
    /// it was taken so.
    fn inverse_extrapolated_reference(
        buffer: &mut [i16; COEFFICIENTS],
        scratch: &mut [i16; COEFFICIENTS],
    ) -> (i32, i32, i32) {
        level_extrapolated_a_sample_at_a_time(&mut buffer[3807..], scratch, 3);
        let third = corner_made_whole(&mut buffer[3807..], scratch, 3);
        // Level 2 only subtracts its low band's last coefficient.
        level_extrapolated_a_sample_at_a_time(&mut buffer[3007..], scratch, 2);
        let second = corner_made_whole(&mut buffer[3007..], scratch, 2);
        level_extrapolated_a_sample_at_a_time(&mut buffer[..], scratch, 1);
        // Level 1's 33 low rows of 64 are in the scratch: the last row's last
        // sample is half its sample before and the corner, which is 2 x(63,
        // 63) - x(62, 63) and so no further from zero than 12,288, and taken
        // so of its values 32,768 apart; the tile's last, half the sample
        // over it and that.
        let half = (i32::from(scratch[32 * 64 + 62]) + second) / 2;
        let row = store(if half >= 16_384 {
            half - 32_768
        } else if half < -16_384 {
            half + 32_768
        } else {
            half
        });
        buffer[COEFFICIENTS - 1] = store((i32::from(buffer[62 * 64 + 63]) + i32::from(row)) / 2);
        (third, second, half)
    }

    /// After a level with one more low row than high ones, written a sample
    /// at a time: its last sample whole, from the rows it left in the
    /// scratch (its low rows, then its high ones), the last low row's last
    /// sample less the last high row's; and the sample over it made again,
    /// half the one over that and the corner, and twice that high sample.
    fn corner_made_whole(out: &mut [i16], scratch: &[i16], level: u32) -> i32 {
        let (low, high) = extrapolated(level);
        let side = low + high;
        let at = side - 1;
        let h = i32::from(scratch[low * side + (high - 1) * side + at]);
        let corner = i32::from(scratch[(low - 1) * side + at]) - h;
        let over = i32::from(out[(2 * high - 2) * side + at]);
        out[(2 * high - 1) * side + at] = store((over + corner) / 2 + 2 * h);
        corner
    }

    /// Coefficients from `seed`, each within `most` of zero.
    fn coefficients(seed: u64, most: i16) -> Box<[i16; COEFFICIENTS]> {
        let mut buffer = tile();
        let mut state = seed | 1;
        for v in buffer.iter_mut() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let any = state as i16;
            *v = if most == i16::MAX {
                any
            } else {
                any % (most + 1)
            };
        }
        buffer
    }

    /// The three halvings in 16 bits are the 32-bit sums they stand for, for
    /// every pair at the ends of the range and around zero: the sum of two
    /// samples does not fit 16 bits, and its half does.
    #[test]
    fn a_half_in_16_bits_is_the_half_of_the_32_bit_sum() {
        let edge = [
            i16::MIN,
            i16::MIN + 1,
            -4097,
            -3,
            -2,
            -1,
            0,
            1,
            2,
            3,
            4096,
            i16::MAX - 1,
            i16::MAX,
        ];
        for a in edge {
            for b in edge {
                let sum = i32::from(a) + i32::from(b);
                assert_eq!(i32::from(half_up(a, b)), (sum + 1) >> 1, "{a} {b}");
                assert_eq!(i32::from(half_down(a, b)), sum >> 1, "{a} {b}");
                assert_eq!(i32::from(half_toward_zero(a, b)), sum / 2, "{a} {b}");
            }
        }
    }

    proptest! {
        /// The transform that runs, a row at a time in 16 bits, gives what
        /// the one written a sample at a time gives: for coefficients as
        /// small as a quantised tile's and for any 16 bits at all, where
        /// sums wrap.
        #[test]
        fn the_ordinary_transform_is_value_for_value_the_one_first_written(
            seed in any::<u64>(),
            most in prop_oneof![Just(3i16), Just(200), Just(4095), Just(i16::MAX)],
        ) {
            let mut scratch = tile();
            let mut buffer = coefficients(seed, most);
            let mut reference = buffer.clone();
            inverse(&mut buffer, &mut scratch);
            inverse_a_sample_at_a_time(&mut reference, &mut scratch);
            prop_assert!(buffer == reference);
        }

        /// And Reduce-Extrapolate's, the same way, with the low band's last
        /// coefficient taken whole from level to level and the first
        /// level's last low row's last sample taken where it can be (SC-31):
        /// wherever each corner fits 16 bits and that sample is within
        /// 16,384 of zero every sample is the one first written, and past
        /// the first level's, all but the last three samples of the tile's
        /// last column.
        #[test]
        fn the_extrapolated_transform_is_value_for_value_the_one_first_written(
            seed in any::<u64>(),
            most in prop_oneof![Just(3i16), Just(200), Just(4095), Just(i16::MAX)],
        ) {
            let mut scratch = tile();
            let mut buffer = coefficients(seed, most);
            let (mut freerdp, mut reference) = (buffer.clone(), buffer.clone());
            inverse_extrapolated(&mut buffer, &mut scratch);
            inverse_extrapolated_a_sample_at_a_time(&mut freerdp, &mut scratch);
            let (third, second, half) =
                inverse_extrapolated_reference(&mut reference, &mut scratch);
            prop_assert!(buffer == reference);
            // Level 3's corner fits 16 bits for every picture, and level 2's
            // only reaches the last column's last three samples.
            let fits = |v: i32| i16::try_from(v).is_ok();
            let last_three = [61 * 64 + 63, 62 * 64 + 63, 63 * 64 + 63];
            if fits(third) {
                for i in (0..COEFFICIENTS).filter(|i| !last_three.contains(i)) {
                    prop_assert_eq!(buffer[i], freerdp[i], "at ({}, {})", i % 64, i / 64);
                }
            }
            if fits(third) && fits(second) && (-16_384..16_384).contains(&half) {
                prop_assert!(buffer == freerdp);
            }
        }

        #[test]
        fn any_coefficients_transform_without_a_panic(seed in any::<u64>()) {
            let (mut buffer, mut scratch) = (tile(), tile());
            let mut state = seed | 1;
            for v in buffer.iter_mut() {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                *v = state as i16;
            }
            let mut other = buffer.clone();
            inverse(&mut buffer, &mut scratch);
            inverse_extrapolated(&mut other, &mut scratch);
        }
    }
}
