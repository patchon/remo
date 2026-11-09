//! Criterion benchmarks for NTLM session security (MS-NLMP 3.4.4).
//!
//! `ntlm_gss_seal_1kib` times one GSS_WrapEx of a 1 KiB message: RC4 over
//! the message, HMAC-MD5 over seq || message, RC4 over the 8-byte checksum.
//! It is the before/after number for the RA-02 RC4 swap.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use remo_core::protocol::nla::ntlm::NtlmSecurity;
use std::hint::black_box;

fn ntlm_benches(c: &mut Criterion) {
    let message = vec![0x5Au8; 1024];
    let mut group = c.benchmark_group("ntlm");
    group.throughput(Throughput::Bytes(message.len() as u64));
    group.bench_function("ntlm_gss_seal_1kib", |b| {
        // one context per iteration batch so the RC4 state and seq_num
        // advance the way they do on a real session
        let mut security = NtlmSecurity::new(&[0x55u8; 16]);
        b.iter(|| black_box(security.gss_encrypt(black_box(&message))));
    });
    group.finish();
}

criterion_group!(benches, ntlm_benches);
criterion_main!(benches);
