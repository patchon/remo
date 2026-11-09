//! What a connection tells its frontend, so that the log lines about a
//! session are the frontend's, naming the session, rather than the
//! verifier's, naming nothing: whether RFC 7671 section 5.1's warning is
//! due and that its name rule holds, what the handshake settled on, and the
//! server's key, from both clients. And that a native connection can run
//! from a task of a multi-threaded runtime, which the proxy needed while it
//! dialed the server itself.
//!
//! `expired_cert.pem` is self-signed from `server_key_pkcs8.der`, so its pin
//! is [`CERT_PIN`], and its dates are long past, with OpenSSL 3.4 or later:
//!
//! ```text
//! openssl req -x509 -new -key server_key_pkcs8.der -keyform DER -config /dev/null \
//!     -subj /CN=remo-test-expired -addext basicConstraints=critical,CA:FALSE \
//!     -not_before 20200101000000Z -not_after 20210101000000Z -out expired_cert.pem
//! ```

#[macro_use]
mod common;

use common::{
    cert, certified, certified_chain, fixture, handshake, handshake_native, pinned, Connected,
    FakeServer, Sni, Via, BOTH, CERT_PIN,
};
use remo_tls::{ServerStream, ServerTls};
use rustls::SupportedProtocolVersion;
use tokio::io::DuplexStream;

/// What `policy`, through `via`'s client, gets from a server presenting
/// `cert` with its own key.
async fn connected(
    via: Via,
    policy: &ServerTls,
    cert: &str,
    versions: &[&'static SupportedProtocolVersion],
) -> Connected {
    let server = FakeServer::new(certified(cert, "server_key_pkcs8.der"));
    let outcome = handshake(via, policy, "127.0.0.1", server.acceptor(versions)).await;
    match outcome.client {
        Ok(connected) => connected,
        Err(e) => panic!("{via:?}: the handshake failed: {e}"),
    }
}

both!(
    /// RFC 7671 section 5.1: with a pin, "the expiration date of the server
    /// certificate MUST be ignored", and each frontend logs that it did. The
    /// connection says so, with the key that was pinned.
    a_pinned_certificate_past_its_not_after_says_so,
    |via| {
        let connected = connected(via, &pinned(), "expired_cert.pem", BOTH).await;
        assert_eq!(connected.pinned_past_not_after, CERT_PIN.parse().ok());
    }
);

both!(a_pinned_certificate_within_its_dates_does_not, |via| {
    let connected = connected(via, &pinned(), "server_cert.der", BOTH).await;
    assert_eq!(connected.pinned_past_not_after, None);
});

both!(
    /// The warning is about a pin that overrode the dates. Without a pin
    /// nothing was pinned: `--insecure-server-tls` has its own warning, and
    /// the CA check refuses an expired certificate outright.
    only_a_pin_makes_an_expired_certificate_a_warning,
    |via| {
        let connected = connected(via, &ServerTls::insecure(), "expired_cert.pem", BOTH).await;
        assert_eq!(connected.pinned_past_not_after, None);
    }
);

both!(
    /// RFC 7671 section 5.1's other half: with a pin, the name is not
    /// checked either ("MUST be considered authenticated even if none of
    /// the names in the certificate match"), so a pinned handshake to a DNS
    /// name the certificate does not carry completes, from both clients.
    /// `server_cert.der`'s only subjectAltName is `IP:127.0.0.1`, and the
    /// name is sent, as the server's resolver sees, so the pin ignored a
    /// name it was given rather than never seeing one. The contrast is the
    /// CA check's, in `refusals.rs`: a CA:TRUE certificate like this one is
    /// refused as `CaUsedAsEndEntity` for any name, and a CA:FALSE one
    /// without the name as "not valid for name".
    a_pin_accepts_its_key_whatever_the_name,
    |via| {
        let policy = pinned();
        let server = FakeServer::new(certified("server_cert.der", "server_key_pkcs8.der"));
        let outcome = handshake(via, &policy, "rdp.example.test", server.acceptor(BOTH)).await;
        assert!(
            outcome.client.is_ok(),
            "{via:?}: {:?}",
            outcome.client.err()
        );
        assert_eq!(
            server.sni(),
            Sni::Name("rdp.example.test".to_string()),
            "{via:?}"
        );
    }
);

/// The chain the leaf tests send: the server's own certificate first, with
/// its CA after it (RFC 8446 section 4.4.2, RFC 5246 section 7.4.2).
fn leaf_and_ca() -> std::sync::Arc<FakeServer> {
    FakeServer::new(certified_chain(
        &["server_leaf_cert.der", "ca_cert.pem"],
        "server_leaf_key_pkcs8.der",
    ))
}

/// The certificate CredSSP binds to is the server's own (MS-CSSP 3.1.5),
/// which comes first in the chain it sends. The native stream hands its
/// DER over, and `pinned_past_not_after` reads the same certificate.
#[tokio::test]
async fn the_peer_certificate_is_the_leaf_of_the_chain_sent() {
    let policy = ServerTls::verifying(&[fixture("ca_cert.pem")]).unwrap();
    let stream = handshake_native(&policy, "127.0.0.1", leaf_and_ca().acceptor(BOTH))
        .await
        .expect("the handshake completes");
    let leaf = cert("server_leaf_cert.der");
    assert_eq!(stream.peer_certificate(), Some(leaf.as_ref()));
}

both!(
    /// And the key CredSSP binds to is that leaf's `subjectPublicKey` by the
    /// one walker, from either client: the native stream's through its DER,
    /// the browser's through `peer_spki`, so the wasm's `start_tls` hands
    /// core what the native transport hands it.
    the_peer_key_is_the_leafs_subject_public_key,
    |via| {
        let policy = ServerTls::verifying(&[fixture("ca_cert.pem")]).unwrap();
        let outcome = handshake(via, &policy, "127.0.0.1", leaf_and_ca().acceptor(BOTH)).await;
        let connected = outcome.client.expect("the handshake completes");
        let expected = remo_spki::subject_public_key(cert("server_leaf_cert.der").as_ref());
        assert!(expected.is_some());
        assert_eq!(connected.peer_spki, expected, "{via:?}");
    }
);

both!(
    negotiated_names_the_version_the_suite_and_the_group,
    |via| {
        let tls13 = connected(
            via,
            &pinned(),
            "server_cert.der",
            &[&rustls::version::TLS13],
        )
        .await
        .negotiated;
        assert_eq!(tls13.version, "TLSv1_3", "{via:?}");
        assert!(
            tls13.suite.starts_with("TLS13_"),
            "{via:?}: {}",
            tls13.suite
        );
        // Both clients' first preference, and the fake server's too, which runs
        // on aws-lc-rs with its hybrid first (`key_exchange.rs`).
        assert_eq!(tls13.group, "X25519MLKEM768", "{via:?}");
        assert_eq!(
            tls13.to_string(),
            format!("{}, {}, {}", tls13.version, tls13.suite, tls13.group)
        );

        let tls12 = connected(
            via,
            &pinned(),
            "server_cert.der",
            &[&rustls::version::TLS12],
        )
        .await
        .negotiated;
        assert_eq!(tls12.version, "TLSv1_2", "{via:?}");
        assert!(
            tls12.suite.starts_with("TLS_ECDHE_RSA_"),
            "{via:?}: {}",
            tls12.suite
        );
        // The hybrid is a TLS 1.3 group alone (RFC 10024), so TLS 1.2 takes the
        // next.
        assert_eq!(tls12.group, "X25519", "{via:?}");
    }
);

fn is_send<T: Send>(_: &T) {}

/// The proxy ran each session's handshake to the server in a task of
/// tokio's multi-threaded runtime, which moves a task between threads at any
/// await, so both the handshake and the stream it hands back had to be
/// `Send` for a `Send` socket. The proxy dials no TLS since the browser
/// took the server's TLS over; the check still holds the native
/// client to it. A compile-time check: nothing here is polled. The web
/// client is driven from the browser's one thread and has no such need.
#[test]
fn a_connection_can_move_between_threads() {
    let policy = ServerTls::default();
    let (io, _peer) = tokio::io::duplex(1);
    let handshake = policy.connect("127.0.0.1", io);
    is_send(&handshake);
    fn stream_is_send<T: Send>() {}
    stream_is_send::<ServerStream<DuplexStream>>();
}

/// The native stream's AsyncRead and AsyncWrite forward to the TLS stream.
/// The handshake tests never wrote a byte through them, and cargo-mutants
/// found that a stream that wrote nothing, or read nothing, lived
/// (2026-10-30): so bytes cross both ways here, vectored and plain, the
/// server echoing them and seeing the client's close.
#[tokio::test]
async fn application_data_crosses_the_native_stream_both_ways() {
    use std::io::IoSlice;
    use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
    let server = FakeServer::new(certified("server_cert.der", "server_key_pkcs8.der"));
    let acceptor = server.acceptor(BOTH);
    let (client_io, server_io) = tokio::io::duplex(64 * 1024);
    let echo = async move {
        let mut tls = acceptor.accept(server_io).await?;
        let mut buf = [0u8; 12];
        tls.read_exact(&mut buf).await?;
        tls.write_all(&buf).await?;
        tls.flush().await?;
        // The client's close_notify ends the stream cleanly.
        let mut rest = Vec::new();
        tls.read_to_end(&mut rest).await?;
        Ok::<_, std::io::Error>((buf, rest))
    };
    let client = async move {
        let mut stream = pinned()
            .connect("127.0.0.1", client_io)
            .await
            .expect("the handshake");
        assert!(
            format!("{stream:?}").contains("ServerStream"),
            "its Debug names it"
        );
        let _ = AsyncWrite::is_write_vectored(&stream);
        let text = b"hello, world";
        let mut written = stream
            .write_vectored(&[IoSlice::new(&text[..5]), IoSlice::new(&text[5..])])
            .await
            .unwrap();
        assert!(written > 0, "a vectored write writes something");
        while written < text.len() {
            written += stream.write(&text[written..]).await.unwrap();
        }
        stream.flush().await.unwrap();
        let mut back = vec![0u8; text.len()];
        stream.read_exact(&mut back).await.unwrap();
        stream.shutdown().await.unwrap();
        back
    };
    let (echoed, back) = tokio::join!(echo, client);
    let (echoed, rest) = echoed.expect("the server side");
    assert_eq!(&echoed, b"hello, world");
    assert_eq!(back, b"hello, world");
    assert!(rest.is_empty(), "nothing after the echo but the close");
}

/// The plain write, the flush and the vectored-write answer, each on its
/// own: cargo-mutants (2026-10-31) found the test above satisfied by the
/// vectored write alone, so a `poll_write` that wrote nothing, a `poll_flush`
/// that pushed nothing and an `is_write_vectored` of either answer lived.
/// Through a 4 KiB pipe a 64 KiB plain write leaves records in rustls's
/// buffer, which only the flush pushes out; the server reads them all within
/// a bound, and the answer is tokio-rustls's own, `true`.
#[tokio::test]
async fn plain_writes_and_the_flush_reach_the_server_through_a_narrow_pipe() {
    use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
    let server = FakeServer::new(certified("server_cert.der", "server_key_pkcs8.der"));
    let acceptor = server.acceptor(BOTH);
    let (client_io, server_io) = tokio::io::duplex(4096);
    let text: Vec<u8> = (0..65_536u32).map(|i| (i % 251) as u8).collect();
    let expected = text.clone();
    let reader = async move {
        let mut tls = acceptor.accept(server_io).await?;
        let mut got = vec![0u8; expected.len()];
        tls.read_exact(&mut got).await?;
        assert_eq!(got, expected, "every byte, in order");
        tls.write_all(b"ok").await?;
        tls.flush().await?;
        Ok::<_, std::io::Error>(())
    };
    let writer = async move {
        let mut stream = pinned()
            .connect("127.0.0.1", client_io)
            .await
            .expect("the handshake");
        assert!(
            AsyncWrite::is_write_vectored(&stream),
            "tokio-rustls's answer, forwarded"
        );
        stream.write_all(&text).await.expect("the plain write");
        stream
            .flush()
            .await
            .expect("the flush pushes the records out");
        let mut ack = [0u8; 2];
        stream.read_exact(&mut ack).await.expect("the server's ack");
        assert_eq!(&ack, b"ok");
    };
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        let (read, ()) = tokio::join!(reader, writer);
        read.expect("the server side");
    })
    .await
    .expect("the write, the flush and the echo within the bound");
}
