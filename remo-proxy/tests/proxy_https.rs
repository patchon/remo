//! The optional HTTPS listener (`--tls-cert`/`--tls-key`): serve_https must
//! give the same router, connection info and websocket upgrades as the
//! HTTP path, only wrapped in TLS.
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
use futures_util::SinkExt;
use remo_proxy::{serve_https, tls_acceptor, ConcurrencyLimit};
use remo_tls::{ServerStream, ServerTls};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::Message;

async fn serve_tls(identity: ServerIdentity) -> SocketAddr {
    serve_tls_limited(identity, ConcurrencyLimit::default()).await
}

/// `serve_tls` with the connection ceiling the test wants to reach.
async fn serve_tls_limited(identity: ServerIdentity, connections: ConcurrencyLimit) -> SocketAddr {
    serve_identity(identity.load(), connections).await
}

/// The HTTPS listener on the loopback, serving `identity` however it was
/// loaded.
async fn serve_identity(
    identity: remo_proxy::Identity,
    connections: ConcurrencyLimit,
) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let acceptor = tls_acceptor(identity).unwrap_or_else(|e| panic!("the fixture builds: {e}"));
    tokio::spawn(serve_https(
        listener,
        loopback_router(),
        acceptor,
        connections,
    ));
    addr
}

/// A TLS client that, like a browser after the one-time warning, accepts
/// the self-signed fixture: remo-tls's `--insecure-server-tls`, which
/// takes any certificate from a server that holds its key.
async fn tls_connect(addr: SocketAddr) -> ServerStream<TcpStream> {
    let tcp = TcpStream::connect(addr).await.unwrap();
    ServerTls::insecure()
        .connect("localhost", tcp)
        .await
        .unwrap_or_else(|e| panic!("{e}"))
}

#[tokio::test]
async fn https_serves_the_embedded_index() {
    let addr = serve_tls(rsa_identity()).await;
    let mut tls = tls_connect(addr).await;
    let resp = http_get_over(&mut tls, "/").await;
    assert_eq!(resp.status, 200);
    assert_eq!(
        resp.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn https_serves_every_embedded_route_and_404s_the_rest() {
    let addr = serve_tls(rsa_identity()).await;
    for (path, status) in [
        ("/input.mjs", 200),
        ("/pkg/rdp_wasm.js", 200),
        ("/pkg/rdp_wasm_bg.wasm", 200),
        ("/nope", 404),
    ] {
        let mut tls = tls_connect(addr).await;
        assert_eq!(http_get_over(&mut tls, path).await.status, status, "{path}");
    }
}

#[tokio::test]
async fn https_works_with_an_ec_identity_too() {
    let addr = serve_tls(ec_identity()).await;
    let mut tls = tls_connect(addr).await;
    assert_eq!(http_get_over(&mut tls, "/").await.status, 200);
}

/// T2.5 of the proxy TLS design: the listener speaks TLS 1.3, which OpenSSL
/// under native-tls's `mozilla_intermediate` configuration did not, and
/// Secure Transport on a Mac never could. The client offers TLS 1.3 alone
/// and trusts the fixture as its own root, the way a browser that has been
/// told to trust it does.
#[tokio::test]
async fn the_listener_speaks_tls13_to_a_client_that_offers_nothing_else() {
    let addr = serve_tls(rsa_identity()).await;
    let tcp = TcpStream::connect(addr).await.unwrap();
    let mut tls = fixture_client(&[&rustls::version::TLS13])
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .unwrap_or_else(|e| panic!("no TLS 1.3 handshake: {e}"));
    assert_eq!(
        tls.get_ref().1.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
    assert_eq!(http_get_over(&mut tls, "/").await.status, 200);
}

/// The design's `load_identity`: the chain file gives every CERTIFICATE
/// block, leaf first, and the listener sends them all, in that order, as its
/// Certificate message's certificate_list (RFC 8446 section 4.4.2), so a
/// certificate a CA issued through an intermediate reaches the browser with
/// its intermediate. What the second block is does not matter to a server,
/// which sends the chain it is given, nor to this client, which trusts the
/// leaf as its own root.
#[tokio::test]
async fn the_listener_serves_every_certificate_of_its_chain() {
    let leaf = std::fs::read(fixture("rsa-cert.pem")).unwrap();
    let next = std::fs::read(fixture("ec-cert.pem")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let chain = dir.path().join("chain.pem");
    std::fs::write(&chain, [leaf.as_slice(), next.as_slice()].concat()).unwrap();
    let identity = remo_proxy::load_identity(&chain, &fixture("rsa-key.pem"))
        .unwrap_or_else(|e| panic!("a chain of two loads: {e}"));
    let addr = serve_identity(identity, ConcurrencyLimit::default()).await;

    let tcp = TcpStream::connect(addr).await.unwrap();
    let tls = fixture_client(&[&rustls::version::TLS13])
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .unwrap_or_else(|e| panic!("no handshake: {e}"));
    let served = tls.get_ref().1.peer_certificates().unwrap().to_vec();
    let expected = [leaf, next].map(|pem| CertificateDer::from_pem_slice(&pem).unwrap());
    assert_eq!(served, expected);
}

/// PRX-10: the listener takes no part in ALPN, since both listeners serve
/// HTTP/1.1 alone. A browser offers h2 first, and a protocol the server
/// selects "SHALL be definitive for the connection" (RFC 7301 section 3.2):
/// a listener that chose h2 would have the browser speak HTTP/2 to a
/// connection hyper reads as HTTP/1.1. With nothing chosen the browser
/// speaks HTTP/1.1, and is answered.
#[tokio::test]
async fn the_listener_selects_no_alpn_protocol_so_the_client_speaks_http1() {
    let addr = serve_tls(rsa_identity()).await;
    let mut config = fixture_config(&[&rustls::version::TLS13, &rustls::version::TLS12]);
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let tcp = TcpStream::connect(addr).await.unwrap();
    let mut tls = TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .unwrap_or_else(|e| panic!("no handshake: {e}"));
    assert_eq!(tls.get_ref().1.alpn_protocol(), None);
    assert_eq!(http_get_over(&mut tls, "/").await.status, 200);
}

/// T2.7 (decision 8): a key in PKCS#1 or SEC1, the encodings OpenSSL's
/// `-traditional` writes, serves as its PKCS#8 form does.
#[tokio::test]
async fn https_serves_with_a_pkcs1_or_a_sec1_key() {
    for identity in [
        ServerIdentity {
            cert: "rsa-cert.pem",
            key: "rsa-key-pkcs1.pem",
        },
        ServerIdentity {
            cert: "ec-cert.pem",
            key: "ec-key-sec1.pem",
        },
    ] {
        let addr = serve_tls(identity).await;
        let mut tls = tls_connect(addr).await;
        assert_eq!(
            http_get_over(&mut tls, "/").await.status,
            200,
            "{identity:?}"
        );
    }
}

#[tokio::test]
async fn https_upgrades_websockets_and_relays_a_session() {
    let addr = serve_tls(rsa_identity()).await;
    let (target, listener) = target_listener().await;
    let tls = tls_connect(addr).await;
    let request = ws_request(addr, &format!("target={target}"), Some(&own_origin(addr)));
    let (mut ws, _) = tokio_tungstenite::client_async(request, tls).await.unwrap();
    ws.send(Message::Binary(connection_request(1).into()))
        .await
        .unwrap();
    let (mut srv, _) = listener.accept().await.unwrap();
    let cr = read_tpkt(&mut srv).await;
    assert_eq!(cr, connection_request(1));
    srv.write_all(&plain_connection_confirm()).await.unwrap();
    // The step that says where the relay connected and the policy frame
    // first, over the listener's TLS like everything else, then what the
    // target wrote.
    match futures_util::StreamExt::next(&mut ws).await {
        Some(Ok(Message::Text(step))) => assert!(
            step.starts_with(&format!("STEP: connected to {target} in ")),
            "{step}"
        ),
        other => panic!("expected the connected step, got {other:?}"),
    }
    match futures_util::StreamExt::next(&mut ws).await {
        Some(Ok(Message::Binary(frame))) => {
            remo_tls::PolicyFrame::parse(&frame).expect("the policy frame");
        }
        other => panic!("expected the policy frame, got {other:?}"),
    }
    match futures_util::StreamExt::next(&mut ws).await {
        Some(Ok(Message::Binary(cc))) => assert_eq!(cc, plain_connection_confirm()),
        other => panic!("expected the CC, got {other:?}"),
    }
    ws.send(Message::Binary(b"over tls".to_vec().into()))
        .await
        .unwrap();
    let mut got = [0u8; 8];
    srv.read_exact(&mut got).await.unwrap();
    assert_eq!(&got, b"over tls");
}

#[tokio::test]
async fn https_reports_a_missing_target_the_same_way_as_http() {
    let addr = serve_tls(rsa_identity()).await;
    let tls = tls_connect(addr).await;
    let (mut ws, _) =
        tokio_tungstenite::client_async(ws_request(addr, "", Some(&own_origin(addr))), tls)
            .await
            .unwrap();
    match futures_util::StreamExt::next(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => {
            assert_eq!(
                frame.code,
                tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::Policy
            );
            assert_eq!(frame.reason, "missing target");
        }
        other => panic!("expected a Close frame, got {other:?}"),
    }
}

#[tokio::test]
async fn a_closing_handshake_over_tls_ends_with_the_listeners_close_notify() {
    // Q3-03 (docs/audit/2026-11-06-release-review/): after the closing
    // handshake R4-01 completes, the relay let the connection go with no
    // TLS close_notify before the TCP end, which RFC 8446 6.1 makes a MUST
    // of a party closing its write side, and RFC 6455 7.1.1 asks that the
    // TLS session be closed cleanly with the TCP connection. The client
    // read a truncation where it should read the end. tokio-rustls's own
    // client, which reports one from the other.
    let addr = serve_tls(rsa_identity()).await;
    let tcp = TcpStream::connect(addr).await.unwrap();
    let tls = fixture_client(&[&rustls::version::TLS13])
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .unwrap_or_else(|e| panic!("no handshake: {e}"));
    let (mut ws, _) =
        tokio_tungstenite::client_async(ws_request(addr, "", Some(&own_origin(addr))), tls)
            .await
            .unwrap();
    match futures_util::StreamExt::next(&mut ws).await {
        Some(Ok(Message::Close(Some(frame)))) => assert_eq!(frame.reason, "missing target"),
        other => panic!("expected a Close frame, got {other:?}"),
    }
    // Reading on answers the close, as a browser does, and then reads the
    // stream to its end.
    let mut end = None;
    while let Some(item) = futures_util::StreamExt::next(&mut ws).await {
        if let Err(e) = item {
            end = Some(e.to_string());
            break;
        }
    }
    assert_eq!(end, None, "the TLS session did not end cleanly");
}

#[tokio::test]
async fn a_browser_whose_tls_connection_ends_without_a_close_is_said_to_have_ended() {
    // R2-16 (docs/audit/2026-11-06-release-review/): a browser that leaves
    // with no close frame, its TCP connection ended in order, reaches the
    // relay on this listener as TLS's end without its close_notify, an I/O
    // error (RFC 8446 6.1 allows the end so), where on the plain listener
    // it is the end of the stream. Its close line said the browser's side
    // had failed; it says it ended, with no close frame, as on the plain
    // listener (`a_browser_whose_connection_ends_without_a_close_is_said_to_
    // have_ended` in proxy_relay.rs).
    captured_log::watch_this_thread();
    let sessions = ConcurrencyLimit::new(1);
    let router = remo_proxy::build_router(
        None,
        loopback_policy(),
        remo_proxy::OriginPolicy::default(),
        remo_proxy::SessionLimits {
            sessions: sessions.clone(),
            ..Default::default()
        },
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let acceptor = tls_acceptor(rsa_identity().load()).unwrap();
    tokio::spawn(serve_https(
        listener,
        router,
        acceptor,
        ConcurrencyLimit::default(),
    ));
    let (target, targets) = target_listener().await;
    // tokio-rustls's own client, which sends no close_notify when dropped.
    let tcp = TcpStream::connect(addr).await.unwrap();
    let tls = fixture_client(&[&rustls::version::TLS13])
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .unwrap_or_else(|e| panic!("no handshake: {e}"));
    let request = ws_request(addr, &format!("target={target}"), Some(&own_origin(addr)));
    let (mut ws, _) = tokio_tungstenite::client_async(request, tls).await.unwrap();
    let _srv = targets.accept().await.unwrap();
    // The step and the policy frame read, so that nothing is left unread
    // when the client goes, which would make its end a reset.
    for _ in 0..2 {
        assert!(
            matches!(
                futures_util::StreamExt::next(&mut ws).await,
                Some(Ok(Message::Text(_) | Message::Binary(_)))
            ),
            "the step and the policy frame"
        );
    }
    drop(ws);
    let released = within_real(REAL_PATIENCE, sessions.acquire()).await;
    assert!(matches!(released, Ok(Some(_))), "the session never ended");
    let closed: Vec<String> = captured_log::lines_of_this_thread()
        .into_iter()
        .filter(|line| line.contains("session closed: ") && line.contains(&target.to_string()))
        .collect();
    assert_eq!(closed.len(), 1, "{closed:#?}");
    assert!(
        closed[0].contains(" (browser side ended, no close frame, "),
        "{}",
        closed[0]
    );
}

/// A single fatal TLS alert record (RFC 8446 sections 5.1 and 6): content
/// type 21, a legacy version of 3.x, a length of two, then the level, 2 for
/// fatal, and the description.
fn is_one_fatal_alert(bytes: &[u8]) -> bool {
    matches!(bytes, [0x15, 0x03, _, 0x00, 0x02, 0x02, _])
}

/// Plaintext HTTP sent to the HTTPS listener gets no HTTP back. The
/// handshake fails on the first bytes, since 'G' is no TLS content type,
/// and the socket closes at once, well before the handshake deadline would
/// have closed it, having carried at most the one fatal alert rustls sends
/// with its refusal. Changed on purpose from "nothing at all" with the
/// listener's move to rustls, and from a request padded past the record
/// length its first bytes announce, which Secure Transport waited out
/// (MAC-07). The client does not shut its side: hyper drops a half-closed
/// connection without answering, and the answer is what this test is here
/// to see never comes.
#[tokio::test]
async fn plaintext_http_on_the_https_listener_is_dropped() {
    let addr = serve_tls(rsa_identity()).await;
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    tcp.write_all(b"GET / HTTP/1.1\r\nHost: test\r\n\r\n")
        .await
        .unwrap();
    let mut back = Vec::new();
    // A third of the 30 s handshake deadline (`TLS_HANDSHAKE_TIMEOUT`),
    // written here rather than read from the proxy: a close inside it can
    // only be the refusal's.
    let read = tokio::time::timeout(Duration::from_secs(10), tcp.read_to_end(&mut back))
        .await
        .expect("dropped for the failed handshake, not at the deadline");
    if let Err(e) = read {
        assert_eq!(e.kind(), std::io::ErrorKind::ConnectionReset, "{e}");
    }
    assert!(
        back.is_empty() || is_one_fatal_alert(&back),
        "got {} bytes back on a failed handshake: {back:?}",
        back.len()
    );
}

#[tokio::test]
async fn the_listener_keeps_accepting_after_a_failed_handshake() {
    let addr = serve_tls(rsa_identity()).await;
    let mut bad = TcpStream::connect(addr).await.unwrap();
    bad.write_all(b"junk").await.unwrap();
    drop(bad);
    let mut tls = tls_connect(addr).await;
    assert_eq!(http_get_over(&mut tls, "/").await.status, 200);
}

/// A client of the listener that trusts the fixture as its own root and
/// offers `versions` alone.
fn fixture_client(versions: &[&'static rustls::SupportedProtocolVersion]) -> TlsConnector {
    TlsConnector::from(Arc::new(fixture_config(versions)))
}

/// `fixture_client`'s configuration, for a test that changes it.
fn fixture_config(versions: &[&'static rustls::SupportedProtocolVersion]) -> rustls::ClientConfig {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(
        CertificateDer::pem_file_iter(fixture("rsa-cert.pem"))
            .unwrap()
            .map(Result::unwrap),
    );
    rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(versions)
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth()
}

/// A TLS connection to probe the listener with, with `probe` written over it
/// and the clock paused, so the listener's request deadline is reached
/// without waiting for it. The handshake runs on the real clock: its round
/// trips cross loopback, and paused before them the clock leapt to the
/// listener's 30 s handshake deadline mid-handshake (MAC-05). Paused after
/// them, with the test's patience `assert_closed_within`'s real time, the
/// deadline under test is the one timer the paused clock can reach, and the
/// clock's reading once the connection has closed is how long it was.
///
/// "After them" has to mean after the listener's end of the handshake as
/// well as the client's, and the client offers TLS 1.2 alone for that. In
/// TLS 1.2 the server's Finished is the handshake's last message (RFC 5246
/// section 7.3), so a client that has it knows the listener is done and has
/// armed its request deadline. In TLS 1.3 the client's Finished is the last
/// (RFC 8446 section 2), and the listener reads it one loopback crossing
/// after the client is done: paused then, the clock leapt to the handshake
/// deadline while the Finished was in flight, and the request deadline was
/// armed only after that, closing the connection 57 to 59 s after the pause
/// (seen on testhost when the listener moved to rustls, which speaks TLS 1.3).
async fn paused_tls_connection(
    probe: &[u8],
) -> (tokio_rustls::client::TlsStream<TcpStream>, PausedClock) {
    let addr = serve_tls(rsa_identity()).await;
    let tcp = TcpStream::connect(addr).await.unwrap();
    let mut tls = fixture_client(&[&rustls::version::TLS12])
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .unwrap_or_else(|e| panic!("no TLS 1.2 handshake: {e}"));
    tls.write_all(probe).await.unwrap();
    (tls, PausedClock::pause())
}

#[tokio::test]
async fn https_listener_drops_client_that_sends_no_request() {
    // PRX-10: the deadline is the hyper builder's, so it has to be set on
    // this listener too; the handshake here succeeds, only the request
    // never arrives.
    let (mut tls, clock) = paused_tls_connection(b"GET / HTTP/1.1\r\n").await;
    assert_closed_within(
        &mut tls,
        &clock,
        REQUEST_HEAD_DEADLINE,
        "half a request line",
    )
    .await;
}

#[tokio::test]
async fn https_listener_drops_client_that_says_nothing_after_the_handshake() {
    let (mut tls, clock) = paused_tls_connection(b"").await;
    assert_closed_within(&mut tls, &clock, REQUEST_HEAD_DEADLINE, "silent connection").await;
}

#[tokio::test]
async fn https_listener_drops_client_that_sends_an_h2_preface_prefix() {
    // PRX-10: the same probes as on the HTTP listener, which reaches this
    // one through TLS just as well.
    let (mut tls, clock) = paused_tls_connection(&H2_PREFACE[..3]).await;
    assert_closed_within(&mut tls, &clock, REQUEST_HEAD_DEADLINE, "h2 preface prefix").await;
}

#[tokio::test]
async fn https_listener_drops_client_that_sends_the_whole_h2_preface() {
    let (mut tls, clock) = paused_tls_connection(H2_PREFACE).await;
    assert_closed_within(&mut tls, &clock, REQUEST_HEAD_DEADLINE, "h2 preface").await;
}

#[tokio::test]
async fn serve_https_drops_client_that_never_starts_tls() {
    // Paused once the connection is up, and waited for in real time, so the
    // one timer the paused clock can reach is the listener's handshake
    // deadline (MAC-06): a 60 s timer of the test's own on the paused clock
    // was reached first, before the listener had even accepted.
    let addr = serve_tls(rsa_identity()).await;
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    let clock = PausedClock::pause();
    let mut buf = [0u8; 16];
    let read = within_real(REAL_PATIENCE, tcp.read(&mut buf)).await;
    match read.expect("the handshake timeout closes the socket") {
        Ok(0) => {}
        Ok(n) => panic!("got {n} bytes without a handshake"),
        Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::ConnectionReset, "{e}"),
    }
    clock.assert_within(LISTENER_HANDSHAKE_DEADLINE, "no ClientHello");
}

// ------------------------------------------------------------- connection limit

#[tokio::test]
async fn https_stops_accepting_past_the_connection_limit() {
    // PRX-05: a connection that opens TCP and never says anything costs a
    // task, an fd and a TLS context. With the ceiling at one, the
    // second connection waits in the kernel's backlog instead.
    let addr = serve_tls_limited(rsa_identity(), ConcurrencyLimit::new(1)).await;
    let held = tls_connect(addr).await;
    let second = tokio::time::timeout(Duration::from_millis(300), tls_connect(addr)).await;
    assert!(
        second.is_err(),
        "a second connection was accepted past the ceiling"
    );
    drop(held);
    // The waiting connection was dropped by its timeout; the freed slot lets
    // a new one through.
    let mut tls = tokio::time::timeout(Duration::from_secs(5), tls_connect(addr))
        .await
        .expect("the slot was never freed");
    assert_eq!(http_get_over(&mut tls, "/").await.status, 200);
}
