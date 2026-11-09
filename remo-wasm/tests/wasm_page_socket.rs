// Native-only: these use proptest or read the crate's own sources. The
// browser tests are the `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! Characterization of the inbound byte queue through the public API: the
//! stream fed to `Inbound` split at arbitrary WebSocket message boundaries
//! and read back by exact counts, the close every read past the end
//! reports, and the shape the transport's refusal of a first message that
//! is no policy frame takes. The fuzz-style tests feed arbitrary chunking
//! and reads; every read must return promptly and never panic.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use futures_util::FutureExt;
use proptest::prelude::*;
use remo_core::RdpError;
use remo_wasm::policy::{FirstMessage, Route, NO_POLICY_FRAME};
use remo_wasm::socket::{
    close_error, inbound_channel, proxy_error_text, Inbound, InboundTx, Traffic, WsClose, WsMessage,
};

/// An `Inbound` fed `chunks` with the sender then dropped, so a read past
/// the end fails with `Closed` instead of parking.
fn closed_after(chunks: &[Vec<u8>]) -> Inbound {
    let (tx, inbound) = open_with(chunks);
    drop(tx);
    inbound
}

/// An `Inbound` whose sender stays alive, so a read past the end parks.
fn open_with(chunks: &[Vec<u8>]) -> (InboundTx, Inbound) {
    let (tx, inbound) = inbound_channel(&Traffic::default());
    for chunk in chunks {
        tx.send(WsMessage::Data(chunk.clone()));
    }
    (tx, inbound)
}

/// Poll to completion: `Inbound` only awaits the channel, which is ready
/// whenever a chunk is queued or the sender is gone, so one poll finishes
/// any read that can finish at all. `None` means the read parked.
fn read_exact(inbound: &mut Inbound, n: usize) -> Option<Result<Vec<u8>, RdpError>> {
    inbound.recv_exact(n).now_or_never()
}

/// What `WsTransport`'s `onmessage` does with a first message that is not
/// the policy frame, which `FirstMessage` refuses: `InboundTx::refuse` ends
/// the stream with the reason, so the read core makes next, of the
/// Connection Confirm, fails with it, and so does every read after it. It
/// is the page's own diagnosis, so it reaches the page as it is, never as
/// a "proxy error:" that blames the proxy for words the proxy never said
/// (BT-W6). The closure that carries the route out runs only in a browser;
/// this is everything it does but the call.
#[test]
fn a_first_message_that_is_no_frame_fails_every_later_read_in_the_pages_own_words() {
    let (tx, mut inbound) = inbound_channel(&Traffic::default());
    let Route::Refuse(why) = FirstMessage::default().route(vec![0x03, 0x00, 0x00, 0x13]) else {
        panic!("a TPKT is no frame");
    };
    tx.refuse(why);
    for _ in 0..2 {
        match read_exact(&mut inbound, 1) {
            Some(Err(RdpError::Io(msg))) => assert_eq!(msg, NO_POLICY_FRAME),
            other => panic!("the refusal must reach every read: {other:?}"),
        }
    }
    assert_eq!(inbound.buffered(), 0, "nothing of the message was queued");
}

proptest! {
    #[test]
    fn exact_reads_return_the_stream_in_order_whatever_the_chunking(
        chunks in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..40), 0..8),
        reads in prop::collection::vec(0usize..50, 0..12),
    ) {
        let stream: Vec<u8> = chunks.concat();
        let mut inbound = closed_after(&chunks);
        let mut got = Vec::new();
        for n in reads {
            // A read fails with Closed exactly when the stream cannot supply
            // it; what did arrive stays buffered, so a smaller read after a
            // failed one still succeeds.
            match read_exact(&mut inbound, n).expect("a closed stream never parks") {
                Ok(bytes) => {
                    prop_assert!(got.len() + n <= stream.len());
                    prop_assert_eq!(bytes.len(), n);
                    got.extend(bytes);
                }
                Err(RdpError::Closed) => prop_assert!(got.len() + n > stream.len()),
                Err(other) => prop_assert!(false, "unexpected error {other:?}"),
            }
        }
        prop_assert!(got.len() <= stream.len());
        prop_assert_eq!(got.as_slice(), &stream[..got.len()]);
    }

    #[test]
    fn a_read_parks_exactly_when_the_open_stream_is_short(
        chunks in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..40), 0..6),
        n in 0usize..200,
    ) {
        let stream: Vec<u8> = chunks.concat();
        let (_tx, mut inbound) = open_with(&chunks);
        match read_exact(&mut inbound, n) {
            Some(Ok(bytes)) => {
                prop_assert!(n <= stream.len());
                prop_assert_eq!(bytes.as_slice(), &stream[..n]);
            }
            Some(Err(e)) => prop_assert!(false, "unexpected error {e:?}"),
            None => {
                prop_assert!(n > stream.len());
                // Everything that had arrived is still buffered for the next read.
                prop_assert_eq!(inbound.buffered(), stream.len());
            }
        }
    }

    #[test]
    fn some_reads_hand_the_stream_over_whole_and_in_order(
        chunks in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..40), 0..8),
    ) {
        // The tunnel's read: whatever has arrived, until the stream ends.
        // Every byte comes out once, in order, and an empty message hands
        // nothing over on its own.
        let stream: Vec<u8> = chunks.concat();
        let mut inbound = closed_after(&chunks);
        let mut got = Vec::new();
        loop {
            match inbound.recv_some().now_or_never().expect("a closed stream never parks") {
                Ok(bytes) => {
                    prop_assert!(!bytes.is_empty(), "a read of nothing");
                    got.extend(bytes);
                }
                Err(RdpError::Closed) => break,
                Err(other) => prop_assert!(false, "unexpected error {other:?}"),
            }
        }
        prop_assert_eq!(got, stream);
    }
}

/// A close event as the browser may report it: any code, a reason that is
/// usually empty (the browser's own 1005 and 1006 never carry one).
fn closes() -> impl Strategy<Value = WsClose> {
    (
        any::<u16>(),
        prop_oneof![3 => Just(String::new()), 1 => ".{1,40}"],
    )
        .prop_map(|(code, reason)| WsClose { code, reason })
}

proptest! {
    #[test]
    fn a_close_reason_reaches_the_error_verbatim_whatever_the_code(
        code in any::<u16>(),
        reason in ".{1,40}",
        text in proptest::option::of(".{1,40}"),
    ) {
        // Whatever codes the proxy settles on for its Close frames (the
        // audit names 1008/1011 and 4400/4502/4504), the reason must reach
        // the user, and it wins over any text frame that came before.
        let close = WsClose { code, reason: reason.clone() };
        match close_error(Some(&close), text.as_deref()) {
            RdpError::Io(msg) => {
                prop_assert!(msg.ends_with(&format!(": {reason}")), "{msg}");
                prop_assert!(msg.contains(&format!("code {code}")), "{msg}");
            }
            other => prop_assert!(false, "reason lost: {other:?}"),
        }
    }

    #[test]
    fn a_proxy_error_text_is_the_reason_of_every_reasonless_close(
        close in closes().prop_map(|c| WsClose { reason: String::new(), ..c }),
        text in ".{1,40}",
    ) {
        match close_error(Some(&close), Some(&text)) {
            RdpError::Io(msg) => prop_assert_eq!(msg, format!("proxy error: {text}")),
            other => prop_assert!(false, "proxy text lost: {other:?}"),
        }
        match close_error(None, Some(&text)) {
            RdpError::Io(msg) => prop_assert_eq!(msg, format!("proxy error: {text}")),
            other => prop_assert!(false, "proxy text lost: {other:?}"),
        }
    }

    #[test]
    fn only_a_silent_orderly_close_is_plain_closed(close in closes()) {
        let silent = close.reason.is_empty() && matches!(close.code, 1000 | 1005);
        match close_error(Some(&close), None) {
            RdpError::Closed => prop_assert!(silent, "{close:?} must name its code"),
            RdpError::Io(msg) => {
                prop_assert!(!silent, "{close:?} says nothing, got {msg}");
                prop_assert!(msg.starts_with("websocket closed with code "), "{msg}");
            }
            other => prop_assert!(false, "unexpected error {other:?}"),
        }
    }

    #[test]
    fn a_text_then_close_stream_reads_its_bytes_then_fails_the_same_way_forever(
        chunks in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..8), 0..4),
        text in proptest::option::of(".{1,20}".prop_map(|t| format!("ERROR: {t}"))),
        close in closes(),
    ) {
        // Fuzz-style: any interleaving of data, an optional error text and
        // a close must hand back exactly the bytes sent, then fail every
        // later read promptly with one and the same error, never panic.
        let (tx, mut inbound) = inbound_channel(&Traffic::default());
        let mut stream = Vec::new();
        for chunk in &chunks {
            stream.extend_from_slice(chunk);
            tx.send(WsMessage::Data(chunk.clone()));
        }
        if let Some(text) = &text {
            tx.send(WsMessage::Text(text.clone()));
        }
        tx.send(WsMessage::Close(close.clone()));
        drop(tx);
        match read_exact(&mut inbound, stream.len()) {
            Some(Ok(got)) => prop_assert_eq!(got, stream),
            other => prop_assert!(false, "bytes before the close lost: {other:?}"),
        }
        let first = read_exact(&mut inbound, 1);
        let second = read_exact(&mut inbound, 1);
        let reason = text.as_deref().and_then(proxy_error_text);
        let expected = close_error(Some(&close), reason.as_deref());
        prop_assert_eq!(format!("{first:?}"), format!("{:?}", Some(Err::<Vec<u8>, _>(expected))));
        prop_assert_eq!(format!("{first:?}"), format!("{second:?}"));
    }
}

/// The two seeds proptest once found (`wasm_page_socket.proptest-regressions`),
/// pinned as CLAUDE.md asks: a proxy text of spaces alone, and one with a
/// control character, each before a close with no code, and no bytes.
#[test]
fn the_seeds_proptest_found_read_nothing_then_fail_the_same_way_twice() {
    for text in ["ERROR:  ", "ERROR: A\u{b}\u{a1}"] {
        let (tx, mut inbound) = inbound_channel(&Traffic::default());
        tx.send(WsMessage::Text(text.to_owned()));
        let close = WsClose {
            code: 0,
            reason: String::new(),
        };
        tx.send(WsMessage::Close(close.clone()));
        drop(tx);
        assert!(matches!(read_exact(&mut inbound, 0), Some(Ok(bytes)) if bytes.is_empty()));
        let first = read_exact(&mut inbound, 1);
        let second = read_exact(&mut inbound, 1);
        let reason = proxy_error_text(text);
        let expected = close_error(Some(&close), reason.as_deref());
        assert_eq!(
            format!("{first:?}"),
            format!("{:?}", Some(Err::<Vec<u8>, _>(expected))),
            "{text:?}"
        );
        assert_eq!(format!("{first:?}"), format!("{second:?}"), "{text:?}");
    }
}
