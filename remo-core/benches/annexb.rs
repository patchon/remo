//! Criterion benchmarks for the Annex B scan core runs on every H.264 access
//! unit it hands a frontend: `H264NalEvent::new` reads `is_key` from the
//! bytes the way the RDPGFX handler does, which on the browser's path is
//! every picture the page decodes.
//!
//! The two shapes are a keyframe as grd sends one (a sequence parameter set,
//! a picture parameter set and one IDR slice, each behind a 4-byte start
//! code) and a P frame (one slice). Slice data is pseudo-random with
//! emulation prevention applied (ITU-T H.264 7.4.1), as entropy-coded data
//! is, so the scan meets zero bytes as often as it would in a real stream. A
//! P frame has no IDR slice, so it is scanned to its end; that is the shape
//! nearly every frame of a session has.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use criterion::{criterion_group, criterion_main, BatchSize, Criterion, Throughput};
use remo_core::H264NalEvent;

/// Pseudo-random bytes (xorshift64), the same on every run.
fn noise(len: usize, mut state: u64) -> Vec<u8> {
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

/// `rbsp` with an emulation prevention byte after every two zeros that a
/// byte of 3 or less follows (ITU-T H.264 7.4.1).
fn emulation_prevented(rbsp: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rbsp.len() + rbsp.len() / 64);
    let mut zeros = 0;
    for &byte in rbsp {
        if zeros >= 2 && byte <= 3 {
            out.push(3);
            zeros = 0;
        }
        out.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    out
}

/// One NAL unit behind a 4-byte start code: its header, `len` bytes of
/// slice data and the stop bit.
fn nal(header: u8, len: usize, seed: u64) -> Vec<u8> {
    let mut rbsp = vec![header];
    rbsp.extend(noise(len, seed));
    rbsp.push(0x80);
    let mut unit = vec![0, 0, 0, 1];
    unit.extend(emulation_prevented(&rbsp));
    unit
}

fn bench_h264_event_scan(c: &mut Criterion) {
    let mut keyframe = nal(0x67, 16, 1);
    keyframe.extend(nal(0x68, 4, 2));
    keyframe.extend(nal(0x65, 256 * 1024, 3));
    let p_frame = nal(0x41, 32 * 1024, 4);

    let mut group = c.benchmark_group("h264_event_scan");
    for (name, frame, is_key) in [
        ("keyframe_256k", keyframe, true),
        ("p_frame_32k", p_frame, false),
    ] {
        assert_eq!(H264NalEvent::new(frame.clone()).is_key, is_key, "{name}");
        group.throughput(Throughput::Bytes(frame.len() as u64));
        group.bench_function(name, |b| {
            b.iter_batched(|| frame.clone(), H264NalEvent::new, BatchSize::LargeInput)
        });
    }
    group.finish();
}

criterion_group!(benches, bench_h264_event_scan);
criterion_main!(benches);
