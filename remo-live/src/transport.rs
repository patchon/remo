//! The live checks' transport: a TCP socket, optionally upgraded to TLS,
//! behind core's [`Transport`] trait.
//!
//! Core does no I/O at all, so this is the whole of what the live checks put
//! on a socket, under core's contract, which is the same for every
//! transport. The browser's equivalent is `WsTransport` in `remo-wasm`; the
//! two implement the same four methods and nothing else is shared between
//! them.
//!
//! Two properties are load-bearing and easy to break by rewriting a method
//! here to look more ordinary:
//!
//! - **[`NativeTransport::send`] never parks.** Core's `recv_event` sends
//!   frame ACKs from a future a caller may drop whenever something else
//!   wins its race, and `write_all` is not cancel-safe, so a call that awaited the
//!   socket could be dropped with half a PDU written. It queues instead, and
//!   the rest goes out from the next send or while `recv_exact` waits.
//! - **`recv_exact` is cancel-safe.** Its partial read lives in the
//!   transport, not on the future's stack, so a dropped call loses nothing.
//!
//! The TLS here is the session's own, terminated against the RDP server. It
//! carries the confidentiality of the stream and the server's
//! `subjectPublicKey`, which CredSSP binds the NTLM exchange to (MS-CSSP
//! 3.1.5), and the certificate behind that key is checked: [`ServerTls`],
//! from `remo-tls`, is the policy: it verifies against the system roots
//! plus any `RDP_SERVER_CA`, `RDP_SERVER_PIN` replaces that with the pinned
//! keys, and `RDP_INSECURE_SERVER_TLS` checks only the handshake signature.

use async_trait::async_trait;
use remo_core::client::RdpSession;
use remo_core::error::RdpError;
use remo_core::protocol::spki::subject_public_key;
use remo_core::protocol::Transport;
use remo_core::{Credentials, License, LicenseNews, LoginOptions, ServerRedirection};
use remo_tls::{ConnectError, ServerStream};
use std::error::Error;
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use zeroize::Zeroize;

use crate::LiveConfig;

pub use remo_tls::{ServerTls, INSECURE_SERVER_TLS_WARNING};

/// The policy `config` asks for: [`ServerTls::insecure`] when
/// `RDP_INSECURE_SERVER_TLS` is set, [`ServerTls::pinning`] over
/// `RDP_SERVER_PIN` when there are pins, and [`ServerTls::verifying`] over
/// `RDP_SERVER_CA` otherwise.
///
/// # Errors
///
/// As [`ServerTls::verifying`] and [`ServerTls::pinning`]. The insecure
/// mode reads no files and so never fails here.
/// [`LiveConfig::from_sources`] refuses it beside a pin or a CA, and a CA
/// beside a pin, so this never has to choose between them.
pub fn server_tls(config: &LiveConfig) -> Result<ServerTls, String> {
    if config.insecure_server_tls {
        Ok(ServerTls::insecure())
    } else if !config.server_pin.is_empty() {
        ServerTls::pinning(&config.server_pin)
    } else {
        ServerTls::verifying(&config.server_ca)
    }
}

/// The words for each way `ServerTls::connect` can fail, which `start_tls`
/// reports as [`RdpError::Io`].
fn connect_error(e: &ConnectError) -> RdpError {
    // The error's own words: `ConnectError`'s Display is what the browser
    // shows for the same refusal, and a second spelling here drifted from it.
    RdpError::Io(e.to_string())
}

enum Stream {
    Plain(TcpStream),
    Tls(Box<ServerStream<TcpStream>>),
}

// Both variants are Unpin, so delegating through Pin::new is sound.
impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_flush(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

/// One RDP connection's socket: TCP until [`Transport::start_tls`] upgrades
/// it, TLS after.
///
/// Single-session and single-threaded. Core's `Transport` is
/// `#[async_trait(?Send)]` so that the same code compiles for wasm, which
/// means every method must be polled from the thread that built it. A
/// redirect or a reconnect builds a new one; there is no reset.
///
/// It owns two buffers that live between calls, and both are there for
/// cancellation rather than for speed: `read_buf` holds a PDU that has only
/// partly arrived, and `write_buf` holds bytes [`Transport::send`] has
/// accepted but the socket has not taken. Dropping the transport is
/// [`Transport::close`]: what the socket takes at once goes out, TLS's
/// `close_notify` included, and the rest is dropped.
pub struct NativeTransport {
    stream: Option<Stream>,
    host: String,
    // Persistent read buffer — survives future cancellation so partial reads are not lost.
    read_buf: Vec<u8>,
    // Bytes `send` has accepted but the socket has not taken yet. `send`
    // queues here before its first await and never parks, which is the
    // `Transport` cancellation contract: `recv_event` sends from a future a
    // caller may drop whenever something else wins its race, and `write_all` is not
    // cancel-safe, so a dropped call could otherwise leave half a PDU on the
    // wire. The rest goes out, in order, from the next send or while
    // `recv_exact` waits for data.
    write_buf: Vec<u8>,
    // How much of `write_buf` the socket has already taken. Advancing an
    // offset keeps a partial write O(1); removing the prefix instead copies
    // the whole tail on every one of them.
    write_sent: usize,
    // What `start_tls` checks the server's certificate against. Verifying by
    // default, so a transport nobody configured is not one that logs into
    // anyone.
    server_tls: ServerTls,
}

/// How much unsent data `send` accepts before it gives up on the peer. A
/// server that stops reading altogether never gets the queue back down, and
/// input PDUs keep arriving, so without a cap the buffer grows for as long as
/// the session lasts.
///
/// It caps the unsent bytes, not the allocation: `write_buf` also holds the
/// prefix the socket has taken until that prefix is at least half the buffer,
/// so the vector can reach just under twice this before `send` refuses.
const MAX_WRITE_BUF: usize = 4 * 1024 * 1024;

/// Write as much of the unsent tail of `write_buf` as the socket takes right
/// now, then flush the stream. `Ready(Ok)` once nothing is left on either side
/// — the buffer is emptied then, so it does not hold the sent bytes' memory —
/// and `Pending` (write waker registered) when the socket is full. Never loses
/// bytes: `poll_write` takes some or none, and `sent` only ever moves over what
/// it took.
///
/// The flush is what keeps the promise for TLS: `poll_write` on a
/// `TlsStream` returns `Ready(Ok(n))` once rustls has encrypted the plaintext,
/// whether or not the socket took the resulting records, so an empty
/// `write_buf` does not mean an empty session. Without it the leftover records
/// would wait for the next `send` instead of going out while `recv_exact`
/// waits for data.
fn poll_drain(
    stream: &mut Stream,
    write_buf: &mut Vec<u8>,
    sent: &mut usize,
    cx: &mut Context<'_>,
) -> Poll<Result<(), RdpError>> {
    while *sent < write_buf.len() {
        match Pin::new(&mut *stream).poll_write(cx, &write_buf[*sent..]) {
            Poll::Ready(Ok(0)) => return Poll::Ready(Err(RdpError::Closed)),
            Poll::Ready(Ok(n)) => *sent += n,
            Poll::Ready(Err(e)) => return Poll::Ready(Err(RdpError::from(e))),
            Poll::Pending => return Poll::Pending,
        }
    }
    // Wiped, not cleared: a Client Info PDU or an RDSTLS request carries a
    // password in the clear, and a `clear` left it in the capacity behind the
    // length until the allocation went (SEC-023,
    // docs/audit/2026-10-30-full-review/).
    write_buf.zeroize();
    *sent = 0;
    Pin::new(stream).poll_flush(cx).map_err(RdpError::from)
}

impl Drop for NativeTransport {
    /// A session ends by being dropped, never by a call to
    /// [`Transport::close`], so the TLS stream's `close_notify` (RFC 8446
    /// 6.1) is sent from here (SD-14).
    fn drop(&mut self) {
        self.close_now();
    }
}

impl NativeTransport {
    /// [`Transport::close`]'s work, without an await: one poll of the drain
    /// and one of the shutdown, which queues TLS's `close_notify` and writes
    /// it if the socket will take it. One poll each, because a peer that
    /// stopped reading would keep either pending for ever, and a drop cannot
    /// wait anyway. The poll's waker is a no-op since nothing waits on it.
    fn close_now(&mut self) {
        if let Some(mut s) = self.stream.take() {
            let mut cx = Context::from_waker(Waker::noop());
            let _ = poll_drain(&mut s, &mut self.write_buf, &mut self.write_sent, &mut cx);
            let _ = Pin::new(&mut s).poll_shutdown(&mut cx);
        }
        self.write_buf.zeroize();
        self.write_sent = 0;
    }

    /// A transport over an already connected plaintext socket. `host` is the
    /// name `start_tls` upgrades against, and the name the certificate is
    /// checked against, since the default policy is
    /// [`ServerTls::default`]: verify, against the system roots.
    pub fn new(stream: TcpStream, host: &str) -> Self {
        Self {
            stream: Some(Stream::Plain(stream)),
            host: host.to_owned(),
            read_buf: Vec::new(),
            write_buf: Vec::new(),
            write_sent: 0,
            server_tls: ServerTls::default(),
        }
    }

    /// The same transport with an explicit certificate policy, which is what
    /// `RDP_SERVER_CA`, `RDP_SERVER_PIN` and `RDP_INSECURE_SERVER_TLS` reach.
    pub fn with_server_tls(mut self, server_tls: ServerTls) -> Self {
        self.server_tls = server_tls;
        self
    }

    /// Bytes `send` has accepted that the socket has not taken yet.
    fn pending(&self) -> usize {
        self.write_buf.len() - self.write_sent
    }
}

#[async_trait(?Send)]
impl Transport for NativeTransport {
    /// Queues `data` and pushes out as much as the socket takes without
    /// waiting. `Ok(())` means the bytes are committed, in order, not that
    /// they have left the machine.
    ///
    /// # Errors
    ///
    /// [`RdpError::Closed`] once [`Transport::close`] has run, when the peer
    /// has stopped reading for long enough that the unsent queue would pass
    /// `MAX_WRITE_BUF`, and on a write that reports zero bytes taken;
    /// [`RdpError::Io`] for anything the socket or rustls reports.
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        if self.stream.is_none() {
            return Err(RdpError::Closed);
        }
        if self.pending() + data.len() > MAX_WRITE_BUF {
            log::error!("write buffer full at {MAX_WRITE_BUF} bytes, the peer stopped reading");
            return Err(RdpError::Closed);
        }
        // Drop what the socket took once it is at least half the buffer: the
        // copy is then paid for by as many bytes as it moves, so queueing
        // stays amortised O(1) per byte however often a write goes partial.
        if self.write_sent > 0 && self.write_sent >= self.write_buf.len() - self.write_sent {
            // The unsent tail moves to the front; what it leaves behind the
            // new length, the sent prefix among it, is wiped before the
            // length is cut (SEC-023), since a Client Info PDU or an RDSTLS
            // request may be there.
            let live = self.write_buf.len() - self.write_sent;
            self.write_buf.copy_within(self.write_sent.., 0);
            self.write_buf[live..].zeroize();
            self.write_buf.truncate(live);
            self.write_sent = 0;
        }
        let stream = self.stream.as_mut().ok_or(RdpError::Closed)?;
        let write_buf = &mut self.write_buf;
        let sent = &mut self.write_sent;
        write_buf.extend_from_slice(data);
        poll_fn(|cx| match poll_drain(stream, write_buf, sent, cx) {
            Poll::Pending => Poll::Ready(Ok(())), // the rest goes out later
            ready => ready,
        })
        .await
    }

    /// Exactly `n` bytes, waiting for as many reads as that takes.
    ///
    /// Cancel-safe: drop the future at any point and the bytes already read
    /// stay in the transport for the next call. It also drains whatever a
    /// dropped [`Transport::send`] left queued while it waits, so a stalled
    /// write does not sit there until the next send.
    ///
    /// # Errors
    ///
    /// [`RdpError::Closed`] when the transport is closed or the peer shuts
    /// the connection down before `n` bytes arrive — a short read is never
    /// returned as a short `Vec`. [`RdpError::Io`] for a socket or TLS
    /// failure on either direction, since the queued write is polled here
    /// too.
    #[expect(
        unsafe_code,
        reason = "the one block in the tree outside a test: `set_len` over the bytes `poll_read` filled, its SAFETY comment stating the invariant"
    )]
    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        // The persistent buffers make this cancel-safe: `poll_read` and
        // `poll_write` move bytes atomically, so a call dropped by
        // tokio::time::timeout loses nothing on either side.
        while self.read_buf.len() < n {
            let filled = self.read_buf.len();
            let want = n - filled;
            // The socket writes straight into the buffer's spare capacity, so
            // the PDU is copied once, from the kernel, however many reads it
            // takes. One reserve covers the whole PDU: every later round of
            // this loop asks for what is still missing, which already fits.
            self.read_buf.reserve(want);
            let stream = self.stream.as_mut().ok_or(RdpError::Closed)?;
            let write_buf = &mut self.write_buf;
            let sent = &mut self.write_sent;
            let spare = &mut self.read_buf.spare_capacity_mut()[..want];
            let got = poll_fn(|cx| {
                // What a dropped send left behind goes out as soon as the
                // socket takes it, not only with the next send.
                if let Poll::Ready(Err(e)) = poll_drain(stream, write_buf, sent, cx) {
                    return Poll::Ready(Err(e));
                }
                // A cancelled call leaves the spare capacity untouched, and a
                // poll that reads nothing leaves `filled` at 0, so a fresh
                // `ReadBuf` per poll starts where the last one stopped.
                let mut buf = ReadBuf::uninit(&mut spare[..]);
                match Pin::new(&mut *stream).poll_read(cx, &mut buf) {
                    Poll::Ready(Ok(())) => Poll::Ready(Ok(buf.filled().len())),
                    Poll::Ready(Err(e)) => Poll::Ready(Err(RdpError::from(e))),
                    Poll::Pending => Poll::Pending,
                }
            })
            .await?;
            if got == 0 {
                return Err(RdpError::Closed);
            }
            // SAFETY: `poll_read` initialised the `got` bytes the `ReadBuf`
            // reports as filled, at the front of the spare capacity, and
            // `got` never exceeds the `want` bytes `reserve` guaranteed, so
            // `filled + got` bytes are initialised and within the capacity.
            unsafe { self.read_buf.set_len(filled + got) };
        }
        // The buffer holds exactly this PDU, so hand the allocation over
        // instead of copying the PDU out and moving the rest down. `split_off`
        // covers a leftover too, at the price of a copy of the leftover alone.
        let rest = self.read_buf.split_off(n);
        Ok(std::mem::replace(&mut self.read_buf, rest))
    }

    /// Shuts the socket down and drops the transport's buffers.
    ///
    /// Best effort throughout: whatever the socket will take right now goes
    /// out, the rest is discarded rather than waited for, and every failure
    /// is ignored — there is nothing a caller could do about a shutdown that
    /// did not land. Calling it twice is harmless; every later `send` and
    /// `recv_exact` is [`RdpError::Closed`]. Dropping the transport does the
    /// same, which is how a session ends.
    async fn close(&mut self) {
        self.close_now();
    }

    /// Upgrades the plaintext socket in place and returns the server's
    /// `subjectPublicKey` — the BIT STRING contents of its leaf certificate's
    /// SubjectPublicKeyInfo, whatever the algorithm, for core to seal into
    /// the CredSSP `pubKeyAuth` (MS-CSSP 3.1.5).
    ///
    /// The certificate is checked by the transport's [`ServerTls`] first, so
    /// a chain, an expiry or a name that does not hold up ends the
    /// connection here rather than after the password has been sent. An
    /// empty `Vec` means the handshake produced no readable certificate,
    /// which a TLS-only login never looks at and an NLA login refuses in
    /// core, so it is not returned as an error here.
    ///
    /// Call it once, right after the X.224 Connection Confirm selected a
    /// protocol other than plain RDP.
    ///
    /// # Errors
    ///
    /// [`RdpError::Unsupported`] when the transport is closed or already
    /// upgraded, and [`RdpError::Io`] for a hostname rustls will not take as
    /// a server name, a rustls provider that has no protocol versions in
    /// common, no root certificate to verify against, a handshake that
    /// failed -- a certificate the policy does not accept among the reasons
    /// -- or a socket error while the last plaintext bytes are flushed.
    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        let Some(Stream::Plain(mut plain)) = self.stream.take() else {
            return Err(RdpError::Unsupported(
                "start_tls called in invalid state".to_string(),
            ));
        };
        // Anything still queued belongs to the plaintext phase. (In practice
        // nothing is: the Connection Confirm that triggers this cannot arrive
        // before our request has fully left the buffer.)
        if self.pending() > 0 {
            plain
                .write_all(&self.write_buf[self.write_sent..])
                .await
                .map_err(RdpError::from)?;
            self.write_buf.zeroize();
            self.write_sent = 0;
        }

        let tls_stream = self
            .server_tls
            .connect(&self.host, plain)
            .await
            .map_err(|e| connect_error(&e))?;

        // The server's subjectPublicKey, which CredSSP binds to (MS-CSSP
        // 3.1.5). Not RSA-specific: whatever the certificate's algorithm,
        // the walker hands back the BIT STRING contents and core seals
        // those bytes. An unreadable certificate leaves it empty, which a
        // TLS-only login never looks at and an NLA login refuses in core.
        let pub_key = tls_stream
            .peer_certificate()
            .and_then(subject_public_key)
            .unwrap_or_default();

        if let Some(pin) = tls_stream.pinned_past_not_after() {
            log::warn!(
                "[tls] the server's certificate is past its notAfter; its key {pin} is pinned, \
                 so the session goes ahead (RFC 7671 section 5.1)"
            );
        }
        log::debug!(
            "TLS handshake complete ({}), subjectPublicKey len={}",
            tls_stream.negotiated(),
            pub_key.len()
        );

        self.stream = Some(Stream::Tls(Box::new(tls_stream)));
        Ok(pub_key)
    }
}

/// Writes the licence a server issued where the next login reads it, for
/// this account alone: it is this machine's identity to that server.
fn keep_license(path: &std::path::Path, license: &License) {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(license.as_bytes()));
    if let Err(e) = written {
        log::warn!("[live] the licence could not be kept: {e}");
    }
}

/// What [`connect`] asks `RdpSession::login` for: the configured credentials
/// and desktop size, the clipboard as the configuration says, with images
/// whenever it is on (as the browser asks for them), and after a Server
/// Redirection the same options as [`LoginOptions::follow`] turns them for
/// the reconnect, less RDSTLS when the server's certificate is not checked
/// ([`LoginOptions::without_rdstls`]). No AVC decoder: H.264 arrives as raw NAL units, which the
/// checks do not decode, and core acknowledges each frame at its END_FRAME.
///
/// Split out of `connect`, which needs a server before it gets as far as a
/// login, so that what every login of a run is asked for is a value a test
/// can read.
pub fn login_options(config: &LiveConfig, redirect: Option<&ServerRedirection>) -> LoginOptions {
    let mut options = LoginOptions::new(
        Credentials {
            domain: config.domain.clone(),
            user: config.username.clone(),
            password: config.password.clone(),
        },
        config.width,
        config.height,
    );
    options.clipboard = config.clipboard;
    options.clipboard_controls = config.clipboard_controls;
    options.clipboard_text_limit = config.clipboard_text_limit;
    options.license_device = config.license_device.clone();
    if let Some(path) = &config.license_file {
        options
            .licenses
            .extend(std::fs::read(path).ok().and_then(License::from_bytes));
        let path = path.clone();
        options.license_sink = Some(std::rc::Rc::new(move |news| {
            if let LicenseNews::Issued(license) = news {
                keep_license(&path, &license);
            }
        }));
    }
    options.clipboard_images = config.clipboard.is_some();
    if options.clipboard.is_some() {
        // Core times the clipboard's request timeout, copy intent and echo
        // window by the clock it is lent and has no fallback for a session
        // given none (docs/design/2026-09-28-clipboard.md, "Public API").
        // Each login starts its own: the clipboard's state is the session's,
        // and a redirect starts a new one.
        let origin = Instant::now();
        options.clock = Some(std::rc::Rc::new(move || origin.elapsed()));
    }
    match redirect {
        // Never RDSTLS over a connection whose certificate is not checked:
        // it hands the redirect's one-time password over in the clear
        // inside TLS, where CredSSP gives a terminating man in the middle
        // only an NTLMv2 response (D3 of
        // docs/design/2026-10-21-rejoin-after-a-drop.md). `server_tls` is
        // `ServerTls::insecure` exactly when this flag is set.
        Some(r) if config.insecure_server_tls => options.follow(r).without_rdstls(),
        Some(r) => options.follow(r),
        None => options,
    }
}

/// Establish one RDP session. When `redirect` is given, its credentials and
/// routing token are applied via [`LoginOptions::follow`] and its
/// [`ServerRedirection::target_host`] (if any) overrides the TCP target.
///
/// Everything up to a desktop is done before this returns: DNS, the TCP
/// connect, X.224, TLS, NLA, MCS, licensing and capability exchange. All of
/// it is given `within`, one window from the call: the TCP connect under a
/// timeout, and the login through core's
/// [`RdpSession::login_with_deadline`] with what is left of it, which is how
/// a server that accepts the connection and then says nothing is given up
/// on. The checks pass [`remo_core::CONNECT_TIMEOUT`].
///
/// The returned session is `!Send` and must be driven from the thread that
/// called this.
///
/// The server's certificate is checked as [`server_tls`] says; the insecure
/// mode logs [`INSECURE_SERVER_TLS_WARNING`] here, on every connection,
/// because it is each connection's credentials that travel unauthenticated.
///
/// # Errors
///
/// The `RDP_SERVER_CA` message when one of those files cannot be read or
/// holds no certificate. A [`std::io::Error`] when the host does not
/// resolve or the TCP connect or `TCP_NODELAY` fails, and one of
/// [`io::ErrorKind::TimedOut`] when the TCP connect has not finished within
/// `within`; an [`RdpError`] from the login for everything after that, with
/// [`RdpError::Io`] saying "login timed out" for one that has not finished
/// when `within` runs out.
pub async fn connect(
    config: &LiveConfig,
    redirect: Option<&ServerRedirection>,
    within: Duration,
) -> Result<RdpSession<NativeTransport>, Box<dyn Error>> {
    let deadline = tokio::time::Instant::now() + within;
    let transport = dial(config, redirect, deadline).await?;
    let session = RdpSession::login_with_deadline(
        transport,
        &login_options(config, redirect),
        tokio::time::sleep_until(deadline),
    )
    .await?;
    log::info!("session established");
    Ok(session)
}

/// The transport [`connect`] logs in over, dialled and not yet spoken on:
/// the server's certificate policy read, the connect line written, the TCP
/// connection made by `deadline`. For a harness that logs in itself, over
/// a transport of its own round this one: the test suite's recorder
/// (`examples/session_record.rs`).
///
/// # Errors
///
/// As [`connect`]'s, less the login's.
pub async fn dial(
    config: &LiveConfig,
    redirect: Option<&ServerRedirection>,
    deadline: tokio::time::Instant,
) -> Result<NativeTransport, Box<dyn Error>> {
    let server_tls = server_tls(config)?;
    if !server_tls.verifies() {
        log::warn!("[tls] {INSECURE_SERVER_TLS_WARNING}");
    }

    // A redirect may name a different target host; with a routing token it
    // returns None and we stay on the same host.
    let host = redirect
        .and_then(ServerRedirection::target_host)
        .unwrap_or(&config.host);

    // Which way text crosses and which control characters it loses are
    // the run's choices, so every connect line names them.
    let clipboard = config.clipboard.map_or_else(String::new, |direction| {
        format!(", {}", direction.connect_line(config.clipboard_controls))
    });
    let opening = match redirect {
        Some(_) => Opening::Redirect,
        None => Opening::Login {
            user: &config.username,
        },
    };
    log::info!("{}", connect_line(host, config.port, opening, &clipboard));

    let stream = tokio::time::timeout_at(deadline, TcpStream::connect((host, config.port)))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "TCP connect timed out"))??;
    stream.set_nodelay(true)?;

    Ok(NativeTransport::new(stream, host).with_server_tls(server_tls))
}

/// How a connection begins: the session's own login, with the configured
/// user, or a redirected one, which carries no user here because after
/// grd's handover the redirect's is a name grd generated for that one
/// login, half of a one-time credential (MS-RDPBCGR 2.2.13.1).
#[derive(Clone, Copy)]
enum Opening<'a> {
    Login { user: &'a str },
    Redirect,
}

/// The line a connection opens with, at `info`, the clipboard's choices
/// after it.
fn connect_line(host: &str, port: u16, opening: Opening<'_>, clipboard: &str) -> String {
    match opening {
        Opening::Login { user } => format!("connecting to {host}:{port} as {user}{clipboard}"),
        Opening::Redirect => format!("following server redirection to {host}:{port}{clipboard}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        connect_error, connect_line, server_tls, subject_public_key, LiveConfig, NativeTransport,
        Opening, ServerTls, Stream, MAX_WRITE_BUF,
    };
    use proptest::prelude::*;
    use remo_core::error::RdpError;
    use remo_core::protocol::Transport;
    use remo_tls::ConnectError;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use socket2::SockRef;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::TlsAcceptor;

    /// Self-signed RSA-2048 certificate for CN=remo-test, generated with
    /// the openssl CLI (see tests/fixtures). The PKCS#1 file is what
    /// `openssl rsa -RSAPublicKey_out` printed for the same key.
    const CERT_DER: &[u8] = include_bytes!("../tests/fixtures/server_cert.der");
    const KEY_PKCS8_DER: &[u8] = include_bytes!("../tests/fixtures/server_key_pkcs8.der");
    const RSA_PUBKEY_PKCS1: &[u8] = include_bytes!("../tests/fixtures/server_rsa_pubkey_pkcs1.der");
    /// A second fixture, for the tests about the certificate check rather
    /// than about the bytes: a CA (`ca_cert.pem`, the PEM form `--server-ca`
    /// takes) and the leaf it signed, which carries
    /// `subjectAltName = IP:127.0.0.1` and `extendedKeyUsage = serverAuth`,
    /// so it verifies for a loopback peer once the CA is trusted. The
    /// self-signed `server_cert.der` above cannot: it is a CA certificate,
    /// and webpki refuses one as an end entity.
    const LEAF_CERT_DER: &[u8] = include_bytes!("../tests/fixtures/server_leaf_cert.der");
    const LEAF_KEY_PKCS8_DER: &[u8] = include_bytes!("../tests/fixtures/server_leaf_key_pkcs8.der");

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    fn server_ca_pem() -> PathBuf {
        fixture("ca_cert.pem")
    }

    /// An acceptor presenting the leaf the fixture CA signed.
    fn leaf_tls_acceptor() -> TlsAcceptor {
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(LEAF_CERT_DER.to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(LEAF_KEY_PKCS8_DER.to_vec())),
        )
        .unwrap();
        TlsAcceptor::from(Arc::new(config))
    }

    async fn loopback_pair(host: &str) -> (NativeTransport, TcpStream) {
        loopback_pair_with(host, ServerTls::default()).await
    }

    /// A pair whose client side checks certificates as `server_tls` says.
    /// The transport tests that only need bytes on a socket take the
    /// default; the ones that hand the fixture server a real handshake say
    /// which policy they are testing.
    async fn loopback_pair_with(host: &str, server_tls: ServerTls) -> (NativeTransport, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (server, _) = listener.accept().await.unwrap();
        (
            NativeTransport::new(client, host).with_server_tls(server_tls),
            server,
        )
    }

    fn tls_acceptor() -> TlsAcceptor {
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(CERT_DER.to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(KEY_PKCS8_DER.to_vec())),
        )
        .unwrap();
        TlsAcceptor::from(Arc::new(config))
    }

    // ---- recv_exact ------------------------------------------------------

    #[tokio::test]
    async fn connection_recv_exact_returns_bytes_across_partial_reads() {
        let (mut t, mut server) = loopback_pair("127.0.0.1").await;
        let payload: Vec<u8> = (0..200_000u32).map(|i| (i % 253) as u8).collect();
        let expected = payload.clone();
        let writer = tokio::spawn(async move {
            for chunk in payload.chunks(1000) {
                server.write_all(chunk).await.unwrap();
                tokio::time::sleep(Duration::from_micros(50)).await;
            }
            server
        });
        // Three reads of different sizes must reassemble the stream exactly.
        let a = t.recv_exact(70_000).await.unwrap();
        let b = t.recv_exact(1).await.unwrap();
        let c = t.recv_exact(129_999).await.unwrap();
        assert_eq!(a, &expected[..70_000]);
        assert_eq!(b, &expected[70_000..70_001]);
        assert_eq!(c, &expected[70_001..]);
        assert!(t.read_buf.is_empty());
        let _server = writer.await.unwrap();
    }

    #[tokio::test]
    async fn recv_exact_reads_only_what_it_needs() {
        let (mut t, mut server) = loopback_pair("127.0.0.1").await;
        server.write_all(&[1, 2, 3, 4, 5, 6]).await.unwrap();
        // Each call reads at most what it still needs, so the surplus stays
        // in the kernel, not in read_buf, and the next call picks it up.
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(t.recv_exact(2).await.unwrap(), vec![1, 2]);
        assert!(t.read_buf.is_empty());
        assert_eq!(t.recv_exact(4).await.unwrap(), vec![3, 4, 5, 6]);
        assert!(t.read_buf.is_empty());
        assert_eq!(t.recv_exact(0).await.unwrap(), Vec::<u8>::new());
    }

    #[tokio::test]
    async fn recv_exact_reports_closed_on_eof() {
        let (mut t, mut server) = loopback_pair("127.0.0.1").await;
        server.write_all(&[9, 9]).await.unwrap();
        drop(server);
        // The two bytes are still delivered; the third read hits EOF.
        assert_eq!(t.recv_exact(2).await.unwrap(), vec![9, 9]);
        assert!(matches!(t.recv_exact(1).await, Err(RdpError::Closed)));
    }

    #[tokio::test]
    async fn recv_exact_after_a_dropped_call_loses_nothing() {
        let (mut t, mut server) = loopback_pair("127.0.0.1").await;
        // Nothing arrives yet, so the call is cancelled by the timeout, as
        // the live clipboard check's pump times out recv_event, and as the
        // wasm drops recv_event's future on input.
        assert!(
            tokio::time::timeout(Duration::from_millis(10), t.recv_exact(4))
                .await
                .is_err()
        );
        server.write_all(&[1, 2]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(10), t.recv_exact(4))
                .await
                .is_err()
        );
        assert_eq!(t.read_buf, vec![1, 2]);
        server.write_all(&[3, 4]).await.unwrap();
        assert_eq!(t.recv_exact(4).await.unwrap(), vec![1, 2, 3, 4]);
    }

    /// Two PDUs in a row, each of them cut in half by a cancelled call, must
    /// come back byte for byte. `recv_exact` fills the read buffer's spare
    /// capacity, so a mistake there shows up as stale or uninitialised bytes
    /// inside a PDU rather than as a short read.
    #[tokio::test]
    async fn recv_exact_returns_only_socket_bytes_across_consecutive_pdus() {
        const PDU: usize = 100_000;
        let (mut t, mut server) = loopback_pair("127.0.0.1").await;
        for pdu in 0..2u8 {
            let payload: Vec<u8> = (0..PDU).map(|i| (i % 251) as u8 ^ pdu).collect();
            server.write_all(&payload[..PDU / 2]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
            // Half a PDU: the call is cancelled and what arrived stays put.
            assert!(
                tokio::time::timeout(Duration::from_millis(10), t.recv_exact(PDU))
                    .await
                    .is_err()
            );
            assert_eq!(t.read_buf.len(), PDU / 2);
            server.write_all(&payload[PDU / 2..]).await.unwrap();
            assert_eq!(t.recv_exact(PDU).await.unwrap(), payload);
            assert!(t.read_buf.is_empty());
        }
    }

    // ---- send / close ----------------------------------------------------

    #[tokio::test]
    async fn send_delivers_in_order_and_close_flushes_then_shuts_down() {
        let (mut t, mut server) = loopback_pair("127.0.0.1").await;
        t.send(b"first ").await.unwrap();
        t.send(b"second").await.unwrap();
        t.close().await;
        let mut got = Vec::new();
        server.read_to_end(&mut got).await.unwrap();
        assert_eq!(got, b"first second");
        assert!(t.stream.is_none());
        assert!(t.write_buf.is_empty());
        // Closed once, every further operation fails and close is a no-op.
        assert!(matches!(t.send(b"x").await, Err(RdpError::Closed)));
        assert!(matches!(t.recv_exact(1).await, Err(RdpError::Closed)));
        t.close().await;
    }

    #[tokio::test]
    async fn close_drops_what_the_peer_would_not_take() {
        let (mut t, server) = congested_pair().await;
        let big = vec![7u8; 4_000_000];
        t.send(&big).await.unwrap();
        assert!(!t.write_buf.is_empty());
        // The peer never reads: close must not park on the leftover.
        tokio::time::timeout(Duration::from_secs(2), t.close())
            .await
            .expect("close parked on a peer that stopped reading");
        assert!(t.write_buf.is_empty());
        drop(server);
    }

    /// SD-14: the session is dropped, never closed, so a transport that
    /// sent `close_notify` only from `close` never sent it at all. Dropping
    /// it ends the TLS stream as RFC 8446 6.1 asks, and the server reads a
    /// clean end of stream rather than a truncation.
    #[tokio::test]
    async fn dropping_a_tls_transport_sends_close_notify() {
        let (mut t, server) = loopback_pair_with("127.0.0.1", ServerTls::insecure()).await;
        let acceptor = tls_acceptor();
        let peer = tokio::spawn(async move {
            let mut tls = acceptor.accept(server).await.unwrap();
            let mut got = Vec::new();
            tls.read_to_end(&mut got).await.map(|_| got)
        });
        t.start_tls().await.unwrap();
        t.send(b"last PDU").await.unwrap();
        drop(t);
        let got = tokio::time::timeout(Duration::from_secs(5), peer)
            .await
            .expect("the server saw the stream end")
            .unwrap()
            .expect("a close_notify, not a truncated stream");
        assert_eq!(got, b"last PDU");
    }

    /// SD-14: TLS's shutdown waits for the socket to take `close_notify`,
    /// which a peer that stopped reading never lets it, so `close` polls it
    /// once rather than awaiting it.
    #[tokio::test]
    async fn close_over_tls_does_not_park_on_a_peer_that_stopped_reading() {
        let (t, server) = congested_pair().await;
        let mut t = t.with_server_tls(ServerTls::insecure());
        t.host = "127.0.0.1".into();
        let acceptor = tls_acceptor();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let peer = tokio::spawn(async move {
            let tls = acceptor.accept(server).await.unwrap();
            // Handshake done, then nothing more is read.
            let _ = stopped.await;
            drop(tls);
        });
        t.start_tls().await.unwrap();
        t.send(&vec![7u8; 4_000_000]).await.unwrap();
        // The kernel takes more once loopback's window opens; send again
        // until it takes nothing, so the socket is truly full at the close.
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            t.send(b"x").await.unwrap();
        }
        tokio::time::timeout(Duration::from_secs(2), t.close())
            .await
            .expect("close parked on a TLS peer that stopped reading");
        assert!(t.stream.is_none());
        let _ = stop.send(());
        peer.await.unwrap();
    }

    #[tokio::test]
    async fn connection_send_fails_when_write_buffer_exceeds_cap() {
        let (mut t, _server) = congested_pair().await;
        let chunk = vec![0u8; 1 << 20];
        let mut queued = 0usize;
        let mut buffered = 0usize;
        let mut refused = None;
        for _ in 0..64 {
            match t.send(&chunk).await {
                Ok(()) => {
                    queued += chunk.len();
                    buffered = t.write_buf.len();
                }
                Err(e) => {
                    refused = Some(e);
                    break;
                }
            }
        }
        let err = refused.expect("64 MB queued for a peer that never reads without an error");
        // Closed, not Io: the caller must tear the session down, and a peer
        // this far behind is gone whatever the socket still reports.
        assert!(matches!(err, RdpError::Closed), "{err:?}");
        // It bites at the cap, not on the first send and not megabytes later:
        // four 1 MiB sends fit under MAX_WRITE_BUF unsent, the fifth does not.
        assert!(
            queued.abs_diff(MAX_WRITE_BUF) <= chunk.len(),
            "refused after {queued} bytes queued, not near {MAX_WRITE_BUF}"
        );
        // The defect itself: what the failed session costs in memory. Unsent
        // bytes stay under the cap and the sent prefix kept beside them cannot
        // do worse than double it.
        assert!(t.pending() <= MAX_WRITE_BUF, "{} unsent", t.pending());
        assert!(
            t.write_buf.len() < 2 * MAX_WRITE_BUF,
            "{} buffered",
            t.write_buf.len()
        );
        assert_eq!(
            t.write_buf.len(),
            buffered,
            "the refused send queued its bytes anyway"
        );
    }

    /// Covers the compaction in `send`, the only place already sent bytes
    /// leave `write_buf`: a wrong range there drops unsent PDU bytes or puts
    /// sent ones on the wire twice. The other `congested_pair` tests never
    /// reach it — one big write leaves a prefix far smaller than its tail.
    #[tokio::test]
    async fn send_drops_the_sent_prefix_once_it_is_half_the_buffer() {
        let (mut t, mut server) = congested_pair().await;
        // A partial write, without depending on how much of one this host's
        // socket takes: push bytes into the kernel buffer until it is full
        // and book exactly those as sent. The socket takes nothing more
        // afterwards, so what `send` leaves in `write_buf` is observable.
        let head = fill_socket(&t);
        let tail: Vec<u8> = (0..8192u32).map(|i| (i % 251) as u8).collect();
        assert!(head.len() >= tail.len(), "{} on the wire", head.len());
        t.write_buf.extend_from_slice(&head);
        t.write_buf.extend_from_slice(&tail);
        t.write_sent = head.len();

        let more = vec![b'm'; 4096];
        t.send(&more).await.unwrap();

        assert_eq!(t.write_sent, 0, "the sent prefix was not dropped");
        assert_eq!(t.write_buf.len(), tail.len() + more.len());
        assert!(t.write_buf[..tail.len()] == tail[..], "tail corrupted");
        assert!(
            t.write_buf[tail.len()..] == more[..],
            "queued PDU corrupted"
        );

        // And on the wire, once the peer reads: the head once, then the rest.
        let expected_len = head.len() + tail.len() + more.len();
        let reader = tokio::spawn(async move {
            let mut got = Vec::with_capacity(expected_len);
            server.read_to_end(&mut got).await.unwrap();
            got
        });
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !t.write_buf.is_empty() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "leftover never drained"
            );
            let _ = tokio::time::timeout(Duration::from_millis(5), t.recv_exact(1)).await;
        }
        t.close().await; // the shutdown lets read_to_end finish
        let got = reader.await.unwrap();
        assert_eq!(got.len(), expected_len, "bytes lost or sent twice");
        let (sent_head, rest) = got.split_at(head.len());
        let (sent_tail, sent_more) = rest.split_at(tail.len());
        assert!(sent_head == &head[..], "head corrupted");
        assert!(sent_tail == &tail[..], "tail corrupted");
        assert!(sent_more == &more[..], "queued PDU corrupted");
    }

    #[tokio::test]
    #[expect(
        unsafe_code,
        reason = "reads the buffer's spare capacity, bytes this test wrote and the wipe zeroed, which is the only way to see the wipe"
    )]
    async fn the_bytes_the_socket_took_are_wiped_from_the_write_buffer() {
        // SEC-023 (docs/audit/2026-10-30-full-review/): the Client Info PDU
        // and an RDSTLS request carry a password in the clear, and
        // `write_buf` kept their bytes after the socket took them, in the
        // capacity behind its length after a drain and in the tail behind a
        // compaction, until the allocation went.
        let (mut t, _server) = congested_pair().await;
        let secret: Vec<u8> = b"hunter2 in a Client Info PDU".to_vec();
        t.send(&secret).await.unwrap();
        assert!(t.write_buf.is_empty(), "the socket took the PDU at once");
        let spare = t.write_buf.spare_capacity_mut();
        assert!(spare.len() >= secret.len());
        // SAFETY: the send above initialised these bytes (the Vec held them
        // before its length was cut), so reading them reads initialised
        // memory, whatever the wipe left in them.
        let left: Vec<u8> = spare[..secret.len()]
            .iter()
            .map(|b| unsafe { b.assume_init() })
            .collect();
        assert!(
            left.iter().all(|&b| b == 0),
            "the drained PDU is still in the buffer: {left:?}"
        );

        // The compaction's tail: the sent prefix copied over leaves its own
        // bytes behind the new length.
        let head = fill_socket(&t);
        let tail: Vec<u8> = b"the unsent rest".to_vec();
        t.write_buf.extend_from_slice(&head);
        t.write_buf.extend_from_slice(&tail);
        t.write_sent = head.len();
        let old_len = t.write_buf.len();
        t.send(b"more").await.unwrap();
        assert_eq!(t.write_sent, 0, "compacted");
        let new_len = t.write_buf.len();
        assert!(new_len < old_len);
        let spare = t.write_buf.spare_capacity_mut();
        // SAFETY: as above, for the bytes the buffer held up to `old_len`.
        let left: Vec<u8> = spare[..old_len - new_len]
            .iter()
            .map(|b| unsafe { b.assume_init() })
            .collect();
        assert!(
            left.iter().all(|&b| b == 0),
            "the sent prefix is still behind the buffer's length"
        );
    }

    // ---- start_tls -------------------------------------------------------

    #[tokio::test]
    async fn start_tls_requires_a_plain_stream() {
        let mut t = NativeTransport {
            stream: None,
            host: "127.0.0.1".into(),
            read_buf: Vec::new(),
            write_buf: Vec::new(),
            write_sent: 0,
            server_tls: ServerTls::default(),
        };
        match t.start_tls().await {
            Err(RdpError::Unsupported(msg)) => {
                assert_eq!(msg, "start_tls called in invalid state")
            }
            other => panic!("{other:?}"),
        }
    }

    /// The certificate the fixture server presents is self-signed and named
    /// by nothing the machine trusts, which is every man-in-the-middle's
    /// certificate too. A client that takes it hands its NTLMv2 response to
    /// whatever answered on the address (PRX-09).
    #[tokio::test]
    async fn start_tls_refuses_a_certificate_no_root_vouches_for() {
        let (mut t, server) = loopback_pair("127.0.0.1").await;
        let acceptor = tls_acceptor();
        let peer = tokio::spawn(async move { acceptor.accept(server).await.is_err() });
        let err = t.start_tls().await.unwrap_err();
        let RdpError::Io(message) = &err else {
            panic!("{err:?}");
        };
        assert!(
            message.contains("certificate") || message.contains("UnknownIssuer"),
            "{message}"
        );
        // And the refusal names the server's key, so a user who has checked
        // it out of band can pin it: grd's own certificate always lands here.
        assert!(
            message.contains(&format!("--server-pin {CERT_PIN}")),
            "{message}"
        );
        assert!(peer.await.unwrap(), "the server saw the handshake fail too");
    }

    /// The other half of the same choice: --insecure-server-tls takes the
    /// certificate nothing vouches for, and the wrong name with it.
    #[tokio::test]
    async fn start_tls_takes_any_certificate_when_told_to_be_insecure() {
        let (mut t, server) = loopback_pair_with("127.0.0.1", ServerTls::insecure()).await;
        let acceptor = tls_acceptor();
        let peer = tokio::spawn(async move { acceptor.accept(server).await.is_ok() });
        assert_eq!(t.start_tls().await.unwrap(), RSA_PUBKEY_PKCS1);
        assert!(peer.await.unwrap());
    }

    /// And a certificate named by --server-ca verifies, chain, expiry and
    /// name, without the flag: this is the gnome-remote-desktop case.
    #[tokio::test]
    async fn start_tls_takes_a_certificate_named_by_server_ca() {
        let policy = ServerTls::verifying(&[server_ca_pem()]).unwrap();
        assert!(policy.verifies());
        let (mut t, server) = loopback_pair_with("127.0.0.1", policy).await;
        let acceptor = leaf_tls_acceptor();
        let peer = tokio::spawn(async move { acceptor.accept(server).await.is_ok() });
        assert!(
            !t.start_tls().await.unwrap().is_empty(),
            "the handshake completed and the key came back"
        );
        assert!(peer.await.unwrap());
    }

    /// The certificate is checked against the name the transport dialled, so
    /// the same trusted root does not vouch for a different host.
    #[tokio::test]
    async fn a_trusted_root_still_does_not_vouch_for_another_name() {
        let policy = ServerTls::verifying(&[server_ca_pem()]).unwrap();
        let (mut t, server) = loopback_pair_with("localhost", policy).await;
        let acceptor = leaf_tls_acceptor();
        let peer = tokio::spawn(async move { acceptor.accept(server).await.is_err() });
        let err = t.start_tls().await.unwrap_err();
        let RdpError::Io(message) = &err else {
            panic!("{err:?}");
        };
        assert!(message.contains("not valid for name"), "{message}");
        assert!(peer.await.unwrap());
    }

    // ---- --server-pin (docs/design/2026-09-23-server-pinning.md) ----------

    /// The fixture's pin as the openssl CLI computes it, which is the
    /// independent check on what remo-spki hashes:
    /// `openssl x509 -inform der -in server_cert.der -pubkey -noout |
    ///  openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | base64`
    const CERT_PIN: &str = "sha256//OCb11GIc+1SIVxVV04cFH91Q/8kaIfkukj+HOF00j0I=";
    /// The same for the CA-signed leaf.
    const LEAF_PIN: &str = "sha256//lTdp6/sVa2cmSYcSCSloqFkam3LVEKqtQid02ApOop4=";

    #[test]
    fn pins_come_from_their_text_or_from_a_certificate_file() {
        let from_text = ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap();
        let path = fixture("server_cert.pem").to_string_lossy().into_owned();
        let from_file = ServerTls::pinning(&[path]).unwrap();
        assert_eq!(from_text, from_file);
        assert!(from_text.verifies());
    }

    #[test]
    fn a_pin_that_is_neither_text_nor_a_certificate_file_is_named() {
        let err = ServerTls::pinning(&["sha256//short".to_string()]).unwrap_err();
        assert!(err.contains("sha256//short"), "{err}");
        let err = ServerTls::pinning(&["/no/such/cert.pem".to_string()]).unwrap_err();
        assert!(err.contains("/no/such/cert.pem"), "{err}");
    }

    /// DANE-EE (RFC 7671 section 5.1): a pinned key authenticates the server
    /// "even if none of the names in the certificate match". The fixture is
    /// self-signed and CA:TRUE, which webpki refuses outright, the way it
    /// refuses gnome-remote-desktop's.
    #[tokio::test]
    async fn start_tls_takes_a_pinned_self_signed_certificate_whatever_its_name() {
        let policy = ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap();
        let (mut t, server) = loopback_pair_with("not-its-name.example", policy).await;
        let acceptor = tls_acceptor();
        let peer = tokio::spawn(async move { acceptor.accept(server).await.is_ok() });
        assert_eq!(t.start_tls().await.unwrap(), RSA_PUBKEY_PKCS1);
        assert!(peer.await.unwrap());
    }

    /// With pins given nothing else is accepted, not even a certificate a
    /// trusted CA signed for the right name: that is what a pin is for.
    #[tokio::test]
    async fn start_tls_refuses_a_key_that_is_not_pinned() {
        let policy = ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap();
        let (mut t, server) = loopback_pair_with("127.0.0.1", policy).await;
        let acceptor = leaf_tls_acceptor();
        let peer = tokio::spawn(async move { acceptor.accept(server).await.is_err() });
        let err = t.start_tls().await.unwrap_err();
        let RdpError::Io(message) = &err else {
            panic!("{err:?}");
        };
        assert!(
            message.contains(LEAF_PIN),
            "names the key it saw: {message}"
        );
        assert!(peer.await.unwrap());
    }

    /// A server that presents the pinned certificate but holds a different
    /// private key: what a man-in-the-middle with a copy of the public
    /// certificate is. Built through a certificate resolver, which, unlike
    /// `with_single_cert`, does not check that key and certificate belong
    /// together.
    #[derive(Debug)]
    struct Impostor(Arc<rustls::sign::CertifiedKey>);

    impl rustls::server::ResolvesServerCert for Impostor {
        fn resolve(
            &self,
            _hello: rustls::server::ClientHello<'_>,
        ) -> Option<Arc<rustls::sign::CertifiedKey>> {
            Some(Arc::clone(&self.0))
        }
    }

    /// The pin is on the key, and holding the key is what the handshake
    /// proves: the server's signature is checked against the pinned
    /// certificate's key, so the copy without the key gets nowhere.
    #[tokio::test]
    async fn a_pinned_certificate_without_its_key_does_not_get_through() {
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        let wrong_key = provider
            .key_provider
            .load_private_key(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                LEAF_KEY_PKCS8_DER.to_vec(),
            )))
            .unwrap();
        let impostor = rustls::sign::CertifiedKey::new(
            vec![CertificateDer::from(CERT_DER.to_vec())],
            wrong_key,
        );
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(Impostor(Arc::new(impostor))));
        let acceptor = TlsAcceptor::from(Arc::new(config));

        let policy = ServerTls::pinning(&[CERT_PIN.to_string()]).unwrap();
        let (mut t, server) = loopback_pair_with("127.0.0.1", policy).await;
        let peer = tokio::spawn(async move { acceptor.accept(server).await.is_err() });
        assert!(t.start_tls().await.is_err());
        assert!(peer.await.unwrap());
    }

    /// The same impostor against --insecure-server-tls, which checks no
    /// certificate but still has the server prove it holds the key of the
    /// one it shows (TLS-01). CredSSP binds to that key, so a server that
    /// shows the real certificate without its key would otherwise relay the
    /// login to the real server untouched and read the session after it.
    #[tokio::test]
    async fn an_insecure_connection_still_refuses_a_certificate_without_its_key() {
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        let wrong_key = provider
            .key_provider
            .load_private_key(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                LEAF_KEY_PKCS8_DER.to_vec(),
            )))
            .unwrap();
        let impostor = rustls::sign::CertifiedKey::new(
            vec![CertificateDer::from(CERT_DER.to_vec())],
            wrong_key,
        );
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(Impostor(Arc::new(impostor))));
        let acceptor = TlsAcceptor::from(Arc::new(config));

        let (mut t, server) = loopback_pair_with("127.0.0.1", ServerTls::insecure()).await;
        let peer = tokio::spawn(async move { acceptor.accept(server).await.is_err() });
        let err = t.start_tls().await.unwrap_err();
        let RdpError::Io(message) = &err else {
            panic!("{err:?}");
        };
        assert!(message.contains("BadSignature"), "{message}");
        assert!(peer.await.unwrap());
    }

    #[test]
    fn server_ca_files_are_read_and_bad_ones_named() {
        let policy = ServerTls::verifying(&[server_ca_pem()]).unwrap();
        assert!(policy.verifies());
        assert_ne!(policy, ServerTls::default(), "the root was loaded");
        assert!(!ServerTls::insecure().verifies());
        // Nothing is read for the default, which is the system roots alone.
        assert_eq!(ServerTls::verifying(&[]).unwrap(), ServerTls::default());

        let missing = fixture("nope.pem");
        let err = ServerTls::verifying(&[missing]).unwrap_err();
        assert!(err.starts_with("read "), "{err}");
        assert!(err.contains("nope.pem"), "{err}");
        // A file that is not PEM at all holds no CERTIFICATE block.
        let der = fixture("server_cert.der");
        let err = ServerTls::verifying(&[der]).unwrap_err();
        assert!(err.ends_with("holds no CERTIFICATE block"), "{err}");
    }

    /// `--server-ca` takes a directory as well as a file, so the flag and
    /// `SSL_CERT_DIR` agree about what a path may be.
    #[test]
    fn server_ca_takes_a_directory_as_well_as_a_file() {
        let dir = std::env::temp_dir().join(format!("remo-ca-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let pem = std::fs::read(fixture("ca_cert.pem")).expect("fixture");
        std::fs::write(dir.join("root.pem"), &pem).expect("write");

        let from_dir =
            ServerTls::verifying(std::slice::from_ref(&dir)).expect("a directory of roots");
        let from_file = ServerTls::verifying(&[fixture("ca_cert.pem")]).expect("one file");
        assert_eq!(from_dir, from_file, "the same root, named two ways");

        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    /// A configuration with the three certificate settings as given and
    /// nothing else that `server_tls` reads.
    fn tls_config(
        server_ca: Vec<PathBuf>,
        server_pin: Vec<String>,
        insecure_server_tls: bool,
    ) -> LiveConfig {
        LiveConfig {
            host: "127.0.0.1".into(),
            port: 3389,
            username: String::new(),
            password: String::new(),
            domain: String::new(),
            width: 640,
            height: 480,
            server_ca,
            insecure_server_tls,
            server_pin,
            clipboard: None,
            clipboard_controls: remo_core::ClipboardControls::Strip,
            clipboard_text_limit: remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES,
            license_device: None,
            license_file: None,
        }
    }

    /// Each flag gives its own policy, and none gives the system roots. A
    /// flag lost on the way to `remo-tls` fails closed, but it fails the
    /// user who asked for a pin or for the insecure mode, so it is pinned
    /// here rather than left to the live check.
    #[test]
    fn server_tls_is_the_policy_the_flags_name() {
        let insecure = server_tls(&tls_config(Vec::new(), Vec::new(), true)).unwrap();
        assert_eq!(insecure, ServerTls::insecure());

        let pins = vec![CERT_PIN.to_string()];
        let pinned = server_tls(&tls_config(Vec::new(), pins.clone(), false)).unwrap();
        assert_eq!(pinned, ServerTls::pinning(&pins).unwrap());

        let roots = vec![server_ca_pem()];
        let verifying = server_tls(&tls_config(roots.clone(), Vec::new(), false)).unwrap();
        assert_eq!(verifying, ServerTls::verifying(&roots).unwrap());
        assert!(verifying.verifies());

        let default = server_tls(&tls_config(Vec::new(), Vec::new(), false)).unwrap();
        assert_eq!(default, ServerTls::default());

        let err =
            server_tls(&tls_config(Vec::new(), vec!["sha256//short".into()], false)).unwrap_err();
        assert!(err.contains("sha256//short"), "{err}");
    }

    /// `start_tls` reports each way `remo-tls` refuses in the words it
    /// used before the check moved there. The name and the handshake are
    /// reached through `start_tls` above; the configuration is not, since
    /// an empty root store needs a machine without system roots, so the
    /// mapping is held here and the message itself in `remo-tls`.
    #[test]
    fn connect_error_keeps_the_words_start_tls_always_used() {
        let config = "no root certificates to verify the server against, name one with --server-ca";
        let e = connect_error(&ConnectError::Config(config.into()));
        assert!(matches!(&e, RdpError::Io(m) if m == config), "{e:?}");

        let e = connect_error(&ConnectError::Name("not a host!".into()));
        assert!(
            matches!(&e, RdpError::Io(m) if m == "not a server name: not a host!"),
            "{e:?}"
        );

        let e = connect_error(&ConnectError::Handshake(std::io::Error::other("refused")));
        assert!(
            matches!(&e, RdpError::Io(m) if m == "TLS handshake failed: refused"),
            "{e:?}"
        );
    }

    #[tokio::test]
    async fn start_tls_returns_the_servers_rsa_public_key_and_encrypts_the_stream() {
        // Insecure on purpose: what this test is about is the key the
        // handshake hands back and the stream it leaves behind, and the
        // certificate it reads that key from is one no root vouches for.
        // Which certificates are accepted is the subject of the three tests
        // above.
        let (mut t, server) = loopback_pair_with("127.0.0.1", ServerTls::insecure()).await;
        let acceptor = tls_acceptor();
        let echo = tokio::spawn(async move {
            let mut tls = acceptor.accept(server).await.unwrap();
            let mut buf = [0u8; 5];
            tls.read_exact(&mut buf).await.unwrap();
            tls.write_all(&buf).await.unwrap();
            tls.write_all(b" back").await.unwrap();
            tls.flush().await.unwrap();
            buf.to_vec()
        });
        let pub_key = t.start_tls().await.unwrap();
        assert_eq!(
            pub_key, RSA_PUBKEY_PKCS1,
            "the subjectPublicKey of an RSA certificate is its PKCS#1 RSAPublicKey"
        );
        assert!(matches!(t.stream, Some(Stream::Tls(_))));
        t.send(b"hello").await.unwrap();
        assert_eq!(t.recv_exact(10).await.unwrap(), b"hello back");
        assert_eq!(echo.await.unwrap(), b"hello");
        // A second upgrade is refused: the stream is no longer plain.
        assert!(matches!(t.start_tls().await, Err(RdpError::Unsupported(_))));
        assert!(t.stream.is_none(), "the failed upgrade consumed the stream");
    }

    #[tokio::test]
    async fn start_tls_flushes_queued_plaintext_before_the_handshake() {
        // "localhost" is not a name the fixture certificate carries, so this
        // one dials without checking it: the plaintext flush in front of the
        // handshake is what it is about.
        let (mut t, mut server) = loopback_pair_with("localhost", ServerTls::insecure()).await;
        // The state a partial write leaves: "sent" is on the wire already and
        // only the tail is still queued. Re-sending the prefix here would put
        // plaintext twice in front of the handshake.
        t.write_buf.extend_from_slice(b"sentleftover");
        t.write_sent = 4;
        let acceptor = tls_acceptor();
        let peer = tokio::spawn(async move {
            let mut head = [0u8; 8];
            server.read_exact(&mut head).await.unwrap();
            let _tls = acceptor.accept(server).await.unwrap();
            head
        });
        // "localhost" takes the DNS-name branch of the ServerName parse.
        let pub_key = t.start_tls().await.unwrap();
        assert_eq!(pub_key, RSA_PUBKEY_PKCS1);
        assert!(t.write_buf.is_empty());
        assert_eq!(t.write_sent, 0);
        assert_eq!(&peer.await.unwrap(), b"leftover");
    }

    #[tokio::test]
    async fn start_tls_rejects_an_invalid_hostname() {
        let (mut t, _server) = loopback_pair("not a host!").await;
        match t.start_tls().await {
            Err(RdpError::Io(msg)) => assert_eq!(msg, "not a server name: not a host!"),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn start_tls_reports_a_failed_handshake() {
        let (mut t, mut server) = loopback_pair("127.0.0.1").await;
        let peer = tokio::spawn(async move {
            let mut hello = [0u8; 5];
            server.read_exact(&mut hello).await.unwrap();
            server.write_all(b"not a TLS server\r\n").await.unwrap();
            server.shutdown().await.unwrap();
        });
        match t.start_tls().await {
            Err(RdpError::Io(msg)) => assert!(msg.starts_with("TLS handshake failed: "), "{msg}"),
            other => panic!("{other:?}"),
        }
        peer.await.unwrap();
    }

    /// On a TLS stream `poll_write` returning `Ready(Ok(n))` only
    /// means rustls took the plaintext; the records it could not hand to a
    /// full socket stay inside the session. `write_buf` is empty then, so a
    /// `poll_drain` that stops there leaves them sitting until the next send.
    #[tokio::test]
    async fn connection_tls_pending_records_flush_while_receiving() {
        // Kernel buffers far below the payload, so the socket cannot take the
        // records in one go, and a payload below rustls' 64 KiB send limit, so
        // the session takes all of the plaintext and `write_buf` ends empty.
        const PAYLOAD: usize = 32 * 1024;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (server, _) = listener.accept().await.unwrap();
        SockRef::from(&client).set_send_buffer_size(4096).unwrap();
        SockRef::from(&server).set_recv_buffer_size(4096).unwrap();
        // Insecure on purpose, as the other tests that hand the fixture
        // server a handshake: what this one is about is when the TLS records
        // a queued send produced reach the socket.
        let mut t =
            NativeTransport::new(client, "127.0.0.1").with_server_tls(ServerTls::insecure());

        let acceptor = tls_acceptor();
        let peer = tokio::spawn(async move {
            let mut tls = acceptor.accept(server).await.unwrap();
            // The answer comes only after the last byte, which is what the
            // receiving client has to push out to earn.
            let mut got = vec![0u8; PAYLOAD];
            tls.read_exact(&mut got).await.unwrap();
            tls.write_all(b"acked").await.unwrap();
            tls.flush().await.unwrap();
            got
        });
        t.start_tls().await.unwrap();

        let payload: Vec<u8> = (0..PAYLOAD as u32).map(|i| (i % 251) as u8).collect();
        t.send(&payload).await.unwrap();
        assert!(
            t.write_buf.is_empty(),
            "{} bytes left for poll_drain to push",
            t.pending()
        );

        let ack = tokio::time::timeout(Duration::from_secs(10), t.recv_exact(5))
            .await
            .expect("the records rustls held never went out while receiving")
            .unwrap();
        assert_eq!(ack, b"acked");
        assert!(peer.await.unwrap() == payload, "payload corrupted");
    }

    // ---- the shared subjectPublicKey walker, on this crate's own
    // certificate fixture (SEC-11: the walk itself lives in
    // remo_core::protocol::spki and is tested there too)  -------------

    #[test]
    fn subject_public_key_matches_openssl_for_the_fixture() {
        assert_eq!(
            subject_public_key(CERT_DER).as_deref(),
            Some(RSA_PUBKEY_PKCS1)
        );
    }

    #[test]
    fn subject_public_key_rejects_garbage_and_wrong_outer_tags() {
        assert_eq!(subject_public_key(&[]), None);
        assert_eq!(subject_public_key(&[0x30]), None);
        assert_eq!(subject_public_key(&[0x31, 0x00]), None);
        let mut cert = CERT_DER.to_vec();
        cert[0] = 0x31; // outer SEQUENCE tag
        assert_eq!(subject_public_key(&cert), None);
        let mut cert = CERT_DER.to_vec();
        cert[4] = 0x31; // tbsCertificate SEQUENCE tag
        assert_eq!(subject_public_key(&cert), None);
    }

    #[test]
    fn subject_public_key_rejects_an_empty_bit_string() {
        // Find the subjectPublicKey BIT STRING by the known PKCS#1 payload
        // and give it length 0: the unused-bits octet alone does not fit.
        let off = CERT_DER
            .windows(RSA_PUBKEY_PKCS1.len())
            .position(|w| w == RSA_PUBKEY_PKCS1)
            .unwrap();
        // ... 03 82 01 0f 00 <pkcs1>: the header sits 5 bytes before.
        let hdr = off - 5;
        assert_eq!(CERT_DER[hdr], 0x03);
        let mut cert = CERT_DER.to_vec();
        cert[hdr + 1] = 0x00;
        assert_eq!(subject_public_key(&cert), None);
    }

    #[test]
    fn a_zero_padded_nine_octet_length_is_refused() {
        // SEC-11: this copy read a 9-octet long-form length whenever the
        // value fit a usize after its zero padding, where the remo-proxy
        // copy refused the octet count outright. Re-encode the outer
        // SEQUENCE length of the fixture in that form and nothing else.
        let len = u16::from_be_bytes([CERT_DER[2], CERT_DER[3]]);
        let mut cert = vec![0x30, 0x89, 0, 0, 0, 0, 0, 0, 0];
        cert.extend_from_slice(&len.to_be_bytes());
        cert.extend_from_slice(&CERT_DER[4..]);
        assert_eq!(subject_public_key(&cert), None);
    }

    #[test]
    fn subject_public_key_survives_truncation_before_the_tbs_body() {
        // The first 8 bytes are the two SEQUENCE headers; cutting inside
        // them is refused by the tag/length checks alone.
        for n in 0..8 {
            assert_eq!(subject_public_key(&CERT_DER[..n]), None, "len {n}");
        }
    }

    #[test]
    fn subject_public_key_rejects_every_truncation_of_the_fixture() {
        // Every prefix of a real certificate must be refused, never indexed
        // past the end.
        for n in 0..CERT_DER.len() {
            let r = std::panic::catch_unwind(|| subject_public_key(&CERT_DER[..n]));
            assert!(r.is_ok(), "panicked at truncation {n}");
            assert_eq!(r.unwrap(), None, "truncation {n}");
        }
        // tbsCertificate length overstated by one on an otherwise valid cert.
        let mut cert = CERT_DER.to_vec();
        cert[7] = cert[7].wrapping_add(1);
        let _ = subject_public_key(&cert);
    }

    proptest! {
        #[test]
            fn subject_public_key_never_panics_on_arbitrary_bytes(data in proptest::collection::vec(any::<u8>(), 0..64)) {
            let _ = subject_public_key(&data);
        }

        #[test]
            fn subject_public_key_never_panics_on_a_mutated_fixture(
            idx in 0usize..767,
            byte in any::<u8>(),
        ) {
            let mut cert = CERT_DER.to_vec();
            cert[idx] = byte;
            let _ = subject_public_key(&cert);
        }
    }

    /// Push bytes straight into the kernel send buffer until it is full and
    /// return them. Nothing more leaves the socket afterwards, so `poll_drain`
    /// cannot empty `write_buf` behind a test's back.
    fn fill_socket(t: &NativeTransport) -> Vec<u8> {
        let Some(Stream::Plain(s)) = t.stream.as_ref() else {
            panic!("a plain stream");
        };
        let chunk = vec![b'h'; 4096];
        let mut out = Vec::new();
        loop {
            match s.try_write(&chunk) {
                Ok(n) => out.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return out,
                Err(e) => panic!("{e}"),
            }
        }
    }

    /// A connected loopback pair whose kernel buffers hold ~256 KB together
    /// (kept above the 64 KB loopback MSS: smaller buffers make TCP crawl on
    /// zero-window probes), so a multi-megabyte write cannot be taken at once.
    async fn congested_pair() -> (NativeTransport, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (server, _) = listener.accept().await.unwrap();
        SockRef::from(&client).set_send_buffer_size(65536).unwrap();
        SockRef::from(&server).set_recv_buffer_size(65536).unwrap();
        (NativeTransport::new(client, ""), server)
    }

    #[tokio::test]
    async fn send_never_parks_and_the_rest_drains_in_order_while_receiving() {
        let (mut t, mut server) = congested_pair().await;
        let first: Vec<u8> = (0..4_000_000u32).map(|i| (i % 251) as u8).collect();
        let second = b"next PDU".to_vec();

        // The peer is not reading, so the socket takes only a few KB, yet
        // send returns at once: a caller that is dropped (recv_event losing
        // its race to an input command) can never cut a PDU in half.
        tokio::time::timeout(Duration::from_millis(100), t.send(&first))
            .await
            .expect("send must not park on a full socket")
            .unwrap();
        assert!(
            !t.write_buf.is_empty(),
            "256 KB of socket buffers cannot have taken 4 MB"
        );
        t.send(&second).await.unwrap();

        // Once the peer reads, the leftover goes out while we wait for data,
        // across as many dropped recv_exact calls as it takes.
        let expected_len = first.len() + second.len();
        let reader = tokio::spawn(async move {
            let mut got = Vec::with_capacity(expected_len);
            server.read_to_end(&mut got).await.unwrap();
            got
        });
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while !t.write_buf.is_empty() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "leftover never drained"
            );
            // Nothing ever arrives, so this only times out; each attempt
            // pushes out what the socket takes meanwhile.
            let _ = tokio::time::timeout(Duration::from_millis(5), t.recv_exact(1)).await;
        }
        t.close().await; // the shutdown lets read_to_end finish
        let got = reader.await.unwrap();
        assert_eq!(got.len(), expected_len);
        assert!(got[..first.len()] == first[..], "first PDU corrupted");
        assert!(got[first.len()..] == second[..], "second PDU corrupted");
    }

    #[tokio::test]
    async fn send_on_a_closed_transport_fails() {
        let mut t = NativeTransport {
            stream: None,
            host: String::new(),
            read_buf: Vec::new(),
            write_buf: Vec::new(),
            write_sent: 0,
            server_tls: ServerTls::default(),
        };
        assert!(t.send(b"x").await.is_err());
        assert!(t.recv_exact(1).await.is_err());
    }

    /// The line a redirected login opens with names its target and the
    /// clipboard's choices, never the user the redirect carries: after grd's
    /// handover that is a name grd generated for that one login, half of a
    /// one-time credential (MS-RDPBCGR 2.2.13.1; CLAUDE.md, Logging
    /// conventions). The session's own login names the user the person
    /// typed, as it always has.
    #[test]
    fn a_redirected_login_is_logged_without_its_user() {
        let clipboard = ", clipboard: both ways, control characters: strip";
        let redirected = connect_line("testhost", 3389, Opening::Redirect, clipboard);
        assert_eq!(
            redirected,
            "following server redirection to testhost:3389, clipboard: both ways, control characters: strip"
        );
        assert_eq!(
            connect_line("testhost", 3389, Opening::Login { user: "user" }, ""),
            "connecting to testhost:3389 as user"
        );
    }
}
