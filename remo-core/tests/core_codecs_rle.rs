//! Characterization of `remo_core::core::rle::decompress` through the
//! public API: round trips against the test-side Interleaved RLE and planar
//! encoders, and fuzz-style inputs that must return without panicking.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_core::core::rle::decompress;

#[path = "core_codecs_support/rle_encode.rs"]
mod enc;
use enc::Order;

fn pixel(bpp: usize, seed: u8) -> Vec<u8> {
    (0..bpp)
        .map(|i| seed.wrapping_mul(31).wrapping_add(i as u8))
        .collect()
}

#[test]
fn copy_rows_round_trip_at_every_depth() {
    for (bpp, bytes) in [(8, 1), (15, 2), (16, 2), (24, 3)] {
        let (w, h) = (7usize, 5usize);
        let pixels = enc::synthetic_pixels(w * h * bytes, bpp as u64);
        let stream = enc::encode_copy_rows(&pixels, w, h, bytes);
        assert_eq!(decompress(&stream, w, h, bpp), pixels, "bpp {bpp}");
    }
}

#[test]
fn every_order_matches_the_model() {
    let bpp = 2;
    let orders = vec![
        Order::Copy(vec![
            pixel(bpp, 1),
            pixel(bpp, 2),
            pixel(bpp, 3),
            pixel(bpp, 4),
        ]),
        Order::Fill(3),
        Order::Mix(2),
        Order::SetMix(pixel(bpp, 9), 5),
        Order::Fom(vec![
            true, false, true, true, false, false, true, false, true,
        ]),
        Order::FomSet(pixel(bpp, 5), vec![false, true, true]),
        Order::Colour(pixel(bpp, 7), 6),
        Order::Bicolour(pixel(bpp, 10), pixel(bpp, 11), 3),
        Order::Special1,
        Order::Special2,
        Order::White,
        Order::Black,
        Order::Fill(40),
        Order::Copy(vec![pixel(bpp, 12)]),
        Order::Fill(300),
    ];
    let (w, h) = (9, 12);
    let expected = enc::model(&orders, w, h, bpp);
    assert_eq!(decompress(&enc::encode(&orders), w, h, 16), expected);
}

#[test]
fn unsupported_depth_returns_empty() {
    assert!(decompress(&[0x81, 0x00], 1, 1, 4).is_empty());
    assert!(decompress(&[0x81, 0x00], 1, 1, 12).is_empty());
    assert!(decompress(&[0x81, 0x00], 1, 1, 0).is_empty());
}

#[test]
fn zero_sized_tile_returns_empty() {
    assert!(decompress(&[0x81, 0x00], 0, 4, 8).is_empty());
    assert!(decompress(&[0x81, 0x00], 4, 0, 16).is_empty());
    assert!(decompress(&[0x10], 0, 0, 32).is_empty());
}

#[test]
fn oversized_scanline_tile_returns_empty() {
    // 32 MiB is the cap: one byte over it yields nothing.
    assert!(decompress(&[0x81, 0x00], 32 * 1024 * 1024 + 1, 1, 8).is_empty());
    assert_eq!(
        decompress(&[], 32 * 1024 * 1024, 1, 8).len(),
        32 * 1024 * 1024
    );
}

#[test]
fn rle_decompress_32bpp_rejects_huge_dimensions() {
    assert!(decompress(&[0x10], 65535, 65535, 32).is_empty());
}

#[test]
fn planar_round_trips_with_and_without_alpha() {
    let (w, h) = (6usize, 4usize);
    let mut bgra = enc::synthetic_pixels(w * h * 4, 42);
    let stream = enc::encode_planar(&bgra, w, h, false);
    assert_eq!(decompress(&stream, w, h, 32), bgra);

    let stream = enc::encode_planar(&bgra, w, h, true);
    for px in bgra.chunks_mut(4) {
        px[3] = 0xFF;
    }
    assert_eq!(decompress(&stream, w, h, 32), bgra);
}

/// The raw form of the planar stream (format header without RLE, MS-RDPEGDI
/// 2.2.2.5.1): alpha, red, green, blue planes, bottom row first, then a pad
/// byte.
fn raw_planar(bgra: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut stream = vec![0x00];
    for channel in [3, 2, 1, 0] {
        for row in (0..h).rev() {
            stream.extend((0..w).map(|x| bgra[(row * w + x) * 4 + channel]));
        }
    }
    stream.push(0x00);
    stream
}

/// This test pinned the defect CH-38 names (a raw-plane tile decoded as
/// zeros); it now asserts the raw planes are read.
#[test]
fn planar_without_rle_flag_reads_raw_planes() {
    let (w, h) = (6usize, 4usize);
    let bgra = enc::synthetic_pixels(w * h * 4, 42);
    assert_eq!(decompress(&raw_planar(&bgra, w, h), w, h, 32), bgra);
    let out = decompress(&[], 2, 2, 32);
    assert_eq!(out, vec![0u8; 16]);
}

proptest! {
    #[test]
    fn prop_raw_planar_round_trips(
        (w, h, bgra) in (1usize..9, 1usize..9)
            .prop_flat_map(|(w, h)| (Just(w), Just(h), proptest::collection::vec(any::<u8>(), w * h * 4)))
    ) {
        prop_assert_eq!(decompress(&raw_planar(&bgra, w, h), w, h, 32), bgra);
    }
}

fn bgra_image(w: usize, h: usize) -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(0u8..6, w * h * 4)
}

fn order_strategy(bpp: usize) -> impl Strategy<Value = Order> {
    let px = move || proptest::collection::vec(any::<u8>(), bpp);
    let count = || prop_oneof![1usize..32, 32usize..288, 288usize..600];
    let lite = || prop_oneof![1usize..16, 16usize..272, 272usize..400];
    let bits = || proptest::collection::vec(any::<bool>(), 1..300);
    prop_oneof![
        count().prop_map(Order::Fill),
        count().prop_map(Order::Mix),
        (px(), lite()).prop_map(|(m, n)| Order::SetMix(m, n)),
        bits().prop_map(Order::Fom),
        (px(), bits()).prop_map(|(m, b)| Order::FomSet(m, b)),
        (px(), count()).prop_map(|(c, n)| Order::Colour(c, n)),
        proptest::collection::vec(px(), 1..40).prop_map(Order::Copy),
        (px(), px(), lite()).prop_map(|(a, b, n)| Order::Bicolour(a, b, n)),
        Just(Order::Special1),
        Just(Order::Special2),
        Just(Order::White),
        Just(Order::Black),
    ]
}

fn orders_strategy(bpp: usize) -> impl Strategy<Value = Vec<Order>> {
    proptest::collection::vec(order_strategy(bpp), 0..24)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn prop_orders_match_the_model_8bpp(
        orders in orders_strategy(1), w in 1usize..24, h in 1usize..24,
    ) {
        let expected = enc::model(&orders, w, h, 1);
        prop_assert_eq!(decompress(&enc::encode(&orders), w, h, 8), expected);
    }

    #[test]
    fn prop_orders_match_the_model_16bpp(
        orders in orders_strategy(2), w in 1usize..24, h in 1usize..24,
    ) {
        let expected = enc::model(&orders, w, h, 2);
        prop_assert_eq!(decompress(&enc::encode(&orders), w, h, 16), expected);
    }

    #[test]
    fn prop_orders_match_the_model_24bpp(
        orders in orders_strategy(3), w in 1usize..24, h in 1usize..24,
    ) {
        let expected = enc::model(&orders, w, h, 3);
        prop_assert_eq!(decompress(&enc::encode(&orders), w, h, 24), expected);
    }

    #[test]
    fn prop_planar_round_trips(
        (w, h, bgra) in (1usize..12, 1usize..12).prop_flat_map(|(w, h)| (Just(w), Just(h), bgra_image(w, h))),
        no_alpha in any::<bool>(),
    ) {
        let stream = enc::encode_planar(&bgra, w, h, no_alpha);
        let mut expected = bgra;
        if no_alpha {
            for px in expected.chunks_mut(4) {
                px[3] = 0xFF;
            }
        }
        prop_assert_eq!(decompress(&stream, w, h, 32), expected);
    }

    #[test]
    fn prop_arbitrary_bytes_never_panic(
        bytes in proptest::collection::vec(any::<u8>(), 0..400),
        w in 0usize..40, h in 0usize..40,
        bpp in prop_oneof![Just(8usize), Just(15), Just(16), Just(24), Just(32), Just(1)],
    ) {
        let out = decompress(&bytes, w, h, bpp);
        let bytes_pp = match bpp { 8 => 1, 15 | 16 => 2, 24 => 3, 32 => 4, _ => 0 };
        prop_assert!(out.len() == w * h * bytes_pp || out.is_empty());
    }

    #[test]
    fn prop_truncated_stream_never_panics(
        orders in orders_strategy(2), w in 1usize..16, h in 1usize..16, cut in 0usize..2000,
    ) {
        let stream = enc::encode(&orders);
        let cut = cut.min(stream.len());
        prop_assert_eq!(decompress(&stream[..cut], w, h, 16).len(), w * h * 2);
    }

    #[test]
    fn prop_truncated_planar_never_panics(
        (w, h, bgra) in (1usize..10, 1usize..10).prop_flat_map(|(w, h)| (Just(w), Just(h), bgra_image(w, h))),
        cut in 0usize..500,
    ) {
        let stream = enc::encode_planar(&bgra, w, h, false);
        let cut = cut.min(stream.len());
        prop_assert_eq!(decompress(&stream[..cut], w, h, 32).len(), w * h * 4);
    }
}
