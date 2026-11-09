//! Criterion benchmarks for the slow-path receive chain: `Tpkt::recv` on the
//! largest TPKT frame (65,535 bytes), which is what a full-screen bitmap
//! update arrives as, and `McsClient::recv_data` through X.224 and TPKT on
//! the shape the display stream actually has: a static channel's chunks of
//! CHANNEL_CHUNK_LENGTH (MS-RDPBCGR 3.1.5.2.1, 1,600 bytes of user data),
//! which is how RDPGFX reaches a client that sent no VCChunkSize. The
//! transport below serves the bytes from memory, so only the readers are
//! measured; these are the baselines a performance commit compares against.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use async_trait::async_trait;
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use remo_core::error::RdpError;
use remo_core::protocol::t125::mcs::McsClient;
use remo_core::protocol::tpkt::Tpkt;
use remo_core::protocol::x224::X224;
use remo_core::protocol::Transport;
use remo_core::testing::mcs_indication;
use std::future::Future;
use std::task::{Context, Poll, Waker};

/// The largest frame a 16-bit TPKT length can carry.
const FRAME_LEN: usize = 0xFFFF;

/// Replays one frame forever; `recv_exact` copies from it at `offset` so the
/// per-call cost is a memcpy, the same as a socket read that already has the
/// bytes buffered.
struct Replay {
    frame: Vec<u8>,
    offset: usize,
}

#[async_trait(?Send)]
impl Transport for Replay {
    async fn send(&mut self, _data: &[u8]) -> Result<(), RdpError> {
        Ok(())
    }

    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            let take = (n - out.len()).min(self.frame.len() - self.offset);
            out.extend_from_slice(&self.frame[self.offset..self.offset + take]);
            self.offset = (self.offset + take) % self.frame.len();
        }
        Ok(out)
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        Ok(Vec::new())
    }
}

fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("Replay never pends"),
    }
}

fn frame_64k() -> Vec<u8> {
    let mut frame = vec![0x03, 0x00, 0xFF, 0xFF];
    frame.extend((0..FRAME_LEN - 4).map(|i| i as u8));
    frame
}

fn bench_tpkt_recv_64k_pdu(c: &mut Criterion) {
    let mut group = c.benchmark_group("tpkt");
    group.throughput(Throughput::Bytes(FRAME_LEN as u64));
    group.bench_function("recv_64k_pdu", |b| {
        let mut tpkt = Tpkt::new(Replay {
            frame: frame_64k(),
            offset: 0,
        });
        b.iter(|| {
            let (is_fastpath, payload) = block_on(tpkt.recv()).expect("replayed frame parses");
            assert!(!is_fastpath);
            assert_eq!(payload.len(), FRAME_LEN - 4);
        });
    });
    group.finish();
}

/// One static channel chunk's user data (CHANNEL_CHUNK_LENGTH).
const CHUNK_LEN: usize = 1600;
/// A 64 KiB picture's worth of chunks: what one `READ_CHUNK` of the relay
/// can carry at most.
const CHUNKS: usize = 41;

/// `CHUNKS` Send Data Indications on one channel, TPKT framed, end to end.
fn chunk_stream() -> Vec<u8> {
    let payload: Vec<u8> = (0..CHUNK_LEN).map(|i| i as u8).collect();
    mcs_indication(1003, &payload).repeat(CHUNKS)
}

fn bench_recv_data_chunks(c: &mut Criterion) {
    let stream = chunk_stream();
    let mut group = c.benchmark_group("tpkt");
    group.throughput(Throughput::Bytes(stream.len() as u64));
    group.bench_function("recv_data_41_chunks_of_1600", |b| {
        let mut mcs = McsClient::new(X224::new(Tpkt::new(Replay {
            frame: stream.clone(),
            offset: 0,
        })));
        b.iter(|| {
            for _ in 0..CHUNKS {
                let (channel, payload) =
                    block_on(mcs.recv_data()).expect("a replayed indication parses");
                assert_eq!(channel, 1003);
                assert_eq!(payload.len(), CHUNK_LEN);
            }
        });
    });
    group.finish();
}

criterion_group!(benches, bench_tpkt_recv_64k_pdu, bench_recv_data_chunks);
criterion_main!(benches);
