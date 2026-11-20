//! A TLS peer for crates whose tests may not name rustls, which is the
//! wasm's (`remo-wasm/tests/wasm_one_verifier.rs` fails the build if it
//! does): a rustls server with no I/O of its own, on aws-lc-rs, presenting
//! `tests/fixtures/server_cert.der`, or `tests/fixtures/expired_cert.pem`,
//! which has the same key. Feature `testing`, which implies `native`; never
//! for a binary.
//!
//! It is driven as `web::Client` is, bytes in through [`FixtureServer::feed`]
//! and out through [`FixtureServer::take_outgoing`], so a test carries the
//! bytes between the two by hand, or through the transport under test, and
//! needs no socket. Every method takes and returns bytes or this crate's own
//! types: the public API names no rustls type here either.
//!
//! A record no rustls server sends, such as a TLS 1.2 HelloRequest, comes
//! from a [`FixtureServer::tls12`] server once rustls has handed its keys
//! over to [`Tls12Records`], which seals what the test says under them.

use crate::pin_of;
use crate::pump;
use remo_spki as spki;
use rustls::crypto::aws_lc_rs::cipher_suite as aws_lc_rs_suite;
use rustls::crypto::cipher::{
    InboundOpaqueMessage, MessageDecrypter, MessageEncrypter, OutboundPlainMessage,
};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{
    ConnectionTrafficSecrets, ContentType, ProtocolVersion, ServerConfig, ServerConnection,
    SupportedCipherSuite, SupportedProtocolVersion,
};
use std::fmt;
use std::io::Write;
use std::sync::Arc;

/// `tests/fixtures/server_cert.der`: a self-signed RSA-2048 certificate for
/// CN=remo-test, good until 2126, CA:TRUE, with `IP:127.0.0.1` as its one
/// subjectAltName. Its pin is `sha256//OCb11GIc+1SIVxVV04cFH91Q/8kaIfkukj+HOF00j0I=`,
/// which [`FixtureServer::pin`] computes from these bytes.
///
/// CA:TRUE is what gnome-remote-desktop's certificate is too, and what no
/// CA check takes as a server's own certificate (webpki's
/// `CaUsedAsEndEntity`, `tests/refusals.rs`), so a test against this server
/// pins it, as a grd user does, rather than verifying it by roots.
const CERT_DER: &[u8] = include_bytes!("../tests/fixtures/server_cert.der");
/// Its key, PKCS#8 DER.
const KEY_DER: &[u8] = include_bytes!("../tests/fixtures/server_key_pkcs8.der");
/// `tests/fixtures/expired_cert.pem`: self-signed with [`KEY_DER`], so its
/// pin is [`CERT_DER`]'s, and good from 2020-01-01 to 2021-01-01 alone
/// (`tests/stream.rs` has the command that made it).
const EXPIRED_CERT_PEM: &[u8] = include_bytes!("../tests/fixtures/expired_cert.pem");

/// The suite a [`FixtureServer::choosing`] server takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerSuite {
    /// TLS_AES_256_GCM_SHA384, which Windows Server 2025 and Windows 11
    /// take.
    Aes256Gcm13,
    /// TLS_AES_128_GCM_SHA256.
    Aes128Gcm13,
    /// TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384, which Windows 10, Server 2016
    /// and 2019 take.
    Aes256Gcm12,
    /// TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256.
    Aes128Gcm12,
}

/// A rustls server with no I/O of its own, on aws-lc-rs, over TLS 1.3 and
/// 1.2, presenting a fixture certificate and signing with the fixture key.
pub struct FixtureServer {
    conn: ServerConnection,
    /// What `feed` has decrypted and `read_plain` has not yet taken, kept
    /// here for the reason `web::Client` keeps its own: rustls refuses the
    /// next `read_tls` while 16 KiB of decrypted plaintext awaits its reader.
    plain: Vec<u8>,
    peer_closed: bool,
}

impl FixtureServer {
    /// A server at the start of its handshake. Nothing here can fail: the
    /// provider offers both versions, the fixture key is the certificate's,
    /// and both are compiled in.
    pub fn new() -> Self {
        Self::presenting(CertificateDer::from(CERT_DER))
    }

    /// A server like [`FixtureServer::new`]'s that presents a certificate
    /// past its notAfter, with the same key, so [`FixtureServer::pin`] takes
    /// it: for a test of what a client that pins says of the dates it was
    /// told to ignore (RFC 7671 section 5.1). No CA check takes it.
    pub fn expired() -> Self {
        Self::presenting(
            CertificateDer::from_pem_slice(EXPIRED_CERT_PEM)
                .expect("the expired fixture is a PEM certificate"),
        )
    }

    /// A server like [`FixtureServer::new`]'s that speaks TLS 1.2 alone, and
    /// whose keys [`FixtureServer::into_tls12_records`] can take once its
    /// handshake is done: for a test of a record no rustls server sends.
    pub fn tls12() -> Self {
        Self::speaking(
            CertificateDer::from(CERT_DER),
            &[&rustls::version::TLS12],
            true,
        )
    }

    /// A server like [`FixtureServer::new`]'s that takes `suite` and no
    /// other, as a Windows server takes AES-GCM whatever the client offers
    /// first (Schannel goes by its own order): for a test of the records
    /// the browser decrypts itself (`web::Records`).
    pub fn choosing(suite: ServerSuite) -> Self {
        let (suite, version) = match suite {
            ServerSuite::Aes256Gcm13 => (
                aws_lc_rs_suite::TLS13_AES_256_GCM_SHA384,
                &rustls::version::TLS13,
            ),
            ServerSuite::Aes128Gcm13 => (
                aws_lc_rs_suite::TLS13_AES_128_GCM_SHA256,
                &rustls::version::TLS13,
            ),
            // The fixture key is RSA, so TLS 1.2's suite is ECDHE_RSA's.
            ServerSuite::Aes256Gcm12 => (
                aws_lc_rs_suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
                &rustls::version::TLS12,
            ),
            ServerSuite::Aes128Gcm12 => (
                aws_lc_rs_suite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
                &rustls::version::TLS12,
            ),
        };
        let provider = CryptoProvider {
            cipher_suites: vec![suite],
            ..crate::native::provider()
        };
        Self::speaking_with(provider, CertificateDer::from(CERT_DER), &[version], false)
    }

    fn presenting(cert: CertificateDer<'static>) -> Self {
        Self::speaking(
            cert,
            &[&rustls::version::TLS13, &rustls::version::TLS12],
            false,
        )
    }

    fn speaking(
        cert: CertificateDer<'static>,
        versions: &[&'static SupportedProtocolVersion],
        hands_keys_over: bool,
    ) -> Self {
        Self::speaking_with(crate::native::provider(), cert, versions, hands_keys_over)
    }

    fn speaking_with(
        provider: CryptoProvider,
        cert: CertificateDer<'static>,
        versions: &[&'static SupportedProtocolVersion],
        hands_keys_over: bool,
    ) -> Self {
        let mut config = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(versions)
            .expect("aws-lc-rs offers TLS 1.3 and 1.2")
            .with_no_client_auth()
            .with_single_cert(
                vec![cert],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(KEY_DER)),
            )
            .expect("the fixture key is the fixture certificate's");
        config.enable_secret_extraction = hands_keys_over;
        let mut conn =
            ServerConnection::new(Arc::new(config)).expect("a connection from a built config");
        // As the web client: a test writes a PDU of up to 65,535 bytes whole,
        // past rustls's 64 KiB default.
        conn.set_buffer_limit(None);
        Self {
            conn,
            plain: Vec::new(),
            peer_closed: false,
        }
    }

    /// The pin of the certificate this server presents, computed from it by
    /// the one rule (`remo-spki`, RFC 7469 section 2.4): what a test's
    /// policy pins to accept this server.
    pub fn pin() -> spki::Pin {
        pin_of(CERT_DER).expect("the fixture certificate carries a key")
    }

    /// Takes bytes the client sent, decrypting what they complete, which
    /// [`FixtureServer::read_plain`] then hands on. Any size, as the client's
    /// `feed`: part of a record or many records. The server's own answers,
    /// the handshake's flight, an alert, a close_notify's reply, are queued
    /// for [`FixtureServer::take_outgoing`].
    ///
    /// # Errors
    ///
    /// What rustls refused, as text: a malformed record, a client that
    /// offers nothing this server takes, or an alert from the client. The
    /// alert rustls answers with is waiting in `take_outgoing`.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), String> {
        pump::feed(
            &mut self.conn,
            bytes,
            &mut self.plain,
            &mut self.peer_closed,
        )
        .map_err(|e| e.to_string())
    }

    /// Every byte the server has to send: the handshake's flight, the
    /// records [`FixtureServer::write_plain`] encrypted, an alert, a
    /// close_notify. Empty when there is nothing.
    pub fn take_outgoing(&mut self) -> Vec<u8> {
        pump::take_outgoing(&mut self.conn)
    }

    /// Whether the handshake is still under way.
    pub fn is_handshaking(&self) -> bool {
        self.conn.is_handshaking()
    }

    /// Appends to `out` every plaintext byte received and not yet read, in
    /// order, and returns how many; 0 when nothing has arrived since the
    /// last call.
    pub fn read_plain(&mut self, out: &mut Vec<u8>) -> usize {
        self.drain();
        let n = self.plain.len();
        out.append(&mut self.plain);
        n
    }

    /// Encrypts `bytes` for the client, whole; [`FixtureServer::take_outgoing`]
    /// gives the records. Before the handshake is done rustls holds them and
    /// sends them after it.
    pub fn write_plain(&mut self, bytes: &[u8]) {
        self.conn
            .writer()
            .write_all(bytes)
            .expect("rustls's writer takes everything with its buffer limit off");
    }

    /// Queues a close_notify for the client (RFC 8446 section 6.1), which
    /// [`FixtureServer::take_outgoing`] then gives: the server ending its
    /// side, for a test of what a client does with that. Idempotent, as
    /// `web::Client::close` is: rustls queues nothing once a close_notify
    /// has been sent.
    pub fn close(&mut self) {
        self.conn.send_close_notify();
    }

    /// Queues a TLS 1.3 KeyUpdate that asks the client to update its keys
    /// as well (RFC 8446 section 4.6.3), which [`FixtureServer::take_outgoing`]
    /// then gives, followed by whatever the server writes after it under
    /// its new keys: the server asking for an answer after the handshake,
    /// for a test of when a client sends it. rustls's
    /// `refresh_traffic_keys`.
    ///
    /// # Errors
    ///
    /// rustls's refusal as text: before the handshake is done, or under
    /// TLS 1.2, which has no KeyUpdate.
    pub fn request_key_update(&mut self) -> Result<(), String> {
        self.conn.refresh_traffic_keys().map_err(|e| e.to_string())
    }

    /// Whether the client has said it will send no more: its close_notify
    /// has arrived (RFC 8446 section 6.1). What arrived before it is still
    /// in [`FixtureServer::read_plain`].
    pub fn peer_closed(&self) -> bool {
        self.peer_closed
    }

    /// Ends this server as rustls runs it and hands its keys over, with the
    /// sequence number each direction has reached, as [`Tls12Records`]: the
    /// records a test then seals for the client and opens from it go
    /// through the negotiated suite's own AEAD, and only their content is
    /// the test's. For a record no rustls server sends, such as a TLS 1.2
    /// HelloRequest (RFC 5246 section 7.4.1.1).
    ///
    /// # Errors
    ///
    /// The refusal as text: a server not made by [`FixtureServer::tls12`],
    /// one whose handshake is not done, or one with records still to send,
    /// which the handover would lose (rustls's own words for the last two);
    /// or a suite other than ChaCha20-Poly1305, which no client here
    /// negotiates.
    pub fn into_tls12_records(self) -> Result<Tls12Records, String> {
        let Some(SupportedCipherSuite::Tls12(suite)) = self.conn.negotiated_cipher_suite() else {
            return Err("no TLS 1.2 handshake to take the keys of".to_owned());
        };
        let secrets = self
            .conn
            .dangerous_extract_secrets()
            .map_err(|e| e.to_string())?;
        let (seal_seq, tx) = secrets.tx;
        let (open_seq, rx) = secrets.rx;
        // ChaCha20-Poly1305 alone, which is what the web client offers first
        // under TLS 1.2 and a rustls server, following the client's order,
        // takes: its fixed IV is the whole twelve bytes a record's nonce is
        // made from (RFC 7905 section 2), where AES-GCM's would have to be
        // split into salt and explicit part again, a path no test needs.
        match (tx, rx) {
            (
                ConnectionTrafficSecrets::Chacha20Poly1305 {
                    key: tx_key,
                    iv: tx_iv,
                },
                ConnectionTrafficSecrets::Chacha20Poly1305 {
                    key: rx_key,
                    iv: rx_iv,
                },
            ) => Ok(Tls12Records {
                seal: suite.aead_alg.encrypter(tx_key, tx_iv.as_ref(), &[]),
                seal_seq,
                open: suite.aead_alg.decrypter(rx_key, rx_iv.as_ref()),
                open_seq,
            }),
            _ => Err(format!(
                "{:?} is not ChaCha20-Poly1305, the one suite this fixture seals",
                suite.common.suite
            )),
        }
    }

    /// Moves what rustls has decrypted into `plain` ([`pump::drain`]).
    fn drain(&mut self) {
        pump::drain(&mut self.conn, &mut self.plain, &mut self.peer_closed);
    }
}

/// A [`FixtureServer::tls12`] server's side of the connection once rustls
/// has handed its keys over ([`FixtureServer::into_tls12_records`]): records
/// sealed for the client and opened from it one at a time, each under the
/// next sequence number of its direction (RFC 5246 section 6.2.3.3), by the
/// negotiated suite's own AEAD. Only what a record holds is the test's,
/// which is how a test sends the client a record no rustls server sends.
pub struct Tls12Records {
    seal: Box<dyn MessageEncrypter>,
    seal_seq: u64,
    open: Box<dyn MessageDecrypter>,
    open_seq: u64,
}

impl Tls12Records {
    /// The alert content type (RFC 5246 section 6.2.1).
    pub const ALERT: u8 = 21;
    /// The handshake content type (RFC 5246 section 6.2.1).
    pub const HANDSHAKE: u8 = 22;
    /// The application_data content type (RFC 5246 section 6.2.1).
    pub const APPLICATION_DATA: u8 = 23;

    /// One record of `content_type` holding `payload`, for the client.
    ///
    /// # Errors
    ///
    /// The AEAD's refusal as text, such as for a payload past a record's
    /// 2^14 bytes (RFC 5246 section 6.2.1).
    pub fn seal(&mut self, content_type: u8, payload: &[u8]) -> Result<Vec<u8>, String> {
        let record = self
            .seal
            .encrypt(
                OutboundPlainMessage {
                    typ: ContentType::from(content_type),
                    version: ProtocolVersion::TLSv1_2,
                    payload: payload.into(),
                },
                self.seal_seq,
            )
            .map_err(|e| e.to_string())?;
        self.seal_seq += 1;
        Ok(record.encode())
    }

    /// The content type and plaintext of `record`, one whole record from
    /// the client.
    ///
    /// # Errors
    ///
    /// The refusal as text: bytes that are not one whole record, or a
    /// record that does not decrypt under the client's keys at the next
    /// sequence number.
    pub fn open(&mut self, record: &[u8]) -> Result<(u8, Vec<u8>), String> {
        let [content_type, major, minor, high, low, body @ ..] = record else {
            return Err(format!("{} bytes are no record header", record.len()));
        };
        if usize::from(u16::from_be_bytes([*high, *low])) != body.len() {
            return Err(format!(
                "a record of {} bytes is not one whole record",
                record.len()
            ));
        }
        let mut body = body.to_vec();
        let plain = self
            .open
            .decrypt(
                InboundOpaqueMessage::new(
                    ContentType::from(*content_type),
                    ProtocolVersion::from(u16::from_be_bytes([*major, *minor])),
                    &mut body,
                ),
                self.open_seq,
            )
            .map_err(|e| e.to_string())?;
        self.open_seq += 1;
        Ok((u8::from(plain.typ), plain.payload.to_vec()))
    }
}

// By hand: the sequence numbers, never a key.
impl fmt::Debug for Tls12Records {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tls12Records")
            .field("seal_seq", &self.seal_seq)
            .field("open_seq", &self.open_seq)
            .finish_non_exhaustive()
    }
}

impl Default for FixtureServer {
    fn default() -> Self {
        Self::new()
    }
}

// By hand: the state, never a key or a buffer.
impl fmt::Debug for FixtureServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FixtureServer")
            .field("handshaking", &self.conn.is_handshaking())
            .field("peer_closed", &self.peer_closed)
            .finish_non_exhaustive()
    }
}

// The handshake with the web client is driven here and nowhere else without
// a browser, so the test needs both clients' features.
#[cfg(all(test, feature = "web"))]
mod tests {
    use super::{FixtureServer, Tls12Records};
    use crate::{web, ServerTls};

    /// The fixture's pin as the openssl CLI computes it; `lib.rs`'s tests
    /// hold the walker to the same literal.
    const CERT_PIN: &str = "sha256//OCb11GIc+1SIVxVV04cFH91Q/8kaIfkukj+HOF00j0I=";

    #[test]
    fn the_pin_is_the_fixture_certificates() {
        assert_eq!(FixtureServer::pin().to_string(), CERT_PIN);
        assert!(FixtureServer::default().is_handshaking());
    }

    /// `web::Client` against the server with no I/O anywhere: the bytes of
    /// the handshake carried by hand each way until both sides are done,
    /// then one plaintext message each way, then the client's close_notify.
    #[test]
    fn the_web_client_completes_a_handshake_and_exchanges_plaintext() {
        let policy = ServerTls::pinning(&[FixtureServer::pin().to_string()]).unwrap();
        let frame = policy.policy_frame("127.0.0.1").unwrap().bytes;
        let mut client = web::Client::new(&frame).unwrap();
        let mut server = FixtureServer::new();

        let mut rounds = 0;
        while client.is_handshaking() || server.is_handshaking() {
            rounds += 1;
            assert!(rounds <= 4, "the handshake does not settle");
            server.feed(&client.take_outgoing()).unwrap();
            client.feed(&server.take_outgoing()).unwrap();
        }
        assert_eq!(
            client.negotiated().to_string(),
            "TLSv1_3, TLS13_CHACHA20_POLY1305_SHA256, X25519MLKEM768"
        );
        assert_eq!(
            client.peer_spki(),
            remo_spki::subject_public_key(super::CERT_DER)
        );
        assert_eq!(client.pinned_past_not_after(), None);

        client.write_plain(b"from the browser").unwrap();
        server.feed(&client.take_outgoing()).unwrap();
        let mut got = Vec::new();
        assert_eq!(server.read_plain(&mut got), 16);
        assert_eq!(got, b"from the browser");
        assert_eq!(server.read_plain(&mut got), 0);

        server.write_plain(b"from the server");
        client.feed(&server.take_outgoing()).unwrap();
        let mut got = Vec::new();
        assert_eq!(client.read_plain(&mut got), 15);
        assert_eq!(got, b"from the server");
        assert!(!server.peer_closed());

        client.close();
        server.feed(&client.take_outgoing()).unwrap();
        assert!(server.peer_closed());
    }

    /// The server's close_notify reaches the client as the end of its
    /// stream (RFC 8446 section 6.1), after what was written before it: the
    /// case a client's read loop has to end on, which the wasm's is held to
    /// through this.
    #[test]
    fn the_server_can_close_its_side_once() {
        let policy = ServerTls::pinning(&[FixtureServer::pin().to_string()]).unwrap();
        let frame = policy.policy_frame("127.0.0.1").unwrap().bytes;
        let mut client = web::Client::new(&frame).unwrap();
        let mut server = FixtureServer::new();
        while client.is_handshaking() || server.is_handshaking() {
            server.feed(&client.take_outgoing()).unwrap();
            client.feed(&server.take_outgoing()).unwrap();
        }

        server.write_plain(b"the last words");
        server.close();
        client.feed(&server.take_outgoing()).unwrap();
        let mut got = Vec::new();
        client.read_plain(&mut got);
        assert_eq!(got, b"the last words");
        assert!(client.peer_closed());
        // As the client's: a second close queues nothing.
        server.close();
        assert!(server.take_outgoing().is_empty());
    }

    /// The server can ask the client to update its keys (RFC 8446 section
    /// 4.6.3), for a test of what a client does with that, and the session
    /// goes on both ways under the new keys.
    #[test]
    fn the_server_can_ask_for_a_key_update() {
        let policy = ServerTls::pinning(&[FixtureServer::pin().to_string()]).unwrap();
        let frame = policy.policy_frame("127.0.0.1").unwrap().bytes;
        let mut client = web::Client::new(&frame).unwrap();
        let mut server = FixtureServer::new();
        assert!(
            server.request_key_update().is_err(),
            "no key update before the handshake"
        );
        while client.is_handshaking() || server.is_handshaking() {
            server.feed(&client.take_outgoing()).unwrap();
            client.feed(&server.take_outgoing()).unwrap();
        }

        server.request_key_update().unwrap();
        let request = server.take_outgoing();
        assert!(!request.is_empty(), "the KeyUpdate's record");
        server.write_plain(b"under the new keys");
        let mut records = request;
        records.extend(server.take_outgoing());
        client.feed(&records).unwrap();
        let mut got = Vec::new();
        client.read_plain(&mut got);
        assert_eq!(got, b"under the new keys");

        // The client's answer goes before its next record, which the server
        // reads only under the client's new keys.
        client.write_plain(b"and back").unwrap();
        server.feed(&client.take_outgoing()).unwrap();
        let mut got = Vec::new();
        server.read_plain(&mut got);
        assert_eq!(got, b"and back");
    }

    /// A TLS 1.2 handshake carried by hand to its end, for the tests below.
    fn tls12_session() -> (web::Client, FixtureServer) {
        let policy = ServerTls::pinning(&[FixtureServer::pin().to_string()]).unwrap();
        let frame = policy.policy_frame("127.0.0.1").unwrap().bytes;
        let mut client = web::Client::new(&frame).unwrap();
        let mut server = FixtureServer::tls12();
        while client.is_handshaking() || server.is_handshaking() {
            server.feed(&client.take_outgoing()).unwrap();
            client.feed(&server.take_outgoing()).unwrap();
        }
        assert_eq!(client.negotiated().version, "TLSv1_2");
        (client, server)
    }

    /// Once rustls has handed a TLS 1.2 server's keys over, the records they
    /// seal are read by the web client and the ones it answers with are
    /// opened, at the sequence numbers rustls left: for a record no rustls
    /// server sends. Here the HelloRequest (RFC 5246 section 7.4.1.1, a
    /// handshake message of type 0 and length 0, section 7.4), which rustls's
    /// client answers as it reads it with a no_renegotiation warning
    /// (section 7.2.2: level 1, description 100).
    #[test]
    fn a_tls12_servers_records_are_sealed_and_opened_by_hand_after_the_handover() {
        let (mut client, mut server) = tls12_session();
        server.write_plain(b"before");
        client.feed(&server.take_outgoing()).unwrap();
        let mut records = server
            .into_tls12_records()
            .expect("a TLS 1.2 server past its handshake with nothing left to send");

        let hello_request = records
            .seal(Tls12Records::HANDSHAKE, &[0, 0, 0, 0])
            .unwrap();
        client.feed(&hello_request).unwrap();
        assert_eq!(
            records.open(&client.take_outgoing()).unwrap(),
            (Tls12Records::ALERT, vec![1, 100]),
            "the client refused to renegotiate, in a warning"
        );

        client
            .feed(
                &records
                    .seal(Tls12Records::APPLICATION_DATA, b" and after")
                    .unwrap(),
            )
            .unwrap();
        let mut got = Vec::new();
        client.read_plain(&mut got);
        assert_eq!(got, b"before and after");

        client.write_plain(b"and back").unwrap();
        assert_eq!(
            records.open(&client.take_outgoing()).unwrap(),
            (Tls12Records::APPLICATION_DATA, b"and back".to_vec())
        );
    }

    /// Only a TLS 1.2 server past its handshake hands its keys over: one of
    /// [`FixtureServer::new`]'s, whatever it negotiated, never does, nor a
    /// TLS 1.2 one before its handshake is done, nor one with records still
    /// to send, which the handover would lose.
    #[test]
    fn only_a_tls12_server_past_its_handshake_with_nothing_queued_hands_its_keys_over() {
        let refused = FixtureServer::tls12().into_tls12_records().unwrap_err();
        assert_eq!(refused, "no TLS 1.2 handshake to take the keys of");

        let (_, mut server) = tls12_session();
        server.write_plain(b"unsent");
        let refused = server.into_tls12_records().unwrap_err();
        assert!(
            refused.contains("buffered TLS records to send"),
            "{refused}"
        );

        let policy = ServerTls::pinning(&[FixtureServer::pin().to_string()]).unwrap();
        let frame = policy.policy_frame("127.0.0.1").unwrap().bytes;
        let mut client = web::Client::new(&frame).unwrap();
        let mut server = FixtureServer::new();
        while client.is_handshaking() || server.is_handshaking() {
            server.feed(&client.take_outgoing()).unwrap();
            client.feed(&server.take_outgoing()).unwrap();
        }
        let _ = server.take_outgoing();
        let refused = server.into_tls12_records().unwrap_err();
        assert_eq!(refused, "no TLS 1.2 handshake to take the keys of");
    }

    /// The expired server presents a certificate past its notAfter with the
    /// fixture's own key, so the fixture's pin takes it, and the client says
    /// that the dates were overridden for the key it pinned (RFC 7671
    /// section 5.1); the one that is in date says nothing of the kind.
    #[test]
    fn the_expired_server_is_taken_by_the_pin_and_said_to_be_past_its_dates() {
        let policy = ServerTls::pinning(&[FixtureServer::pin().to_string()]).unwrap();
        let frame = policy.policy_frame("127.0.0.1").unwrap().bytes;
        for (mut server, past) in [
            (FixtureServer::expired(), Some(FixtureServer::pin())),
            (FixtureServer::new(), None),
        ] {
            let mut client = web::Client::new(&frame).unwrap();
            while client.is_handshaking() || server.is_handshaking() {
                server.feed(&client.take_outgoing()).unwrap();
                client.feed(&server.take_outgoing()).unwrap();
            }
            assert_eq!(client.pinned_past_not_after(), past);
        }
    }

    /// What the server refuses is reported as text, not a panic: bytes that
    /// are no TLS record.
    #[test]
    fn bytes_that_are_no_record_are_refused() {
        let mut server = FixtureServer::new();
        let refused = server.feed(b"GET / HTTP/1.1\r\n\r\n");
        assert!(refused.is_err(), "{refused:?}");
    }
}
