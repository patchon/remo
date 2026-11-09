//! Shared helpers for the `nla_*` integration tests: a scripted
//! [`Transport`], a fixed random source, MS-NLMP 4.2 constants and a small
//! DER walker. Everything here uses only the crate's public API.
#![allow(dead_code)]
// each test binary uses a different subset

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use async_trait::async_trait;
use remo_core::error::RdpError;
use remo_core::protocol::nla::ntlm::NtlmRng;
use remo_core::protocol::Transport;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

pub fn hex(s: &str) -> Vec<u8> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

// ── scripted transport

pub type Inbox = Rc<RefCell<VecDeque<u8>>>;
pub type Sent = Rc<RefCell<Vec<Vec<u8>>>>;

/// Server bytes are queued in `inbox`, every client send is recorded in
/// `sent`; `recv_exact` pends until the requested bytes are all there and
/// `start_tls` hands back `pub_key`.
pub struct Scripted {
    pub inbox: Inbox,
    pub sent: Sent,
    pub pub_key: Vec<u8>,
}

impl Scripted {
    pub fn new() -> (Self, Inbox, Sent) {
        let inbox: Inbox = Rc::default();
        let sent: Sent = Rc::default();
        let transport = Scripted {
            inbox: inbox.clone(),
            sent: sent.clone(),
            pub_key: Vec::new(),
        };
        (transport, inbox, sent)
    }
}

#[async_trait(?Send)]
impl Transport for Scripted {
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        self.sent.borrow_mut().push(data.to_vec());
        Ok(())
    }

    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        let inbox = self.inbox.clone();
        std::future::poll_fn(move |_cx| {
            let mut inbox = inbox.borrow_mut();
            if inbox.len() >= n {
                Poll::Ready(Ok(inbox.drain(..n).collect()))
            } else {
                Poll::Pending
            }
        })
        .await
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        Ok(self.pub_key.clone())
    }
}

pub fn feed(inbox: &Inbox, bytes: &[u8]) {
    inbox.borrow_mut().extend(bytes.iter().copied());
}

pub fn poll_once<F: Future>(fut: &mut Pin<Box<F>>) -> Poll<F::Output> {
    fut.as_mut().poll(&mut Context::from_waker(Waker::noop()))
}

pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = Box::pin(fut);
    match poll_once(&mut fut) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("future pended: scripted bytes missing"),
    }
}

// ── fixed random source

pub struct FixedRng(pub Vec<u8>);

impl NtlmRng for FixedRng {
    fn fill(&mut self, buf: &mut [u8]) -> Result<(), RdpError> {
        let take: Vec<u8> = self.0.drain(..buf.len()).collect();
        buf.copy_from_slice(&take);
        Ok(())
    }
}

// ── MS-NLMP 4.2.1 common values and the 4.2.4.3 CHALLENGE

pub const SERVER_CHALLENGE: [u8; 8] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
pub const CLIENT_CHALLENGE: [u8; 8] = [0xaa; 8];
pub const RANDOM_SESSION_KEY: [u8; 16] = [0x55; 16];

pub fn challenge_4_2_4_3() -> Vec<u8> {
    hex(
        "4e544c4d53535000 02000000 0c000c00 38000000 33828ae2 0123456789abcdef \
         0000000000000000 24002400 44000000 0600701700 00000f \
         530065007200760065007200 \
         02000c0044006f006d00610069006e00 01000c00530065007200760065007200 00000000",
    )
}

// ── DER walker for TSRequests the client sends

pub fn der_length(data: &[u8], pos: &mut usize) -> usize {
    let b = data[*pos] as usize;
    *pos += 1;
    if b & 0x80 == 0 {
        return b;
    }
    let n = b & 0x7F;
    let mut len = 0;
    for _ in 0..n {
        len = (len << 8) | data[*pos] as usize;
        *pos += 1;
    }
    len
}

/// (tag, content) of every TLV directly inside `data`.
pub fn tlvs(data: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let tag = data[pos];
        pos += 1;
        let len = der_length(data, &mut pos);
        out.push((tag, data[pos..pos + len].to_vec()));
        pos += len;
    }
    out
}

/// The children of a TSRequest SEQUENCE.
pub fn ts_request_fields(data: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let outer = tlvs(data);
    assert_eq!(outer.len(), 1, "one top-level TLV");
    assert_eq!(outer[0].0, 0x30);
    tlvs(&outer[0].1)
}

pub fn field(fields: &[(u8, Vec<u8>)], tag: u8) -> Option<Vec<u8>> {
    fields
        .iter()
        .find(|(t, _)| *t == tag)
        .map(|(_, v)| v.clone())
}

/// `[n] OCTET STRING` content.
pub fn octet_string_in(fields: &[(u8, Vec<u8>)], tag: u8) -> Option<Vec<u8>> {
    field(fields, tag).map(|v| {
        let inner = tlvs(&v);
        assert_eq!(inner.len(), 1);
        assert_eq!(inner[0].0, 0x04);
        inner[0].1.clone()
    })
}

/// The NTLM token inside `[1] negoTokens`.
pub fn nego_token(data: &[u8]) -> Option<Vec<u8>> {
    let nego = field(&ts_request_fields(data), 0xA1)?;
    let seq_of = tlvs(&nego);
    let seq = tlvs(&seq_of[0].1);
    let a0 = tlvs(&seq[0].1);
    let os = tlvs(&a0[0].1);
    Some(os[0].1.clone())
}

/// TSRequest as a server builds it: version, optional token, optional
/// pubKeyAuth.
pub fn server_ts_request(version: u8, token: &[u8], pub_key_auth: &[u8]) -> Vec<u8> {
    fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        let len = content.len();
        if len < 0x80 {
            out.push(len as u8);
        } else if len < 0x100 {
            out.extend_from_slice(&[0x81, len as u8]);
        } else {
            out.extend_from_slice(&[0x82, (len >> 8) as u8, len as u8]);
        }
        out.extend_from_slice(content);
        out
    }
    let mut fields = tlv(0xA0, &tlv(0x02, &[version]));
    if !token.is_empty() {
        let nego = tlv(0x30, &tlv(0x30, &tlv(0xA0, &tlv(0x04, token))));
        fields.extend_from_slice(&tlv(0xA1, &nego));
    }
    if !pub_key_auth.is_empty() {
        fields.extend_from_slice(&tlv(0xA3, &tlv(0x04, pub_key_auth)));
    }
    tlv(0x30, &fields)
}

/// (len, offset) of an NTLM message field header at `at`.
pub fn ntlm_field(msg: &[u8], at: usize) -> (usize, usize) {
    let len = u16::from_le_bytes([msg[at], msg[at + 1]]) as usize;
    let off = u32::from_le_bytes([msg[at + 4], msg[at + 5], msg[at + 6], msg[at + 7]]) as usize;
    (len, off)
}

pub fn ntlm_payload(msg: &[u8], at: usize) -> Vec<u8> {
    let (len, off) = ntlm_field(msg, at);
    msg[off..off + len].to_vec()
}

// ── the server's pubKeyAuth (MS-CSSP 3.1.5 step 4)

/// The clientNonce a [`FixedRng`] hands out after the NTLM randoms, for the
/// tests that queue the server's whole answer before the client runs.
pub const CLIENT_NONCE: [u8; 32] = [0x77; 32];

/// The `[5] clientNonce` of a TSRequest the client sent (MS-CSSP 2.2.1).
pub fn client_nonce(data: &[u8]) -> Option<Vec<u8>> {
    octet_string_in(&ts_request_fields(data), 0xA5)
}

/// GSS_WrapEx as a version 5 or 6 server does it at MS-CSSP 3.1.5 step 4:
/// SHA-256 over the Server-To-Client label, the client's `nonce` and its
/// public key, sealed under the server-to-client keys (MS-NLMP 3.4.5.2,
/// 3.4.5.3) at sequence number 0. Written out here, not taken from the
/// crate, so the tests stay an independent implementation of the peer.
pub fn server_pub_key_auth(exported_session_key: &[u8], pub_key: &[u8], nonce: &[u8]) -> Vec<u8> {
    use md5::Digest;
    use remo_core::protocol::nla::ntlm::{hmac_md5, Rc4Cipher};

    let derive = |magic: &[u8]| -> [u8; 16] {
        md5::Md5::digest([exported_session_key, magic].concat()).into()
    };
    let seal_key = derive(b"session key to server-to-client sealing key magic constant\0");
    let sign_key = derive(b"session key to server-to-client signing key magic constant\0");
    let mut hash = sha2::Sha256::new();
    hash.update(b"CredSSP Server-To-Client Binding Hash\0");
    hash.update(nonce);
    hash.update(pub_key);
    let plain = hash.finalize().to_vec();
    let mut rc4 = Rc4Cipher::new(&seal_key);
    let sealed = rc4.process(&plain);
    let checksum = hmac_md5(&sign_key, &[&0u32.to_le_bytes()[..], &plain].concat());
    let sealed_checksum = rc4.process(&checksum[..8]);
    [
        &[0x01u8, 0x00, 0x00, 0x00][..],
        &sealed_checksum,
        &0u32.to_le_bytes(),
        &sealed,
    ]
    .concat()
}

/// What the client seals into its pubKeyAuth from version 5 on (MS-CSSP
/// 3.1.5): SHA-256 over the Client-To-Server label, its nonce and the key.
pub fn client_binding_hash(nonce: &[u8], pub_key: &[u8]) -> Vec<u8> {
    use sha2::Digest;

    let mut hash = sha2::Sha256::new();
    hash.update(b"CredSSP Client-To-Server Binding Hash\0");
    hash.update(nonce);
    hash.update(pub_key);
    hash.finalize().to_vec()
}
