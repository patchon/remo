//! The policy frame's build is held to `--idle-timeout` like every step from
//! the dial on (CLAUDE.md, Proxy deployment model; the BT-P4 follow-up of
//! `docs/audit/2026-10-10-browser-tls.md`).
//!
//! With the default policy each session's build reads the system root bundle
//! on tokio's blocking pool, and a `SSL_CERT_FILE` that never answers, a FIFO
//! nobody writes or a hung network mount, held the build there for ever, and
//! with it the session's slot, its connection slot and its target socket.
//! This test makes that file a FIFO, which is the failure itself rather than
//! a stand-in for it, so it is a binary of its own: the process's
//! environment is every test's in a binary.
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
use remo_proxy::{
    build_router_with_server_tls, ConcurrencyLimit, OriginPolicy, ServerTls, SessionLimits,
};
use std::time::Duration;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::Message;

/// The next message on `ws`, which must be the relay's close with `code`
/// and `reason`, waited for in real time.
async fn expect_close(ws: &mut Ws, code: CloseCode, reason: &str) {
    match within_real(REAL_PATIENCE, next_message(ws)).await {
        Ok(Some(Ok(Message::Close(Some(frame))))) => {
            assert_eq!(frame.code, code);
            assert_eq!(frame.reason, reason);
        }
        other => panic!("expected the relay's close, got {other:?}"),
    }
}

#[tokio::test]
async fn a_frame_build_that_never_returns_is_given_up_at_the_idle_timeout() {
    // Long, because the deadline is armed on the clock before it is paused,
    // and real time spent before the pause comes off the half way the test
    // waits: the clock moves past the pause only by hand, so a minute costs
    // nothing and leaves the half way well clear of a slow machine.
    const IDLE: Duration = Duration::from_secs(60);
    captured_log::watch_this_thread();

    // The system bundle is a FIFO. Opening it to read waits for a writer,
    // and the writer here opens it only once the build has, and then holds
    // it open without writing, so the build's read waits on: a build that
    // never returns until the test lets it.
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("roots.pem");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success(), "mkfifo failed");
    std::env::set_var("SSL_CERT_FILE", &fifo);
    std::env::remove_var("SSL_CERT_DIR");
    let (opened, on_open) = tokio::sync::oneshot::channel::<()>();
    let (release, on_release) = std::sync::mpsc::channel::<()>();
    let writer = std::thread::spawn({
        let fifo = fifo.clone();
        move || {
            let held = std::fs::OpenOptions::new().write(true).open(&fifo).unwrap();
            let _ = opened.send(());
            let _ = on_release.recv();
            drop(held);
        }
    });

    let sessions = ConcurrencyLimit::new(1);
    let builds = ConcurrencyLimit::new(1);
    let addr = serve(build_router_with_server_tls(
        None,
        loopback_policy(),
        OriginPolicy::default(),
        SessionLimits {
            idle_timeout: IDLE,
            sessions: sessions.clone(),
            frame_builds: builds.clone(),
            ..Default::default()
        },
        ServerTls::default(),
    ))
    .await;
    let (target, listener) = target_listener().await;
    let mut ws = ws_target(addr, &target.to_string()).await;
    let (mut srv, _) = listener.accept().await.unwrap();
    within_real(REAL_PATIENCE, on_open)
        .await
        .expect("the build never opened the system bundle")
        .unwrap();
    // The step that says where the relay connected went out before the
    // build began, and crosses loopback, so it is read before the clock is
    // paused (MAC-06).
    assert_eq!(connected_to(&expect_step(&mut ws).await), target);

    // The build is under way, and its deadline armed: the task that spawned
    // it armed it in the same poll, and the writer's open, which said so,
    // could only complete once the build's open had. Nothing crosses
    // loopback from here until the deadline's effect (MAC-06). The clock is
    // moved by hand, since tokio does not let a paused clock advance by
    // itself while a blocking task runs (`BlockingSchedule`), and the build
    // under test is one that never returns. For the same reason the
    // deadline is bounded by the two advances, not by the clock's reading
    // afterwards (`PausedClock::assert_within` would read exactly IDLE plus
    // the grain whatever the proxy did): the check half way bounds it from
    // below, and the session's end after the second from above. The end is
    // the target let go of, which comes first (BT-P1), before the close the
    // browser has to answer.
    tokio::time::pause();
    tokio::time::advance(IDLE / 2).await;
    assert_eq!(
        sessions.available(),
        0,
        "the session ended half way to its build's deadline"
    );
    tokio::time::advance(IDLE / 2 + TIMER_GRAIN).await;
    within_real(REAL_PATIENCE, wait_for_end(&mut srv))
        .await
        .expect("the session waited on its frame's build past --idle-timeout");
    expect_close(&mut ws, CloseCode::Error, "policy cannot be sent").await;
    // The browser answers the close, as a browser's network stack does at
    // once, and the session lets its socket go and ends (R4-01): the paused
    // clock cannot run out the wait for an answer while the build blocks.
    let answered = within_real(REAL_PATIENCE, drain_to_end(&mut ws))
        .await
        .expect("the relay never let the answered socket go");
    assert_eq!(answered, None, "clean close after the close");
    let ended = within_real(REAL_PATIENCE, sessions.acquire())
        .await
        .expect("the session never ended once its close was answered");
    drop(ended);

    // The build given up is still on its thread, and keeps its slot until
    // that thread returns, as an abandoned dial does (PRX-08): a session that
    // asks meanwhile is refused at once rather than parking another thread
    // of the pool. The clock cannot move by itself while the build runs, so
    // this refusal is no deadline's, and the loopback steps below are safe
    // under the paused clock for that reason alone: no deadline can come
    // due with their bytes (MAC-06).
    let mut again = ws_target(addr, &target.to_string()).await;
    let _srv = within_real(REAL_PATIENCE, listener.accept())
        .await
        .expect("the second session never dialed")
        .unwrap();
    assert_eq!(connected_to(&expect_step(&mut again).await), target);
    expect_close(&mut again, CloseCode::Error, "policy cannot be sent").await;

    let lines = captured_log::lines_of_this_thread();
    let target_tag = format!(" -> {:?}]", target.to_string());
    for why in [
        "policy frame not built within 60s",
        "policy frame not built: all 1 frame builds are in use",
    ] {
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("ERROR ") && l.contains(&target_tag) && l.contains(why)),
            "no error line saying {why:?} in {lines:#?}"
        );
    }

    // Let the build return; its slot comes back with its thread.
    release.send(()).unwrap();
    writer.join().unwrap();
    let slot = within_real(REAL_PATIENCE, builds.acquire())
        .await
        .expect("the build's slot never came back");
    assert!(slot.is_some());
}
