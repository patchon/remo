//! The RDP protocol itself: parsers, builders and the state machines that
//! drive them, with no I/O of its own.
//!
//! The layers stack roughly bottom-up: [`tpkt`] frames everything,
//! [`x224`] negotiates the security protocol, [`t125`] carries the MCS/GCC
//! channel setup, [`sec`] and [`lic`] cover the security header and the
//! licensing phase, [`pdu`] holds the share-level PDUs and capability sets,
//! and the virtual channels ([`rdpsnd`], [`cliprdr`], [`rdpdr`] with
//! [`rdpepc`] and [`drive`], [`drdynvc`] and under it [`rdpgfx`] with
//! [`zgfx`], [`rdpedisp`], [`rdpecam`], [`rdpeai`] and [`rdpeusb`]) carry
//! audio, the clipboard, a printer and a folder of this computer's, graphics,
//! the desktop's size, a camera, a microphone and USB devices, and [`rail`]
//! one program in place of the desktop.
//! [`nla`] is the CredSSP/NTLM authentication that runs inside the TLS the
//! [`Transport`] sets up, and [`rdstls`] the authentication a redirected
//! login runs instead when the server selects it.
//!
//! Everything here reads bytes a peer sent, so nothing panics on malformed
//! input: parsers return [`RdpError::Protocol`]
//! or skip the item and log it.

pub mod autodetect;
pub mod cliprdr;
pub mod drdynvc;
pub mod drive;
pub mod lic;
pub mod nla;
pub mod pdu;
pub mod rail;
pub mod rdpdr;
pub mod rdpeai;
pub mod rdpecam;
pub mod rdpedisp;
pub mod rdpepc;
pub mod rdpeusb;
pub mod rdpgfx;
pub mod rdpsnd;
pub mod rdstls;
pub mod redirection;
pub mod sec;
pub mod spki;
pub mod t125;
pub mod tpkt;
pub mod x224;
pub mod zgfx;

use crate::error::RdpError;
use async_trait::async_trait;

/// Byte stream under an [`RdpSession`](crate::client::RdpSession),
/// implemented once by the browser (`WsTransport` in the wasm) and once by
/// the live checks (`NativeTransport` in `remo-live`).
///
/// Cancellation contract: `RdpSession::recv_event` sends frame acks, the
/// activation reply and DVC responses from inside a future that the browser
/// races against its input queue and drop whenever input wins. `send` must
/// therefore commit `data` before its first await and return without
/// parking: the bytes go out whole and in order even if the future is
/// dropped, and no send or state update behind it is skipped. What the
/// socket does not take at once is queued and written from the next call
/// (`WebSocket.send` buffers by itself; `NativeTransport` keeps a write
/// buffer). `recv_exact` must likewise keep partially read bytes across a
/// drop. `start_tls` returns the server's subjectPublicKey so NLA can bind
/// to it (MS-CSSP 3.1.5): the contents of the certificate's subjectPublicKey
/// BIT STRING, which is neither the SubjectPublicKeyInfo itself nor
/// RSA-only. Both transports take it from
/// [`spki::subject_public_key`].
/// # Examples
///
/// A transport over an in-memory buffer, enough to show the shape of an
/// implementation. Note that `send` does its work before the first `await`,
/// which is what the cancellation contract above requires.
///
/// ```
/// use async_trait::async_trait;
/// use remo_core::error::RdpError;
/// use remo_core::protocol::Transport;
///
/// struct Loopback {
///     inbox: Vec<u8>,
///     sent: Vec<u8>,
/// }
///
/// #[async_trait(?Send)]
/// impl Transport for Loopback {
///     async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
///         // Committed immediately: nothing here can park.
///         self.sent.extend_from_slice(data);
///         Ok(())
///     }
///
///     async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
///         if self.inbox.len() < n {
///             // End of stream part-way through a PDU.
///             return Err(RdpError::Closed);
///         }
///         Ok(self.inbox.drain(..n).collect())
///     }
///
///     async fn close(&mut self) {
///         self.inbox.clear();
///     }
///
///     async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
///         Err(RdpError::Unsupported("loopback has no TLS".into()))
///     }
/// }
///
/// # async fn demo() -> Result<(), RdpError> {
/// let mut t = Loopback { inbox: vec![3, 0, 0, 7], sent: Vec::new() };
/// assert_eq!(t.recv_exact(4).await?, [3, 0, 0, 7]);
/// assert!(matches!(t.recv_exact(1).await, Err(RdpError::Closed)));
/// # Ok(())
/// # }
/// ```
#[async_trait(?Send)]
pub trait Transport {
    /// Write `data` to the peer, whole and in order.
    ///
    /// Must commit the bytes in the first poll, as the cancellation contract
    /// above explains: an implementation that parks with `data` half written
    /// corrupts the stream when the caller drops the future. Buffer what the
    /// socket will not take and write it from a later call.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] if the write fails, or
    /// [`RdpError::Closed`] if the peer has
    /// already gone. A successful return means the bytes were accepted for
    /// sending, not that the peer received them.
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError>;
    /// Read exactly `n` bytes, waiting for as many as it takes.
    ///
    /// A short read is never a valid result: return the full `n` or an error.
    /// Bytes already read must survive the caller dropping the future, so
    /// partial reads belong in the implementation's own buffer and not on the
    /// future's stack.
    ///
    /// # Errors
    ///
    /// [`RdpError::Closed`] when the stream
    /// ends before `n` bytes arrive — which the session treats as the ordinary
    /// end of a connection — or
    /// [`RdpError::Io`] for a read that failed.
    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError>;
    /// Shut the connection down. Infallible by design: it runs on paths that
    /// have already failed and have nothing useful to do with an error.
    /// Calling it more than once must be harmless.
    async fn close(&mut self);
    /// Upgrade the connection to TLS and return the server certificate's
    /// `subjectPublicKey`.
    ///
    /// Called once, after X.224 negotiation has selected a TLS-based protocol.
    /// The returned bytes are the contents of the certificate's
    /// `subjectPublicKey` BIT STRING — not the whole `SubjectPublicKeyInfo`,
    /// and not RSA-specific — because that is what CredSSP binds its
    /// `pubKeyAuth` to (MS-CSSP 3.1.5). Use
    /// [`spki::subject_public_key`] to extract it
    /// rather than writing a second walker.
    ///
    /// # Errors
    ///
    /// [`RdpError::Io`] if the handshake fails,
    /// or [`RdpError::Protocol`] if the
    /// certificate cannot be walked. An implementation with no TLS at all
    /// returns [`RdpError::Unsupported`];
    /// a session that negotiated TLS and gets one cannot continue.
    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError>;
}
