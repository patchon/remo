//! Loopback throughput for the relay (PRX-PERF; `docs/audit/inventory.md`
//! section 3, rank 10).
//!
//! The display stream is nearly all of a session's bytes and all of it goes
//! through the server -> browser arm of `relay`, so that arm is what this
//! benchmark measures. Each iteration runs a real session: the router serves
//! on an ephemeral loopback port, a websocket client stands in for the
//! browser and a `TcpListener` for the RDP server. Only the streaming phase
//! is timed; the upgrade, the policy frame and the X.224 exchange are setup.
//!
//! The TLS arms that stood beside this one (`server_to_browser_tls`,
//! `tls_stack_rustls`) measured the server-side TLS the relay used to finish
//! itself, and went with it: the browser does the server's TLS now and the
//! relay carries its records as it carries any byte
//! (`docs/design/2026-10-09-browser-tls.md`), so the plain session is the
//! session.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

// The tests' own session plumbing (serve, the websocket client, the X.224
// fixtures), one copy rather than the bench's own (PX-30, inventory
// 2026-10-17).
#[path = "../tests/common/mod.rs"]
mod common;

use common::{
    connection_request, expect_binary, expect_policy_frame, loopback_policy,
    plain_connection_confirm, serve, ws_target, Ws, PROTOCOL_SSL,
};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use futures_util::SinkExt;
use remo_proxy::{build_router, OriginPolicy, SessionLimits};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio_tungstenite::tungstenite::Message;

/// Bytes streamed per iteration. Large enough that the handshake's cost
/// disappears against it, small enough that a sample of twenty runs in
/// seconds.
const STREAM: u64 = 32 << 20;

/// What the server leg writes per `write_all`: a TLS record's most
/// plaintext, 16 KiB, about what one record puts on the stream. The relay
/// reads the stream and not records, so a read takes whatever has arrived,
/// up to `READ_CHUNK`, across record boundaries; this is the size the
/// server hands the stream, not the size of each read.
const WRITE: usize = 16 * 1024;

/// One thread for the relay, the target and the browser stand-in together.
/// The binary runs multi-threaded, but with the whole session inside one
/// benchmark process the multi-threaded scheduler adds more variance
/// between runs than the work being measured: on one thread the number is
/// the CPU cost of moving the stream, which is what the copy shows up in.
fn runtime() -> Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// Read binary frames until `STREAM` bytes have arrived and return how long
/// that took, counted from `started`. The websocket client is the browser's
/// side of the arm under test, so its cost is inside the number on purpose:
/// the frames the relay chooses to send are part of what is measured.
async fn drain(ws: &mut Ws, started: Instant) -> Duration {
    let mut received = 0u64;
    while received < STREAM {
        received += expect_binary(ws).await.len() as u64;
    }
    started.elapsed()
}

/// Write `STREAM` bytes in `WRITE`-sized chunks, as the RDP server sends a
/// display stream.
async fn stream_out<W: AsyncWrite + Unpin>(server: &mut W) {
    let chunk = vec![0x5au8; WRITE];
    let mut sent = 0u64;
    while sent < STREAM {
        server.write_all(&chunk).await.unwrap();
        sent += chunk.len() as u64;
    }
    server.flush().await.unwrap();
}

/// One session, timed over the stream only. The X.224 exchange is kept as
/// setup so the stream follows a login's first bytes as it does live, and
/// the connected step and the policy frame, the relay's first messages, are
/// read off before the clock starts.
async fn plain_session() -> Duration {
    let addr = serve(build_router(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = listener.local_addr().unwrap();
    let mut ws = ws_target(addr, &target.to_string()).await;
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();

    let (mut server, _) = listener.accept().await.unwrap();
    let mut cr = vec![0u8; connection_request(PROTOCOL_SSL).len()];
    server.read_exact(&mut cr).await.unwrap();
    server.write_all(&plain_connection_confirm()).await.unwrap();
    expect_policy_frame(&mut ws).await; // the connected step and the policy frame
    expect_binary(&mut ws).await; // the Connection Confirm

    let started = Instant::now();
    let writer = tokio::spawn(async move {
        stream_out(&mut server).await;
        server
    });
    let elapsed = drain(&mut ws, started).await;
    drop(writer.await.unwrap());
    elapsed
}

fn relay_benches(c: &mut Criterion) {
    let rt = runtime();
    let mut group = c.benchmark_group("relay");
    group.throughput(Throughput::Bytes(STREAM));
    group.sample_size(20);
    group.bench_function("server_to_browser_plain", |b| {
        b.iter_custom(|iters| {
            rt.block_on(async move {
                let mut total = Duration::ZERO;
                for _ in 0..iters {
                    total += plain_session().await;
                }
                total
            })
        });
    });
    group.finish();
}

criterion_group!(benches, relay_benches);
criterion_main!(benches);
