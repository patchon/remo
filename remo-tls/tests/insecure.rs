//! `--insecure-server-tls` checks no certificate, and the server must still
//! prove it holds the key of the one it presents (TLS-01,
//! `docs/audit/2026-09-30-server-tls.md`), to both clients.
//!
//! That proof is what leaves CredSSP's binding worth anything. The client
//! binds `pubKeyAuth` to the key in the certificate it was shown (MS-CSSP
//! 3.1.5), so a man-in-the-middle that shows the real server's certificate,
//! which anyone can fetch by connecting, and finishes the handshake with a
//! key of its own relays the login untouched and reads the session after it.
//! Only the handshake's signature, made with the certificate's key, stops it.

#[macro_use]
mod common;

use common::{assert_server_saw, certified, handshake, refusal, FakeServer, Outcome, Via};
use remo_tls::ServerTls;
use rustls::{AlertDescription, SupportedProtocolVersion};

/// A handshake under `--insecure-server-tls` through `via`'s client, with a
/// server that presents `server_cert.der` and signs with `key`, over
/// `version` alone. TLS 1.2 signs the ServerKeyExchange and TLS 1.3 the
/// CertificateVerify, and rustls leaves each to its own method of the
/// verifier.
async fn insecure_against(
    via: Via,
    key: &str,
    version: &'static SupportedProtocolVersion,
) -> Outcome {
    let server = FakeServer::new(certified("server_cert.der", key));
    handshake(
        via,
        &ServerTls::insecure(),
        "127.0.0.1",
        server.acceptor(&[version]),
    )
    .await
}

/// The impostor: `server_cert.der` with the leaf fixture's key, which is not
/// its own. Refused for the signature with decrypt_error, as under the
/// other two policies (`impostors.rs`), since the checks are rustls's own.
const WRONG_KEY: &str = "server_leaf_key_pkcs8.der";
/// `server_cert.der`'s own key.
const ITS_KEY: &str = "server_key_pkcs8.der";

both!(
    insecure_refuses_a_certificate_without_its_key_under_tls13,
    |via| {
        let outcome = insecure_against(via, WRONG_KEY, &rustls::version::TLS13).await;
        let message = refusal(&outcome);
        assert!(message.contains("BadSignature"), "{via:?}: {message}");
        assert_server_saw(&outcome.server, AlertDescription::DecryptError);
    }
);

both!(
    insecure_refuses_a_certificate_without_its_key_under_tls12,
    |via| {
        let outcome = insecure_against(via, WRONG_KEY, &rustls::version::TLS12).await;
        let message = refusal(&outcome);
        assert!(message.contains("BadSignature"), "{via:?}: {message}");
        assert_server_saw(&outcome.server, AlertDescription::DecryptError);
    }
);

both!(
    /// And what the flag is for still works under both versions: a
    /// certificate nothing vouches for, from the server that holds its key.
    insecure_takes_an_unvouched_certificate_from_its_holder,
    |via| {
        for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
            let outcome = insecure_against(via, ITS_KEY, version).await;
            assert!(
                outcome.client.is_ok(),
                "{via:?}, {version:?}: {:?}",
                outcome.client.err()
            );
            assert!(
                outcome.server.is_ok(),
                "{via:?}, {version:?}: {:?}",
                outcome.server.err()
            );
        }
    }
);
