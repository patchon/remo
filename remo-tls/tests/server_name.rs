//! Which name the handshake sends: none for an address, the name for a name
//! (RFC 6066 section 3: "Literal IPv4 and IPv6 addresses are not permitted
//! in HostName"), from both clients.
//!
//! The proxy relied on OpenSSL leaving SNI out for an address without saying
//! so, and Secure Transport sent `::1` as SNI (MAC-03). The native client
//! parses an address first, and the browser's client takes the name from
//! the proxy's frame; these pin that rule where every client now takes it
//! from.

#[macro_use]
mod common;

use common::{certified, handshake, FakeServer, Sni, Via, BOTH};
use proptest::prelude::*;
use remo_tls::ServerTls;
use std::net::{Ipv4Addr, Ipv6Addr};

/// The SNI a handshake to `host` through `via`'s client carried. The policy
/// is the one that checks no name, so the handshake completes whatever
/// `host` is, and the question is only what the ClientHello said.
async fn sni_for(via: Via, host: &str) -> Option<String> {
    let server = FakeServer::new(certified("server_cert.der", "server_key_pkcs8.der"));
    let outcome = handshake(via, &ServerTls::insecure(), host, server.acceptor(BOTH)).await;
    assert!(
        outcome.client.is_ok(),
        "{via:?}, {host}: {:?}",
        outcome.client.err()
    );
    match server.sni() {
        Sni::NoHello => panic!("the server saw a ClientHello"),
        Sni::NoName => None,
        Sni::Name(name) => Some(name),
    }
}

both!(an_ipv4_address_is_sent_no_server_name, |via| {
    assert_eq!(sni_for(via, "127.0.0.1").await, None);
});

both!(an_ipv6_address_is_sent_no_server_name, |via| {
    assert_eq!(sni_for(via, "::1").await, None);
});

both!(a_dns_name_is_sent_as_the_server_name, |via| {
    assert_eq!(
        sni_for(via, "rdp.example.test").await.as_deref(),
        Some("rdp.example.test")
    );
});

proptest! {
    // Each case is four whole handshakes, so fewer than proptest's 256.
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn no_address_is_ever_sent_as_a_server_name(
        v4 in any::<[u8; 4]>(),
        v6 in any::<[u16; 8]>(),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        for via in [Via::Native, Via::Web] {
            for host in [
                Ipv4Addr::from(v4).to_string(),
                Ipv6Addr::from(v6).to_string(),
            ] {
                prop_assert_eq!(runtime.block_on(sni_for(via, &host)), None, "{:?}, {}", via, host);
            }
        }
    }
}
