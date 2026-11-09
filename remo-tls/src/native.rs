//! The tokio handshake on aws-lc-rs, which the live checks dial with:
//! [`ServerTls::connect`] and the [`ServerStream`] it hands back. The
//! proxy's tests use it as an HTTPS client; the proxy itself dials no TLS.
//! Feature `native`; the browser's client is the `web` feature's
//! `web::Client`, on ring, and the two share the policy, the verifiers and
//! the error types of the base.

use crate::verify::{client_config, pinned_past_not_after};
use crate::{negotiated_of, ConnectError, Negotiated, ServerTls};
use remo_spki as spki;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::ServerName;
use std::fmt;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;

/// The one crypto provider this client's TLS runs on, for the configuration
/// and for the signature checks of all three verifiers alike: aws-lc-rs,
/// on every platform (`docs/design/2026-09-30-proxy-tls.md`, decision 2).
/// This is the one place in the crate that names it.
///
/// Its key exchange offers X25519MLKEM768 first, with a key share for it,
/// through rustls's `prefer-post-quantum` feature in this crate's `native`
/// feature: gnome-remote-desktop picks that group and prefers it, and would
/// ask a client that shared another key for it with a HelloRetryRequest (RFC
/// 8446 section 4.1.1).
pub(crate) fn provider() -> CryptoProvider {
    rustls::crypto::aws_lc_rs::default_provider()
}

impl ServerTls {
    /// Runs the TLS handshake with the RDP server over `io`, checking its
    /// certificate as this policy says, and hands back the encrypted stream.
    ///
    /// `host` is the name or the address the connection dialled, bare: an
    /// address is checked against the certificate's IP addresses and sent no
    /// SNI (RFC 6066 section 3), and anything else must be a DNS name.
    /// Stripping an IPv6 literal's brackets is the caller's job.
    ///
    /// # Errors
    ///
    /// [`ConnectError::Config`] when this connection's configuration cannot
    /// be built, [`ConnectError::Name`] for a host that is neither an address
    /// nor a DNS name, and [`ConnectError::Handshake`] for a handshake that
    /// failed, a certificate the policy refuses among the reasons.
    pub async fn connect<S>(&self, host: &str, io: S) -> Result<ServerStream<S>, ConnectError>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        // The roots are read from disk at every connect, so a CA added since
        // needs no restart, as for the proxy's frame; on a thread of the
        // blocking pool, since a hung mount under SSL_CERT_FILE held the
        // runtime's thread, where the live harness's CONNECT_TIMEOUT could
        // not interrupt it (RUST-003, docs/audit/2026-10-30-full-review/,
        // SD-15's other half).
        let this = self.clone();
        let check = tokio::task::spawn_blocking(move || this.check())
            .await
            .map_err(|e| ConnectError::Config(format!("the root read did not return: {e}")))?
            .map_err(ConnectError::Config)?;
        let (config, refusal) =
            client_config(check, Arc::new(provider())).map_err(ConnectError::Config)?;

        let server_name: ServerName<'static> = match host.parse::<IpAddr>() {
            Ok(ip) => ServerName::IpAddress(ip.into()),
            Err(_) => ServerName::try_from(host.to_owned())
                .map_err(|_| ConnectError::Name(host.to_owned()))?,
        };

        let connector = TlsConnector::from(Arc::new(config));
        let inner = connector
            .connect(server_name, io)
            .await
            .map_err(|e| ConnectError::Handshake(refusal.reported(e)))?;
        let pinned_past_not_after =
            leaf(&inner).and_then(|cert| pinned_past_not_after(&self.pins, cert));
        Ok(ServerStream {
            inner,
            pinned_past_not_after,
        })
    }
}

/// A connection to the RDP server once [`ServerTls::connect`] has run its
/// handshake: the plaintext side of the session's TLS.
pub struct ServerStream<S> {
    inner: TlsStream<S>,
    pinned_past_not_after: Option<spki::Pin>,
}

/// The leaf of the chain the server presented, as DER.
fn leaf<S>(stream: &TlsStream<S>) -> Option<&[u8]> {
    stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|certs| certs.first())
        .map(|cert| cert.as_ref())
}

impl<S> ServerStream<S> {
    /// The server's certificate, the leaf of the chain it presented, as DER:
    /// what CredSSP binds to (MS-CSSP 3.1.5), through its `subjectPublicKey`.
    /// `None` when the server presented none, which no policy here accepts.
    pub fn peer_certificate(&self) -> Option<&[u8]> {
        leaf(&self.inner)
    }

    /// The pinned key, when `--server-pin` accepted a certificate past its
    /// notAfter, and `None` otherwise.
    ///
    /// RFC 7671 section 5.1 has "the expiration date of the server
    /// certificate MUST be ignored" for a pinned key, and this client goes
    /// ahead, but a server still presenting an expired certificate is worth
    /// a warning. Each client writes it, naming what it can name, which is
    /// why the verifier does not. A certificate accepted any other way is
    /// never past its dates for this: the CA check refuses an expired one,
    /// and `--insecure-server-tls` has its own warning.
    pub fn pinned_past_not_after(&self) -> Option<spki::Pin> {
        self.pinned_past_not_after
    }

    /// What the handshake settled on, for a debug line.
    pub fn negotiated(&self) -> Negotiated {
        negotiated_of(self.inner.get_ref().1)
    }
}

impl<S> fmt::Debug for ServerStream<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerStream").finish_non_exhaustive()
    }
}

// The stream is Unpin whenever `S` is, which the bounds ask for, so
// delegating through Pin::new is sound.
impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for ServerStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_read(cx, buf)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for ServerStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    // Forwarded rather than left to the default, which writes one buffer at
    // a time: tokio-rustls encrypts a vectored write as one run of records.
    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    // The flush is what pushes out the records rustls holds for a socket that
    // took only part of them, so it must reach the TLS stream.
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}
