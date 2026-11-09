//! Who the request really came from (PRX-12).
//!
//! The relay is meant to sit behind an auth gateway, so the peer of every
//! connection is that gateway and the logs name it rather than the person
//! using the browser: abuse cannot be attributed, and a per-client limit
//! has nothing to count. The gateway does say who it forwarded for, in
//! `X-Forwarded-For`, but that header is a request header like any other:
//! a client that reaches the relay directly writes whatever it likes in
//! it.
//!
//! So the header is read only from a peer the operator named with
//! `--trusted-proxy`, and even then for two things alone: to name the
//! client in the log, and to count a client's sessions against
//! `--max-sessions-per-client` (`docs/design/2026-10-25-sessions-per-client.md`,
//! DEC-042), a ceiling a lying proxy can only loosen for itself under the
//! process-wide one. No other check reads it: the target allowlist, the
//! origin check and the process-wide ceilings all work on what the socket
//! says.

use crate::policy::{canonical, Cidr};
use axum::http::HeaderMap;
use std::net::{IpAddr, SocketAddr};

/// The de facto forwarding header. `Forwarded` (RFC 7239) and `X-Real-IP`
/// are not read: one header is one thing to get wrong, and this is the one
/// every gateway in front of this relay writes.
const X_FORWARDED_FOR: &str = "x-forwarded-for";

/// The address to blame for a request: the peer itself, or, when the peer
/// is a trusted proxy, the rightmost `X-Forwarded-For` entry that is not a
/// trusted proxy either.
///
/// The chain is walked from the right because that end is the one that was
/// written by someone who was asked to: each proxy appends the peer it saw,
/// so every entry past the last trusted one is the client's own text. The
/// walk stops at the peer whenever the chain says nothing the peer did not
/// already say, so the result is never less trustworthy than the socket.
///
/// The answer is always canonical, the peer included: a dual-stack listener
/// reports an IPv4 client as `::ffff:a.b.c.d`, and a caller comparing the
/// two spellings would read a client that came straight here as one some
/// proxy forwarded.
pub fn client_addr(peer: IpAddr, headers: &HeaderMap, trusted: &[Cidr]) -> IpAddr {
    let peer = canonical(peer);
    let is_trusted = |ip: IpAddr| trusted.iter().any(|entry| entry.contains(ip));
    if !is_trusted(peer) {
        return peer;
    }
    // Several proxies may each add their own header line; the lines are
    // read in order, which is the order the entries were appended in.
    let mut chain = Vec::new();
    for value in headers.get_all(X_FORWARDED_FOR) {
        // A value whose bytes are not visible ASCII is not what a proxy
        // wrote, and a chain that cannot be read cannot be walked.
        let Ok(value) = value.to_str() else {
            return peer;
        };
        chain.extend(value.split(','));
    }
    for entry in chain.iter().rev() {
        // The obfuscated identifiers RFC 7239 6.3 allows, and anything else
        // that is not an address, end the walk: what is left of them names
        // no one.
        let Some(ip) = parse_entry(entry) else {
            return peer;
        };
        if !is_trusted(ip) {
            return ip;
        }
    }
    peer
}

/// One `X-Forwarded-For` entry as the address it names. The header is
/// specified as a bare address, but proxies do write the bracketed IPv6
/// node name of RFC 7239 6.1 and the port of 6.2, so those are read too.
fn parse_entry(entry: &str) -> Option<IpAddr> {
    let entry = entry.trim();
    let ip = entry
        .parse::<IpAddr>()
        .or_else(|_| entry.parse::<SocketAddr>().map(|s| s.ip()))
        .ok()
        .or_else(|| {
            entry
                .strip_prefix('[')?
                .strip_suffix(']')?
                .parse::<IpAddr>()
                .ok()
        })?;
    Some(canonical(ip))
}

/// How a request's origin is written in the log: the peer alone, or the
/// client a trusted proxy forwarded for and the proxy that vouched for it,
/// since the second one is what an operator greps for in the gateway's own
/// log.
pub fn client_label(peer: SocketAddr, client: IpAddr) -> String {
    if client == canonical(peer.ip()) {
        peer.to_string()
    } else {
        format!("{client} via {peer}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn trusted(entries: &[&str]) -> Vec<Cidr> {
        entries.iter().map(|e| Cidr::parse(e).unwrap()).collect()
    }

    /// `X-Forwarded-For` as the gateway sends it: one header line per
    /// element of `values`, which is how several proxies in a row write it.
    fn headers(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(X_FORWARDED_FOR, value.parse().unwrap());
        }
        headers
    }

    #[test]
    fn client_addr_uses_forwarded_for_only_from_trusted_proxy() {
        let chain = headers(&["1.2.3.4, 10.0.0.5"]);
        assert_eq!(
            client_addr(ip("10.0.0.5"), &chain, &trusted(&["10.0.0.5"])),
            ip("1.2.3.4")
        );
        // The same request from a peer nobody vouched for: the header is
        // whatever that peer typed, so it is not read at all. The chain
        // has to name someone other than the peer for that to be visible;
        // one whose rightmost entry is the peer gives the same answer
        // whether the header was read or ignored.
        let forged = headers(&["1.2.3.4, 203.0.113.9"]);
        assert_eq!(client_addr(ip("10.0.0.5"), &forged, &[]), ip("10.0.0.5"));
        assert_eq!(client_addr(ip("10.0.0.5"), &chain, &[]), ip("10.0.0.5"));
        // Everything left of the rightmost untrusted entry is the client's
        // own doing: the gateway appended the peer it saw, and that is the
        // last entry anyone vouches for.
        let partly_forged = headers(&["evil, 1.2.3.4"]);
        assert_eq!(
            client_addr(ip("10.0.0.5"), &partly_forged, &trusted(&["10.0.0.5"])),
            ip("1.2.3.4")
        );
    }

    #[test]
    fn an_untrusted_peer_cannot_name_a_client() {
        // The header as it arrives when there is no proxy in front of the
        // relay, or one the operator did not name with --trusted-proxy:
        // it was written by whoever opened the socket, so no spelling of
        // it, and no number of header lines, names anyone but that peer.
        for chain in [
            &["1.2.3.4"][..],
            &["1.2.3.4:51000"],
            &["[2001:db8::1]"],
            &["::ffff:1.2.3.4"],
            &["10.0.0.9, 1.2.3.4"],
            &["1.2.3.4", "2001:db8::1"],
        ] {
            let sent = headers(chain);
            assert_eq!(
                client_addr(ip("203.0.113.9"), &sent, &[]),
                ip("203.0.113.9"),
                "{chain:?}"
            );
            // Trusting the addresses the header names does not help it
            // either: --trusted-proxy says who may be believed, and that
            // is the peer, never what the peer wrote about itself.
            assert_eq!(
                client_addr(
                    ip("203.0.113.9"),
                    &sent,
                    &trusted(&["10.0.0.0/8", "1.2.3.4"])
                ),
                ip("203.0.113.9"),
                "{chain:?}"
            );
        }
    }

    #[test]
    fn a_chain_of_trusted_proxies_is_walked_to_the_client() {
        let chain = headers(&["1.2.3.4, 10.0.0.9", "10.0.0.5"]);
        assert_eq!(
            client_addr(ip("10.0.0.5"), &chain, &trusted(&["10.0.0.0/8"])),
            ip("1.2.3.4")
        );
    }

    #[test]
    fn a_chain_that_is_all_trusted_names_the_peer() {
        let chain = headers(&["10.0.0.9, 10.0.0.5"]);
        assert_eq!(
            client_addr(ip("10.0.0.5"), &chain, &trusted(&["10.0.0.0/8"])),
            ip("10.0.0.5")
        );
        // The same peer as a dual-stack listener reports it: the answer is
        // still the address the operator would recognise, not its mapped
        // spelling, or the label below would read it as someone else.
        assert_eq!(
            client_addr(ip("::ffff:10.0.0.5"), &chain, &trusted(&["10.0.0.0/8"])),
            ip("10.0.0.5")
        );
    }

    #[test]
    fn a_mapped_peer_is_named_as_itself_when_no_proxy_is_trusted() {
        // The default deployment on a `[::]` listener: an IPv4 client's peer
        // is ::ffff:10.0.0.5, and every answer client_addr gives is compared
        // against canonical(peer.ip()) by client_label. A peer handed back
        // in its mapped spelling never matches, so every plain client was
        // logged as having come "via" itself.
        let peer: SocketAddr = "[::ffff:10.0.0.5]:51000".parse().unwrap();
        let client = client_addr(peer.ip(), &HeaderMap::new(), &[]);
        assert_eq!(client, ip("10.0.0.5"));
        assert_eq!(client_label(peer, client), "[::ffff:10.0.0.5]:51000");
    }

    #[test]
    fn a_mapped_peer_is_named_as_itself_when_the_chain_says_nothing() {
        // The two remaining ways out of the walk, from a trusted mapped
        // peer: a chain that is all trusted, and one that ends in something
        // that names no one. Neither may rename the peer either.
        let peer: SocketAddr = "[::ffff:10.0.0.5]:51000".parse().unwrap();
        for value in ["10.0.0.9, 10.0.0.5", "1.2.3.4, unknown", ""] {
            let client = client_addr(peer.ip(), &headers(&[value]), &trusted(&["10.0.0.0/8"]));
            assert_eq!(client, ip("10.0.0.5"), "{value:?}");
            assert_eq!(
                client_label(peer, client),
                "[::ffff:10.0.0.5]:51000",
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_broken_chain_names_the_peer() {
        // The rightmost entry is what the trusted proxy itself wrote; when
        // that is not an address the chain says nothing about the client.
        for value in ["1.2.3.4, unknown", "_hidden", ""] {
            assert_eq!(
                client_addr(ip("10.0.0.5"), &headers(&[value]), &trusted(&["10.0.0.5"])),
                ip("10.0.0.5"),
                "{value:?}"
            );
        }
    }

    #[test]
    fn an_entry_may_carry_a_port_or_brackets() {
        for (value, client) in [
            ("1.2.3.4:51000", "1.2.3.4"),
            ("[2001:db8::1]:51000", "2001:db8::1"),
            ("[2001:db8::1]", "2001:db8::1"),
            ("::ffff:1.2.3.4", "1.2.3.4"),
        ] {
            assert_eq!(
                client_addr(ip("10.0.0.5"), &headers(&[value]), &trusted(&["10.0.0.5"])),
                ip(client),
                "{value:?}"
            );
        }
    }

    #[test]
    fn a_mapped_peer_matches_the_ipv4_entry_it_names() {
        // A dual-stack listener reports an IPv4 client as ::ffff:10.0.0.5,
        // which is the address the operator wrote as 10.0.0.5.
        let chain = headers(&["1.2.3.4"]);
        assert_eq!(
            client_addr(ip("::ffff:10.0.0.5"), &chain, &trusted(&["10.0.0.5"])),
            ip("1.2.3.4")
        );
    }

    #[test]
    fn cidr_parses_an_address_a_network_and_nothing_else() {
        assert!(Cidr::parse("10.0.0.5").unwrap().contains(ip("10.0.0.5")));
        assert!(!Cidr::parse("10.0.0.5").unwrap().contains(ip("10.0.0.6")));
        assert!(Cidr::parse("10.0.0.0/8").unwrap().contains(ip("10.9.9.9")));
        assert!(!Cidr::parse("10.0.0.0/8").unwrap().contains(ip("11.0.0.1")));
        assert!(Cidr::parse("2001:db8::/32")
            .unwrap()
            .contains(ip("2001:db8::1")));
        // A v4 rule never covers a v6 address and the other way round.
        assert!(!Cidr::parse("0.0.0.0/0")
            .unwrap()
            .contains(ip("2001:db8::1")));
        for bad in ["10.0.0.5/8", "10.0.0.0/33", "rdp.example", "10.0.0.0/x", ""] {
            assert!(Cidr::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_label_names_the_proxy_a_forwarded_client_came_through() {
        let peer: SocketAddr = "10.0.0.5:51000".parse().unwrap();
        assert_eq!(client_label(peer, ip("10.0.0.5")), "10.0.0.5:51000");
        assert_eq!(
            client_label(peer, ip("1.2.3.4")),
            "1.2.3.4 via 10.0.0.5:51000"
        );
    }

    /// One header line as an untrusted peer may write it. Arbitrary text
    /// alone is not enough to test the trust decision with: the walk only
    /// reaches that decision for an entry `parse_entry` reads, and text
    /// that spells an address by chance is far too rare to rely on, so
    /// the addresses are drawn and the junk is put around them.
    fn forged_header() -> impl Strategy<Value = String> {
        let address = any::<IpAddr>;
        let junk = "[ -~]{0,40}";
        prop_oneof![
            address().prop_map(|ip| ip.to_string()),
            (address(), any::<u16>()).prop_map(|(ip, port)| SocketAddr::new(ip, port).to_string()),
            (junk, address()).prop_map(|(junk, ip)| format!("{junk}, {ip}")),
            (address(), junk).prop_map(|(ip, junk)| format!("{ip}, {junk}")),
            "[ -~]{0,200}",
        ]
    }

    proptest! {
        /// The security property: whatever the header says, a peer the
        /// operator did not name is never allowed to rename itself.
        #[test]
        fn an_untrusted_peer_is_never_renamed_by_the_header(
            values in prop::collection::vec(forged_header(), 0..4),
        ) {
            let mut headers = HeaderMap::new();
            for value in &values {
                if let Ok(value) = value.parse() {
                    headers.append(X_FORWARDED_FOR, value);
                }
            }
            prop_assert_eq!(
                client_addr(ip("203.0.113.9"), &headers, &trusted(&["10.0.0.0/8"])),
                ip("203.0.113.9")
            );
        }
    }
}
