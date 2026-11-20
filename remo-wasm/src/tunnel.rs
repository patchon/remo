//! The browser's TLS to the RDP server, as `WsTransport` drives it: bytes
//! from the socket in, records for the socket out, and plaintext for core's
//! reads (`docs/design/2026-10-09-browser-tls.md`, "remo-wasm's
//! transport"). The client is `remo_tls`'s `web::Client`, built from the
//! proxy's policy frame, which checks the server inside the handshake; this
//! is the glue around it and nothing of rustls's. Pure, so `cargo test`
//! drives it against `remo_tls::testing::FixtureServer`
//! (`tests/wasm_page_tunnel.rs`).

use remo_core::protocol::spki::Pin;
use remo_core::RdpError;
use remo_tls::web::Client;
use remo_tls::web::{Decrypted, Opened, Position, ReadKey};
use remo_tls::{ConnectError, Negotiated, PolicyKind};
use std::collections::VecDeque;

/// `web::Client` plus what the transport needs around it: the plaintext the
/// client has decrypted and core has not yet read, by exact counts.
///
/// One queue, and no more: the client keeps the plaintext of each round
/// itself and hands it over whole through `read_plain`, so what is kept here
/// is only what a read by exact count leaves behind. A read takes its bytes
/// off the queue's front, so the queue holds what has arrived and not been
/// read, and its room follows the most that has ever been unread at once,
/// never the traffic. It has to: a record need not end where a PDU does
/// (RFC 5246 section 6.2.1, RFC 8446 section 5.1), and a buffer emptied
/// only when read to its end grows by every byte that comes in for as long
/// as the server's records stay out of step with its PDUs, which this one
/// did until a review found it holding 200,050 bytes for 50 unread.
pub struct Tunnel {
    client: Client,
    plain: VecDeque<u8>,
}

/// The transport's error for a refusal of the client's: `Io`, in the words
/// the native client uses at the same point. During the handshake that is
/// its `ConnectError`, a `Config` or a `Handshake` refusal, so the page's
/// status line reads `TLS handshake failed: ...`. After it, a record that
/// does not decrypt or an alert reaches the native client as tokio-rustls's
/// `io::Error`, which core makes `Io` of the error's own text, and so does
/// this: the handshake did not fail, and saying it did sends whoever reads
/// the line to the certificate and the pin.
fn io_error(e: ConnectError, handshaking: bool) -> RdpError {
    match e {
        ConnectError::Handshake(inner) if !handshaking => RdpError::Io(inner.to_string()),
        e => RdpError::Io(e.to_string()),
    }
}

impl Tunnel {
    /// A tunnel for the server `frame` names, checked as `frame` says.
    ///
    /// # Errors
    ///
    /// `RdpError::Io` with the client's refusal of the frame: not a frame,
    /// or one the client cannot build a configuration from.
    pub fn new(frame: &[u8]) -> Result<Self, RdpError> {
        Ok(Self {
            client: Client::new(frame).map_err(|e| io_error(e, true))?,
            plain: VecDeque::new(),
        })
    }

    /// How the server is checked, as the frame said.
    pub fn kind(&self) -> PolicyKind {
        self.client.kind()
    }

    /// Whether the handshake is still under way.
    pub fn is_handshaking(&self) -> bool {
        self.client.is_handshaking()
    }

    /// Takes a chunk from the socket, any size, and hands back the records
    /// to send after it, taken off the client so that they are the caller's
    /// to send or lose: the handshake's next flight, or after the handshake
    /// a TLS 1.2 renegotiation request's refusal or the close_notify rustls
    /// sends near the sequence limit (`tls_io::read_exact`); empty when
    /// there is nothing, as there is for a KeyUpdate request, whose answer
    /// rustls writes before the next record [`Tunnel::write`] makes (RFC 8446
    /// section 4.6.3). Fed nothing, it hands back what the client has queued
    /// on its own, which at the start is the ClientHello. What the chunk
    /// completes is decrypted and kept for [`Tunnel::take`].
    ///
    /// # Errors
    ///
    /// `RdpError::Io` with what the client refused: the certificate under
    /// the policy, a handshake signature, a malformed record or an alert,
    /// as the native client says it during the handshake and as its socket
    /// does after it (`io_error`). The alert the client answers with is in
    /// the error's wake, and a caller that wants it sent calls
    /// [`Tunnel::close`] before dropping the socket.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<u8>, RdpError> {
        // Whether the handshake is over is read after the refusal: a chunk
        // that completes it and then holds a bad record is a session's
        // error, and a refused handshake never completes.
        self.client
            .feed(bytes)
            .map_err(|e| io_error(e, self.client.is_handshaking()))?;
        let mut fresh = Vec::new();
        self.client.read_plain(&mut fresh);
        self.plain.extend(fresh);
        Ok(self.client.take_outgoing())
    }

    /// A record the browser opened, for the client's decrypter to hand
    /// rustls when it reads that very record ([`Client::offer`]): offered
    /// before the chunk that completes the record is fed.
    pub fn offer(&mut self, opened: Opened) {
        self.client.offer(opened);
    }

    /// The keys rustls installed for the server's records since the last
    /// call, for the browser to import ([`Client::installed_keys`]).
    pub fn installed_keys(&mut self) -> Vec<ReadKey> {
        self.client.installed_keys()
    }

    /// Where rustls's reading of the server's records stands
    /// ([`Client::read_position`]).
    pub fn read_position(&self) -> Option<Position> {
        self.client.read_position()
    }

    /// How many of the server's AES-GCM records the browser decrypted and
    /// how many ring did.
    pub fn decrypted(&self) -> Decrypted {
        self.client.decrypted()
    }

    /// Encrypts one PDU and hands back its records: one websocket message.
    ///
    /// # Errors
    ///
    /// `RdpError::Io` with what the client's writer said, which with its
    /// buffer limit off is nothing today.
    pub fn write(&mut self, pdu: &[u8]) -> Result<Vec<u8>, RdpError> {
        self.client
            .write_plain(pdu)
            .map_err(|e| io_error(e, self.client.is_handshaking()))?;
        Ok(self.client.take_outgoing())
    }

    /// Plaintext decrypted and not yet taken.
    pub fn buffered(&self) -> usize {
        self.plain.len()
    }

    /// For tests and diagnostics, which are its only callers: the bytes of
    /// memory the tunnel keeps for plaintext, its queue's capacity, spare
    /// room included, which follows the most ever [`Tunnel::buffered`] at
    /// once and never what has gone through. It is the number a buffer that
    /// kept what it handed out would give away, where [`Tunnel::buffered`]
    /// would not.
    pub fn held(&self) -> usize {
        self.plain.capacity()
    }

    /// Exactly `n` bytes of plaintext, or `None` while fewer are buffered,
    /// in which case nothing is taken: the caller feeds the next chunk and
    /// asks again.
    pub fn take(&mut self, n: usize) -> Option<Vec<u8>> {
        if self.plain.len() < n {
            return None;
        }
        // One copy out of each of the queue's two slices, rather than one a
        // byte through an iterator, and then the bytes leave its front. The
        // length check above is what makes both `get`s succeed.
        let (front, back) = self.plain.as_slices();
        let from_front = front.len().min(n);
        let mut out = Vec::with_capacity(n);
        out.extend_from_slice(front.get(..from_front)?);
        out.extend_from_slice(back.get(..n - from_front)?);
        self.plain.drain(..n);
        Some(out)
    }

    /// Whether the server has said it will send no more, by its close_notify
    /// (RFC 8446 section 6.1). What it sent before that is still in
    /// [`Tunnel::take`]; nothing after it ever will be, since the client
    /// drops whatever follows.
    pub fn peer_closed(&self) -> bool {
        self.client.peer_closed()
    }

    /// Queues a close_notify and hands back what the client has queued, for
    /// the socket before it closes: the close_notify, or the fatal alert a
    /// refused record left queued, after which rustls queues no
    /// close_notify. Idempotent: a second call hands back nothing, so
    /// `close` and `Drop` may both call it and the server gets one alert.
    pub fn close(&mut self) -> Vec<u8> {
        self.client.close();
        self.client.take_outgoing()
    }

    /// The `subjectPublicKey` of the certificate the handshake verified, for
    /// CredSSP's binding; `None` before the handshake, or for a certificate
    /// the one walker cannot read.
    pub fn peer_spki(&self) -> Option<Vec<u8>> {
        self.client.peer_spki()
    }

    /// For tests and diagnostics, which are its only callers: what the
    /// handshake settled on. The transport neither calls it nor logs it,
    /// since `web::Client` writes the one `[tls] negotiated` line itself as
    /// the handshake completes.
    pub fn negotiated(&self) -> Negotiated {
        self.client.negotiated()
    }

    /// The pinned key, when the frame's pins accepted a certificate past its
    /// notAfter, which the transport warns about as the proxy did.
    pub fn pinned_past_not_after(&self) -> Option<Pin> {
        self.client.pinned_past_not_after()
    }
}

// By hand, as the client's own: the state, never a buffer.
impl std::fmt::Debug for Tunnel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tunnel")
            .field("client", &self.client)
            .field("buffered", &self.buffered())
            .finish()
    }
}
