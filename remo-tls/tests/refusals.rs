//! What the CA check refuses, pinned where both clients now take it from:
//! a server name found only in the certificate's CN, and a self-signed
//! CA:TRUE certificate given as its own root, which is what
//! gnome-remote-desktop presents (`docs/design/2026-09-30-proxy-tls.md`,
//! decision 6). OpenSSL accepts the first and, by name, the second, so the
//! proxy took both on Linux until it moved onto this crate. And what a pin
//! refuses: a key no pin names, from both clients, in the same words. And
//! the certificates a pin cannot take either, whose refusal names no pin.
//!
//! The four fixtures are self-signed from `server_key_pkcs8.der`, so their
//! pin is [`CERT_PIN`], with OpenSSL 3.4 or later:
//!
//! ```text
//! openssl req -x509 -new -key server_key_pkcs8.der -keyform DER -config /dev/null \
//!     -subj /CN=localhost -addext basicConstraints=critical,CA:FALSE \
//!     -not_before 20190630000000Z -not_after 21190630000000Z -out cn_only_cert.pem
//! openssl req -x509 -new -key server_key_pkcs8.der -keyform DER -config /dev/null \
//!     -subj /CN=localhost -addext basicConstraints=critical,CA:TRUE \
//!     -not_before 20190630000000Z -not_after 21190630000000Z -out grd_shaped_cert.pem
//! openssl req -x509v1 -new -key server_key_pkcs8.der -keyform DER -config /dev/null \
//!     -subj /CN=localhost -not_before 20190630000000Z -not_after 21190630000000Z \
//!     -out v1_cert.pem
//! openssl req -x509 -new -key server_key_pkcs8.der -keyform DER -config /dev/null \
//!     -subj /CN=localhost -addext basicConstraints=critical,CA:FALSE \
//!     -addext subjectAltName=IP:127.0.0.1 -addext 1.3.6.1.4.1.32473.1=critical,DER:05:00 \
//!     -not_before 20190630000000Z -not_after 21190630000000Z -out critical_extension_cert.pem
//! ```
//!
//! The first two have no subjectAltName; the first is CA:FALSE, which
//! webpki needs to take a self-signed certificate as its own anchor, and the
//! second is CA:TRUE, as grd's is. The third is X.509 version 1, with no
//! extensions at all, as `openssl x509 -req` made a certificate before
//! OpenSSL 3.2. The fourth carries a critical extension no client knows,
//! under the enterprise number RFC 5612 sets aside for documentation.
//!
//! Each refusal is held to two things (PROTO-015): the alert the server is
//! sent, which is all it learns of why and what its log says, is the one
//! RFC 8446 section 6.2 and RFC 5246 section 7.2.2 name for the reason
//! ("Whenever an implementation encounters a fatal error condition, it
//! SHOULD send an appropriate fatal alert"), as rustls sends for its own
//! webpki refusals, never handshake_failure, which says the two sides could
//! not "negotiate an acceptable set of security parameters"; and the words
//! the person reads, word for word, under TLS 1.3 and 1.2 alike.

#[macro_use]
mod common;

use common::{
    ca_refusal, certified, fixture, handshake, pinned, refused, FakeServer, Via, CERT_PIN, LEAF_PIN,
};
use remo_tls::ServerTls;
use rustls::AlertDescription;

both!(
    /// A name is taken from the subjectAltName alone (RFC 9525 section 2,
    /// "The Common Name RDN MUST NOT be used to identify a service", and
    /// appendix A; webpki keeps no CN fallback), so a certificate whose only
    /// name is its CN names nothing, even for a client that trusts it as a
    /// root. The refusal is about the name, which webpki checks only once
    /// the chain holds, and the server is sent bad_certificate, as rustls
    /// sends for a name its own verifier refuses.
    a_name_found_only_in_the_common_name_is_refused,
    |via| {
        let policy = ServerTls::verifying(&[fixture("cn_only_cert.pem")]).unwrap();
        let said = refused(
            via,
            &policy,
            "localhost",
            ("cn_only_cert.pem", "server_key_pkcs8.der"),
            AlertDescription::BadCertificate,
        )
        .await;
        let expected = ca_refusal(
            "certificate not valid for name \"localhost\"; certificate is not valid for any \
             names (according to its subjectAltName extension)",
            CERT_PIN,
        );
        assert_eq!(said, [expected.clone(), expected], "{via:?}");
    }
);

/// A grd-shaped certificate given as `--server-ca` is refused as a CA used
/// as an end entity before any name is looked at, and the refusal names the
/// pin that would trust it, which is what a grd user is to do instead.
/// webpki has no `CertificateError` of its own for that, so rustls's
/// verifier sends certificate_unknown, "some other (unspecified) issue",
/// and so does this one.
async fn a_self_signed_ca_given_as_its_own_root(via: Via, host: &str) {
    let policy = ServerTls::verifying(&[fixture("grd_shaped_cert.pem")]).unwrap();
    let said = refused(
        via,
        &policy,
        host,
        ("grd_shaped_cert.pem", "server_key_pkcs8.der"),
        AlertDescription::CertificateUnknown,
    )
    .await;
    let expected = ca_refusal("Other(OtherError(CaUsedAsEndEntity))", CERT_PIN);
    assert_eq!(said, [expected.clone(), expected], "{via:?}, {host}");
}

both!(
    a_self_signed_ca_given_as_its_own_root_is_refused_by_name,
    |via| {
        a_self_signed_ca_given_as_its_own_root(via, "localhost").await;
    }
);

both!(
    a_self_signed_ca_given_as_its_own_root_is_refused_by_address,
    |via| {
        a_self_signed_ca_given_as_its_own_root(via, "127.0.0.1").await;
    }
);

both!(
    /// A leaf whose CA the client does not trust: `--server-ca` names
    /// another root. The server is sent unknown_ca, "the CA certificate
    /// could not be located or could not be matched with a known trust
    /// anchor", and the person reads the pin that would trust the server.
    a_certificate_no_trusted_ca_signed_is_refused,
    |via| {
        let policy = ServerTls::verifying(&[fixture("cn_only_cert.pem")]).unwrap();
        let said = refused(
            via,
            &policy,
            "127.0.0.1",
            ("server_leaf_cert.der", "server_leaf_key_pkcs8.der"),
            AlertDescription::UnknownCA,
        )
        .await;
        let expected = ca_refusal("UnknownIssuer", LEAF_PIN);
        assert_eq!(said, [expected.clone(), expected], "{via:?}");
    }
);

both!(
    /// A certificate past its notAfter, though it is its own root: the
    /// server is sent certificate_expired, "a certificate has expired or is
    /// not currently valid". The refusal gives the time it was checked at,
    /// so it is held to its start and its end.
    an_expired_certificate_is_refused,
    |via| {
        let policy = ServerTls::verifying(&[fixture("expired_cert.pem")]).unwrap();
        let said = refused(
            via,
            &policy,
            "127.0.0.1",
            ("expired_cert.pem", "server_key_pkcs8.der"),
            AlertDescription::CertificateExpired,
        )
        .await;
        let whole = ca_refusal("certificate expired: verification time ", CERT_PIN);
        let (start, end) = whole.split_at(
            whole.find("; the server's key is").unwrap(),
        );
        for message in &said {
            assert!(message.starts_with(start), "{via:?}: {message}");
            assert!(
                message.contains("but certificate is not valid after 1609459200"),
                "{via:?}: {message}"
            );
            assert!(message.ends_with(end), "{via:?}: {message}");
        }
    }
);

both!(
    /// Bytes that are no certificate, under the CA check: webpki refuses
    /// them as `BadEncoding`, which rustls answers with bad_certificate,
    /// "a certificate was corrupt", and with no key to read there is no pin
    /// to name, so the refusal is rustls's own words.
    the_ca_check_refuses_bytes_that_are_no_certificate,
    |via| {
        let policy = ServerTls::verifying(&[fixture("ca_cert.pem")]).unwrap();
        let said = refused(
            via,
            &policy,
            "127.0.0.1",
            ("not_x509_cert.pem", "server_key_pkcs8.der"),
            AlertDescription::BadCertificate,
        )
        .await;
        let expected = "TLS handshake failed: invalid peer certificate: BadEncoding";
        assert_eq!(said, [expected, expected], "{via:?}");
    }
);

both!(
    /// `--server-pin` accepts the key it names and no other (RFC 7671
    /// section 5.1, DANE-EE: nothing falls back to the CA path). The pin
    /// names `server_cert.der`'s key and the server presents
    /// `server_leaf_cert.der` with its own key, so the signature holds and
    /// the key is the one thing wrong; the refusal names it.
    ///
    /// The server is sent certificate_unknown, "some other (unspecified)
    /// issue arose in processing the certificate, rendering it
    /// unacceptable": a pin checks the key alone, not the chain, the dates
    /// or the name, so the alerts that say "a valid certificate" was
    /// received (unknown_ca, access_denied) claim more than was checked,
    /// and the certificate is not corrupt (bad_certificate).
    a_key_no_pin_names_is_refused,
    |via| {
        let policy = ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap();
        let said = refused(
            via,
            &policy,
            "127.0.0.1",
            ("server_leaf_cert.der", "server_leaf_key_pkcs8.der"),
            AlertDescription::CertificateUnknown,
        )
        .await;
        let expected = format!(
            "TLS handshake failed: unexpected error: the server's key is {LEAF_PIN}, \
             which no --server-pin names"
        );
        assert_eq!(said, [expected.clone(), expected], "{via:?}");
    }
);

both!(
    /// Under a pin, bytes that are no certificate hold no key to compare:
    /// the server is sent bad_certificate, "a certificate was corrupt", as
    /// the CA check sends for the same bytes.
    a_pin_refuses_bytes_that_are_no_certificate,
    |via| {
        let policy = ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap();
        let said = refused(
            via,
            &policy,
            "127.0.0.1",
            ("not_x509_cert.pem", "server_key_pkcs8.der"),
            AlertDescription::BadCertificate,
        )
        .await;
        let expected = "TLS handshake failed: unexpected error: \
                        the server's certificate holds no public key this client can read";
        assert_eq!(said, [expected, expected], "{via:?}");
    }
);

/// A certificate whose key is [`CERT_PIN`] that no pin can take either,
/// given as its own `--server-ca`, pinned, and under
/// `--insecure-server-tls` in turn: each is refused in `expected`, webpki's
/// words, with no pin named, and the server is sent certificate_unknown, as
/// rustls sends for a webpki refusal that has no `CertificateError` of its
/// own. A pin, like the insecure mode, skips the chain, the name and the
/// dates, but the signature check under both parses the certificate as
/// webpki parses a server's, so a refusal of that parse holds whatever the
/// flag, and the CA check's naming `--server-pin` sent the person to a
/// second refusal with no hint at all (R1-71,
/// `docs/audit/2026-11-06-release-review/`).
async fn refused_naming_no_pin(via: Via, cert: &str, expected: &str) {
    let ca = ServerTls::verifying(&[fixture(cert)]).unwrap();
    for (flag, policy) in [
        ("--server-ca", ca),
        ("--server-pin", pinned()),
        ("--insecure-server-tls", ServerTls::insecure()),
    ] {
        let said = refused(
            via,
            &policy,
            "localhost",
            (cert, "server_key_pkcs8.der"),
            AlertDescription::CertificateUnknown,
        )
        .await;
        assert_eq!(said, [expected, expected], "{via:?}, {flag}");
    }
}

both!(
    /// An X.509 version 1 certificate, which webpki takes as a trust anchor
    /// but parses a server's certificate as version 3 alone.
    a_version_1_certificate_is_refused_naming_no_pin,
    |via| {
        refused_naming_no_pin(
            via,
            "v1_cert.pem",
            "TLS handshake failed: invalid peer certificate: \
             Other(OtherError(UnsupportedCertVersion))",
        )
        .await;
    }
);

both!(
    /// A certificate with a critical extension webpki does not know, which
    /// RFC 5280 section 4.2 has a client refuse ("A certificate-using
    /// system MUST reject the certificate if it encounters a critical
    /// extension it does not recognize").
    a_certificate_with_an_unknown_critical_extension_is_refused_naming_no_pin,
    |via| {
        refused_naming_no_pin(
            via,
            "critical_extension_cert.pem",
            "TLS handshake failed: invalid peer certificate: \
             Other(OtherError(UnsupportedCriticalExtension))",
        )
        .await;
    }
);

/// A self-signed certificate whose RSA key is of a size no RSA algorithm of
/// either provider takes (they take 2048 to 8192 bits), or has a public
/// exponent none takes (they take an odd one of 3 to 2^33 - 1), made as
/// `src/verify.rs`'s `pin_hint` tests say and given as its own
/// `--server-ca`: webpki checks the certificate's signature with that key,
/// which the algorithm refuses, and refuses the certificate as
/// `BadSignature`, which rustls answers with decrypt_error. A pin could not
/// take the server either, since a pin's check of the handshake signature
/// meets the same algorithms, so the refusal is webpki's words alone
/// (Q1-08 and T1-03, `docs/audit/2026-11-06-release-review/`).
///
/// The server signs its handshake with the fixture key, since aws-lc-rs
/// loads no such RSA key to sign with, and the CA check refuses
/// the certificate before it reads that signature. For the same reason no
/// test here makes a pinned or an insecure client refuse such a server's
/// own signature: `a_pin_could_take`'s test holds the rule.
async fn refused_for_its_key(via: Via, cert: &str) {
    let policy = ServerTls::verifying(&[fixture(cert)]).unwrap();
    let said = refused(
        via,
        &policy,
        "127.0.0.1",
        (cert, "server_key_pkcs8.der"),
        AlertDescription::DecryptError,
    )
    .await;
    let expected = "TLS handshake failed: invalid peer certificate: BadSignature";
    assert_eq!(said, [expected, expected], "{via:?}, {cert}");
}

both!(
    /// RSA-1024, as legacy appliances and old self-made certificates have.
    an_rsa_key_under_2048_bits_is_refused_naming_no_pin,
    |via| {
        refused_for_its_key(via, "rsa1024_cert.pem").await;
    }
);

both!(
    /// RSA-8200, eight bits past what either provider takes.
    an_rsa_key_over_8192_bits_is_refused_naming_no_pin,
    |via| {
        refused_for_its_key(via, "rsa8200_cert.pem").await;
    }
);

both!(
    /// RSA-2048 with a public exponent of 2^33 + 1, one past the largest
    /// either provider takes (ring's `PublicExponent::MAX`, AWS-LC's 33
    /// bits in `is_public_component_of_rsa_key_good`): refused as a key of
    /// a size neither takes is, for the same reason, and so naming no pin
    /// (T1-03, `docs/audit/2026-11-06-release-review/`).
    an_rsa_key_whose_exponent_no_provider_takes_is_refused_naming_no_pin,
    |via| {
        refused_for_its_key(via, "rsa_big_exponent_cert.pem").await;
    }
);

/// The pin of `p256_compressed_cert.pem`'s key, as [`CERT_PIN`] is computed.
const COMPRESSED_PIN: &str = "sha256//Hv3ORVxTjAplFoQrAmhaTu4vhztO/Hyuf7YxzoG6kj0=";

/// A self-signed certificate whose ECDSA P-256 key is in compressed form, a
/// first octet of 2 or 3 and 33 octets (SEC 1 2.3.3, which RFC 5480 section
/// 2.2 lets a certificate carry), made as `src/verify.rs`'s `pin_hint`
/// tests say, the server signing with the same key. ring, the browser's
/// provider, reads an EC key in uncompressed form alone (its
/// `ec::suite_b::public_key`), so the browser checks no signature by it:
/// under `--server-ca` webpki's check of the certificate's own signature
/// fails, and under `--server-pin` and `--insecure-server-tls` the
/// handshake signature does, each as `BadSignature`, which rustls answers
/// with decrypt_error. The CA check's refusal names no pin, since none
/// could take the server (T1-02, `docs/audit/2026-11-06-release-review/`).
/// The native client, on aws-lc-rs, takes such a key.
#[tokio::test]
async fn the_browser_refuses_an_ecdsa_key_in_compressed_form_naming_no_pin() {
    let ca = ServerTls::verifying(&[fixture("p256_compressed_cert.pem")]).unwrap();
    let pin = ServerTls::pinning(&[COMPRESSED_PIN.to_string()]).unwrap();
    for (flag, policy) in [
        ("--server-ca", ca),
        ("--server-pin", pin),
        ("--insecure-server-tls", ServerTls::insecure()),
    ] {
        let said = refused(
            Via::Web,
            &policy,
            "127.0.0.1",
            ("p256_compressed_cert.pem", "p256_compressed_key_pkcs8.der"),
            AlertDescription::DecryptError,
        )
        .await;
        let expected = "TLS handshake failed: invalid peer certificate: BadSignature";
        assert_eq!(said, [expected, expected], "{flag}");
    }
    for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
        let server = FakeServer::new(certified(
            "p256_compressed_cert.pem",
            "p256_compressed_key_pkcs8.der",
        ));
        let pin = ServerTls::pinning(&[COMPRESSED_PIN.to_string()]).unwrap();
        let outcome = handshake(Via::Native, &pin, "127.0.0.1", server.acceptor(&[version])).await;
        assert!(outcome.client.is_ok(), "native, {version:?}");
    }
}
