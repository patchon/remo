//! Criterion benchmarks for `Bitmap::to_rgba` (inventory.md section 3, rank 8):
//! the conversion every bitmap update on the browser's non-AVC path goes
//! through before the page can hand it to `putImageData`. It used to be a
//! per-pixel JavaScript loop on the main thread (WASM-04); it is Rust now, so
//! this is where that cost went.
//!
//! The inputs are the shapes the wire has, not the ones that divide evenly:
//!
//! * 1280x800, the page's own default size, is what the first full repaint
//!   after activation and a whole-desktop refresh arrive as.
//! * All three depths a server may negotiate get a row, because they are three
//!   different loops: 32-bpp copies three of four bytes, 24-bpp reads a 3-byte
//!   source stride that never lines up with the 4-byte destination, and 16-bpp
//!   is the only one that does arithmetic per pixel (RGB565 widening).
//! * 64x32 is the tile band a 64-aligned server sends for the bottom row of an
//!   800-high screen, 800 being 12.5 tiles and not 13. Small updates are the
//!   common case during typing, and at that size the `vec![0u8; n]` is a
//!   larger share of the call than the loop is.
//! * The truncated row is a rect whose data stops three bytes short of its
//!   last pixel. The length is the server's word, so this path runs on real
//!   input; it measures the early stop rather than throughput, and it is here
//!   so that a change buying speed by dropping the length check shows up as
//!   this row moving with the full ones.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use remo_core::bitmap::Bitmap;
use std::hint::black_box;

/// The browser page's default canvas, and so the size of a full repaint.
const W: i32 = 1280;
const H: i32 = 800;

/// A 64-wide tile band: 800 rows is 12 whole tiles and a 32-row remainder.
const TILE_W: i32 = 64;
const TILE_H: i32 = 32;

/// Pixels that are neither constant nor a pattern the optimiser can fold
/// away, from a multiplicative generator rather than from a file.
fn pixels(len: usize, seed: u32) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) as u8
        })
        .collect()
}

fn bitmap(bits_per_pixel: i32, width: i32, height: i32, data: Vec<u8>) -> Bitmap {
    Bitmap {
        dest_left: 0,
        dest_top: 0,
        dest_right: width,
        dest_bottom: height,
        width,
        height,
        bits_per_pixel,
        data,
    }
}

/// A full rect at `bits_per_pixel`, carrying exactly the bytes its size implies.
fn full(bits_per_pixel: i32, width: i32, height: i32, seed: u32) -> Bitmap {
    let bytes = (width as usize) * (height as usize) * (bits_per_pixel as usize / 8);
    bitmap(bits_per_pixel, width, height, pixels(bytes, seed))
}

fn bitmap_benches(c: &mut Criterion) {
    let mut group = c.benchmark_group("bitmap_to_rgba");

    // Throughput is the RGBA the caller gets back, which is the same count for
    // all three depths, so the rows are comparable to each other in MB/s.
    let out_bytes = |w: i32, h: i32| Throughput::Bytes((w as u64) * (h as u64) * 4);

    for bpp in [32, 24, 16] {
        let bmp = full(bpp, W, H, 0x9E37_79B9 ^ bpp as u32);
        group.throughput(out_bytes(W, H));
        group.bench_with_input(
            BenchmarkId::from_parameter(format!("{bpp}bpp_{W}x{H}")),
            &bmp,
            |b, bmp| b.iter(|| black_box(black_box(bmp).to_rgba())),
        );
    }

    let tile = full(32, TILE_W, TILE_H, 0x5BF0_3635);
    group.throughput(out_bytes(TILE_W, TILE_H));
    group.bench_with_input(
        BenchmarkId::from_parameter(format!("32bpp_{TILE_W}x{TILE_H}_tile")),
        &tile,
        |b, bmp| b.iter(|| black_box(black_box(bmp).to_rgba())),
    );

    // Three bytes short of the last pixel: the rect converts to nothing,
    // since nothing is allocated past what the data fills (BR-1).
    let mut short = full(32, W, H, 0x2545_F491);
    short.data.truncate(short.data.len() - 3);
    group.throughput(out_bytes(W, H));
    group.bench_with_input(
        BenchmarkId::from_parameter(format!("32bpp_{W}x{H}_truncated")),
        &short,
        |b, bmp| b.iter(|| black_box(black_box(bmp).to_rgba())),
    );

    group.finish();
}

criterion_group!(benches, bitmap_benches);
criterion_main!(benches);
