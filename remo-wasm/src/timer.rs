//! The browser's clock as a future, and the deadlines the page puts on
//! connecting and logging in (WASM-14). How long each is, is core's
//! `CONNECT_TIMEOUT`, which the live checks read as well: the page gives
//! the proxy that long to open the WebSocket, and then the login as long
//! again.
//!
//! Browser only: there is no runtime here and no `tokio::time`, so a delay
//! is `setTimeout` wrapped in a promise. Core takes the future this module
//! builds rather than a duration, because the timer is the one thing a
//! protocol library cannot provide for both the browser and a native runtime.

use futures_util::future::{select, Either};
use std::future::Future;
use std::time::Duration;
use wasm_bindgen_futures::JsFuture;

/// A future that completes once `delay` has passed.
///
/// If the page has no window to schedule on, the timer never fires and
/// whatever it was racing runs unbounded, which is where this started; the
/// warning is there so the console says so.
///
/// A sleep dropped before it fires (the socket opened, or the login ended,
/// first) leaves its `setTimeout` armed: the timer, the promise and
/// `JsFuture`'s two callbacks live until it fires, `CONNECT_TIMEOUT` at
/// most, and then go. That is kept on purpose (REF-011, audit 2026-10-22).
/// `JsFuture` frees its callbacks only when its promise settles, so
/// clearing the timeout alone would keep them for good; a cancel that
/// works keeps `resolve` and, on drop, calls it and then clears the timer.
/// That is code no test can observe, for two sleeps per connect attempt.
/// Build it if a sleep ever runs in a loop.
pub async fn sleep(delay: Duration) {
    let ms = i32::try_from(delay.as_millis()).unwrap_or(i32::MAX);
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let scheduled = web_sys::window().and_then(|window| {
            window
                .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
                .ok()
        });
        if scheduled.is_none() {
            log::warn!("no window timer to schedule on, this deadline will not fire");
        }
    });
    let _ = JsFuture::from(promise).await;
}

/// `future`'s output, or `None` when `delay` passed first. The loser is
/// dropped; for `WsTransport::connect` that drop is what closes a socket
/// still CONNECTING (`socket::wait_open`'s guard, BR-2).
///
/// `RdpSession::login` has core's own [`remo_core::RdpSession::login_with_deadline`]
/// instead, so the live checks can share the rule; this is for the steps
/// core knows nothing about, which is opening the socket.
pub async fn with_timeout<T>(delay: Duration, future: impl Future<Output = T>) -> Option<T> {
    match select(Box::pin(future), Box::pin(sleep(delay))).await {
        Either::Left((output, _)) => Some(output),
        Either::Right(((), _)) => None,
    }
}

/// The text the page shows when a deadline passed, naming the step and how
/// long it waited.
pub fn timed_out(step: &str, delay: Duration) -> String {
    format!("timed out after {delay:?} {step}")
}

#[cfg(test)]
mod tests {
    use super::{timed_out, with_timeout};
    use remo_core::CONNECT_TIMEOUT;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    use std::time::Duration;

    #[test]
    fn a_future_that_has_finished_wins_its_deadline() {
        // Runnable outside a browser for the same reason it is correct:
        // `select` polls the future first and returns without polling the
        // timer it beat, so nothing here asks the page for a `setTimeout`.
        // A deadline that lost must also not swallow the value it raced.
        let mut raced = Box::pin(with_timeout(CONNECT_TIMEOUT, async { 42u8 }));
        assert_eq!(
            raced.as_mut().poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(Some(42))
        );
    }

    #[test]
    fn the_timeout_text_names_the_step_and_the_wait() {
        assert_eq!(
            timed_out(
                "waiting for the proxy to open the connection",
                CONNECT_TIMEOUT
            ),
            "timed out after 30s waiting for the proxy to open the connection"
        );
        assert_eq!(
            timed_out("logging in", Duration::from_millis(1500)),
            "timed out after 1.5s logging in"
        );
    }
}
