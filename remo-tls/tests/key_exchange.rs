//! Post-quantum key exchange: every policy's ClientHello, from both clients,
//! offers X25519MLKEM768 (RFC 10024, NamedGroup 0x11EC) first among its
//! groups, with a key share for it, and an X25519 share beside it.
//!
//! gnome-remote-desktop picks the hybrid and prefers it: offered it with a
//! key share for another group only, grd answers with a HelloRetryRequest
//! for it, and the proxy's OpenSSL already negotiated it with grd on Linux
//! (the design's step P, testhost, 2026-09-30). ring cannot offer it on its
//! own, which is why the native clients run on aws-lc-rs
//! (`docs/design/2026-09-30-proxy-tls.md`, decision 2) and the browser's
//! client carries the group itself (`docs/design/2026-10-09-browser-tls.md`,
//! "The hybrid group").
//!
//! RFC 8446 section 4.2.7 has a client send its groups "ordered from most
//! preferred to least preferred", and section 4.1.1 has a server that
//! selects a group the client sent no key share for "respond with a
//! HelloRetryRequest", which costs a second ClientHello and a round trip. So
//! a server that takes one group and nothing else shows both halves: the
//! group is in the ClientHello it sees with a share, and no second
//! ClientHello follows. The ClientHello is read from the bytes the client
//! wrote (`common::hello`), the same reader for both clients, and checked
//! against what the server's resolver saw of it.

#[macro_use]
mod common;

use common::hello::{client_hello, ClientHello};
use common::{certified, fixture, handshake_with_hello, FakeServer, Via, CERT_PIN};
use remo_tls::ServerTls;
use rustls::crypto::aws_lc_rs::kx_group;
use rustls::crypto::SupportedKxGroup;

/// What `policy`, through `via`'s client, offered a TLS 1.3 server that
/// presents `cert`, signs with `key` and takes `groups` alone: its first
/// ClientHello, how many ClientHellos the server saw (two means a
/// HelloRetryRequest), and the group the handshake settled on.
async fn offered(
    via: Via,
    policy: &ServerTls,
    cert: &str,
    key: &str,
    groups: &[&'static dyn SupportedKxGroup],
) -> (ClientHello, usize, String) {
    let server = FakeServer::new(certified(cert, key));
    let (bytes, outcome) =
        handshake_with_hello(via, policy, "127.0.0.1", server.acceptor_taking(groups)).await;
    let group = match outcome.client {
        Ok(connected) => connected.negotiated.group,
        Err(e) => panic!("{via:?}: the handshake failed: {e}"),
    };
    let hello = client_hello(&bytes);
    // The reader's hello is the one the server read: its groups, as the
    // resolver saw them in the first ClientHello.
    let hellos = server.groups();
    let seen: Vec<u16> = hellos
        .first()
        .expect("the server saw a ClientHello")
        .iter()
        .map(|group| u16::from(*group))
        .collect();
    assert_eq!(hello.groups, seen, "{via:?}");
    (hello, hellos.len(), group)
}

/// The design's order of groups, both clients alike: the hybrid, X25519,
/// secp256r1, secp384r1 (`docs/design/2026-09-30-proxy-tls.md`, step P1).
const GROUPS: [u16; 4] = [0x11EC, 0x001D, 0x0017, 0x0018];

/// RFC 10024 sections 4.1 and 7.1: a share for the hybrid is its 1,216
/// bytes, the ML-KEM-768 encapsulation key and then the X25519 share, and
/// the X25519 share beside it (RFC 8446 section 4.2.8 allows several) is
/// 32, so that neither a server taking the hybrid nor one taking X25519
/// alone needs a HelloRetryRequest.
const KEY_SHARES: [(u16, usize); 2] = [(0x11EC, 1216), (0x001D, 32)];

async fn offers_x25519mlkem768_first_with_a_key_share(
    via: Via,
    policy: &ServerTls,
    cert: &str,
    key: &str,
) {
    let (hello, hellos, group) = offered(via, policy, cert, key, &[kx_group::X25519MLKEM768]).await;
    // The order first, since a client without the group fails the handshake
    // and would otherwise be reported as that.
    assert_eq!(
        hello.groups, GROUPS,
        "{via:?}: the groups offered, in order"
    );
    assert_eq!(hello.key_shares, KEY_SHARES, "{via:?}: the key shares");
    assert_eq!(
        hellos, 1,
        "{via:?}: a HelloRetryRequest asked for a key share the first ClientHello lacked"
    );
    assert_eq!(group, "X25519MLKEM768", "{via:?}");
}

both!(
    insecure_offers_x25519mlkem768_first_with_a_key_share,
    |via| {
        offers_x25519mlkem768_first_with_a_key_share(
            via,
            &ServerTls::insecure(),
            "server_cert.der",
            "server_key_pkcs8.der",
        )
        .await;
    }
);

both!(a_pin_offers_x25519mlkem768_first_with_a_key_share, |via| {
    offers_x25519mlkem768_first_with_a_key_share(
        via,
        &ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap(),
        "server_cert.der",
        "server_key_pkcs8.der",
    )
    .await;
});

both!(
    the_ca_check_offers_x25519mlkem768_first_with_a_key_share,
    |via| {
        offers_x25519mlkem768_first_with_a_key_share(
            via,
            &ServerTls::verifying(&[fixture("ca_cert.pem")]).unwrap(),
            "server_leaf_cert.der",
            "server_leaf_key_pkcs8.der",
        )
        .await;
    }
);

both!(
    /// The X25519 share is what spares a server without the hybrid the
    /// round trip: one that takes X25519 alone completes on the first
    /// ClientHello.
    an_x25519_only_server_takes_the_classical_share_without_a_retry,
    |via| {
        let (hello, hellos, group) = offered(
            via,
            &ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap(),
            "server_cert.der",
            "server_key_pkcs8.der",
            &[kx_group::X25519],
        )
        .await;
        assert_eq!(hello.key_shares, KEY_SHARES, "{via:?}: the key shares");
        assert_eq!(
            hellos, 1,
            "{via:?}: a HelloRetryRequest asked for the X25519 share"
        );
        assert_eq!(group, "X25519", "{via:?}");
    }
);
