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
fn level(buffer: &mut [i16], scratch: &mut [i16], n: usize) {
    let (band, total) = (n * n, 2 * n);
    // LL with HL makes the low half's rows, LH with HH the high half's.
    let (hl, rest) = buffer.split_at(band);
    let (lh, rest) = rest.split_at(band);
    let (hh, ll) = rest.split_at(band);
    let (low, high) = scratch.split_at_mut(2 * band);
    rows(ll, hl, low, n);
    rows(lh, hh, high, n);
    for x in 0..total {
        // Even rows: the low sample less half the two high samples beside
        // it, rounded up, the first mirrored at the top.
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
        // Odd rows: twice the high sample and half the two even rows
        // around it, rounded down, the last mirrored at the bottom.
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

/// The rows of one half of a level: `low` and `high`, each `n` square,
/// into `n` rows of `2n`.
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
                // The last odd sample has one neighbour, taken whole.
                here
            };
            dst[2 * k + 1] = store((i32::from(h[k]) << 1) + next);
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
/// square) into `low + high` square in their place.
fn level_extrapolated(buffer: &mut [i16], scratch: &mut [i16], level: u32) {
    let (low, high) = extrapolated(level);
    let side = low + high;
    let (hl, rest) = buffer.split_at(high * low);
    let (lh, rest) = rest.split_at(low * high);
    let (hh, ll) = rest.split_at(high * high);
    // The low half's `low` rows, then the high half's `high` rows.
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

/// One line of the Reduce-Extrapolate inverse: `low` low and `high` high
/// coefficients into `low + high` samples. Every sum is kept in 16 bits and
/// every halving rounds toward zero, as the C that this follows has them.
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
        // One low coefficient more: the last even sample has a high
        // coefficient on one side alone.
        x0 = store(i32::from(l(high)) - i32::from(h0));
        put(at, x2);
        put(at + 1, store(half(x0, x2) + 2 * i32::from(h0)));
        put(at + 2, x0);
    } else {
        // Two more (33 and 31): the 32nd high coefficient is taken as 0,
        // and the 65th sample that would make is not written (MS-RDPEGFX
        // 3.3.8.2.2).
        x0 = store(i32::from(l(high)) - i32::from(h0) / 2);
        put(at, x2);
        put(at + 1, store(half(x0, x2) + 2 * i32::from(h0)));
        put(at + 2, x0);
        put(at + 3, store(half(x0, l(high + 1))));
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

    proptest! {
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
