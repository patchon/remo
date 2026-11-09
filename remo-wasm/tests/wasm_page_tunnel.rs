// Native-only: the fixture server is remo-tls's `testing` feature, which
// implies its native client. The browser tests are the `*_browser.rs` files,
// run by `wasm-pack test`.
#![cfg(not(target_arch = "wasm32"))]

//! The tunnel `WsTransport` runs the browser's TLS through, driven against
//! `remo_tls::testing::FixtureServer` by hand, the way the transport
//! drives it over the WebSocket: bytes from the socket go in through
//! [`Tunnel::feed`], records for the socket come out of `feed`, `write` and
//! `close`, and core's reads come out of [`Tunnel::take`]. What is held here
//! is the glue and nothing of rustls's: the handshake completes, a PDU in is
//! one message out and one message in is a PDU out, a PDU of the largest
//! TPKT size fits the relay's message bound, a read dropped mid-wait loses
//! no byte, records that end inside a PDU leave the tunnel holding only what
//! is unread, and `close` sends the server a close_notify.
//!
//! [`Tunnel::feed`]: remo_wasm::tunnel::Tunnel::feed
//! [`Tunnel::take`]: remo_wasm::tunnel::Tunnel::take

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use remo_core::RdpError;
use remo_tls::testing::FixtureServer;
use remo_tls::{PolicyKind, ServerTls};
use remo_wasm::tunnel::Tunnel;

/// The frame a proxy run with `--server-pin <the fixture's pin>` sends for a
/// target on the IPv4 loopback: what the tunnel is built from.
fn pinned_frame() -> Vec<u8> {
    ServerTls::pinning(&[FixtureServer::pin().to_string()])
        .unwrap()
        .policy_frame("127.0.0.1")
        .unwrap()
        .bytes
}

/// Carry bytes between the two until neither is handshaking: what
/// `start_tls` does over the socket, with the socket left out.
fn handshake(tunnel: &mut Tunnel, server: &mut FixtureServer) {
    // The ClientHello is queued by construction and comes out of a feed of
    // nothing, which is how the transport takes it before anything arrives.
    let mut to_server = tunnel.feed(&[]).unwrap();
    assert!(
        !to_server.is_empty(),
        "the ClientHello comes out of the first feed"
    );
    for _ in 0..8 {
        server.feed(&to_server).unwrap();
        let to_client = server.take_outgoing();
        to_server = tunnel.feed(&to_client).unwrap();
        if !tunnel.is_handshaking() && !server.is_handshaking() && to_server.is_empty() {
            return;
        }
    }
    panic!("the handshake did not finish in eight rounds");
}

/// A tunnel and a fixture server with their handshake done.
fn connected() -> (Tunnel, FixtureServer) {
    let mut tunnel = Tunnel::new(&pinned_frame()).unwrap();
    let mut server = FixtureServer::new();
    handshake(&mut tunnel, &mut server);
    (tunnel, server)
}

#[test]
fn the_handshake_completes_and_the_tunnel_reports_what_it_settled_on() {
    let (tunnel, server) = connected();
    assert!(!tunnel.is_handshaking());
    assert!(!server.is_handshaking());
    assert_eq!(tunnel.kind(), PolicyKind::Pins);
    let negotiated = tunnel.negotiated();
    assert_eq!(negotiated.version, "TLSv1_3", "{negotiated}");
    assert_eq!(negotiated.group, "X25519MLKEM768", "{negotiated}");
    // The key CredSSP binds to: the fixture certificate's subjectPublicKey,
    // which an RSA-2048 key makes 270 bytes of BIT STRING contents.
    let key = tunnel
        .peer_spki()
        .expect("the handshake verified a certificate");
    assert_eq!(key.len(), 270);
    // The fixture is good until 2126, so the pin accepted no expired key.
    assert!(tunnel.pinned_past_not_after().is_none());
}

#[test]
fn a_frame_the_client_refuses_is_an_io_error_in_the_native_clients_words() {
    match Tunnel::new(b"not a frame") {
        Err(RdpError::Io(msg)) => assert!(msg.contains("policy frame"), "{msg}"),
        other => panic!("a bad frame must fail as the native client's Config does: {other:?}"),
    }
}

#[test]
fn one_pdu_in_is_one_message_out_and_one_message_in_is_one_pdu_out() {
    let (mut tunnel, mut server) = connected();

    // browser -> server: `send` hands core's PDU to `write` and sends what
    // comes back as one websocket message.
    let pdu: Vec<u8> = (0..300u32).map(|i| (i % 251) as u8).collect();
    let message = tunnel.write(&pdu).unwrap();
    assert!(!message.is_empty());
    server.feed(&message).unwrap();
    let mut got = Vec::new();
    server.read_plain(&mut got);
    assert_eq!(got, pdu);

    // server -> browser: one message's records, fed, are read back by exact
    // counts as core reads a TPKT, header first and then the body.
    let answer = b"\x03\x00\x00\x0bdisplay".to_vec();
    server.write_plain(&answer);
    let out = tunnel.feed(&server.take_outgoing()).unwrap();
    assert!(out.is_empty(), "application data needs no answer");
    assert_eq!(tunnel.buffered(), answer.len());
    assert_eq!(tunnel.take(1).unwrap(), [0x03]);
    assert_eq!(tunnel.take(3).unwrap(), [0x00, 0x00, 0x0b]);
    assert_eq!(tunnel.take(7).unwrap(), b"display");
    assert_eq!(tunnel.buffered(), 0);
    assert_eq!(tunnel.take(0).unwrap(), Vec::<u8>::new());
}

#[test]
fn the_largest_tpkt_frames_records_fit_the_relay_message_bound() {
    // The proxy refuses a message over `MAX_RELAY_MESSAGE`: 65,535 bytes,
    // the most a TPKT's 16-bit length carries, as four records of at most
    // 16,384 bytes with at most 29 bytes of framing each (TLS 1.2 GCM's
    // 5-byte header, 8-byte nonce and 16-byte tag; TLS 1.3 adds 22 instead
    // of 29), plus the 64 bytes of slack the relay always had: 65,535 + 4 *
    // 29 + 64. Written as the number, so a bound that moved would move this
    // test with it.
    let (mut tunnel, mut server) = connected();
    let pdu = vec![0x5a; 65_535];
    // Core gathers a message's frames into sends of up to this many bytes
    // (`Tpkt::send_all`), so every send it makes is this PDU at most.
    assert_eq!(remo_core::protocol::tpkt::MAX_SEND_LEN, pdu.len());
    let message = tunnel.write(&pdu).unwrap();
    assert!(
        message.len() <= 65_715,
        "{} bytes of records for a 65,535-byte PDU",
        message.len()
    );
    assert!(
        message.len() > pdu.len(),
        "the records carry the PDU and its framing"
    );
    server.feed(&message).unwrap();
    let mut got = Vec::new();
    server.read_plain(&mut got);
    assert_eq!(got, pdu);
}

#[test]
fn a_read_dropped_mid_wait_and_asked_again_loses_no_byte() {
    // `recv_exact`'s loop: take what is buffered, or await one chunk, feed
    // it and try again. The session loop drops that future whenever input
    // wins its select, so a chunk fed before the drop has to be there for
    // the read that comes after it; a record cut in two by the websocket is
    // the case, since half a record decrypts to nothing.
    let (mut tunnel, mut server) = connected();
    let pdu: Vec<u8> = (0..2000u32).map(|i| (i % 253) as u8).collect();
    server.write_plain(&pdu);
    let records = server.take_outgoing();
    let half = records.len() / 2;

    let out = tunnel.feed(&records[..half]).unwrap();
    assert!(out.is_empty());
    assert!(
        tunnel.take(pdu.len()).is_none(),
        "half a record is not a PDU"
    );
    assert!(tunnel.buffered() < pdu.len());

    // The future is dropped here and a new read starts: nothing of the
    // first half may be lost.
    let out = tunnel.feed(&records[half..]).unwrap();
    assert!(out.is_empty());
    assert_eq!(tunnel.take(pdu.len()).unwrap(), pdu);
}

#[test]
fn records_that_end_inside_a_pdu_leave_the_tunnel_holding_only_what_is_unread() {
    // TLS keeps no write boundaries: "client message boundaries are not
    // preserved in the record layer" (RFC 5246 section 6.2.1), and TLS 1.3
    // fragments a stream into records the same way (RFC 8446 section 5.1),
    // so a server may end a record anywhere in a PDU. Here every record
    // carries the second half of one 100-byte PDU and the first half of the
    // next, so core's reads, by exact counts, never empty the buffer at a
    // record's end: 200,050 bytes go through the tunnel, and no more than
    // 150 of them are ever unread at once. What the tunnel keeps has to
    // follow the second number. A review's probe found it following the
    // first: 50 bytes unread in a buffer of 200,050.
    const PDU: usize = 100;
    const PDUS: usize = 2_000;
    let (mut tunnel, mut server) = connected();
    let stream: Vec<u8> = (0..PDU * PDUS + PDU / 2).map(|i| (i % 251) as u8).collect();
    // Half a PDU first, then a PDU's length at a time: every record after
    // the first ends in the middle of a PDU.
    let records = std::iter::once(&stream[..PDU / 2]).chain(stream[PDU / 2..].chunks(PDU));
    let mut read = 0;
    for record in records {
        server.write_plain(record);
        let out = tunnel.feed(&server.take_outgoing()).unwrap();
        assert!(out.is_empty(), "application data needs no answer");
        while let Some(pdu) = tunnel.take(PDU) {
            assert_eq!(pdu, stream[read..read + PDU], "the PDU at {read}");
            read += PDU;
        }
        // 4 KiB is the most unread here, 150 bytes, many times over,
        // whatever a buffer's growth policy, and about a fiftieth of what
        // goes through: a buffer that grows with the traffic passes it by
        // the 42nd record.
        assert!(
            tunnel.held() <= 4096,
            "{} bytes held for {} unread, after {read} bytes read",
            tunnel.held(),
            tunnel.buffered()
        );
    }
    assert_eq!(read, PDU * PDUS);
    assert_eq!(tunnel.buffered(), PDU / 2, "half a PDU is left unread");
}

#[test]
fn close_sends_the_server_a_close_notify_and_sends_it_once() {
    let (mut tunnel, mut server) = connected();
    assert!(!server.peer_closed());
    let alert = tunnel.close();
    assert!(!alert.is_empty(), "close_notify's bytes");
    server.feed(&alert).unwrap();
    assert!(server.peer_closed(), "the server read a close_notify");
    // `Drop` calls it after `close` did: one alert, not two.
    assert!(tunnel.close().is_empty());
}
