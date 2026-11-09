//! Criterion benchmarks for the bitmap RLE decompressor (inventory.md section
//! 3, rank 9): a 64x64 16-bpp Interleaved RLE tile with a realistic order
//! mix, a literal-only tile, and a 64x64 planar 32-bpp tile. Reported per
//! tile in nanoseconds.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use remo_core::core::rle::decompress;

#[path = "../tests/core_codecs_support/rle_encode.rs"]
mod enc;
use enc::Order;

const TILE: usize = 64;

fn mixed_orders() -> Vec<Order> {
    let mut orders = Vec::new();
    let px = |s: u8| vec![s, s.wrapping_mul(3)];
    for row in 0..TILE as u8 {
        orders.push(Order::Copy(
            (0..8).map(|i| px(row.wrapping_add(i))).collect(),
        ));
        orders.push(Order::Fill(16));
        orders.push(Order::SetMix(px(row), 8));
        orders.push(Order::Fom((0..16).map(|i| i % 3 == 0).collect()));
        orders.push(Order::Colour(px(row ^ 0x55), 8));
        orders.push(Order::Bicolour(px(1), px(2), 4));
    }
    orders
}

fn rle_benches(c: &mut Criterion) {
    let mut group = c.benchmark_group("rle_decompress");
    group.throughput(Throughput::Elements(1));

    let mixed = enc::encode(&mixed_orders());
    group.bench_with_input(
        BenchmarkId::from_parameter("16bpp_64x64_mixed"),
        &mixed,
        |b, stream| b.iter(|| decompress(stream, TILE, TILE, 16)),
    );

    let pixels = enc::synthetic_pixels(TILE * TILE * 2, 9);
    let copy = enc::encode_copy_rows(&pixels, TILE, TILE, 2);
    group.bench_with_input(
        BenchmarkId::from_parameter("16bpp_64x64_copy"),
        &copy,
        |b, stream| b.iter(|| decompress(stream, TILE, TILE, 16)),
    );

    let bgra = enc::synthetic_pixels(TILE * TILE * 4, 5);
    let planar = enc::encode_planar(&bgra, TILE, TILE, true);
    group.bench_with_input(
        BenchmarkId::from_parameter("32bpp_64x64_planar"),
        &planar,
        |b, stream| b.iter(|| decompress(stream, TILE, TILE, 32)),
    );
    group.finish();
}

criterion_group!(benches, rle_benches);
criterion_main!(benches);
