//! The browser's TLS client: rustls on ring, with no I/O of its own
//! (`docs/design/2026-10-09-browser-tls.md`, "web::Client"). Bytes from the
//! server go in through [`Client::feed`], bytes for it come out of
//! [`Client::take_outgoing`], and the session's plaintext goes through
//! [`Client::write_plain`] and [`Client::read_plain`]; the wasm's transport
//! drives it over the WebSocket. Feature `web`; this file and those under
//! `web/` are the places the crate names ring, and `tests/one_provider.rs`
//! holds them to that.
//!
//! A server that takes AES-GCM, as every Windows server does, has its
//! records decrypted by the browser's own AES-GCM wherever the browser has
//! opened them ahead (`docs/design/2026-11-20-records-decrypted-by-the-browser.md`):
//! the client hands out the keys rustls installs ([`Client::installed_keys`])
//! and where its reading stands ([`Client::read_position`]), the caller cuts
//! the records as they arrive ([`Records`]) and offers what the browser
//! opened them to ([`Client::offer`]) before it feeds them, and rustls is
//! handed that plaintext for the very record it was made of, or ring's
//! decryption where there is none (`web/aes.rs`).
//!
//! What it checks the server against comes from the proxy's policy frame
//! (`frame.rs`), through the same three verifiers the native client
//! installs, so the two clients refuse the same servers in the same words:
//! a rustls refusal is wrapped as tokio-rustls wraps it, an `io::Error` of
//! kind `InvalidData`, inside [`ConnectError::Handshake`].

mod aes;
mod hybrid;
mod records;
#[cfg(feature = "testing")]
pub mod stand_in;

pub use aes::{Decrypted, KeyId, Position, Protection, ReadKey};
pub use records::{Opened, Records, Sealed};

use crate::pump;
use crate::verify::{client_config, pinned_past_not_after, Refusal};
use crate::{negotiated_of, ConnectError, Negotiated, PolicyFrame, PolicyKind};
use remo_spki as spki;
use rustls::client::Resumption;
use rustls::crypto::ring::{cipher_suite, kx_group};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::ServerName;
use rustls::ClientConnection;
use std::fmt;
use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};

/// The browser's provider: ring, with our hybrid first and ChaCha20 first.
///
/// The groups are in the order the native clients send them (step P1 of
/// `docs/design/2026-09-30-proxy-tls.md`): X25519MLKEM768 with a key share,
/// X25519 with one through the hybrid's component, then secp256r1 and
/// secp384r1, so neither gnome-remote-desktop nor an X25519-only server
/// needs a HelloRetryRequest. The suites put ChaCha20-Poly1305 first under
/// both versions: grd follows the client's order (S2 of the design's Step 0
/// findings), and under ring on wasm32 AES-GCM is bitsliced C with no
/// hardware path, five to seven times slower than ChaCha20 in every engine
/// measured (S3). ECDHE and AEAD only, as natively: a server offering only
/// CBC, static RSA or DHE suites is refused. The AES-GCM suites are ring's
/// with a decrypter that takes the browser's plaintext of a record where it
/// has one (`web/aes.rs`), so a server that takes AES-GCM whatever the
/// client prefers, as Windows does, is not left to ring's software AES.
pub(crate) fn provider() -> CryptoProvider {
    let [aes256, aes128, ecdsa_aes256, rsa_aes256, ecdsa_aes128, rsa_aes128] = aes::suites();
    CryptoProvider {
        kx_groups: vec![
            hybrid::X25519MLKEM768,
            kx_group::X25519,
            kx_group::SECP256R1,
            kx_group::SECP384R1,
        ],
        cipher_suites: vec![
            cipher_suite::TLS13_CHACHA20_POLY1305_SHA256,
            aes256,
            aes128,
            cipher_suite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
            cipher_suite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
            ecdsa_aes256,
            rsa_aes256,
            ecdsa_aes128,
            rsa_aes128,
        ],
        ..rustls::crypto::ring::default_provider()
    }
}

/// A TLS connection to the RDP server, driven by whoever holds the socket:
/// the wasm's transport, or a test's pipe.
///
/// Built from the proxy's policy frame, and nothing else: the frame says
/// which server this is and how to check it. Every method takes and returns
/// bytes or this crate's own types, so the wasm never names a rustls type.
pub struct Client {
    conn: ClientConnection,
    name: String,
    kind: PolicyKind,
    pins: Vec<spki::Pin>,
    /// The verifier's own words for a refusal of the certificate, which
    /// `feed` reports in place of rustls's (`verify::Refusal`).
    refusal: Refusal,
    /// What `feed` has decrypted and `read_plain` has not yet taken.
    ///
    /// rustls refuses the next `read_tls` while 16 KiB of decrypted plaintext
    /// awaits its reader, and one WebSocket message carries up to four 16 KiB
    /// records (`MAX_RELAY_MESSAGE`), so `feed` moves each round's plaintext
    /// here rather than ask its caller to read between records. It holds no
    /// more than the caller has fed and not read.
    plain: Vec<u8>,
    peer_closed: bool,
    /// Whether [`Client::close`] has queued our close_notify, after which
    /// `write_plain` refuses: rustls's writer does not check, and RFC 8446
    /// section 6.1 allows no data after it.
    closed: bool,
    /// Whether the negotiated line has been written.
    announced: bool,
    /// What this client shares with the decrypters rustls makes for it:
    /// the keys installed, where reading stands, the browser's plaintexts.
    browser: Arc<Mutex<aes::Shared>>,
}

impl Client {
    /// A client for the server `frame` names, checking it as `frame` says.
    ///
    /// # Errors
    ///
    /// [`ConnectError::Config`] for a frame the reader refuses, a name rustls
    /// does not take (which the reader checked, so this is the two
    /// disagreeing), or a configuration rustls cannot build.
    pub fn new(frame: &[u8]) -> Result<Self, ConnectError> {
        let frame = PolicyFrame::parse(frame).map_err(ConnectError::Config)?;
        log::debug!(
            "[tls] policy frame for {}: {}",
            frame.name(),
            policy_line(frame.kind(), frame.entries())
        );
        let name = frame.name().to_owned();
        let server_name = ServerName::try_from(name.clone())
            .map_err(|e| ConnectError::Config(format!("policy frame: name: {e}")))?;
        let kind = frame.kind();
        let pins = frame.pins().to_vec();
        let (mut config, refusal) =
            client_config(frame.check(), Arc::new(provider())).map_err(ConnectError::Config)?;
        // A redirect's login is a full handshake (the design): there is no
        // ticket to keep and nothing to resume with.
        config.resumption = Resumption::disabled();
        let mut conn = ClientConnection::new(Arc::new(config), server_name)
            .map_err(|e| ConnectError::Config(e.to_string()))?;
        // rustls holds 64 KiB of plaintext awaiting encryption and 64 KiB of
        // records awaiting the socket. A PDU is up to 65,535 bytes, the most
        // a TPKT carries, and `write_plain` writes it whole; with the limit
        // on, the bytes past it came back as a short write.
        conn.set_buffer_limit(None);
        Ok(Self {
            conn,
            name,
            kind,
            pins,
            refusal,
            plain: Vec::new(),
            peer_closed: false,
            closed: false,
            announced: false,
            browser: Arc::default(),
        })
    }

    /// How the server is checked, as the frame said.
    pub fn kind(&self) -> PolicyKind {
        self.kind
    }

    /// Takes bytes the server sent, decrypting what they complete, which
    /// [`Client::read_plain`] then hands on. Any size: a chunk may hold part
    /// of a record or many records, and what it decrypts is kept here until
    /// read. What rustls answers as it reads is queued for
    /// [`Client::take_outgoing`], which the caller sends after every feed:
    /// the handshake's own messages, and after the handshake the
    /// no_renegotiation warning for a TLS 1.2 HelloRequest and the
    /// close_notify rustls sends as the server's records near their
    /// sequence limit. A KeyUpdate's reply is not among them: rustls 0.23
    /// holds it until the next record the client sends, whether
    /// [`Client::write_plain`]'s, a close_notify or an alert (RFC 8446
    /// section 4.6.3 asks no sooner).
    ///
    /// # Errors
    ///
    /// [`ConnectError::Handshake`] when rustls refuses what it read: the
    /// certificate under the policy, a handshake signature, a malformed
    /// record or an alert. After the handshake too, for a record or an
    /// alert, though its message still begins "TLS handshake failed". The
    /// alert rustls answers with is waiting in [`Client::take_outgoing`], so
    /// a caller sends that before dropping the socket, as the native client
    /// does.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), ConnectError> {
        // rustls installs a key in the middle of the feed that completes the
        // message calling for it, and its decrypter is this client's.
        let fed = {
            let _feeding = aes::Feeding::start(&self.browser);
            pump::feed(
                &mut self.conn,
                bytes,
                &mut self.plain,
                &mut self.peer_closed,
            )
        };
        self.announce();
        fed.map_err(|e| ConnectError::Handshake(self.refusal.reported(e)))
    }

    /// The keys rustls has installed for the server's records since the
    /// last call, under the browser's AES-GCM suites, for the browser to
    /// import and to cut the records with ([`Records::installed`]): the
    /// handshake's under TLS 1.3, the session's, and one at each KeyUpdate
    /// (RFC 8446 section 4.6.3). None under ChaCha20-Poly1305, which ring
    /// decrypts fast enough itself.
    pub fn installed_keys(&mut self) -> Vec<ReadKey> {
        self.shared().take_installed()
    }

    /// The key rustls reads the server's records with and the next record's
    /// sequence number, after the last feed, for [`Records::fed`]; `None`
    /// before a key of the browser's AES-GCM suites is installed.
    pub fn read_position(&self) -> Option<Position> {
        self.shared().position()
    }

    /// A record the browser opened, for the decrypter of its key to hand
    /// rustls when rustls reads that very record at that very number. A
    /// caller offers the records a chunk completes before it feeds the
    /// chunk; a plaintext no record of the feed takes is let go of at the
    /// next offer.
    pub fn offer(&mut self, opened: Opened) {
        self.shared().offer(opened);
    }

    /// How many of the server's records under the browser's AES-GCM suites
    /// the browser decrypted, and how many ring did.
    pub fn decrypted(&self) -> Decrypted {
        self.shared().decrypted()
    }

    fn shared(&self) -> std::sync::MutexGuard<'_, aes::Shared> {
        self.browser.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every byte the client has to send: the handshake's messages, the
    /// records [`Client::write_plain`] encrypted, an alert, a close_notify.
    /// Empty when there is nothing.
    pub fn take_outgoing(&mut self) -> Vec<u8> {
        pump::take_outgoing(&mut self.conn)
    }

    /// Whether the handshake is still under way.
    pub fn is_handshaking(&self) -> bool {
        self.conn.is_handshaking()
    }

    /// Encrypts `bytes` for the server, whole; [`Client::take_outgoing`]
    /// gives the records.
    ///
    /// # Errors
    ///
    /// [`ConnectError::Handshake`] after [`Client::close`], with nothing
    /// queued; otherwise with what rustls's writer said, which with the
    /// buffer limit off is nothing, so that is for a change of rustls's.
    pub fn write_plain(&mut self, bytes: &[u8]) -> Result<(), ConnectError> {
        if self.closed {
            return Err(ConnectError::Handshake(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "write after the connection was closed",
            )));
        }
        self.conn
            .writer()
            .write_all(bytes)
            .map_err(ConnectError::Handshake)
    }

    /// Appends to `out` every plaintext byte received and not yet read, in
    /// order, and returns how many; 0 when nothing has arrived since the
    /// last call. Nothing is lost by calling it late.
    pub fn read_plain(&mut self, out: &mut Vec<u8>) -> usize {
        self.drain();
        let n = self.plain.len();
        out.append(&mut self.plain);
        n
    }

    /// Whether the server has said it will send no more: its close_notify
    /// has arrived (RFC 8446 section 6.1). What arrived before it is still
    /// in [`Client::read_plain`]. A socket that closed without one is the
    /// caller's to notice, since this client is given bytes and never the
    /// socket.
    pub fn peer_closed(&self) -> bool {
        self.peer_closed
    }

    /// Queues a close_notify for the server, which [`Client::take_outgoing`]
    /// then gives; the caller sends it and closes the socket. Idempotent:
    /// rustls queues nothing once a close_notify or a fatal alert has been
    /// sent, so a transport may call it from its `close` and again from its
    /// `Drop` and send one alert.
    pub fn close(&mut self) {
        self.closed = true;
        self.conn.send_close_notify();
    }

    /// The `subjectPublicKey` of the server's certificate, the leaf of the
    /// chain it presented: what CredSSP binds to (MS-CSSP 3.1.5), through
    /// `remo_spki::subject_public_key`, the one walker. `None` before the
    /// certificate has arrived, or for a certificate the walker cannot read.
    pub fn peer_spki(&self) -> Option<Vec<u8>> {
        self.leaf().and_then(spki::subject_public_key)
    }

    /// What the handshake settled on, for a debug line.
    pub fn negotiated(&self) -> Negotiated {
        negotiated_of(&self.conn)
    }

    /// The pinned key, when the frame's pins accepted a certificate past
    /// its notAfter, and `None` otherwise, as the native client's
    /// `ServerStream::pinned_past_not_after`: RFC 7671 section 5.1 has the
    /// dates ignored for a pinned key, and the browser logs that it did.
    pub fn pinned_past_not_after(&self) -> Option<spki::Pin> {
        self.leaf()
            .and_then(|leaf| pinned_past_not_after(&self.pins, leaf))
    }

    /// The leaf of the chain the server presented, as DER.
    fn leaf(&self) -> Option<&[u8]> {
        self.conn
            .peer_certificates()
            .and_then(|certs| certs.first())
            .map(|cert| cert.as_ref())
    }

    /// Moves what rustls has decrypted into `plain` ([`pump::drain`]).
    fn drain(&mut self) {
        pump::drain(&mut self.conn, &mut self.plain, &mut self.peer_closed);
    }

    /// The two lines this module logs, once, when the handshake completes:
    /// what it negotiated, and how the certificate was accepted. A handshake
    /// completes only once the policy's verifier has accepted the server, so
    /// the second line says how, never whether.
    fn announce(&mut self) {
        if self.announced || self.conn.is_handshaking() {
            return;
        }
        self.announced = true;
        log::debug!("[tls] handshake done, negotiated {}", self.negotiated());
        let pin = self.leaf().and_then(crate::pin_of);
        log::debug!(
            "[tls] certificate accepted: {}",
            accepted_line(self.kind, &self.name, pin.as_ref())
        );
    }
}

/// How a frame's policy checks the server, for its debug line: by `entries`
/// pins or trust anchors, or not at all.
fn policy_line(kind: PolicyKind, entries: usize) -> String {
    match kind {
        PolicyKind::Pins => format!(
            "the server's key must match {}",
            counted(entries, "pinned key", "pinned keys")
        ),
        PolicyKind::Roots => format!(
            "the certificate must chain to {} and name the server",
            counted(entries, "trust anchor", "trust anchors")
        ),
        PolicyKind::Insecure => {
            "the certificate is not checked (insecure), only the handshake signature".to_owned()
        }
    }
}

/// How the policy accepted the server whose key is `pin`, for the line
/// after the handshake. The pin is a digest of a public key, so it is no
/// secret, and it is the value `--server-pin` takes.
fn accepted_line(kind: PolicyKind, name: &str, pin: Option<&spki::Pin>) -> String {
    let key = pin.map_or_else(|| "unreadable".to_owned(), ToString::to_string);
    match kind {
        PolicyKind::Pins => format!("its key {key} is pinned"),
        PolicyKind::Roots => format!("it chains to a trust anchor and names {name} (key {key})"),
        PolicyKind::Insecure => format!("not checked, the insecure mode is on (key {key})"),
    }
}

/// `1 pinned key`, `2 pinned keys`.
fn counted(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

// By hand: the name, the kind and the state, never a key or a buffer.
impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("handshaking", &self.conn.is_handshaking())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::{accepted_line, policy_line};
    use crate::PolicyKind;
    use remo_spki::Pin;

    /// The policy and acceptance lines say how the server is checked, with
    /// the counts and the pin a person needs and nothing of a certificate's
    /// bytes.
    #[test]
    fn the_policy_and_acceptance_lines_name_how_the_server_is_checked() {
        assert_eq!(
            policy_line(PolicyKind::Pins, 1),
            "the server's key must match 1 pinned key"
        );
        assert_eq!(
            policy_line(PolicyKind::Roots, 146),
            "the certificate must chain to 146 trust anchors and name the server"
        );
        assert_eq!(
            policy_line(PolicyKind::Insecure, 0),
            "the certificate is not checked (insecure), only the handshake signature"
        );
        let pin = Pin::from_sha256([0; 32]);
        assert_eq!(
            accepted_line(PolicyKind::Pins, "rdp.example", Some(&pin)),
            format!("its key {pin} is pinned")
        );
        assert_eq!(
            accepted_line(PolicyKind::Roots, "rdp.example", Some(&pin)),
            format!("it chains to a trust anchor and names rdp.example (key {pin})")
        );
        assert_eq!(
            accepted_line(PolicyKind::Insecure, "192.0.2.1", None),
            "not checked, the insecure mode is on (key unreadable)"
        );
    }
}
