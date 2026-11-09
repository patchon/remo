//! Every policy checks the server's handshake signature with the algorithms
//! of the provider its client runs on, each in its one place (CLAUDE.md:
//! aws-lc-rs for every native client, ring in `web` alone), and not only
//! builds its configuration on it.
//!
//! A handshake cannot show which provider checked a signature: the fixtures'
//! RSA keys verify the same under either. What shows is the list the client
//! offers. rustls sends a verifier's `supported_verify_schemes` as the
//! ClientHello's signature_algorithms, the extension that "applies to
//! signatures in CertificateVerify messages" (RFC 8446 section 4.2.3), and
//! each of the three verifiers takes that list from the algorithms it checks
//! with. aws-lc-rs's include ECDSA_NISTP521_SHA512 and the three ML-DSA
//! schemes, and ring's do not (`rustls/src/crypto/ring/mod.rs`), so the two
//! clients legitimately offer different lists: the native client a list
//! with them, in which a server whose key is P-521 finds a scheme to sign
//! with, and the browser's a list without. A client on the wrong provider
//! would offer the other's list, which is what each half here catches.

#[macro_use]
mod common;

use common::{certified, fixture, handshake, FakeServer, Via, BOTH, CERT_PIN};
use remo_tls::ServerTls;
use rustls::SignatureScheme;

/// The signature_algorithms of every ClientHello `policy` sent, through
/// `via`'s client, a server that presents `cert` and signs with `key`, once
/// the handshake completed.
async fn offered(via: Via, policy: &ServerTls, cert: &str, key: &str) -> Vec<Vec<SignatureScheme>> {
    let server = FakeServer::new(certified(cert, key));
    let outcome = handshake(via, policy, "127.0.0.1", server.acceptor(BOTH)).await;
    if let Err(e) = &outcome.client {
        panic!("{via:?}: the handshake failed: {e}");
    }
    server.schemes()
}

/// The list `via`'s client is to offer: that of the provider it runs on.
fn expected_schemes(via: Via) -> Vec<SignatureScheme> {
    let provider = match via {
        Via::Native => rustls::crypto::aws_lc_rs::default_provider(),
        Via::Web => rustls::crypto::ring::default_provider(),
    };
    provider
        .signature_verification_algorithms
        .supported_schemes()
}

async fn offers_its_providers_schemes(via: Via, policy: &ServerTls, cert: &str, key: &str) {
    let expected = expected_schemes(via);
    // What tells aws-lc-rs's list from ring's, so that this test can: with
    // the two lists alike, a client on the wrong provider would pass.
    assert_eq!(
        expected.contains(&SignatureScheme::ECDSA_NISTP521_SHA512),
        via == Via::Native,
        "{via:?}: {expected:?}"
    );
    let hellos = offered(via, policy, cert, key).await;
    assert!(!hellos.is_empty(), "{via:?}: the server saw no ClientHello");
    for schemes in hellos {
        assert_eq!(schemes, expected, "{via:?}: the signature schemes offered");
    }
}

both!(
    insecure_checks_signatures_with_its_clients_provider,
    |via| {
        offers_its_providers_schemes(
            via,
            &ServerTls::insecure(),
            "server_cert.der",
            "server_key_pkcs8.der",
        )
        .await;
    }
);

both!(a_pin_checks_signatures_with_its_clients_provider, |via| {
    offers_its_providers_schemes(
        via,
        &ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap(),
        "server_cert.der",
        "server_key_pkcs8.der",
    )
    .await;
});

both!(
    the_ca_check_checks_signatures_with_its_clients_provider,
    |via| {
        offers_its_providers_schemes(
            via,
            &ServerTls::verifying(&[fixture("ca_cert.pem")]).unwrap(),
            "server_leaf_cert.der",
            "server_leaf_key_pkcs8.der",
        )
        .await;
    }
);
