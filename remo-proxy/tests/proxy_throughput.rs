//! A display stream's worth of bytes through a real session (PRX-PERF).
//!
//! `benches/relay.rs` says how fast the server -> browser arm is; this says
//! what it must still be true of at that size. The arm hands each read
//! straight to the websocket as one frame, so the things a rewrite of it can
//! break are what a stream of many megabytes shows: a byte in the wrong
//! order, a read that is sent twice or not at all, or a frame longer than
//! the read chunk. Small transfers pass either way, which is why this one is
//! measured in MiB.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

use common::*;
use remo_proxy::READ_CHUNK;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

/// How much the target streams. Large enough that every read is a full
/// chunk and the copy this finding is about would be paid thousands of
/// times, small enough to run in a few seconds in a debug build.
const STREAM: usize = 16 << 20;

/// What the target writes per `write_all`: one TLS record's worth, the size
/// a read sees on a real session.
const WRITE: usize = 16 * 1024;

/// A transfer this long has stopped, not slowed down: the debug build moves
/// this stream in a few seconds and the release build in tens of
/// milliseconds, so the bound is only here to fail a hang as a failure
/// rather than as a test that never ends.
const PATIENCE: Duration = Duration::from_secs(120);

/// Byte `i` of the stream. A counter modulo a prime, so that a chunk
/// delivered out of order, twice or not at all cannot line up with what is
/// expected at that offset. It starts at 3, a TPKT's version (RFC 1006
/// section 6), since the relay passes on nothing from a target whose first
/// byte is not that.
fn stream_byte(i: usize) -> u8 {
    ((i + 3) % 251) as u8
}

#[tokio::test]
async fn a_display_stream_arrives_whole_and_in_order() {
    let addr = serve(loopback_router()).await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    // The policy frame comes before the stream and can be longer than a
    // read chunk (the host's roots are about 60 KB), so it is read off
    // before the loop that holds every frame to `READ_CHUNK`.
    expect_policy_frame(&mut ws).await;

    let writer = tokio::spawn(async move {
        let mut sent = 0;
        while sent < STREAM {
            let end = (sent + WRITE).min(STREAM);
            let chunk: Vec<u8> = (sent..end).map(stream_byte).collect();
            srv.write_all(&chunk).await.unwrap();
            sent = end;
        }
        srv
    });

    let started = Instant::now();
    let mut received = 0usize;
    let mut frames = 0u64;
    while received < STREAM {
        let frame = tokio::time::timeout(PATIENCE, expect_binary(&mut ws))
            .await
            .unwrap_or_else(|_| panic!("the stream stalled after {received} of {STREAM} bytes"));
        assert!(!frame.is_empty(), "an empty frame ends the session");
        assert!(
            frame.len() <= READ_CHUNK,
            "frame of {} bytes is longer than one read chunk",
            frame.len()
        );
        for (offset, byte) in frame.iter().enumerate() {
            let at = received + offset;
            assert_eq!(
                *byte,
                stream_byte(at),
                "byte {at} of the stream arrived wrong"
            );
        }
        received += frame.len();
        frames += 1;
    }
    let elapsed = started.elapsed();
    drop(writer.await.unwrap());

    assert_eq!(received, STREAM);
    // Not an assertion, a number: the benchmark measures the release build,
    // and this line is what a developer running the test sees about the
    // build in front of them.
    eprintln!(
        "relayed {} MiB in {} frames, {:.0} ms, {:.0} MiB/s",
        STREAM >> 20,
        frames,
        elapsed.as_secs_f64() * 1000.0,
        (STREAM as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64()
    );
}
