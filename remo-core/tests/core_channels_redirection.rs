//! Characterization of the Server Redirection PDU parser (MS-RDPBCGR
//! 2.2.13.1) through the crate's public API, the way `RdpSession` hands a
//! redirect to a frontend.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use proptest::prelude::*;
use remo_core::protocol::redirection::{
    RedirectCredentials, LB_LOAD_BALANCE_INFO, LB_NOREDIRECT, LB_PASSWORD, LB_TARGET_FQDN,
    LB_USERNAME, REDIRECT_CREDENTIALS, SEC_REDIRECTION_PKT,
};
use remo_core::{RdpError, ServerRedirection};

fn field(bytes: &[u8]) -> Vec<u8> {
    let mut out = (bytes.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(bytes);
    out
}

fn utf16z(s: &str) -> Vec<u8> {
    let mut out: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
    out.extend_from_slice(&[0, 0]);
    out
}

/// pad2Octets, Flags, Length, SessionID, RedirFlags, fields.
fn packet(session_id: u32, flags: u32, fields: &[Vec<u8>]) -> Vec<u8> {
    let len: usize = 12 + fields.iter().map(Vec::len).sum::<usize>();
    let mut out = vec![0, 0];
    out.extend_from_slice(&SEC_REDIRECTION_PKT.to_le_bytes());
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&session_id.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    for f in fields {
        out.extend_from_slice(f);
    }
    out
}

#[test]
fn a_routing_token_handover_reconnects_to_the_same_host_with_one_time_credentials() {
    let b = packet(
        7,
        LB_LOAD_BALANCE_INFO | LB_USERNAME | LB_PASSWORD,
        &[
            field(b"Cookie: msts=1\r\n"),
            field(&utf16z("one-time-user")),
            field(&utf16z("one-time-pass")),
        ],
    );
    let r = ServerRedirection::parse(&b).unwrap();
    assert_eq!(r.session_id, 7);
    assert_eq!(
        r.load_balance_info.as_deref(),
        Some(&b"Cookie: msts=1\r\n"[..])
    );
    assert_eq!(r.username.as_deref(), Some("one-time-user"));
    assert_eq!(r.password.as_deref(), Some("one-time-pass"));
    assert_eq!(r.target_host(), None, "the token routes it");
    assert!(!r.is_informational());
    // The client announces Windows NT and keeps the person's credential for
    // a redirected CredSSP login (D1 of
    // docs/design/2026-10-21-rejoin-after-a-drop.md); the one-time
    // credential is RDSTLS's.
    assert!(!REDIRECT_CREDENTIALS.uses_one_time_credentials());
    assert_eq!(REDIRECT_CREDENTIALS, RedirectCredentials::Original);
    // Neither half of the one-time credential is shown, the user by its
    // length as the password (CLAUDE.md, Logging conventions).
    let shown = format!("{r:?}");
    assert!(!shown.contains("one-time-pass"), "{shown}");
    assert!(!shown.contains("one-time-user"), "{shown}");
    assert!(shown.contains("username: Some(<13 chars>)"), "{shown}");
}

#[test]
fn a_target_fqdn_redirect_names_the_host() {
    let b = packet(0, LB_TARGET_FQDN, &[field(&utf16z("desk.example"))]);
    let r = ServerRedirection::parse(&b).unwrap();
    assert_eq!(r.target_host(), Some("desk.example"));
}

#[test]
fn an_informational_packet_is_flagged_and_needs_no_reconnect() {
    let r = ServerRedirection::parse(&packet(0, LB_NOREDIRECT, &[])).unwrap();
    assert!(r.is_informational());
    assert_eq!(r.target_host(), None);
}

#[test]
fn malformed_packets_are_protocol_errors() {
    let mut wrong_flags = packet(0, 0, &[]);
    wrong_flags[3] = 0;
    let mut short_length = packet(0, 0, &[]);
    short_length[4] = 11;
    for bad in [
        vec![],
        packet(0, 0, &[])[..13].to_vec(),
        wrong_flags,
        short_length,
        packet(0, LB_USERNAME, &[]),
        packet(0, LB_USERNAME, &[field(&[0x61])]),
    ] {
        assert!(matches!(
            ServerRedirection::parse(&bad),
            Err(RdpError::Protocol(_))
        ));
    }
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..64)) {
        if let Ok(r) = ServerRedirection::parse(&data) {
            let _ = (r.target_host(), r.is_informational(), format!("{r:?}"));
        }
    }
}
