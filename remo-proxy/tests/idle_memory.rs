//! How much memory an idle relayed session holds, and whether shrinking the
//! websocket write buffer after the policy frame reduces it (PERF-003's
//! `out_buffer` candidate, docs/audit/2026-10-30-full-review/). A finer instrument than the
//! session harness, whose run-to-run spread hides a per-session change: this
//! opens many sessions to the idle relay state and reads the process's
//! resident memory, Linux's `/proc/self/status` VmRSS.
//!
//! The clients run in this process too, so the absolute figure is both ends'
//! memory, an upper bound on the proxy's share. The honest number for the fix
//! is the *difference* between this run and a run with the buffer shrunk: the
//! client side is identical and cancels, so the change in bytes per session is
//! the proxy's alone.
//!
//! `#[ignore]`d: it is a measurement, not a pass/fail (VmRSS is page-granular
//! and allocator-dependent), and it holds hundreds of sockets. Run it by hand,
//! after `make serve` is free, with
//!   cargo test -p remo-proxy --test idle_memory -- --ignored --nocapture
//! It still compiles in the gate, so it cannot rot (D-16's spirit).
#![cfg(target_os = "linux")]

mod common;

use common::{
    connection_request, expect_binary, expect_policy_frame, loopback_policy,
    plain_connection_confirm, serve_limited, ws_target, Ws, PROTOCOL_SSL,
};
use futures_util::SinkExt;
use remo_proxy::{build_router, ConcurrencyLimit, OriginPolicy, SessionLimits};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

/// Resident set size in bytes, from `/proc/self/status`.
fn vmrss_bytes() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("proc status");
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kib: u64 = rest
                .split_whitespace()
                .next()
                .and_then(|n| n.parse().ok())
                .expect("VmRSS number");
            return kib * 1024;
        }
    }
    panic!("no VmRSS in /proc/self/status");
}

/// One session carried to the idle relay state, as the relay bench's setup
/// does: the browser's Connection Request (a TPKT, so RDP-shaped), the
/// target's Connection Confirm (its first byte 0x03), then the policy frame
/// and the relayed confirm. Both ends are returned so the caller holds them
/// open.
async fn open_idle(addr: std::net::SocketAddr, listener: &TcpListener) -> (Ws, TcpStream) {
    let target = listener.local_addr().unwrap();
    let mut ws = ws_target(addr, &target.to_string()).await;
    ws.send(Message::Binary(connection_request(PROTOCOL_SSL).into()))
        .await
        .unwrap();
    let (mut server, _) = listener.accept().await.unwrap();
    let mut cr = vec![0u8; connection_request(PROTOCOL_SSL).len()];
    server.read_exact(&mut cr).await.unwrap();
    server.write_all(&plain_connection_confirm()).await.unwrap();
    expect_policy_frame(&mut ws).await;
    expect_binary(&mut ws).await;
    (ws, server)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement that holds hundreds of sockets; run by hand with --ignored"]
async fn memory_per_idle_session() {
    const N: usize = 200;
    // The default caps are 64 sessions; hold more, and keep every session
    // alive through the measurement (a long idle timeout).
    let limits = SessionLimits {
        sessions: ConcurrencyLimit::new(N + 16),
        dials: ConcurrencyLimit::new(N + 16),
        frame_builds: ConcurrencyLimit::new(N + 16),
        idle_timeout: Duration::from_secs(3600),
        connect_timeout: Duration::from_secs(30),
        ..SessionLimits::default()
    };
    let app = build_router(None, loopback_policy(), OriginPolicy::default(), limits);
    // Raise the connection ceiling with the session one: `serve` defaults to 64
    // connections (DEFAULT_MAX_SESSIONS), and each held session keeps one for
    // its life, so the 65th `open_idle` would block the accept loop and hang
    // the next client's upgrade. That ceiling is separate from SessionLimits.
    let addr = serve_limited(app, ConcurrencyLimit::new(N + 16)).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

    // Settle, then the baseline.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let before = vmrss_bytes();

    let mut held: Vec<(Ws, TcpStream)> = Vec::with_capacity(N);
    for _ in 0..N {
        held.push(open_idle(addr, &listener).await);
    }
    // Let the relay's buffers settle before reading.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let after = vmrss_bytes();

    let per = (after.saturating_sub(before)) as f64 / N as f64;
    println!(
        "idle sessions: {N}; VmRSS {:.1} MiB -> {:.1} MiB; {:.1} KiB per session (both ends in this process)",
        before as f64 / (1024.0 * 1024.0),
        after as f64 / (1024.0 * 1024.0),
        per / 1024.0,
    );
    assert_eq!(held.len(), N);
}
