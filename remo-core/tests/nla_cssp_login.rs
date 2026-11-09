//! CredSSP through the public API: the three-message exchange verified
//! server-side, and RdpSession::login driving X.224 -> TLS -> CredSSP ->
//! MCS over a scripted transport.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod nla_support;

use md5::Digest;
use nla_support::*;
use remo_core::client::{Credentials, LoginOptions, RdpSession};
use remo_core::protocol::nla::cssp::Cssp;
use remo_core::protocol::nla::ntlm::{hmac_md5, ntowfv2, rc4_crypt, to_utf16_le, Ntlm, Rc4Cipher};

const PUB_KEY: [u8; 24] = [0xC0; 24];

fn spec_ntlm(password: &str) -> Ntlm {
    Ntlm::with_rng_and_clock(
        "Domain",
        "User",
        password,
        Box::new(FixedRng(
            [
                &CLIENT_CHALLENGE[..],
                &RANDOM_SESSION_KEY[..],
                &CLIENT_NONCE[..],
            ]
            .concat(),
        )),
        Box::new(|| [0; 8]),
    )
}

/// What a server does with AUTHENTICATE (MS-NLMP 3.3.2): recompute
/// NTProofStr from the password and recover the ExportedSessionKey.
fn server_exported_session_key(authenticate: &[u8], password: &str) -> Vec<u8> {
    let key = ntowfv2(password, "User", "Domain");
    let nt = ntlm_payload(authenticate, 20);
    let (proof, temp) = nt.split_at(16);
    assert_eq!(
        proof,
        &hmac_md5(&key, &[&SERVER_CHALLENGE[..], temp].concat())[..]
    );
    let session_base_key = hmac_md5(&key, proof);
    rc4_crypt(&session_base_key, &ntlm_payload(authenticate, 52)).unwrap()
}

/// GSS_UnwrapEx with the client-to-server keys (MS-NLMP 3.4.5.2, 3.4.5.3).
struct Unsealer {
    rc4: Rc4Cipher,
    sign_key: Vec<u8>,
}

impl Unsealer {
    fn new(exported_session_key: &[u8]) -> Self {
        let seal_key: [u8; 16] = md5::Md5::digest(
            [
                exported_session_key,
                b"session key to client-to-server sealing key magic constant\0",
            ]
            .concat(),
        )
        .into();
        let sign_key = md5::Md5::digest(
            [
                exported_session_key,
                b"session key to client-to-server signing key magic constant\0",
            ]
            .concat(),
        );
        Unsealer {
            rc4: Rc4Cipher::new(&seal_key),
            sign_key: sign_key.to_vec(),
        }
    }

    fn unseal(&mut self, wrapped: &[u8], seq: u32) -> Vec<u8> {
        assert_eq!(&wrapped[..4], &[1, 0, 0, 0]);
        assert_eq!(&wrapped[12..16], &seq.to_le_bytes());
        let plain = self.rc4.process(&wrapped[16..]);
        let checksum = hmac_md5(&self.sign_key, &[&seq.to_le_bytes()[..], &plain].concat());
        assert_eq!(&wrapped[4..12], &self.rc4.process(&checksum[..8])[..]);
        plain
    }
}

/// TSPasswordCreds password out of a TSCredentials.
fn password_of(ts_credentials: &[u8]) -> Vec<u8> {
    let outer = tlvs(ts_credentials);
    let fields = tlvs(&outer[0].1);
    let creds = octet_string_in(&fields, 0xA1).unwrap();
    let pw = tlvs(&creds);
    let pw = tlvs(&pw[0].1);
    octet_string_in(&pw, 0xA2).unwrap()
}

#[test]
fn credssp_exchange_verifies_server_side() {
    let (transport, inbox, sent) = Scripted::new();
    let mut cssp = Cssp::with_ntlm(transport, spec_ntlm("Password"));
    feed(&inbox, &server_ts_request(6, &challenge_4_2_4_3(), &[]));
    feed(
        &inbox,
        &server_ts_request(
            6,
            &[],
            &server_pub_key_auth(&RANDOM_SESSION_KEY, &PUB_KEY, &CLIENT_NONCE),
        ),
    );
    block_on(cssp.authenticate(&PUB_KEY)).unwrap();
    let sent = sent.borrow();
    assert_eq!(sent.len(), 3);

    let negotiate = nego_token(&sent[0]).unwrap();
    assert_eq!(&negotiate[..12], b"NTLMSSP\0\x01\0\0\0");
    let authenticate = nego_token(&sent[1]).unwrap();
    assert_eq!(&authenticate[..12], b"NTLMSSP\0\x03\0\0\0");
    let esk = server_exported_session_key(&authenticate, "Password");
    assert_eq!(esk, RANDOM_SESSION_KEY.to_vec());

    let mut unsealer = Unsealer::new(&esk);
    let f2 = ts_request_fields(&sent[1]);
    assert_eq!(octet_string_in(&f2, 0xA5).unwrap(), CLIENT_NONCE);
    assert_eq!(
        unsealer.unseal(&octet_string_in(&f2, 0xA3).unwrap(), 0),
        client_binding_hash(&CLIENT_NONCE, &PUB_KEY)
    );
    let f3 = ts_request_fields(&sent[2]);
    assert!(nego_token(&sent[2]).is_none());
    let creds = unsealer.unseal(&octet_string_in(&f3, 0xA2).unwrap(), 1);
    assert_eq!(password_of(&creds), to_utf16_le("Password"));
    assert!(inbox.borrow().is_empty());
}

#[test]
fn credssp_exchange_fails_before_credentials_on_a_bad_challenge() {
    let (transport, inbox, sent) = Scripted::new();
    let mut cssp = Cssp::with_ntlm(transport, spec_ntlm("Password"));
    feed(&inbox, &server_ts_request(6, &[0; 20], &[]));
    assert!(block_on(cssp.authenticate(&PUB_KEY)).is_err());
    assert_eq!(sent.borrow().len(), 1);
}

/// X.224 Connection Confirm selecting PROTOCOL_HYBRID, TPKT framed.
fn connection_confirm_hybrid() -> Vec<u8> {
    hex("03 00 00 13 0E D0 00 00 12 34 00 02 00 08 00 02 00 00 00")
}

#[test]
fn login_runs_x224_tls_and_credssp_then_sends_mcs_connect_initial() {
    let (mut transport, inbox, sent) = Scripted::new();
    transport.pub_key = PUB_KEY.to_vec();
    feed(&inbox, &connection_confirm_hybrid());
    feed(&inbox, &server_ts_request(6, &challenge_4_2_4_3(), &[]));
    let options = LoginOptions::new(
        Credentials {
            domain: "Domain".into(),
            user: "User".into(),
            password: "Password".into(),
        },
        1280,
        800,
    );
    let mut fut = Box::pin(RdpSession::login(transport, &options));
    assert!(
        poll_once(&mut fut).is_pending(),
        "waits for the server pubKeyAuth"
    );

    // login draws its own ExportedSessionKey from the OS CSPRNG, so the reply
    // can only be sealed once the AUTHENTICATE it is carried in is out.
    let authenticate = nego_token(&sent.borrow()[2]).unwrap();
    let nonce = client_nonce(&sent.borrow()[2]).expect("[5] clientNonce");
    let esk = server_exported_session_key(&authenticate, "Password");
    feed(
        &inbox,
        &server_ts_request(6, &[], &server_pub_key_auth(&esk, &PUB_KEY, &nonce)),
    );
    assert!(
        poll_once(&mut fut).is_pending(),
        "waits for the MCS Connect Response"
    );
    let sent = sent.borrow();
    assert_eq!(sent.len(), 5);

    // X.224 CR with the mstshash cookie, then the three TSRequests
    assert_eq!(&sent[0][..2], &[0x03, 0x00]);
    assert_eq!(sent[0][5], 0xE0);
    assert!(sent[0].windows(22).any(|w| w == b"Cookie: mstshash=User\r"));
    let negotiate = nego_token(&sent[1]).unwrap();
    assert_eq!(&negotiate[..12], b"NTLMSSP\0\x01\0\0\0");
    let mut unsealer = Unsealer::new(&esk);
    let f2 = ts_request_fields(&sent[2]);
    assert_eq!(
        unsealer.unseal(&octet_string_in(&f2, 0xA3).unwrap(), 0),
        client_binding_hash(&nonce, &PUB_KEY)
    );
    let f3 = ts_request_fields(&sent[3]);
    let creds = unsealer.unseal(&octet_string_in(&f3, 0xA2).unwrap(), 1);
    assert_eq!(password_of(&creds), to_utf16_le("Password"));

    // then MCS Connect Initial over TPKT/X.224 data
    assert_eq!(&sent[4][..2], &[0x03, 0x00]);
    assert_eq!(&sent[4][4..9], &[0x02, 0xF0, 0x80, 0x7F, 0x65]);
}

#[test]
fn login_fails_when_the_server_answers_credssp_with_garbage() {
    let (mut transport, inbox, sent) = Scripted::new();
    transport.pub_key = PUB_KEY.to_vec();
    feed(&inbox, &connection_confirm_hybrid());
    feed(&inbox, &[0x03, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00]);
    let options = LoginOptions::new(
        Credentials {
            domain: String::new(),
            user: "alice".into(),
            password: "secret".into(),
        },
        1280,
        800,
    );
    let mut fut = Box::pin(RdpSession::login(transport, &options));
    assert!(matches!(
        poll_once(&mut fut),
        std::task::Poll::Ready(Err(_))
    ));
    assert_eq!(sent.borrow().len(), 2);
}

/// SEC-02: a peer that cannot seal the public key back never sees
/// TSCredentials, so the password stays out of the wire.
#[test]
fn login_stops_before_credentials_when_the_server_pub_key_auth_is_wrong() {
    let (mut transport, inbox, sent) = Scripted::new();
    transport.pub_key = PUB_KEY.to_vec();
    feed(&inbox, &connection_confirm_hybrid());
    feed(&inbox, &server_ts_request(6, &challenge_4_2_4_3(), &[]));
    feed(&inbox, &server_ts_request(6, &[], &[0x99; 32]));
    let options = LoginOptions::new(
        Credentials {
            domain: "Domain".into(),
            user: "User".into(),
            password: "Password".into(),
        },
        1280,
        800,
    );
    assert!(matches!(
        poll_once(&mut Box::pin(RdpSession::login(transport, &options))),
        std::task::Poll::Ready(Err(_))
    ));
    let sent = sent.borrow();
    assert_eq!(sent.len(), 3, "X.224 CR, NEGOTIATE, AUTHENTICATE");
    assert!(field(&ts_request_fields(&sent[2]), 0xA2).is_none());
}
