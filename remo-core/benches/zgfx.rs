//! Criterion benchmarks for the ZGFX decompressor (`docs/audit/inventory.md` section 3,
//! rank 2). No captured START_FRAME..END_FRAME payload lives in the tree, so
//! the inputs are built with the test-side encoder: an LZ77 stream over
//! synthetic data with the run/repeat structure of RDPGFX traffic, a
//! literal-only stream and an unencoded-block stream. Throughput is reported
//! in decompressed bytes per second.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use remo_core::protocol::zgfx::ZgfxContext;

#[path = "../tests/core_codecs_support/zgfx_encode.rs"]
mod enc;

fn zgfx_benches(c: &mut Criterion) {
    let mut group = c.benchmark_group("zgfx_decompress");
    // One segment decodes to at most 65 535 bytes (MS-RDPEGFX 3.1.9.1.2), so
    // the input fills a maximal single segment rather than exceeding it.
    let data = enc::synthetic_stream(65_535, 1);
    let inputs = [
        ("lz77_64k", enc::compress(&data)),
        ("literals_64k", enc::compress_short_literals(&data)),
        ("raw_blocks_64k", enc::compress_raw_blocks(&data)),
    ];
    for (name, payload) in &inputs {
        group.throughput(Throughput::Bytes(data.len() as u64));
        group.bench_with_input(BenchmarkId::from_parameter(name), payload, |b, payload| {
            let mut ctx = ZgfxContext::new();
            b.iter(|| ctx.decompress(payload));
        });
    }
    group.finish();

    c.bench_function("zgfx_context_new", |b| b.iter(ZgfxContext::new));
}

criterion_group!(benches, zgfx_benches);
criterion_main!(benches);
