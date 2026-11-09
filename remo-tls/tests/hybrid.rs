//! The X25519MLKEM768 group (RFC 10024), proven by interoperation with
//! rustls on aws-lc-rs, whose hybrid is aws-lc's own
//! (`docs/design/2026-10-09-browser-tls.md`, "The hybrid group"): the
//! browser's client against servers that take the hybrid, X25519 alone or
//! secp256r1 alone, and what its first ClientHello carries. The other
//! direction, our group encapsulating for an aws-lc-rs client, is a unit
//! test beside the group (`src/web/hybrid.rs`), since the group is
//! crate-private: the public API names no rustls type.
//!
//! RFC 8446 section 4.2.8 has a client send a key share for the groups it
//! expects the server to take, and section 4.1.1 has a server that takes a
//! group it got no share for ask with a HelloRetryRequest, a second
//! ClientHello and a round trip. The fake server records every ClientHello
//! it sees, so one is a handshake without a retry and two is one with.

mod common;

use common::hello::client_hello;
use common::{
    assert_server_saw_alert, certified, frame, pinned, web_handshake, web_refusal, FakeServer,
    WebOutcome,
};
use remo_tls::web;
use rustls::crypto::aws_lc_rs::kx_group;
use rustls::crypto::{ActiveKeyExchange, CompletedKeyExchange, SupportedKxGroup};
use rustls::ffdhe_groups::FfdheGroup;
use rustls::{NamedGroup, ProtocolVersion};
use std::sync::Arc;

/// The pinned client against a TLS 1.3 server whose only groups are
/// `groups`, and the server, which remembers each ClientHello it saw.
async fn against(groups: &[&'static dyn SupportedKxGroup]) -> (Arc<FakeServer>, WebOutcome) {
    let server = FakeServer::new(certified("server_cert.der", "server_key_pkcs8.der"));
    let outcome = web_handshake(
        frame(&pinned(), "127.0.0.1"),
        server.acceptor_taking(groups),
    )
    .await;
    (server, outcome)
}

/// What the handshake settled on, with the handshake completed on both
/// sides, as `version, suite, group` and how many ClientHellos it took.
/// The version and the suite are the same in every case here, so a group
/// taken under another is seen.
fn settled(server: &FakeServer, outcome: &WebOutcome) -> (String, usize) {
    let client = match &outcome.client {
        Ok(pipe) => &pipe.client,
        Err(e) => panic!("the handshake failed: {e}"),
    };
    assert!(
        outcome.server.is_ok(),
        "{:?}",
        outcome.server.as_ref().err()
    );
    let hellos = server.groups();
    assert_eq!(
        hellos.first().and_then(|first| first.first()),
        Some(&NamedGroup::X25519MLKEM768),
        "the groups offered, in order: {hellos:?}"
    );
    (client.negotiated().to_string(), hellos.len())
}

/// gnome-remote-desktop's case: a server preferring the hybrid takes the
/// share the first ClientHello carries.
#[tokio::test]
async fn a_server_taking_the_hybrid_takes_it_without_a_retry() {
    let (server, outcome) = against(&[kx_group::X25519MLKEM768]).await;
    assert_eq!(
        settled(&server, &outcome),
        (
            "TLSv1_3, TLS13_CHACHA20_POLY1305_SHA256, X25519MLKEM768".to_string(),
            1
        )
    );
}

/// The X25519 share goes out beside the hybrid's (RFC 8446 section 4.2.8
/// allows several), through `hybrid_component`, so a server without the
/// hybrid completes the handshake on the first ClientHello.
#[tokio::test]
async fn an_x25519_only_server_takes_the_classical_share_without_a_retry() {
    let (server, outcome) = against(&[kx_group::X25519]).await;
    assert_eq!(
        settled(&server, &outcome),
        (
            "TLSv1_3, TLS13_CHACHA20_POLY1305_SHA256, X25519".to_string(),
            1
        )
    );
}

/// A group offered without a share costs a HelloRetryRequest, and the
/// handshake still completes: the retry path works.
#[tokio::test]
async fn a_secp256r1_only_server_asks_again_and_is_answered() {
    let (server, outcome) = against(&[kx_group::SECP256R1]).await;
    assert_eq!(
        settled(&server, &outcome),
        (
            "TLSv1_3, TLS13_CHACHA20_POLY1305_SHA256, secp256r1".to_string(),
            2
        )
    );
}

/// RFC 10024 sections 4.1 and 7.1: the first ClientHello carries a key
/// share for 0x11EC of 1,216 bytes and one for X25519 (0x001D) of 32,
/// offering the groups in the design's order.
#[test]
fn the_first_client_hello_offers_the_hybrid_first_with_both_key_shares() {
    let mut client = web::Client::new(&frame(&pinned(), "127.0.0.1")).unwrap();
    let hello = client_hello(&client.take_outgoing());
    assert_eq!(hello.groups, [0x11EC, 0x001D, 0x0017, 0x0018]);
    assert_eq!(hello.key_shares, [(0x11EC, 1216), (0x001D, 32)]);
}

/// aws-lc-rs's hybrid, answering with its share cut one byte short of RFC
/// 10024 section 4.2's 1,120: what a server sends when its half of the
/// construction disagrees with ours.
#[derive(Debug)]
struct ShortShare;

impl SupportedKxGroup for ShortShare {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, rustls::Error> {
        kx_group::X25519MLKEM768.start()
    }

    fn start_and_complete(
        &self,
        client_share: &[u8],
    ) -> Result<CompletedKeyExchange, rustls::Error> {
        let mut done = kx_group::X25519MLKEM768.start_and_complete(client_share)?;
        done.pub_key.truncate(1119);
        Ok(done)
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn name(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }

    fn usable_for_version(&self, version: ProtocolVersion) -> bool {
        version == ProtocolVersion::TLSv1_3
    }
}

static SHORT_SHARE: &dyn SupportedKxGroup = &ShortShare;

#[tokio::test]
async fn a_server_share_one_byte_short_is_refused() {
    let (_server, outcome) = against(&[SHORT_SHARE]).await;
    let message = web_refusal(&outcome);
    assert!(message.contains("InvalidKeyShare"), "{message}");
    assert_server_saw_alert(&outcome.server);
}
