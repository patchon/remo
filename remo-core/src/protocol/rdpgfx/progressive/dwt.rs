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
//! of real servers; each line says which rounding it is.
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
    level(&mut buffer[3840..], scratch, 8);
    level(&mut buffer[3072..], scratch, 16);
    level(&mut buffer[..], scratch, 32);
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
fn level(buffer: &mut [i16], scratch: &mut [i16], n: usize) {
    let (band, total) = (n * n, 2 * n);
    // LL with HL makes the low half's rows, LH with HH the high half's.
    let (hl, rest) = buffer.split_at(band);
    let (lh, rest) = rest.split_at(band);
    let (hh, ll) = rest.split_at(band);
    let (low, high) = scratch.split_at_mut(2 * band);
    let high = &mut high[..2 * band];
    rows(ll, hl, low, n);
    rows(lh, hh, high, n);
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

/// The rows of one half of a level: `low` and `high`, each `n` square,
/// into `n` rows of `2n`. A row's even samples first, each from its low
/// coefficient and the high ones beside it, then its odd ones, each from
/// its high coefficient and the even samples beside it, then the two laid
/// in turn: three loops with no sample depending on its neighbour.
fn rows(low: &[i16], high: &[i16], out: &mut [i16], n: usize) {
    debug_assert!((1..=WIDEST).contains(&n));
    let n = n.clamp(1, WIDEST);
    for ((l, h), dst) in low
        .chunks_exact(n)
        .zip(high.chunks_exact(n))
        .zip(out.chunks_exact_mut(2 * n))
    {
        // One more than there are: the last odd sample has one neighbour,
        // taken whole, which is half of it twice.
        let mut even = [0i16; WIDEST + 1];
        let mut odd = [0i16; WIDEST];
        let (even, odd) = (&mut even[..=n], &mut odd[..n]);
        // The first has one high coefficient beside it, taken whole.
        even[0] = l[0].wrapping_sub(h[0]);
        for (((e, &l), &before), &h) in even[1..n].iter_mut().zip(&l[1..]).zip(h).zip(&h[1..]) {
            *e = l.wrapping_sub(half_up(before, h));
        }
        even[n] = even[n - 1];
        for (((o, &h), &here), &next) in odd.iter_mut().zip(h).zip(&even[..n]).zip(&even[1..]) {
            *o = h.wrapping_shl(1).wrapping_add(half_down(here, next));
        }
        for ((pair, &e), &o) in dst
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(&even[..n])
            .zip(&*odd)
        {
            pair[0] = e;
            pair[1] = o;
        }
    }
}

/// How many low and how many high coefficients a line has at `level` (1 to
/// 3) of the Reduce-Extrapolate transform: 33 and 31, 17 and 16, 9 and 8
/// (MS-RDPEGFX 3.2.8.1.2.2, Figure 3).
fn extrapolated(level: u32) -> (usize, usize) {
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
pub(super) fn inverse_extrapolated(
    buffer: &mut [i16; COEFFICIENTS],
    scratch: &mut [i16; COEFFICIENTS],
) {
    level_extrapolated(&mut buffer[3807..], scratch, 3);
    level_extrapolated(&mut buffer[3007..], scratch, 2);
    level_extrapolated(&mut buffer[..], scratch, 1);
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
/// the C that this follows has them ([`half_toward_zero`]).
fn level_extrapolated(buffer: &mut [i16], scratch: &mut [i16], level: u32) {
    let (low, high) = extrapolated(level);
    let side = low + high;
    let (hl, rest) = buffer.split_at(high * low);
    let (lh, rest) = rest.split_at(low * high);
    let (hh, ll) = rest.split_at(high * high);
    // The low half's `low` rows, then the high half's `high` rows.
    let (l_rows, h_rows) = scratch.split_at_mut(low * side);
    let h_rows = &mut h_rows[..high * side];
    for ((l, h), dst) in ll
        .chunks_exact(low)
        .zip(hl.chunks_exact(high))
        .zip(l_rows.chunks_exact_mut(side))
    {
        line_extrapolated(l, h, dst);
    }
    for ((l, h), dst) in lh
        .chunks_exact(low)
        .zip(hh.chunks_exact(high))
        .zip(h_rows.chunks_exact_mut(side))
    {
        line_extrapolated(l, h, dst);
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
}

/// One line of the Reduce-Extrapolate inverse along a row: `l` and `h`
/// into `dst`, as [`level_extrapolated`] says a line goes. The even
/// samples, then the odd ones, then the two laid in turn.
fn line_extrapolated(l: &[i16], h: &[i16], dst: &mut [i16]) {
    // A level has at most 31 high coefficients a line and two more low ones.
    const MOST: usize = 31;
    let high = h.len().clamp(1, MOST);
    debug_assert!(h.len() == high && (l.len() == high + 1 || l.len() == high + 2));
    let two_more = l.len() == high + 2;
    let mut even = [0i16; MOST + 1];
    let mut odd = [0i16; MOST];
    let (even, odd) = (&mut even[..=high], &mut odd[..high]);
    even[0] = l[0].wrapping_sub(h[0]);
    for (((e, &l), &before), &h) in even[1..high].iter_mut().zip(&l[1..]).zip(h).zip(&h[1..]) {
        *e = l.wrapping_sub(half_toward_zero(before, h));
    }
    let last = h[high - 1];
    even[high] = l[high].wrapping_sub(if two_more { last / 2 } else { last });
    for (((o, &h), &here), &next) in odd.iter_mut().zip(h).zip(&even[..high]).zip(&even[1..]) {
        *o = half_toward_zero(here, next).wrapping_add(h.wrapping_shl(1));
    }
    for ((pair, &e), &o) in dst
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(&even[..high])
        .zip(&*odd)
    {
        pair[0] = e;
        pair[1] = o;
    }
    dst[2 * high] = even[high];
    if two_more {
        dst[2 * high + 1] = half_toward_zero(even[high], l[high + 1]);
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
    /// turn: FreeRDP's `progressive.c` line for line, and what `make
    /// gfx_replay` held to FreeRDP's decoder. The transform that runs is
    /// held to it, value for value.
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

        /// And Reduce-Extrapolate's, the same way.
        #[test]
        fn the_extrapolated_transform_is_value_for_value_the_one_first_written(
            seed in any::<u64>(),
            most in prop_oneof![Just(3i16), Just(200), Just(4095), Just(i16::MAX)],
        ) {
            let mut scratch = tile();
            let mut buffer = coefficients(seed, most);
            let mut reference = buffer.clone();
            inverse_extrapolated(&mut buffer, &mut scratch);
            inverse_extrapolated_a_sample_at_a_time(&mut reference, &mut scratch);
            prop_assert!(buffer == reference);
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
