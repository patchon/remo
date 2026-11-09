//! The page's cancel of a connect attempt: the `signal` key of `connect()`'s
//! options, an `AbortSignal` (DOM Standard, 3.2: the one web idiom for
//! ending an operation in flight) that the page aborts when a Cancel or a
//! newer Connect supersedes the attempt. `connect` races the socket's open
//! and the first login against it and, at the abort, drops whichever was in
//! flight: a pending open closes its socket (`socket::PendingOpen`), and a
//! login ends when the session task sees its queue closed, which drops the
//! login and with it the transport, whose `Drop` closes the socket. So a
//! credential the person withdrew is used no further, and the proxy's
//! session slot comes back at once. Until 2026-10-30 Cancel only moved the
//! page on, and the attempt ran to its end, up to two `CONNECT_TIMEOUT`s,
//! with the typed credential (COR-002, docs/audit/2026-10-30-full-review/).
//!
//! The handler is owned by an [`Attached`] guard, as the socket's are, so an
//! attempt that settles first takes its `onabort` off the signal before the
//! closure is freed (WASM-02, WASM-12). Browser only in effect: without a
//! signal, which is what a native test passes, nothing is watched and the
//! future never resolves.

use crate::socket::{Attached, DetachHandlers};
use futures_channel::oneshot;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::JsCast;
use web_sys::AbortSignal;

impl DetachHandlers for AbortSignal {
    fn detach_handlers(&self) {
        self.set_onabort(None);
    }
}

/// Resolves once the page aborts the signal it watches, at once for one
/// already aborted, and never for an attempt that gave no signal.
pub struct Cancelled {
    aborted: Option<oneshot::Receiver<()>>,
    _hook: Option<Attached<AbortSignal, Closure<dyn FnMut()>>>,
}

/// Watch `signal`, if there is one.
#[must_use]
pub fn watch(signal: Option<&AbortSignal>) -> Cancelled {
    let Some(signal) = signal else {
        return Cancelled {
            aborted: None,
            _hook: None,
        };
    };
    let (tx, rx) = oneshot::channel();
    if signal.aborted() {
        let _ = tx.send(());
        return Cancelled {
            aborted: Some(rx),
            _hook: None,
        };
    }
    let mut tx = Some(tx);
    let onabort = Closure::wrap(Box::new(move || {
        if let Some(tx) = tx.take() {
            let _ = tx.send(());
        }
    }) as Box<dyn FnMut()>);
    signal.set_onabort(Some(onabort.as_ref().unchecked_ref()));
    Cancelled {
        aborted: Some(rx),
        _hook: Some(Attached::new(signal.clone(), onabort)),
    }
}

impl Future for Cancelled {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        match self.aborted.as_mut() {
            None => Poll::Pending,
            // The sender lives in the handler this value owns, so it is
            // never dropped unsent while this is polled; a `Canceled` would
            // still be an end, not a wait.
            Some(rx) => Pin::new(rx).poll(cx).map(|_| ()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::watch;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    #[test]
    fn an_attempt_without_a_signal_is_never_cancelled() {
        // Runnable natively because no signal means no JS call: the one case
        // the session tests and a page from before the key run under.
        let mut cancelled = pin!(watch(None));
        for _ in 0..3 {
            assert_eq!(
                cancelled
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop())),
                Poll::Pending
            );
        }
    }
}
