//! The browser's TLS as `WsTransport` runs it over the socket: `start_tls`
//! from the proxy's frame to the key CredSSP binds to, its handshake, and
//! the read by exact counts core makes of the plaintext. Each takes the
//! socket's inbound queue, the tunnel and a sink for the records it owes
//! the server, which `WsTransport` makes of its one send (`socket::send_raw`),
//! so all of it is pure and `cargo test` drives it against
//! `remo_tls::testing::FixtureServer` (`tests/wasm_page_tls_io.rs`)
//! where the browser suite has no TLS peer.
//!
//! The loops are cancel-safe in the sense `session.rs` needs, since its
//! `select!` drops a `recv_event` future, and the read inside it, whenever
//! input wins: the one await in each is the receive from the queue, and the
//! feed and the send come after it with no await between, so a future
//! dropped mid-read has either not taken the chunk or has fed it whole and
//! sent what it owed.
//!
//! The receive hands over a chunk once the browser has opened, or refused,
//! every record it completes (`Inbound::recv_opened`), and the feed offers
//! what it opened before the chunk goes in, so that rustls is handed the
//! browser's plaintext of a record where there is one
//! (`docs/design/2026-11-20-records-decrypted-by-the-browser.md`).

use crate::socket::{Chunk, Inbound};
use crate::tunnel::Tunnel;
use remo_core::protocol::spki::Pin;
use remo_core::RdpError;
use remo_tls::{PolicyKind, INSECURE_SERVER_TLS_WARNING};

/// Where the records the tunnel owes the server go: the socket's send, one
/// websocket message per call, which fails only when the socket will not
/// take the bytes.
pub type Sink<'a> = dyn FnMut(&[u8]) -> Result<(), RdpError> + 'a;

/// `WsTransport::start_tls` once it has the proxy's policy frame: the tunnel
/// the frame describes and no other, the insecure policy's warning, the
/// handshake over the socket, and the key the handshake verified, with what
/// [`verified`] says of it logged at `warn`. The `[tls] negotiated` line is
/// `web::Client`'s, written as the handshake completes.
///
/// The insecure warning goes before the handshake, as the native client
/// writes it before it dials: a connection that then fails still went out
/// unchecked, and the proxy and the native client log it on every
/// connection.
///
/// # Errors
///
/// `Tunnel::new`'s refusal of the frame, and [`handshake`]'s.
pub async fn start_tls(
    inbound: &mut Inbound,
    frame: &[u8],
    send: &mut Sink<'_>,
) -> Result<(Tunnel, Vec<u8>), RdpError> {
    let mut tunnel = Tunnel::new(frame)?;
    if tunnel.kind() == PolicyKind::Insecure {
        log::warn!("{INSECURE_SERVER_TLS_WARNING}");
    }
    // Before the hello goes out, so the server's first byte is the first
    // the browser cuts.
    if !inbound.start_opening() {
        log::debug!(
            "bytes were queued before TLS began, so ring decrypts every record of this connection"
        );
    }
    // A refusal comes back with the alert the client answered it with
    // already sent, as the native client sends it before dropping the
    // socket.
    handshake(inbound, &mut tunnel, send).await?;
    let Verified { key, warnings } = verified(&tunnel);
    for line in warnings {
        log::warn!("{line}");
    }
    Ok((tunnel, key))
}

/// What a handshake leaves `start_tls` to hand core, and to say.
#[derive(Debug, PartialEq, Eq)]
pub struct Verified {
    /// The `subjectPublicKey` CredSSP binds to (MS-CSSP 3.1.5), read through
    /// the one walker; empty for a certificate it cannot read.
    pub key: Vec<u8>,
    /// The lines `start_tls` logs at `warn`, in order.
    pub warnings: Vec<String>,
}

/// The key the tunnel's handshake verified, and the warnings that go with
/// it: a pinned key accepted past its certificate's notAfter, named as the
/// native client names it (RFC 7671 section 5.1 has the dates ignored for
/// a pinned key, and the log says it did), and a certificate with no key
/// the walker can read.
pub fn verified(tunnel: &Tunnel) -> Verified {
    verified_from(tunnel.pinned_past_not_after(), tunnel.peer_spki())
}

/// [`verified`] over the two things it reads of the tunnel, which no
/// fixture server makes but the tests can.
fn verified_from(pinned_past_not_after: Option<Pin>, key: Option<Vec<u8>>) -> Verified {
    let mut warnings = Vec::new();
    if let Some(pin) = pinned_past_not_after {
        warnings.push(format!(
            "the server's certificate is past its notAfter; its key {pin} is pinned, \
             so the session goes ahead (RFC 7671 section 5.1)"
        ));
    }
    // A certificate the walker cannot read gives an empty key, which core
    // refuses for an NLA login and never uses for a TLS-only one, as it did
    // when the proxy read it (`login.rs`).
    let key = key.unwrap_or_default();
    if key.is_empty() {
        warnings.push(
            "the server certificate holds no public key this client can read, so core refuses an NLA login, which would have no channel binding"
                .to_owned(),
        );
    }
    Verified { key, warnings }
}

/// Run the handshake over the socket: the tunnel's first flight out, then
/// every chunk in and whatever the tunnel owes out, until it is done.
/// What `inbound` already holds is fed first: anything queued after the
/// Connection Confirm is the server's, and the server speaks TLS from there.
///
/// # Errors
///
/// What the tunnel refused, in the native client's words (a certificate
/// the policy does not take, a handshake signature, a malformed record, an
/// alert), the socket's end, or a send that failed. On every one of them
/// the alert the client answered with, if it has one, goes out through
/// `send` before the error comes back, as the native client sends it before
/// dropping the socket.
pub async fn handshake(
    inbound: &mut Inbound,
    tunnel: &mut Tunnel,
    send: &mut Sink<'_>,
) -> Result<(), RdpError> {
    match run_handshake(inbound, tunnel, send).await {
        Ok(()) => Ok(()),
        Err(e) => {
            let alert = tunnel.close();
            if !alert.is_empty() {
                // Best effort: the socket may be what failed.
                let _ = send(&alert);
            }
            Err(e)
        }
    }
}

/// The socket's end while the handshake was still under way, as a failed
/// handshake that keeps the socket's own reason: the native client reads
/// `TLS handshake failed: Connection reset by peer` there, and a server
/// with no cipher suite in common ends a handshake that way (Windows Server
/// 2012 R2; SC-9 of `docs/audit/2026-11-16-server-compatibility.md`), which
/// the card can only say once the text names the step.
fn ended_in_handshake(e: RdpError) -> RdpError {
    match e {
        RdpError::Io(why) => RdpError::Io(format!(
            "TLS handshake failed: the connection ended before it was done: {why}"
        )),
        other => other,
    }
}

async fn run_handshake(
    inbound: &mut Inbound,
    tunnel: &mut Tunnel,
    send: &mut Sink<'_>,
) -> Result<(), RdpError> {
    let first = if inbound.buffered() > 0 {
        inbound.recv_some().await?
    } else {
        Vec::new()
    };
    let out = tunnel.feed(&first)?;
    send(&out)?;
    while tunnel.is_handshaking() {
        let chunk = inbound.recv_opened().await.map_err(ended_in_handshake)?;
        let out = feed(inbound, tunnel, chunk)?;
        if !out.is_empty() {
            send(&out)?;
        }
    }
    Ok(())
}

/// `chunk` into the tunnel, the browser's openings of its records offered
/// first, and the queue told after it what rustls read them with: the keys
/// it installed and where its reading stands. No await: it runs whole
/// between the receive and the send.
fn feed(inbound: &mut Inbound, tunnel: &mut Tunnel, chunk: Chunk) -> Result<Vec<u8>, RdpError> {
    let Chunk { bytes, opened } = chunk;
    for one in opened {
        tunnel.offer(one);
    }
    let out = tunnel.feed(&bytes);
    inbound.fed(bytes.len(), tunnel.installed_keys(), tunnel.read_position());
    out
}

/// Exactly `n` bytes of plaintext: what the tunnel holds, or else the next
/// chunk from the socket, fed, and whatever the tunnel owes for it sent,
/// until there are `n`. This is `recv_exact` once the tunnel is up.
///
/// After the handshake the send carries two things, and rustls 0.23.46
/// queues both as it reads. One is the no_renegotiation warning it answers
/// a TLS 1.2 server's HelloRequest with (`common_state.rs`,
/// `process_main_protocol`), which RFC 5246 sections 7.4.1.1 and 7.2.2
/// allow a client that will not renegotiate and RFC 5746 section 4.2
/// requires of one refusing a server without secure renegotiation. The
/// other is the close_notify it sends when the server's records near their
/// sequence limit (`record_layer.rs`, `want_close_before_decrypt`), which no
/// session reaches. No rustls server sends a HelloRequest, so
/// `tests/wasm_page_tls_io.rs` seals one by hand under a TLS 1.2 fixture
/// server's keys and holds the read to sending the warning; the
/// close_notify, 2^64 - 2^16 records in, has no test. The send is needed
/// because `Tunnel::feed` has already taken those bytes off the client to
/// hand them back, and a read that did not send them would drop them, not
/// leave them for later.
///
/// What it does not carry: a TLS 1.3 KeyUpdate's answer, which rustls holds
/// and writes before the client's next record (RFC 8446 section 4.6.3 asks
/// no sooner), so it goes with the next `send`; and the fatal alert for a
/// record the tunnel refuses, which waits in it, since the error returns
/// before the send, and leaves with the close at `Drop`.
///
/// # Errors
///
/// What the tunnel refused, the socket's end, or a send that failed; and
/// `RdpError::Closed` once the server's close_notify has come and fewer
/// than `n` bytes are left, which is where the native client's read meets
/// the end of its stream.
pub async fn read_exact(
    inbound: &mut Inbound,
    tunnel: &mut Tunnel,
    n: usize,
    send: &mut Sink<'_>,
) -> Result<Vec<u8>, RdpError> {
    loop {
        if let Some(bytes) = tunnel.take(n) {
            return Ok(bytes);
        }
        // Nothing the server sends after its close_notify is read, so
        // waiting for more would wait for the socket's close or the proxy's
        // idle timeout, feeding the client chunks it drops.
        if tunnel.peer_closed() {
            return Err(RdpError::Closed);
        }
        // The one await. Nothing may await between it and the feed: a
        // future dropped there would take the chunk with it.
        let chunk = inbound.recv_opened().await?;
        let out = feed(inbound, tunnel, chunk)?;
        if !out.is_empty() {
            send(&out)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{verified_from, Verified};
    use remo_core::protocol::spki::Pin;

    #[test]
    fn a_socket_that_ends_in_the_handshake_is_a_failed_handshake_with_the_sockets_reason() {
        let closed = "websocket closed with code 1011 (internal error): server side failed";
        let said = super::ended_in_handshake(remo_core::RdpError::Io(closed.to_owned()));
        assert!(
            matches!(&said, remo_core::RdpError::Io(m) if *m == format!(
                "TLS handshake failed: the connection ended before it was done: {closed}"
            )),
            "{said}"
        );
        // What is no socket's end is left as it is.
        let other = super::ended_in_handshake(remo_core::RdpError::Protocol("x".to_owned()));
        assert!(matches!(other, remo_core::RdpError::Protocol(m) if m == "x"));
    }

    #[test]
    fn a_readable_key_is_handed_on_with_nothing_to_say() {
        assert_eq!(
            verified_from(None, Some(vec![0x30, 0x82, 0x01])),
            Verified {
                key: vec![0x30, 0x82, 0x01],
                warnings: Vec::new(),
            }
        );
    }

    #[test]
    fn a_pinned_key_past_its_not_after_is_named_as_the_native_client_names_it() {
        let pin = Pin::from_sha256([7; 32]);
        let verified = verified_from(Some(pin), Some(vec![1, 2]));
        assert_eq!(verified.key, [1, 2]);
        assert_eq!(
            verified.warnings,
            [format!(
                "the server's certificate is past its notAfter; its key {pin} is pinned, \
                 so the session goes ahead (RFC 7671 section 5.1)"
            )]
        );
    }

    #[test]
    fn a_certificate_with_no_key_this_client_can_read_gives_an_empty_one_and_says_so() {
        for key in [None, Some(Vec::new())] {
            let verified = verified_from(None, key);
            assert!(verified.key.is_empty());
            assert_eq!(verified.warnings.len(), 1, "{:?}", verified.warnings);
            assert!(
                verified.warnings[0].contains("no public key"),
                "{:?}",
                verified.warnings
            );
        }
    }
}
