//! A server whose certificate a CA issued through an intermediate, as most
//! CA-issued servers' are: it sends its own certificate and the intermediate
//! that signed it (RFC 8446 section 4.4.2, RFC 5246 section 7.4.2), and
//! `--server-ca` names the root alone. The CA check builds the path through
//! what the server sent, from both clients. Every other CA-signed leaf here
//! is signed by its root directly (`server_leaf_cert.der`), so no other test
//! needs the intermediates the server sent to reach the check at all.
//!
//! The root is RSA-2048 and the intermediate ECDSA P-256, as public CAs mix
//! them, so the path is checked with both kinds of signature. The leaf has
//! `server_leaf_key_pkcs8.der`'s key, so its pin is [`LEAF_PIN`], with
//! `subjectAltName = IP:127.0.0.1` and `extendedKeyUsage = serverAuth`.
//! Made with OpenSSL 4.0.3; the root's and the intermediate's keys were not
//! kept:
//!
//! ```text
//! openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out root_key.pem
//! openssl req -x509 -new -key root_key.pem -config /dev/null -subj /CN=remo-test-root \
//!     -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign,cRLSign \
//!     -addext subjectKeyIdentifier=hash \
//!     -not_before 20190630000000Z -not_after 21190630000000Z -out chain_root_cert.pem
//! openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out intermediate_key.pem
//! openssl req -new -key intermediate_key.pem -config /dev/null \
//!     -subj /CN=remo-test-intermediate -CA chain_root_cert.pem -CAkey root_key.pem \
//!     -addext basicConstraints=critical,CA:TRUE,pathlen:0 \
//!     -addext keyUsage=critical,keyCertSign,cRLSign \
//!     -addext subjectKeyIdentifier=hash -addext authorityKeyIdentifier=keyid \
//!     -not_before 20190630000000Z -not_after 21190630000000Z -out chain_intermediate_cert.pem
//! openssl req -new -key server_leaf_key_pkcs8.der -keyform DER -config /dev/null \
//!     -subj /CN=remo-test-chain-leaf -CA chain_intermediate_cert.pem -CAkey intermediate_key.pem \
//!     -addext basicConstraints=critical,CA:FALSE \
//!     -addext keyUsage=critical,digitalSignature,keyEncipherment \
//!     -addext extendedKeyUsage=serverAuth -addext subjectAltName=IP:127.0.0.1 \
//!     -addext subjectKeyIdentifier=hash -addext authorityKeyIdentifier=keyid \
//!     -not_before 20190630000000Z -not_after 21190630000000Z -out chain_leaf_cert.pem
//! ```

#[macro_use]
mod common;

use common::{
    ca_refusal, cert, certified_chain, fixture, handshake, refused, FakeServer, LEAF_PIN,
};
use remo_tls::ServerTls;
use rustls::AlertDescription;

/// `--server-ca` naming the root alone.
fn the_root() -> ServerTls {
    ServerTls::verifying(&[fixture("chain_root_cert.pem")]).unwrap()
}

/// The leaf's key.
const LEAF_KEY: &str = "server_leaf_key_pkcs8.der";

both!(
    /// The path runs leaf, intermediate, root, under TLS 1.3 and 1.2, from
    /// a server that sends the root after the intermediate as well as from
    /// one that leaves it out (RFC 8446 section 4.4.2: "a certificate that
    /// specifies a trust anchor MAY be omitted from the chain"). The key the
    /// connection reports, which CredSSP binds to (MS-CSSP 3.1.5), is the
    /// leaf's, not the intermediate's.
    a_leaf_and_its_intermediate_chain_to_the_root_given,
    |via| {
        let policy = the_root();
        let leaf_key = remo_spki::subject_public_key(cert("chain_leaf_cert.pem").as_ref());
        assert!(leaf_key.is_some());
        let sent: [&[&str]; 2] = [
            &["chain_leaf_cert.pem", "chain_intermediate_cert.pem"],
            &[
                "chain_leaf_cert.pem",
                "chain_intermediate_cert.pem",
                "chain_root_cert.pem",
            ],
        ];
        for chain in sent {
            for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
                let server = FakeServer::new(certified_chain(chain, LEAF_KEY));
                let outcome =
                    handshake(via, &policy, "127.0.0.1", server.acceptor(&[version])).await;
                let connected = match outcome.client {
                    Ok(connected) => connected,
                    Err(e) => panic!("{via:?}, {version:?}, {chain:?}: {e}"),
                };
                assert_eq!(
                    connected.peer_spki, leaf_key,
                    "{via:?}, {version:?}, {chain:?}"
                );
            }
        }
    }
);

both!(
    /// webpki builds the path from the certificates the server sent and
    /// fetches none, so a server that leaves its intermediate out is
    /// refused as signed by no CA the client trusts: unknown_ca, "the CA
    /// certificate could not be located", and the pin that would trust the
    /// server. This also holds the fixtures to their shape: a leaf the root
    /// had signed itself would pass the test above with no intermediate in
    /// the path.
    a_leaf_sent_without_its_intermediate_is_refused,
    |via| {
        let said = refused(
            via,
            &the_root(),
            "127.0.0.1",
            ("chain_leaf_cert.pem", LEAF_KEY),
            AlertDescription::UnknownCA,
        )
        .await;
        let expected = ca_refusal("UnknownIssuer", LEAF_PIN);
        assert_eq!(said, [expected.clone(), expected], "{via:?}");
    }
);
