//! Criterion benchmarks for `annexb_to_avcc`, which every H.264 picture the
//! page decodes goes through on its way to the `VideoDecoder`.
//!
//! The shapes are a keyframe as grd sends one (a sequence parameter set, a
//! picture parameter set and one IDR slice, each behind a 4-byte start code),
//! a P frame (one slice), and the same keyframe with its slice behind a
//! 3-byte start code. The first two are rewritten in the frame's own buffer
//! and the third is rebuilt into a new one, and the bench checks that each
//! takes the path its name says before it measures. Slice data is
//! pseudo-random with emulation prevention applied (ITU-T H.264 7.4.1), as
//! entropy-coded data is, so the scan meets zero bytes as often as it would
//! in a real stream.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use criterion::{criterion_group, criterion_main, BatchSize, Criterion, Throughput};
use remo_wasm::avc::annexb_to_avcc;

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

/// One NAL unit behind `start_code`: its header, `len` bytes of slice data
/// and the stop bit.
fn nal(start_code: &[u8], header: u8, len: usize, seed: u64) -> Vec<u8> {
    let mut rbsp = vec![header];
    rbsp.extend(noise(len, seed));
    rbsp.push(0x80);
    let mut unit = start_code.to_vec();
    unit.extend(emulation_prevented(&rbsp));
    unit
}

const FOUR: &[u8] = &[0, 0, 0, 1];
const THREE: &[u8] = &[0, 0, 1];

fn keyframe(slice_start_code: &[u8]) -> Vec<u8> {
    let mut frame = nal(FOUR, 0x67, 16, 1);
    frame.extend(nal(FOUR, 0x68, 4, 2));
    frame.extend(nal(slice_start_code, 0x65, 256 * 1024, 3));
    frame
}

fn bench_annexb_to_avcc(c: &mut Criterion) {
    let mut group = c.benchmark_group("annexb_to_avcc");
    for (name, frame, in_place) in [
        ("keyframe_256k", keyframe(FOUR), true),
        ("p_frame_32k", nal(FOUR, 0x41, 32 * 1024, 4), true),
        ("keyframe_256k_three_byte_slice", keyframe(THREE), false),
    ] {
        let arrived = frame.clone();
        let at = arrived.as_ptr();
        let avcc = annexb_to_avcc(arrived);
        assert_eq!(std::ptr::eq(avcc.as_ptr(), at), in_place, "{name}");
        group.throughput(Throughput::Bytes(frame.len() as u64));
        group.bench_function(name, |b| {
            b.iter_batched(|| frame.clone(), annexb_to_avcc, BatchSize::LargeInput)
        });
    }
    group.finish();
}

criterion_group!(benches, bench_annexb_to_avcc);
criterion_main!(benches);
