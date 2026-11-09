//! Every policy refuses a server that presents a certificate without its
//! key, under TLS 1.3 and TLS 1.2 alike, from both clients: the pin and the
//! CA check here, and `--insecure-server-tls` in `insecure.rs`.
//!
//! A certificate is public, since anyone can fetch the real server's by
//! connecting to it. What only the holder of its key can do is sign the
//! handshake: the ServerKeyExchange in TLS 1.2 (RFC 5246 section 7.4.3) and
//! the CertificateVerify in TLS 1.3 (RFC 8446 section 4.4.3). rustls hands
//! each to its own method of the verifier, so each policy has two checks to
//! lose, and a policy that lost either would accept whoever relays the real
//! certificate. Nothing after the handshake stands in for them: the proxy
//! dropped its own `check_pin` in wave 2 because the pin is
//! checked inside it (`docs/design/2026-09-30-proxy-tls.md`).

#[macro_use]
mod common;

use common::{
    assert_server_saw, certified, fixture, handshake, pinned, refusal, FakeServer, Outcome, Via,
};
use remo_tls::ServerTls;
use rustls::{AlertDescription, SupportedProtocolVersion};

/// `policy` dials 127.0.0.1 through `via`'s client; the server presents
/// `cert` and signs with `key`, over `version` alone.
async fn dial(
    via: Via,
    policy: &ServerTls,
    cert: &str,
    key: &str,
    version: &'static SupportedProtocolVersion,
) -> Outcome {
    let server = FakeServer::new(certified(cert, key));
    handshake(via, policy, "127.0.0.1", server.acceptor(&[version])).await
}

/// `--server-ca` naming the CA that signed `server_leaf_cert.der`, whose
/// subjectAltName is 127.0.0.1.
fn verifying() -> ServerTls {
    ServerTls::verifying(&[fixture("ca_cert.pem")]).unwrap()
}

/// The pinned certificate, and a key that is not its own: the leaf
/// fixture's.
async fn pin_impostor(via: Via, version: &'static SupportedProtocolVersion) -> Outcome {
    dial(
        via,
        &pinned(),
        "server_cert.der",
        "server_leaf_key_pkcs8.der",
        version,
    )
    .await
}

/// The certificate the CA vouches for, and a key that is not its own:
/// `server_cert.der`'s.
async fn ca_impostor(via: Via, version: &'static SupportedProtocolVersion) -> Outcome {
    dial(
        via,
        &verifying(),
        "server_leaf_cert.der",
        "server_key_pkcs8.der",
        version,
    )
    .await
}

/// Refused for the signature, which is the one thing wrong: the certificate
/// is the one the policy trusts. The server is told so with decrypt_error,
/// "a handshake (not record layer) cryptographic operation failed,
/// including being unable to correctly verify a signature" (RFC 8446
/// section 6.2; RFC 5246 section 7.2.2 alike): rustls's own signature
/// checks give `BadSignature`, which rustls answers with that alert.
fn assert_bad_signature(via: Via, outcome: &Outcome) {
    let message = refusal(outcome);
    assert!(message.contains("BadSignature"), "{via:?}: {message}");
    assert_server_saw(&outcome.server, AlertDescription::DecryptError);
}

both!(
    a_pin_refuses_its_certificate_without_its_key_under_tls13,
    |via| {
        assert_bad_signature(via, &pin_impostor(via, &rustls::version::TLS13).await);
    }
);

both!(
    a_pin_refuses_its_certificate_without_its_key_under_tls12,
    |via| {
        assert_bad_signature(via, &pin_impostor(via, &rustls::version::TLS12).await);
    }
);

both!(
    the_ca_check_refuses_its_certificate_without_its_key_under_tls13,
    |via| {
        assert_bad_signature(via, &ca_impostor(via, &rustls::version::TLS13).await);
    }
);

both!(
    the_ca_check_refuses_its_certificate_without_its_key_under_tls12,
    |via| {
        assert_bad_signature(via, &ca_impostor(via, &rustls::version::TLS12).await);
    }
);

both!(
    /// The same handshakes from the holder of the key complete, under both
    /// versions, so a refusal above is the signature's and not the version's
    /// or the fixture's.
    both_take_their_certificate_from_its_holder_under_either_version,
    |via| {
        for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
            let pin = dial(
                via,
                &pinned(),
                "server_cert.der",
                "server_key_pkcs8.der",
                version,
            )
            .await;
            assert!(
                pin.client.is_ok(),
                "{via:?}, {version:?}: {:?}",
                pin.client.err()
            );
            let ca = dial(
                via,
                &verifying(),
                "server_leaf_cert.der",
                "server_leaf_key_pkcs8.der",
                version,
            )
            .await;
            assert!(
                ca.client.is_ok(),
                "{via:?}, {version:?}: {:?}",
                ca.client.err()
            );
        }
    }
);
