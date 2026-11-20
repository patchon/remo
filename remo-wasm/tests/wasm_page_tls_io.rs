// Native-only: the fixture server is remo-tls's `testing` feature, which
// implies its native client, and proptest has no wasm32 backend. The browser
// tests are the `*_browser.rs` files, run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! The two loops `WsTransport` runs the browser's TLS with, driven natively
//! against `remo_tls::testing::FixtureServer` over the socket's own
//! queue: [`tls_io::handshake`] and [`tls_io::read_exact`]. The browser suite
//! has no TLS peer, so this is where they are held to their contract: the
//! handshake completes and a PDU comes back whole however the proxy's reads
//! cut the server's bytes; a read dropped after it took a chunk loses none
//! of it, which is what the session loop's `select!` relies on; a refused
//! handshake ends with the client's words and its alert sent; a record
//! refused mid-session leaves its alert for the close; a server's KeyUpdate
//! request is read through and answered with the next send; a TLS 1.2
//! server's HelloRequest is answered by the read that takes it; and
//! [`tls_io::start_tls`], `WsTransport::start_tls` past the frame, builds
//! the tunnel the frame names, warns of the insecure policy before the
//! handshake and of a pinned key past its dates after it, and hands back
//! the key the handshake verified.
//!
//! The sink stands for the socket's send. It hands every record to the
//! server and queues the server's answer on the inbound channel at once, as
//! a proxy that relays without delay would, cut where the test says, so a
//! loop that does what it should never waits for a byte, and `drive` polls
//! it to its end with nothing to wake it.
//!
//! [`tls_io::handshake`]: remo_wasm::tls_io::handshake
//! [`tls_io::read_exact`]: remo_wasm::tls_io::read_exact
//! [`tls_io::start_tls`]: remo_wasm::tls_io::start_tls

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
use remo_tls::testing::{FixtureServer, ServerSuite, Tls12Records};
use remo_tls::web::{stand_in, Decrypted, ReadKey, Sealed};
use remo_tls::{ServerTls, INSECURE_SERVER_TLS_WARNING};
use remo_wasm::ahead::{Opener, Opening};
use remo_wasm::socket::{
    inbound_channel, inbound_channel_opening, Inbound, InboundTx, Traffic, WsMessage,
};
use remo_wasm::tls_io::{self, Verified};
use remo_wasm::tunnel::Tunnel;
use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Mutex, Once};
use std::task::{Context, Poll};
use std::thread::ThreadId;

/// The frame a proxy run with `--server-pin <pin>` sends for a target on the
/// IPv4 loopback.
fn frame_pinning(pin: &str) -> Vec<u8> {
    ServerTls::pinning(&[pin.to_string()])
        .unwrap()
        .policy_frame("127.0.0.1")
        .unwrap()
        .bytes
}

/// The server's end of the socket, and the proxy between: every record the
/// client sends is fed to the server, and what the server answers is queued
/// on the client's inbound channel, cut into messages of the sizes in
/// `cuts`, taken in turn, as the proxy's reads would cut it.
struct Peer {
    server: FixtureServer,
    tx: InboundTx,
    cuts: Vec<usize>,
    next_cut: usize,
    /// How many messages the client has sent.
    sent: usize,
    /// What the server said when it refused a message of the client's, and
    /// which message that was, counted from 1.
    refused: Option<(usize, String)>,
}

impl Peer {
    fn new(tx: InboundTx, cuts: Vec<usize>) -> Self {
        Self::with_server(FixtureServer::new(), tx, cuts)
    }

    fn with_server(server: FixtureServer, tx: InboundTx, cuts: Vec<usize>) -> Self {
        Self {
            server,
            tx,
            cuts,
            next_cut: 0,
            sent: 0,
            refused: None,
        }
    }

    /// The socket's send: what `WsTransport` passes as `send_raw`.
    fn send(&mut self, bytes: &[u8]) -> Result<(), RdpError> {
        self.sent += 1;
        if let Err(why) = self.server.feed(bytes) {
            self.refused = Some((self.sent, why));
        }
        let answer = self.server.take_outgoing();
        self.deliver(&answer);
        Ok(())
    }

    /// Queue `bytes` for the client in messages of the next cut sizes.
    fn deliver(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let cut = self.cuts[self.next_cut % self.cuts.len()].clamp(1, bytes.len());
            self.next_cut += 1;
            self.tx.send(WsMessage::Data(bytes[..cut].to_vec()));
            bytes = &bytes[cut..];
        }
    }

    /// Have the server send `pdu` to the client, delivered as `deliver` cuts it.
    fn write(&mut self, pdu: &[u8]) {
        self.server.write_plain(pdu);
        let records = self.server.take_outgoing();
        self.deliver(&records);
    }
}

/// A tunnel for a frame pinning the fixture's key, its inbound queue, and
/// the peer that answers it, with the server's bytes cut as `cuts` says.
fn session(cuts: Vec<usize>) -> (Tunnel, Inbound, Peer) {
    let traffic = Traffic::default();
    let (tx, inbound) = inbound_channel(&traffic);
    let tunnel = Tunnel::new(&frame_pinning(&FixtureServer::pin().to_string())).unwrap();
    (tunnel, inbound, Peer::new(tx, cuts))
}

/// Poll `future` to its end with a waker that does nothing, which a loop
/// whose bytes are all queued reaches without one: a wait for a byte that
/// never comes is a failure, not a hang. Polled again after a `Pending`, so
/// an await that only yields is no failure here; what a dropped future
/// loses is `a_read_dropped_after_taking_half_a_record_loses_none_of_it`'s
/// question.
fn drive<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let waker = futures_util::task::noop_waker();
    let mut cx = Context::from_waker(&waker);
    for _ in 0..1_000 {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
    }
    panic!("waited for bytes that were never queued");
}

/// Run the handshake to its end, which it reaches without a byte to wait
/// for, since the peer answers every flight as it is sent.
fn handshake(tunnel: &mut Tunnel, inbound: &mut Inbound, peer: &mut Peer) {
    drive(tls_io::handshake(inbound, tunnel, &mut |bytes| {
        peer.send(bytes)
    }))
    .expect("the handshake completes");
    assert!(!tunnel.is_handshaking());
}

/// `n` bytes through the read loop, all of them queued already.
fn read(tunnel: &mut Tunnel, inbound: &mut Inbound, peer: &mut Peer, n: usize) -> Vec<u8> {
    drive(tls_io::read_exact(inbound, tunnel, n, &mut |bytes| {
        peer.send(bytes)
    }))
    .expect("the read succeeds")
}

/// A TPKT-sized PDU of `len` bytes whose content says where each byte is.
fn pdu(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// However the proxy's reads cut the server's handshake flights and its
    /// records, the handshake completes and a PDU is read back by exact
    /// counts as core reads one, header first and then the body: the loops
    /// feed every chunk they are given and keep what a record leaves over.
    #[test]
    fn the_handshake_and_a_read_survive_any_cut_of_the_servers_bytes(
        cuts in prop::collection::vec(1usize..2048, 1..8),
        len in 5usize..20_000,
    ) {
        let (mut tunnel, mut inbound, mut peer) = session(cuts);
        handshake(&mut tunnel, &mut inbound, &mut peer);
        prop_assert!(peer.refused.is_none(), "{:?}", peer.refused);

        let pdu = pdu(len);
        peer.write(&pdu);
        let mut got = read(&mut tunnel, &mut inbound, &mut peer, 4);
        got.extend(read(&mut tunnel, &mut inbound, &mut peer, len - 4));
        prop_assert_eq!(got, pdu);
    }
}

#[test]
fn a_read_dropped_after_taking_half_a_record_loses_none_of_it() {
    // `session.rs`'s select drops `recv_event`, and with it a `read_exact`
    // that is waiting, whenever input wins. The read's one await is the
    // receive; the feed comes straight after it. An await between the two
    // would drop the chunk with the future: the first half of a record
    // gone, and the next read decrypting garbage or waiting for ever.
    let (mut tunnel, mut inbound, mut peer) = session(vec![usize::MAX]);
    handshake(&mut tunnel, &mut inbound, &mut peer);
    // A PDU first, so the session tickets the server sent after the
    // handshake are read and the queue holds nothing but what follows.
    peer.write(&pdu(10));
    assert_eq!(read(&mut tunnel, &mut inbound, &mut peer, 10), pdu(10));

    let pdu = pdu(2000);
    peer.server.write_plain(&pdu);
    let records = peer.server.take_outgoing();
    let half = records.len() / 2;
    peer.tx.send(WsMessage::Data(records[..half].to_vec()));

    // Polled once: it takes the half record, decrypts nothing, and waits
    // for more; then it is dropped, as the select drops it.
    let first = tls_io::read_exact(&mut inbound, &mut tunnel, pdu.len(), &mut |bytes| {
        peer.send(bytes)
    })
    .now_or_never();
    assert!(first.is_none(), "half a record is not a PDU: {first:?}");

    peer.tx.send(WsMessage::Data(records[half..].to_vec()));
    assert_eq!(read(&mut tunnel, &mut inbound, &mut peer, pdu.len()), pdu);
}

#[test]
fn a_key_no_pin_names_ends_the_handshake_in_the_native_clients_words_and_sends_the_alert() {
    // Thirty-two zero bytes: a pin no key has.
    let traffic = Traffic::default();
    let (tx, mut inbound) = inbound_channel(&traffic);
    let mut tunnel = Tunnel::new(&frame_pinning(
        "sha256//AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
    ))
    .unwrap();
    let mut peer = Peer::new(tx, vec![usize::MAX]);

    let refused = drive(tls_io::handshake(&mut inbound, &mut tunnel, &mut |bytes| {
        peer.send(bytes)
    }));
    match refused {
        Err(RdpError::Io(message)) => {
            // A refusal during the handshake is the native client's
            // `ConnectError::Handshake`, which says so.
            assert!(message.starts_with("TLS handshake failed: "), "{message}");
            assert!(message.contains("which no --server-pin names"), "{message}");
            assert!(
                message.contains(&FixtureServer::pin().to_string()),
                "the refusal names the server's key, the pin to give: {message}"
            );
        }
        other => panic!("expected the client's refusal, got {other:?}"),
    }
    // The last thing the client sent is the fatal alert it answered with,
    // as the native client sends it before dropping the socket, and the
    // server read it as one.
    let (at, refused) = peer
        .refused
        .expect("the server was told the handshake failed");
    assert!(refused.contains("alert"), "{refused}");
    assert_eq!(at, peer.sent, "the alert is the last message sent");
}

#[test]
fn a_bad_record_after_the_handshake_is_reported_as_itself_and_not_as_a_handshake_failure() {
    // Mid-session the native client's read fails with tokio-rustls's
    // `io::Error`, which core turns into `RdpError::Io` of its text alone:
    // rustls's own words, with no "TLS handshake failed" before them, since
    // the handshake did not fail. The browser's page shows the same text.
    let (mut tunnel, mut inbound, mut peer) = session(vec![usize::MAX]);
    handshake(&mut tunnel, &mut inbound, &mut peer);
    peer.server.write_plain(&pdu(100));
    let mut records = peer.server.take_outgoing();
    // The last byte is the record's authentication tag's: it no longer
    // decrypts.
    let last = records.len() - 1;
    records[last] ^= 0xff;
    peer.tx.send(WsMessage::Data(records));

    match drive(tls_io::read_exact(
        &mut inbound,
        &mut tunnel,
        100,
        &mut |bytes| peer.send(bytes),
    )) {
        Err(RdpError::Io(message)) => {
            assert!(!message.contains("handshake"), "{message}");
            assert!(message.contains("decrypt"), "{message}");
        }
        other => panic!("expected the record's refusal, got {other:?}"),
    }
}

#[test]
fn a_read_after_the_servers_close_notify_ends_with_the_session_closed() {
    // A close_notify says the server will send nothing more (RFC 8446
    // section 6.1). rustls drops whatever comes after it, so a read still
    // waiting for bytes would feed it chunks for nothing until the socket
    // closed or the proxy's idle timeout ended the session. The native
    // client's read sees the end of its stream there and returns
    // `RdpError::Closed`; this one does the same once fewer bytes are left
    // than it was asked for. What came before the close_notify is read as
    // ever.
    let (mut tunnel, mut inbound, mut peer) = session(vec![usize::MAX]);
    handshake(&mut tunnel, &mut inbound, &mut peer);
    let last = pdu(7);
    peer.server.write_plain(&last);
    peer.server.close();
    let records = peer.server.take_outgoing();
    peer.deliver(&records);

    assert_eq!(read(&mut tunnel, &mut inbound, &mut peer, 3), last[..3]);
    match drive(tls_io::read_exact(
        &mut inbound,
        &mut tunnel,
        5,
        &mut |bytes| peer.send(bytes),
    )) {
        Err(RdpError::Closed) => {}
        other => panic!("expected the session closed, got {other:?}"),
    }
}

/// Every `warn` line logged, with the thread that logged it: tests run on
/// threads of their own and the logger is the process's, so each test reads
/// the lines its own thread wrote.
static WARNINGS: Mutex<Vec<(ThreadId, String)>> = Mutex::new(Vec::new());

struct WarnCapture;

impl log::Log for WarnCapture {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            let line = record.args().to_string();
            WARNINGS
                .lock()
                .unwrap()
                .push((std::thread::current().id(), line));
        }
    }

    fn flush(&self) {}
}

/// Install the capturing logger, once per test binary as `log` requires.
/// A test that reads its warnings calls this before anything that logs.
fn capture_warnings() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        if log::set_logger(&WarnCapture).is_ok() {
            log::set_max_level(log::LevelFilter::Warn);
        }
    });
}

/// The `warn` lines this test's thread has logged since it called
/// [`capture_warnings`].
fn my_warnings() -> Vec<String> {
    let me = std::thread::current().id();
    WARNINGS
        .lock()
        .unwrap()
        .iter()
        .filter(|(thread, _)| *thread == me)
        .map(|(_, line)| line.clone())
        .collect()
}

/// The frame a proxy run with `--insecure-server-tls` sends for a target on
/// the IPv4 loopback.
fn frame_insecure() -> Vec<u8> {
    ServerTls::insecure()
        .policy_frame("127.0.0.1")
        .unwrap()
        .bytes
}

#[test]
fn start_tls_runs_the_handshake_the_frame_names_and_returns_the_key_it_verified() {
    capture_warnings();
    // What `WsTransport::start_tls` does once it has the frame: no tunnel
    // of the transport's own making, only the one the frame describes, and
    // the key CredSSP binds to out of the certificate it checked.
    let traffic = Traffic::default();
    let (tx, mut inbound) = inbound_channel(&traffic);
    let mut peer = Peer::new(tx, vec![700]);
    let frame = frame_pinning(&FixtureServer::pin().to_string());
    let (tunnel, key) = drive(tls_io::start_tls(&mut inbound, &frame, &mut |bytes| {
        peer.send(bytes)
    }))
    .expect("the pinned server is taken");
    assert!(!tunnel.is_handshaking());
    assert!(peer.refused.is_none(), "{:?}", peer.refused);
    // The fixture's RSA-2048 key: 270 bytes of BIT STRING contents.
    assert_eq!(key.len(), 270);
    assert_eq!(Some(key.clone()), tunnel.peer_spki());
    assert_eq!(
        tls_io::verified(&tunnel),
        Verified {
            key,
            warnings: Vec::new(),
        }
    );
    assert!(my_warnings().is_empty(), "{:?}", my_warnings());
}

#[test]
fn start_tls_refuses_a_server_the_frame_does_not_take() {
    let traffic = Traffic::default();
    let (tx, mut inbound) = inbound_channel(&traffic);
    let mut peer = Peer::new(tx, vec![usize::MAX]);
    let frame = frame_pinning("sha256//AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=");
    match drive(tls_io::start_tls(&mut inbound, &frame, &mut |bytes| {
        peer.send(bytes)
    })) {
        Err(RdpError::Io(message)) => {
            assert!(message.starts_with("TLS handshake failed: "), "{message}");
            assert!(message.contains("which no --server-pin names"), "{message}");
        }
        other => panic!("expected the client's refusal, got {:?}", other.map(|_| ())),
    }
    let (at, refused) = peer.refused.expect("the alert went to the server");
    assert!(refused.contains("alert"), "{refused}");
    assert_eq!(at, peer.sent, "the alert is the last message sent");
}

#[test]
fn start_tls_warns_of_the_insecure_policy_on_every_connection() {
    capture_warnings();
    // The native client's words, on every connection the frame says not to
    // check, as it and the proxy log them.
    let traffic = Traffic::default();
    let (tx, mut inbound) = inbound_channel(&traffic);
    let mut peer = Peer::new(tx, vec![usize::MAX]);
    let (_, key) = drive(tls_io::start_tls(
        &mut inbound,
        &frame_insecure(),
        &mut |bytes| peer.send(bytes),
    ))
    .expect("the insecure policy still takes a server that holds its key");
    assert_eq!(key.len(), 270);
    assert_eq!(my_warnings(), [INSECURE_SERVER_TLS_WARNING]);
}

#[test]
fn the_insecure_warning_comes_before_the_handshake_and_so_with_one_that_fails() {
    capture_warnings();
    // Said before the handshake, as the native client says it before it
    // dials: a connection that fails still went out unchecked.
    let traffic = Traffic::default();
    let (tx, mut inbound) = inbound_channel(&traffic);
    tx.send(WsMessage::Data(
        b"HTTP/1.1 400 Bad Request\r\n\r\n".to_vec(),
    ));
    let refused = drive(tls_io::start_tls(
        &mut inbound,
        &frame_insecure(),
        &mut |_| Ok(()),
    ));
    assert!(
        matches!(refused, Err(RdpError::Io(_))),
        "{:?}",
        refused.map(|_| ())
    );
    assert_eq!(my_warnings(), [INSECURE_SERVER_TLS_WARNING]);
}

#[test]
fn a_servers_key_update_is_read_through_and_answered_with_the_next_send() {
    // A server may ask for a KeyUpdate after the handshake, and the client
    // MUST send one of its own before its next application data (RFC 8446
    // section 4.6.3). rustls holds that answer and writes it before the next
    // record the client sends, not as the request is read, so the read loop
    // has nothing to send for it: the answer goes with `WsTransport::send`'s
    // next PDU, out of `Tunnel::write`, and the server reads that PDU only
    // under the client's new keys, so only after the answer. If rustls ever
    // answers at once, the read sends it and this says so.
    let (mut tunnel, mut inbound, mut peer) = session(vec![700]);
    handshake(&mut tunnel, &mut inbound, &mut peer);
    // A PDU first, so the session tickets are read and only the update and
    // what follows it are left.
    peer.write(&pdu(10));
    assert_eq!(read(&mut tunnel, &mut inbound, &mut peer, 10), pdu(10));

    peer.server
        .request_key_update()
        .expect("TLS 1.3, past the handshake");
    let request = peer.server.take_outgoing();
    peer.deliver(&request);
    peer.write(&pdu(5000));
    let sent = peer.sent;
    let mut got = read(&mut tunnel, &mut inbound, &mut peer, 4);
    got.extend(read(&mut tunnel, &mut inbound, &mut peer, 4996));
    assert_eq!(
        got,
        pdu(5000),
        "read through the update, under the new keys"
    );
    assert_eq!(peer.sent, sent, "the read sent nothing for the request");

    let message = tunnel.write(&pdu(300)).expect("a PDU encrypts");
    peer.send(&message).expect("the peer takes it");
    assert!(peer.refused.is_none(), "{:?}", peer.refused);
    let mut got = Vec::new();
    peer.server.read_plain(&mut got);
    assert_eq!(got, pdu(300), "the answer went first, with the next send");
}

#[test]
fn a_tls12_servers_hello_request_is_answered_by_the_read_that_takes_it() {
    // A TLS 1.2 server may ask for a renegotiation at any time with a
    // HelloRequest, and a client that will not renegotiate may answer it
    // with a no_renegotiation warning (RFC 5246 sections 7.4.1.1 and 7.2.2).
    // rustls's client does, queuing the alert as it reads the request, and
    // `Tunnel::feed` takes it off the client with the plaintext, so the read
    // that fed the request is the one place it can go out: a read that did
    // not send it would lose it for good, not leave it for the next send.
    // After the handshake it is the one record that makes the read owe
    // anything (a KeyUpdate's answer waits for the next send, above), and
    // one no rustls server sends, so the fixture's server hands its keys
    // over and the request is sealed by hand.
    let traffic = Traffic::default();
    let (tx, mut inbound) = inbound_channel(&traffic);
    let mut tunnel = Tunnel::new(&frame_pinning(&FixtureServer::pin().to_string())).unwrap();
    let mut peer = Peer::new(tx, vec![usize::MAX]);
    peer.server = FixtureServer::tls12();
    handshake(&mut tunnel, &mut inbound, &mut peer);
    assert_eq!(tunnel.negotiated().version, "TLSv1_2");
    let mut records = std::mem::take(&mut peer.server)
        .into_tls12_records()
        .expect("a TLS 1.2 server past its handshake with nothing left to send");

    // hello_request(0), whose body is empty (RFC 5246 section 7.4), then a
    // PDU, in one message.
    let mut message = records
        .seal(Tls12Records::HANDSHAKE, &[0, 0, 0, 0])
        .unwrap();
    message.extend(
        records
            .seal(Tls12Records::APPLICATION_DATA, &pdu(10))
            .unwrap(),
    );
    peer.tx.send(WsMessage::Data(message));
    let mut sent = Vec::new();
    let got = drive(tls_io::read_exact(
        &mut inbound,
        &mut tunnel,
        10,
        &mut |bytes| {
            sent.push(bytes.to_vec());
            Ok(())
        },
    ))
    .expect("the read goes on past the request");
    assert_eq!(got, pdu(10));
    assert_eq!(sent.len(), 1, "the read sent what it owed, once");
    assert_eq!(
        records.open(&sent[0]),
        Ok((Tls12Records::ALERT, vec![1, 100])),
        "a warning (1), no_renegotiation (100)"
    );

    // The session goes on: the next PDU is the client's next record.
    let message = tunnel.write(&pdu(20)).expect("a PDU encrypts");
    assert_eq!(
        records.open(&message),
        Ok((Tls12Records::APPLICATION_DATA, pdu(20)))
    );
}

#[test]
fn the_fatal_alert_for_a_refused_record_leaves_with_the_close() {
    // The read returns the refusal before it sends anything, so the fatal
    // alert rustls answered with waits in the tunnel, and what `Drop` sends
    // through `Tunnel::close` is that alert, not a close_notify, which
    // rustls queues no more once a fatal alert went first. Once.
    let (mut tunnel, mut inbound, mut peer) = session(vec![usize::MAX]);
    handshake(&mut tunnel, &mut inbound, &mut peer);
    peer.server.write_plain(&pdu(100));
    let mut records = peer.server.take_outgoing();
    let last = records.len() - 1;
    records[last] ^= 0xff;
    peer.tx.send(WsMessage::Data(records));
    let sent = peer.sent;
    let refused = drive(tls_io::read_exact(
        &mut inbound,
        &mut tunnel,
        100,
        &mut |bytes| peer.send(bytes),
    ));
    assert!(matches!(refused, Err(RdpError::Io(_))), "{refused:?}");
    assert_eq!(peer.sent, sent, "the read sent nothing before its error");

    let alert = tunnel.close();
    assert!(!alert.is_empty(), "the fatal alert waits in the tunnel");
    peer.send(&alert).expect("the peer takes it");
    let (at, why) = peer.refused.expect("the server read an alert");
    assert_eq!(at, peer.sent);
    assert!(
        why.contains("alert") && !why.contains("CloseNotify"),
        "{why}"
    );
    assert!(tunnel.close().is_empty(), "one alert, not two");
}

#[test]
fn start_tls_says_when_the_pin_took_a_certificate_past_its_dates() {
    // RFC 7671 section 5.1 has a pinned key's dates ignored, and the native
    // client logs that they were, naming the key: so does `start_tls`, with
    // what `tls_io::verified` says, to the browser's console.
    capture_warnings();
    let traffic = Traffic::default();
    let (tx, mut inbound) = inbound_channel(&traffic);
    let mut peer = Peer::new(tx, vec![usize::MAX]);
    peer.server = FixtureServer::expired();
    let pin = FixtureServer::pin();
    let (_, key) = drive(tls_io::start_tls(
        &mut inbound,
        &frame_pinning(&pin.to_string()),
        &mut |bytes| peer.send(bytes),
    ))
    .expect("the pin takes the expired certificate");
    assert_eq!(key.len(), 270);
    assert_eq!(
        my_warnings(),
        [format!(
            "the server's certificate is past its notAfter; its key {pin} is pinned, \
             so the session goes ahead (RFC 7671 section 5.1)"
        )]
    );
}

// ------------------------------------------------ records the browser opens

/// The browser's AES-GCM in these tests: `remo_tls::web::stand_in`, ring's
/// AES over the framer's own nonce and additional data, as the page hands
/// them to the Web Cryptography API. Each opening is done at once, or held
/// until `gate` opens, or refused, as the browser refuses a record whose
/// tag does not check out.
struct StandIn {
    keys: Vec<ReadKey>,
    gate: Option<Rc<Cell<bool>>>,
    refuse: bool,
}

impl StandIn {
    fn at_once() -> Self {
        Self {
            keys: Vec::new(),
            gate: None,
            refuse: false,
        }
    }

    fn held(gate: &Rc<Cell<bool>>) -> Self {
        Self {
            gate: Some(Rc::clone(gate)),
            ..Self::at_once()
        }
    }

    fn refusing() -> Self {
        Self {
            refuse: true,
            ..Self::at_once()
        }
    }
}

impl Opener for StandIn {
    fn import(&mut self, key: &ReadKey) -> bool {
        self.keys.push(key.clone());
        true
    }

    fn open(&mut self, sealed: &Sealed) -> Option<Opening> {
        let key = self.keys.iter().find(|k| k.id() == sealed.key())?;
        let plain = if self.refuse {
            None
        } else {
            stand_in::open(key, sealed)
        };
        Some(match &self.gate {
            Some(gate) => Box::pin(Held {
                gate: Rc::clone(gate),
                plain,
            }),
            None => Box::pin(std::future::ready(plain)),
        })
    }
}

/// An opening held until its gate opens; the test polls again after it
/// does, so nothing needs waking. It settles once, with `plain`.
struct Held {
    gate: Rc<Cell<bool>>,
    plain: Option<Vec<u8>>,
}

impl Future for Held {
    type Output = Option<Vec<u8>>;

    fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        if self.gate.get() {
            Poll::Ready(self.plain.take())
        } else {
            Poll::Pending
        }
    }
}

/// A session with a server that takes `suite` alone, as a Windows server
/// takes AES-GCM, its queue opening the server's records with `opener` from
/// the first byte of TLS on, as `start_tls` has it, past the handshake and a
/// first PDU, so the session tickets are read and what is counted after is
/// the test's.
fn opening_session(
    server: FixtureServer,
    opener: StandIn,
    cuts: Vec<usize>,
) -> (Tunnel, Inbound, Peer) {
    let traffic = Traffic::default();
    let (tx, mut inbound) = inbound_channel_opening(&traffic, Box::new(opener));
    assert!(inbound.start_opening(), "nothing is queued before TLS");
    let mut tunnel = Tunnel::new(&frame_pinning(&FixtureServer::pin().to_string())).unwrap();
    let mut peer = Peer::with_server(server, tx, cuts);
    handshake(&mut tunnel, &mut inbound, &mut peer);
    peer.write(&pdu(10));
    assert_eq!(read(&mut tunnel, &mut inbound, &mut peer, 10), pdu(10));
    (tunnel, inbound, peer)
}

const AES: [ServerSuite; 4] = [
    ServerSuite::Aes256Gcm13,
    ServerSuite::Aes128Gcm13,
    ServerSuite::Aes256Gcm12,
    ServerSuite::Aes128Gcm12,
];

/// How many records the browser and ring decrypted since `before`.
fn since(before: Decrypted, tunnel: &Tunnel) -> (u64, u64) {
    let after = tunnel.decrypted();
    (
        after.by_browser - before.by_browser,
        after.by_ring - before.by_ring,
    )
}

#[test]
fn a_servers_aes_gcm_records_are_opened_by_the_browser_however_the_proxy_cuts_them() {
    for suite in AES {
        for cuts in [vec![usize::MAX], vec![700], vec![1, 4093]] {
            let (mut tunnel, mut inbound, mut peer) = opening_session(
                FixtureServer::choosing(suite),
                StandIn::at_once(),
                cuts.clone(),
            );
            let before = tunnel.decrypted();
            // Four records: 3 of 16 KiB and the rest.
            let pdu = pdu(60_000);
            peer.write(&pdu);
            let mut got = read(&mut tunnel, &mut inbound, &mut peer, 4);
            got.extend(read(&mut tunnel, &mut inbound, &mut peer, 59_996));
            assert_eq!(got, pdu, "{suite:?} cut {cuts:?}");
            assert_eq!(since(before, &tunnel), (4, 0), "{suite:?} cut {cuts:?}");
        }
    }
}

#[test]
fn a_read_dropped_while_the_browser_is_still_opening_loses_nothing() {
    // The session loop drops a waiting read whenever input wins; one that
    // waits on the browser's openings has taken nothing yet, so the next
    // read finds the chunk and its openings where they were.
    let gate = Rc::new(Cell::new(true));
    let (mut tunnel, mut inbound, mut peer) = opening_session(
        FixtureServer::choosing(ServerSuite::Aes256Gcm13),
        StandIn::held(&gate),
        vec![usize::MAX],
    );
    gate.set(false);
    let before = tunnel.decrypted();
    let pdu = pdu(20_000);
    peer.write(&pdu);
    let first = tls_io::read_exact(&mut inbound, &mut tunnel, pdu.len(), &mut |bytes| {
        peer.send(bytes)
    })
    .now_or_never();
    assert!(
        first.is_none(),
        "the openings are still under way: {first:?}"
    );
    assert!(inbound.buffered() > 0, "the chunk is still in the queue");
    gate.set(true);
    assert_eq!(read(&mut tunnel, &mut inbound, &mut peer, pdu.len()), pdu);
    assert_eq!(since(before, &tunnel), (2, 0));
}

#[test]
fn records_the_browser_refuses_are_decrypted_by_ring() {
    for suite in AES {
        let (mut tunnel, mut inbound, mut peer) = opening_session(
            FixtureServer::choosing(suite),
            StandIn::refusing(),
            vec![700],
        );
        let before = tunnel.decrypted();
        let pdu = pdu(30_000);
        peer.write(&pdu);
        assert_eq!(read(&mut tunnel, &mut inbound, &mut peer, pdu.len()), pdu);
        assert_eq!(since(before, &tunnel), (0, 2), "{suite:?}");
    }
}

#[test]
fn after_a_key_update_the_browser_opens_with_the_next_key() {
    let (mut tunnel, mut inbound, mut peer) = opening_session(
        FixtureServer::choosing(ServerSuite::Aes256Gcm13),
        StandIn::at_once(),
        vec![usize::MAX],
    );
    peer.server
        .request_key_update()
        .expect("TLS 1.3, past the handshake");
    peer.server.write_plain(&pdu(100));
    let both = peer.server.take_outgoing();
    peer.deliver(&both);
    let before = tunnel.decrypted();
    assert_eq!(read(&mut tunnel, &mut inbound, &mut peer, 100), pdu(100));
    // The update opened under the old key; the record after it in the same
    // message was cut under the old key too and is ring's.
    assert_eq!(since(before, &tunnel), (1, 1));
    let before = tunnel.decrypted();
    peer.write(&pdu(200));
    assert_eq!(read(&mut tunnel, &mut inbound, &mut peer, 200), pdu(200));
    assert_eq!(since(before, &tunnel), (1, 0), "the next key's record");
}

#[test]
fn a_chacha20_server_gives_the_browser_nothing_to_open() {
    let (mut tunnel, mut inbound, mut peer) =
        opening_session(FixtureServer::new(), StandIn::at_once(), vec![700]);
    let pdu = pdu(30_000);
    peer.write(&pdu);
    assert_eq!(read(&mut tunnel, &mut inbound, &mut peer, pdu.len()), pdu);
    assert_eq!(tunnel.decrypted(), Decrypted::default());
}

#[test]
fn bytes_queued_before_tls_leave_the_connection_to_ring() {
    let traffic = Traffic::default();
    let (tx, mut inbound) = inbound_channel_opening(&traffic, Box::new(StandIn::at_once()));
    tx.send(WsMessage::Data(vec![22, 3, 3]));
    assert!(!inbound.start_opening());
}
