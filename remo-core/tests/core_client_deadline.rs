//! WASM-14: a login that never finishes must end by itself.
//!
//! The browser had no timeout of its own, so a server that accepts the
//! connection and then says nothing left the page at "Connecting..." for
//! ever, with the task and the socket alive until the peer gave up. The
//! deadline belongs in core, where every caller reaches it: since
//! 2026-10-04 the browser races its login through it, against core's one
//! `CONNECT_TIMEOUT`, and so do the live checks.
//!
//! Core has no runtime and no timer of its own -- it is driven by tokio in
//! the live checks and by `wasm_bindgen_futures` in the browser -- so the caller
//! hands in the future that marks the deadline and core races the login
//! against it.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use async_trait::async_trait;
use remo_core::protocol::Transport;
use remo_core::{Credentials, LoginOptions, RdpError, RdpSession};
use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;
use std::task::Poll;

/// A server that accepts everything and answers nothing: every read pends
/// for ever, with no waker, which is exactly the stall being defended
/// against. `closed` flips when the transport is dropped.
struct Stalled {
    closed: Rc<Cell<bool>>,
}

impl Drop for Stalled {
    fn drop(&mut self) {
        self.closed.set(true);
    }
}

#[async_trait(?Send)]
impl Transport for Stalled {
    async fn send(&mut self, _data: &[u8]) -> Result<(), RdpError> {
        Ok(())
    }

    async fn recv_exact(&mut self, _n: usize) -> Result<Vec<u8>, RdpError> {
        std::future::poll_fn(|_| Poll::<Result<Vec<u8>, RdpError>>::Pending).await
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        Ok(vec![0x30, 0x00])
    }
}

/// A server whose very first read fails.
struct Broken;

#[async_trait(?Send)]
impl Transport for Broken {
    async fn send(&mut self, _data: &[u8]) -> Result<(), RdpError> {
        Ok(())
    }

    async fn recv_exact(&mut self, _n: usize) -> Result<Vec<u8>, RdpError> {
        Err(RdpError::Closed)
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        Ok(vec![0x30, 0x00])
    }
}

fn options() -> LoginOptions {
    LoginOptions::new(
        Credentials {
            domain: String::new(),
            user: "user".into(),
            password: "secret".into(),
        },
        1024,
        768,
    )
}

/// Run a `!Send` future to completion on this thread, polling it whenever it
/// wakes. The futures here never park on anything real, so a busy loop over
/// a no-op waker is enough and no runtime is needed.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = Box::pin(future);
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    loop {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// A deadline that has already passed.
async fn expired() {}

/// A deadline that never arrives.
async fn never() {
    std::future::poll_fn(|_| Poll::<()>::Pending).await
}

#[test]
fn login_fails_when_the_transport_stalls_past_the_deadline() {
    let closed = Rc::new(Cell::new(false));
    let transport = Stalled {
        closed: closed.clone(),
    };
    let error = block_on(async {
        RdpSession::login_with_deadline(transport, &options(), expired())
            .await
            .err()
            .expect("a stalled login cannot succeed")
    });
    let text = error.to_string();
    assert!(
        text.contains("login timed out after"),
        "the reason the page shows must say what happened, got {text:?}"
    );
    assert!(
        closed.get(),
        "the transport must be dropped, which is what closes the socket"
    );
}

#[test]
fn a_deadline_that_has_not_arrived_leaves_the_login_alone() {
    // The login's own failure is what the caller gets, not a timeout, and
    // a deadline that never fires never turns a finished login into one.
    let error = block_on(async {
        RdpSession::login_with_deadline(Broken, &options(), never())
            .await
            .err()
            .expect("a broken transport cannot log in")
    });
    assert!(
        matches!(error, RdpError::Closed),
        "expected the transport's own error, got {error:?}"
    );
}

#[test]
fn a_login_that_can_still_make_progress_outranks_an_expired_deadline() {
    // Both are ready in the same poll: the answer that is a real login
    // result wins over the clock, so a deadline set to zero cannot discard
    // work that has already finished.
    let error = block_on(async {
        RdpSession::login_with_deadline(Broken, &options(), expired())
            .await
            .err()
            .expect("a broken transport cannot log in")
    });
    assert!(
        matches!(error, RdpError::Closed),
        "expected the transport's own error, got {error:?}"
    );
}

#[test]
fn a_connection_attempt_is_given_thirty_seconds() {
    // The one number a login is raced against, in core since 2026-10-04: a
    // copy pinned only by a test of its own can move with that test still
    // green (WASM-14).
    assert_eq!(
        remo_core::CONNECT_TIMEOUT,
        std::time::Duration::from_secs(30)
    );
}
