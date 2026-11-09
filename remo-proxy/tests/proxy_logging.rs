//! The binary's log, as an operator gets it, holds no form of what the relay
//! carries, whatever `RUST_LOG` asks for (PRX-TRACE-1,
//! `docs/audit/2026-09-29-proxy-trace-logs-payloads.md`).
//!
//! `clipboard_log` in `src/tests.rs` holds the relay to that with a capture
//! the test installs itself. This file runs `target/debug/remo-proxy`, so
//! what it checks is the logger `main` installs: one session through it
//! carries a marker inside the cliprdr frame a copy makes, both ways, and the
//! child's stderr is searched for the marker in every form a log line could
//! print it in, which are the forms `clipboard_log` searches for, from the
//! same `tests/clipboard_marker`. tungstenite, the websocket library under axum, prints every
//! frame at `trace`, and a longer `RUST_LOG` directive for it beats any
//! shorter one the binary could add, so only a cap in front of the logger
//! keeps its frames out.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod clipboard_marker;
mod common;

use clipboard_marker::{carry_both_ways, every_form, MARKER};
use common::binary::*;
use common::*;
use std::time::Duration;

/// The binary on a loopback port the kernel picks, allowed to dial the
/// loopback, under `rust_log` and with no `RUST_LOG_STYLE` of the test's.
fn spawn_logging(rust_log: &str) -> Proxy {
    spawn_with_env(
        &["--listen", LOOPBACK_ANY_PORT, "--allow-cidr", "127.0.0.0/8"],
        &[("RUST_LOG", Some(rust_log)), ("RUST_LOG_STYLE", None)],
    )
}

/// What one session through the binary under `rust_log` left in its log,
/// and the frames that went up and down.
struct Run {
    log: String,
    up: Vec<u8>,
    down: Vec<u8>,
}

/// Connect through the binary, carry `MARKER` to the server and back, end
/// the session from the browser, and take the child's log.
async fn session_under(rust_log: &str) -> Run {
    let mut proxy = spawn_logging(rust_log);
    let addr = proxy.wait_until_listening().await;
    let (target, listener) = target_listener().await;
    let session = async {
        let mut ws = ws_target(addr, &target.to_string()).await;
        let (mut server, _) = listener.accept().await.unwrap();
        // The policy frame is sent before the relay starts and is not in its
        // counters, so the close line counts the two marker frames alone.
        expect_policy_frame(&mut ws).await;

        let (up, down) = carry_both_ways(&mut ws, &mut server, MARKER).await;
        // The relay lets go of the server's socket before it gives the
        // browser its close (BT-P1), and writes its close line after that,
        // so the log is complete once the line is in it.
        while !proxy.log().contains("session closed: ") {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        (up, down)
    };
    let (up, down) = tokio::time::timeout(BINARY_PATIENCE, session)
        .await
        .unwrap_or_else(|_| panic!("the session never ended:\n{}", proxy.log()));
    Run {
        log: proxy.kill_and_take_log(),
        up,
        down,
    }
}

/// The `<LEVEL> <target>` of every line that starts a record
/// (`<rfc3339 ms UTC> <LEVEL> <target>: <message>`); a record's message can
/// run over several lines, and tungstenite's frames do.
fn record_heads(log: &str) -> Vec<(&str, &str)> {
    log.lines()
        .filter_map(|line| {
            let (ts, rest) = line.split_once(' ')?;
            if ts.len() != 24 || !ts.ends_with('Z') {
                return None;
            }
            let (level, rest) = rest.split_at_checked(5)?;
            let (target, _) = rest.strip_prefix(' ')?.split_once(": ")?;
            Some((level.trim_end(), target))
        })
        .collect()
}

fn is_ours(target: &str) -> bool {
    target.starts_with("remo_")
}

/// What must not be in the log: every form of the marker, and a `trace`
/// record from any crate but ours, which is how a frame from the browser
/// shows. That one is printed with its mask on, which no form of the marker
/// matches, and the mask protects nothing in a log that also prints the
/// frame's first bytes (the audit).
///
/// `live` are the proxy's own records the run's filter lets through, as
/// `(level, target)`: the search for a library's `trace` goes through
/// `record_heads`, and finding them there first is what says it parsed the
/// lines it searches, since a parser that took none would find no library's
/// either.
fn assert_nothing_leaked(log: &str, live: &[(&str, &str)]) {
    let forms: Vec<String> = every_form(MARKER)
        .into_iter()
        .filter(|form| log.contains(form.as_str()))
        .collect();
    assert!(
        forms.is_empty(),
        "the log holds the marker as {forms:#?}:\n{log}"
    );
    let heads = record_heads(log);
    for head in live {
        assert!(
            heads.contains(head),
            "no {head:?} among the records parsed from:\n{log}"
        );
    }
    let library_trace: Vec<&str> = heads
        .into_iter()
        .filter(|(level, target)| *level == "TRACE" && !is_ours(target))
        .map(|(_, target)| target)
        .collect();
    assert!(
        library_trace.is_empty(),
        "trace records from libraries reached the log: {library_trace:?}"
    );
}

/// The relay's close line, which names both frames' sizes: at `info`, so it
/// shows under either filter, and it says the log searched is the session's.
fn assert_close_line(run: &Run) {
    let closed = run
        .log
        .lines()
        .find(|l| l.contains(" INFO  remo_proxy: session closed: "))
        .unwrap_or_else(|| panic!("no close line in:\n{}", run.log));
    assert!(
        closed.contains(&format!(
            "browser -> server 1 frames / {} bytes",
            run.up.len()
        )) && closed.contains(&format!(
            "server -> browser 1 frames / {} bytes",
            run.down.len()
        )),
        "the close line does not count the session's frames: {closed}"
    );
}

#[tokio::test]
async fn rust_log_trace_puts_no_form_of_the_marker_in_the_log() {
    let run = session_under("trace").await;
    // Live first: the relay's own trace line for the browser's frame and its
    // close line, so a search that finds nothing has searched the session.
    let frame_line = format!("] browser -> server {} bytes", run.up.len());
    assert!(
        run.log
            .lines()
            .any(|l| l.contains(" TRACE remo_proxy: [") && l.ends_with(&frame_line)),
        "the relay's trace line for the browser's frame is not in:\n{}",
        run.log
    );
    assert_close_line(&run);
    assert_nothing_leaked(&run.log, &[("INFO", "remo_proxy"), ("TRACE", "remo_proxy")]);
}

#[tokio::test]
async fn a_longer_directive_for_the_library_gets_nothing_past_the_cap() {
    // `env_filter` takes the longest directive that matches a target, so
    // this one beats a `tungstenite=debug` any binary could add. The global
    // `info` is there for the startup line that names the port, and it lets
    // the close line show that this log is the session's too.
    let run = session_under("info,tungstenite::protocol::frame=trace").await;
    assert_close_line(&run);
    assert_nothing_leaked(&run.log, &[("INFO", "remo_proxy")]);
}

#[tokio::test]
async fn a_browser_that_closes_first_gets_its_answer_and_no_close_of_ours_is_tried() {
    // The browser closes first (`carry_both_ways`). The websocket layer
    // queues the answer and refuses a close of ours after it, which
    // tokio-tungstenite wrote at `debug` as "websocket start_send error:
    // WebSocket protocol error: Sending after closing is not allowed" at the
    // end of every such session: noise in a debug log that read as a fault.
    let run = session_under("debug").await;
    // Live: the answer went, and the log is the session's.
    assert!(
        run.log.contains("Replying to close"),
        "the websocket layer's answer to the browser's close is not in:\n{}",
        run.log
    );
    assert_close_line(&run);
    assert!(
        !run.log.contains("Sending after closing"),
        "the relay tried a close of its own after the browser's:\n{}",
        run.log
    );
}
