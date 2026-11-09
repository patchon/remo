//! `web::Client`, the browser's TLS client, against rustls servers on
//! aws-lc-rs over an in-memory pipe, held to what the native client does:
//! the same suites and versions, the same refusals in the same words, the
//! same answer about the server's key, and the sans-I/O surface the wasm's
//! transport drives: feed, take_outgoing, write_plain, read_plain, close.
//!
//! The behaviour tests the two clients share (`chain`, `impostors`,
//! `insecure`, `refusals`, `server_name`, `signature_schemes`, `stream`,
//! `key_exchange`) run against this client through `common`'s `both!`, so
//! nothing here repeats one of their halves. `both_refuse_alike` stays
//! because it asserts word-for-word equality of the two clients' messages,
//! which no `both!` test does: each of those holds both clients to the same
//! words, and this holds them to each other.

mod common;

use common::hello::client_hello;
use common::{
    assert_server_saw_alert, cert, certified, fixture, frame, handshake, pinned, web_handshake,
    web_refusal, FakeServer, Via, WebOutcome, WebPipe, BOTH, CERT_PIN, LEAF_PIN,
};
use remo_tls::{web, ConnectError, PolicyKind, ServerTls};
use rustls::crypto::aws_lc_rs::cipher_suite as aws;
use rustls::{SupportedCipherSuite, SupportedProtocolVersion};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;

/// `server_cert.der` from its holder.
fn server() -> Arc<FakeServer> {
    FakeServer::new(certified("server_cert.der", "server_key_pkcs8.der"))
}

/// The pinned client against `acceptor`, which presents `server_cert.der`.
async fn pinned_against(acceptor: TlsAcceptor) -> WebOutcome {
    web_handshake(frame(&pinned(), "127.0.0.1"), acceptor).await
}

/// Both ends of a handshake that completed.
fn connected(outcome: WebOutcome) -> (WebPipe, TlsStream<DuplexStream>) {
    let client = match outcome.client {
        Ok(pipe) => pipe,
        Err(e) => panic!("the handshake failed: {e}"),
    };
    let server = outcome.server.expect("the server completed it too");
    (client, server)
}

// ------------------------------------------------------- suites and versions

/// What the handshake settles on when the server offers `suite` alone over
/// `version` alone.
async fn suite_alone(
    suite: SupportedCipherSuite,
    version: &'static SupportedProtocolVersion,
) -> remo_tls::Negotiated {
    let outcome = pinned_against(server().acceptor_offering(&[suite], &[version])).await;
    let (pipe, _server) = connected(outcome);
    pipe.client.negotiated()
}

#[tokio::test]
async fn every_tls13_suite_is_taken_when_the_server_offers_it_alone() {
    for (suite, name) in [
        (
            aws::TLS13_CHACHA20_POLY1305_SHA256,
            "TLS13_CHACHA20_POLY1305_SHA256",
        ),
        (aws::TLS13_AES_256_GCM_SHA384, "TLS13_AES_256_GCM_SHA384"),
        (aws::TLS13_AES_128_GCM_SHA256, "TLS13_AES_128_GCM_SHA256"),
    ] {
        let negotiated = suite_alone(suite, &rustls::version::TLS13).await;
        assert_eq!(negotiated.version, "TLSv1_3");
        assert_eq!(negotiated.suite, name);
        assert_eq!(negotiated.group, "X25519MLKEM768");
    }
}

/// The three RSA suites, with the RSA fixture. No fixture here signs with
/// ECDSA (both keys are RSA-2048), so the three ECDSA suites are shown
/// offered below and not completed.
#[tokio::test]
async fn every_tls12_rsa_suite_is_taken_when_the_server_offers_it_alone() {
    for (suite, name) in [
        (
            aws::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
            "TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256",
        ),
        (
            aws::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
            "TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384",
        ),
        (
            aws::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
            "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256",
        ),
    ] {
        let negotiated = suite_alone(suite, &rustls::version::TLS12).await;
        assert_eq!(negotiated.version, "TLSv1_2");
        assert_eq!(negotiated.suite, name);
        // The hybrid is TLS 1.3's alone (RFC 10024), so TLS 1.2 takes the
        // next group.
        assert_eq!(negotiated.group, "X25519");
    }
}

/// The design's nine suites, in its order, ChaCha20 first under each
/// version and ECDSA before RSA within each AEAD: what the ClientHello
/// carries, by IANA code point, which is how the three ECDSA suites are
/// covered without a fixture that signs with ECDSA. rustls appends the
/// TLS_EMPTY_RENEGOTIATION_INFO_SCSV marker (RFC 5746 section 3.3), which
/// is not a suite.
#[test]
fn the_client_hello_offers_the_nine_suites_in_the_designs_order() {
    let mut client = web::Client::new(&frame(&pinned(), "127.0.0.1")).unwrap();
    let hello = client_hello(&client.take_outgoing());
    let suites: Vec<u16> = hello
        .cipher_suites
        .into_iter()
        .filter(|suite| *suite != 0x00FF)
        .collect();
    assert_eq!(
        suites,
        [
            0x1303, // TLS_CHACHA20_POLY1305_SHA256
            0x1302, // TLS_AES_256_GCM_SHA384
            0x1301, // TLS_AES_128_GCM_SHA256
            0xCCA9, // TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256
            0xCCA8, // TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256
            0xC02C, // TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384
            0xC030, // TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384
            0xC02B, // TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256
            0xC02F, // TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256
        ]
    );
}

/// The S3 decision: a server offering every suite takes ChaCha20, under
/// both versions. A rustls server honours the client's order unless told
/// not to, so this is the order the client sent.
#[tokio::test]
async fn chacha20_is_taken_first_from_a_server_offering_every_suite() {
    let (pipe, _server) =
        connected(pinned_against(server().acceptor(&[&rustls::version::TLS13])).await);
    assert_eq!(
        pipe.client.negotiated().suite,
        "TLS13_CHACHA20_POLY1305_SHA256"
    );
    let (pipe, _server) =
        connected(pinned_against(server().acceptor(&[&rustls::version::TLS12])).await);
    assert_eq!(
        pipe.client.negotiated().suite,
        "TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256"
    );
}

#[tokio::test]
async fn negotiated_reads_the_version_the_suite_and_the_group() {
    let (pipe, _server) = connected(pinned_against(server().acceptor(BOTH)).await);
    assert_eq!(
        pipe.client.negotiated().to_string(),
        "TLSv1_3, TLS13_CHACHA20_POLY1305_SHA256, X25519MLKEM768"
    );
}

// ------------------------------------------------------- what the client says

/// The key CredSSP binds to (MS-CSSP 3.1.5) is the leaf's `subjectPublicKey`
/// by the one walker, `remo_spki`, so the wasm's `start_tls` hands core
/// what the native transport hands it. Before the certificate has arrived
/// there is none.
#[tokio::test]
async fn the_peer_key_is_the_servers_subject_public_key() {
    let fresh = web::Client::new(&frame(&pinned(), "127.0.0.1")).unwrap();
    assert_eq!(fresh.peer_spki(), None);

    let (pipe, _server) = connected(pinned_against(server().acceptor(BOTH)).await);
    let expected = remo_spki::subject_public_key(cert("server_cert.der").as_ref());
    assert!(expected.is_some());
    assert_eq!(pipe.client.peer_spki(), expected);
}

#[test]
fn kind_and_name_are_the_frames() {
    let client = web::Client::new(&frame(&ServerTls::insecure(), "localhost")).unwrap();
    assert_eq!(client.kind(), PolicyKind::Insecure);
    assert!(client.is_handshaking());
    let shown = format!("{client:?}");
    assert!(
        shown.contains("localhost") && shown.contains("Insecure"),
        "{shown}"
    );

    let client = web::Client::new(&frame(&pinned(), "127.0.0.1")).unwrap();
    assert_eq!(client.kind(), PolicyKind::Pins);
    assert!(format!("{client:?}").contains("127.0.0.1"));
}

// ------------------------------------------------------------------- refusals

/// A frame the reader refuses never reaches rustls: it is the configuration
/// that is wrong, in the reader's words.
#[test]
fn a_frame_the_reader_refuses_is_a_configuration_error() {
    for bytes in [&b""[..], b"\x03\x00\x00\x13", b"rrpf\x02"] {
        match web::Client::new(bytes) {
            Err(ConnectError::Config(message)) => {
                assert!(message.starts_with("policy frame: "), "{message}");
            }
            other => panic!("{other:?}"),
        }
    }
}

/// The same refusal from both clients, word for word: the same verifier
/// refuses, and both wrap rustls's error the way tokio-rustls does. Three
/// refusals: a certificate without its key (the impostor), a key no pin
/// names, and gnome-remote-desktop's self-signed CA:TRUE certificate given
/// as its own root, whose message carries the pin to use instead.
async fn both_refuse_alike(policy: ServerTls, cert: &str, key: &str, expected: &str) {
    let native = handshake(
        Via::Native,
        &policy,
        "127.0.0.1",
        FakeServer::new(certified(cert, key)).acceptor(BOTH),
    )
    .await;
    let native_message = common::refusal(&native);
    assert_server_saw_alert(&native.server);

    let web = web_handshake(
        frame(&policy, "127.0.0.1"),
        FakeServer::new(certified(cert, key)).acceptor(BOTH),
    )
    .await;
    let web_message = web_refusal(&web);
    assert_server_saw_alert(&web.server);

    assert!(web_message.contains(expected), "{web_message}");
    assert_eq!(web_message, native_message);
}

#[tokio::test]
async fn a_certificate_without_its_key_is_refused_in_the_native_clients_words() {
    both_refuse_alike(
        pinned(),
        "server_cert.der",
        "server_leaf_key_pkcs8.der",
        "BadSignature",
    )
    .await;
}

#[tokio::test]
async fn a_key_no_pin_names_is_refused_in_the_native_clients_words() {
    both_refuse_alike(
        ServerTls::pinning(&[LEAF_PIN.to_string()]).unwrap(),
        "server_cert.der",
        "server_key_pkcs8.der",
        &format!("the server's key is {CERT_PIN}, which no --server-pin names"),
    )
    .await;
}

#[tokio::test]
async fn a_self_signed_ca_given_as_its_own_root_is_refused_in_the_native_clients_words() {
    both_refuse_alike(
        ServerTls::verifying(&[fixture("grd_shaped_cert.pem")]).unwrap(),
        "grd_shaped_cert.pem",
        "server_key_pkcs8.der",
        &format!("CaUsedAsEndEntity)); the server's key is {CERT_PIN}, and if you have checked that it is your server's, --server-pin {CERT_PIN} trusts it"),
    )
    .await;
}

// ------------------------------------------------------------ bytes both ways

/// MS-RDPBCGR 2.2.1, RFC 1006 section 6: a TPKT carries at most 65,535
/// bytes, and one is written whole, where rustls's 64 KiB buffer limit
/// would have left 1,535 of them behind.
#[tokio::test]
async fn a_pdu_of_65535_bytes_is_written_whole_and_read_whole() {
    let (mut pipe, mut server) = connected(pinned_against(server().acceptor(BOTH)).await);
    let pdu: Vec<u8> = (0..65_535u32).map(|i| (i % 251) as u8).collect();
    pipe.send(&pdu).await.unwrap();
    let mut got = vec![0u8; pdu.len()];
    server.read_exact(&mut got).await.unwrap();
    assert_eq!(got, pdu);
}

/// One WebSocket message can carry a whole PDU's records, four of 16 KiB.
/// rustls holds 16 KiB of decrypted plaintext and refuses to read more
/// until it is taken, so a feed of all four at once has to drain as it
/// goes; what it drained is read afterwards, whole and in order, and a
/// close_notify behind them is seen. Bytes after the close_notify are
/// dropped, as rustls drops them, rather than looped over for ever.
#[tokio::test]
async fn one_feed_of_four_records_yields_all_of_their_plaintext() {
    let (mut pipe, mut server) = connected(pinned_against(server().acceptor(BOTH)).await);
    let data: Vec<u8> = (0..64 * 1024u32).map(|i| (i % 253) as u8).collect();
    server.write_all(&data).await.unwrap();
    server.shutdown().await.unwrap();
    drop(server);

    let mut records = pipe.drain_pipe().await;
    assert!(
        records.len() > data.len(),
        "four records and a close_notify"
    );
    records.extend_from_slice(b"after the close_notify");
    pipe.client.feed(&records).unwrap();

    let mut got = Vec::new();
    assert_eq!(pipe.client.read_plain(&mut got), data.len());
    assert_eq!(got, data);
    assert!(pipe.client.peer_closed());
    assert_eq!(pipe.client.read_plain(&mut got), 0);
}

/// The server reads the client's close_notify as a clean end of the stream
/// (RFC 8446 section 6.1): `Ok(0)`, where a pipe dropped without one is an
/// error (`UnexpectedEof`).
#[tokio::test]
async fn close_notify_reaches_the_server() {
    let (mut pipe, mut server) = connected(pinned_against(server().acceptor(BOTH)).await);
    pipe.close().await.unwrap();
    let mut buf = [0u8; 16];
    assert!(matches!(server.read(&mut buf).await, Ok(0)));

    let (pipe, mut server) = connected(pinned_against(self::server().acceptor(BOTH)).await);
    drop(pipe);
    let err = server.read(&mut buf).await.unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::UnexpectedEof);
}

/// Nothing is encrypted after the close_notify (RFC 8446 section 6.1: no
/// data after it): rustls's writer would keep making records, so the
/// client refuses the write and queues nothing (PX-36).
#[tokio::test]
async fn nothing_is_written_after_close() {
    let (mut pipe, _server) = connected(pinned_against(server().acceptor(BOTH)).await);
    pipe.client.close();
    assert!(!pipe.client.take_outgoing().is_empty(), "the close_notify");
    let err = pipe.client.write_plain(b"after close").unwrap_err();
    assert!(err.to_string().contains("closed"), "{err}");
    assert!(pipe.client.take_outgoing().is_empty());
}

/// Plaintext from the server reaches `read_plain` as it is fed, and a
/// client that was never fed anything has nothing.
#[tokio::test]
async fn plaintext_from_the_server_is_read_as_it_is_fed() {
    let (mut pipe, mut server) = connected(pinned_against(server().acceptor(BOTH)).await);
    let mut nothing = Vec::new();
    assert_eq!(pipe.client.read_plain(&mut nothing), 0);
    server.write_all(b"first").await.unwrap();
    server.flush().await.unwrap();
    assert_eq!(pipe.recv(5).await.unwrap(), b"first");
    server.write_all(b"second").await.unwrap();
    server.flush().await.unwrap();
    assert_eq!(pipe.recv(6).await.unwrap(), b"second");
    assert!(!pipe.client.peer_closed());
}

// ---- what the client logs, and what it reads ----------------------------------

/// Every `[tls]` record, with the thread that wrote it (the tests run in
/// parallel threads; a tokio test's body runs on its own).
static LINES: std::sync::Mutex<Vec<(std::thread::ThreadId, String)>> =
    std::sync::Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        let text = record.args().to_string();
        if text.starts_with("[tls]") {
            LINES
                .lock()
                .unwrap()
                .push((std::thread::current().id(), text));
        }
    }

    fn flush(&self) {}
}

fn this_threads(needle: &str) -> Vec<String> {
    let thread = std::thread::current().id();
    LINES
        .lock()
        .unwrap()
        .iter()
        .filter(|(t, text)| *t == thread && text.contains(needle))
        .map(|(_, text)| text.clone())
        .collect()
}

/// The two lines the web client writes when its handshake completes, once,
/// with what was negotiated (CLAUDE.md, remo-tls: the card's Details
/// shows them), and the plaintext the server then sends read back through
/// `read_plain`. cargo-mutants found both unasserted (2026-10-30): a client
/// that announced nothing, or announced while still handshaking, and one
/// whose drain moved nothing, all lived.
#[tokio::test]
async fn the_handshake_is_announced_once_when_done_and_plaintext_reads_back() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        static CAPTURE: Capture = Capture;
        log::set_logger(&CAPTURE).expect("no other logger in this binary");
        log::set_max_level(log::LevelFilter::Trace);
    });
    let server = FakeServer::new(certified("server_cert.der", "server_key_pkcs8.der"));
    let outcome = web_handshake(frame(&pinned(), "127.0.0.1"), server.acceptor(BOTH)).await;
    let mut pipe = outcome.client.expect("the handshake");
    let mut tls = outcome.server.expect("the server side");
    let done = this_threads("[tls] handshake done, negotiated ");
    assert_eq!(done.len(), 1, "{done:?}");
    assert!(done[0].contains("TLS"), "names the version: {done:?}");
    assert_eq!(this_threads("[tls] certificate accepted: ").len(), 1);
    tls.write_all(b"from the server").await.unwrap();
    tls.flush().await.unwrap();
    let got = pipe.recv(15).await.expect("plaintext");
    assert_eq!(got, b"from the server");
    assert_eq!(
        this_threads("[tls] handshake done, negotiated ").len(),
        1,
        "said once, not again for data"
    );
}
