//! Criterion benchmarks for the transport's read path, before the browser's
//! TLS starts and after, and for its send path after.
//!
//! The shape is the browser's. The proxy relays what one read of its 32 KiB
//! buffer gave it (`READ_CHUNK`, read by `relay` in
//! remo-proxy/src/lib.rs), so a message is a slice of the stream up to
//! that size that does not line up with any PDU, or with any TLS record.
//! Core reads the stream back the way `Tpkt::recv` does
//! (remo-core/src/protocol/tpkt.rs): one byte for the version, three more
//! for the rest of the TPKT header, then the payload, so a read almost
//! always starts inside a message and some of them span two. Both a small
//! (1 KiB) and a large (16 KiB) PDU are measured, one mebibyte of them an
//! iteration. The messages are built in the setup step, because the copy out
//! of the JS `ArrayBuffer` is unavoidable and not what is being compared;
//! everything after it is.
//!
//! `chunk_queue_recv_exact` is the measurement behind WASM-05: what it costs
//! to move the stream from the socket handler to the protocol task through
//! `Inbound::recv_exact` alone. Since the browser does the RDP server's TLS
//! itself (`docs/design/2026-10-09-browser-tls.md`) that path reads only the
//! X.224 Connection Confirm, before `start_tls`; it stays as the cost of the
//! queue the tunnel reads from, without the tunnel.
//!
//! `tls_read_exact` is the live path since then (BT-W4 of
//! `docs/audit/2026-10-10-browser-tls.md`): `tls_io::read_exact` over the
//! same queue and a `Tunnel`, which feeds `web::Client` each chunk, keeps
//! what it decrypts and hands core its exact counts, against
//! `remo_tls::testing::FixtureServer`. The server writes each PDU on its
//! own, as gnome-remote-desktop does, so a 1 KiB or a 16 KiB PDU is one
//! record, and the records are cut into messages as above. A fresh handshake
//! and the server's encryption are in the setup step, since no two sessions
//! share keys. The suite is ChaCha20-Poly1305, as the browser's client asks
//! for first, but on ring's native assembly here and its portable C on
//! wasm32, so this weighs the copies and the bookkeeping around the
//! decryption on this machine, not the decryption as the browser runs it.
//!
//! The message size is what makes the awkward half of each true, so each
//! group counts its awkward case before it measures and fails if there is
//! none. For the queue it is a read cut out of two messages
//! ([`spanning_reads`]): a size that divides the PDU size hides the
//! `while out.len() < n` loop in `Inbound::take` altogether, and at 32 KiB
//! exactly both PDU sizes divide the message and the 3072 reads of the 1 KiB
//! run span nothing at all. As it stands, 32 of those 3072 reads span two
//! messages, and 32 of the 192 reads the 16 KiB run makes do: one per
//! message boundary, which is what a 32 KiB message carrying whole PDUs
//! gives. For the tunnel it is a message that ends inside a record
//! ([`records_cut`]), which leaves the client holding half a record until
//! the next message completes it, and the read waiting for a second chunk:
//! all 32 message boundaries of either run fall inside one.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use async_trait::async_trait;
use criterion::{criterion_group, criterion_main, BatchSize, Criterion, Throughput};
use futures_util::FutureExt;
use remo_core::error::RdpError;
use remo_core::protocol::t125::mcs::McsClient;
use remo_core::protocol::tpkt::Tpkt;
use remo_core::protocol::x224::X224;
use remo_core::protocol::Transport;
use remo_tls::testing::FixtureServer;
use remo_tls::ServerTls;
use remo_wasm::socket::{inbound_channel, Inbound, InboundTx, Traffic, WsMessage};
use remo_wasm::tls_io;
use remo_wasm::tunnel::Tunnel;
use std::cell::Cell;
use std::rc::Rc;

/// One WebSocket message: the proxy forwards one read of its 32 KiB buffer,
/// cut where the read ended and not where a PDU ends. Three bytes short of
/// the buffer keeps that true here: 32765 is odd, so it shares no factor
/// with either PDU size and the message boundaries walk across the PDU
/// grid instead of sitting on it.
const CHUNK: usize = 32 * 1024 - 3;
/// How much of the stream one iteration moves.
const TOTAL: usize = 1024 * 1024;
/// The TPKT header, read as one byte and then three.
const HEADER: usize = 4;
/// The PDU sizes each group measures.
const PDUS: [usize; 2] = [1024, 16 * 1024];

/// The chunks one iteration queues, built outside the measurement. The last
/// one is short, as the relay's last read of a burst is. Every chunk is
/// filled with its own byte value so [`spanning_reads`] can tell a read cut
/// out of two of them from a read cut out of one.
fn chunks() -> Vec<Vec<u8>> {
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    let mut left = TOTAL;
    while left > 0 {
        let len = CHUNK.min(left);
        let fill = chunks.len() as u8;
        chunks.push(vec![fill; len]);
        left -= len;
    }
    chunks
}

/// Read the whole stream back as `pdu`-byte PDUs, in the three reads
/// `Tpkt::recv` makes of each one: `read` is given each count in turn.
fn read_pdus(pdu: usize, mut read: impl FnMut(usize)) {
    for _ in 0..TOTAL / pdu {
        read(1);
        read(HEADER - 1);
        read(pdu - HEADER);
    }
}

/// A queue with `messages` in it, as the socket's `onmessage` hands them
/// over. The sender comes back too: dropped, it would end the stream.
fn queued(messages: Vec<Vec<u8>>) -> (InboundTx, Inbound) {
    let traffic = Traffic::default();
    let (tx, inbound) = inbound_channel(&traffic);
    for message in messages {
        tx.send(WsMessage::Data(message));
    }
    (tx, inbound)
}

/// Queue every chunk and read the whole stream back as `pdu`-byte PDUs.
/// Nothing parks: all the bytes are in the channel before the first read,
/// as they are whenever the page has fallen behind the proxy.
fn queue_and_drain(chunks: Vec<Vec<u8>>, pdu: usize, mut observe: impl FnMut(&[u8])) {
    let (_tx, mut inbound) = queued(chunks);
    read_pdus(pdu, |n| {
        let got = inbound
            .recv_exact(n)
            .now_or_never()
            .expect("the whole stream is queued, so no read parks")
            .expect("the sender is alive");
        observe(&got);
    });
}

/// How many of the reads one iteration makes are cut out of more than one
/// queued message, which is the only way the `while out.len() < n` loop in
/// `Inbound::take` goes round twice. Every message is filled with its own
/// byte value and neighbours differ, so a read that spans two shows both.
/// Run once per PDU size outside the measurement, to keep the header
/// comment above honest: a chunk size that divides the PDU size would make
/// this zero and quietly measure only the easy half of the queue.
fn spanning_reads(pdu: usize) -> usize {
    let mut spans = 0;
    queue_and_drain(chunks(), pdu, |got| {
        if let Some((first, rest)) = got.split_first() {
            if rest.iter().any(|b| b != first) {
                spans += 1;
            }
        }
    });
    spans
}

fn bench_chunk_queue_recv_exact(c: &mut Criterion) {
    let mut group = c.benchmark_group("chunk_queue_recv_exact");
    group.throughput(Throughput::Bytes(TOTAL as u64));
    for pdu in PDUS {
        let spans = spanning_reads(pdu);
        assert!(
            spans > 0,
            "{pdu} B PDUs: no read spans two messages, so the queue's \
             multi-message path is not measured"
        );
        group.bench_function(format!("{}KiB_pdus", pdu / 1024), |b| {
            b.iter_batched(
                chunks,
                |chunks| {
                    queue_and_drain(chunks, pdu, |got| {
                        std::hint::black_box(got);
                    })
                },
                BatchSize::LargeInput,
            );
        });
    }
    group.finish();
}

/// The frame a proxy run with `--server-pin <the fixture's pin>` sends for a
/// target on the IPv4 loopback.
fn pinned_frame() -> Vec<u8> {
    ServerTls::pinning(&[FixtureServer::pin().to_string()])
        .expect("the fixture's pin is a pin")
        .policy_frame("127.0.0.1")
        .expect("one pin and an address fit a frame")
        .bytes
}

/// A tunnel past its handshake with a fresh server, with the server's
/// session tickets read, so that what follows is records of PDUs alone.
fn connected(frame: &[u8]) -> (Tunnel, FixtureServer) {
    let mut tunnel = Tunnel::new(frame).expect("the frame is the proxy's");
    let mut server = FixtureServer::new();
    let mut to_server = tunnel.feed(&[]).expect("the ClientHello");
    for _ in 0..8 {
        server
            .feed(&to_server)
            .expect("the server takes the client");
        to_server = tunnel
            .feed(&server.take_outgoing())
            .expect("the client takes the server");
        if !tunnel.is_handshaking() && !server.is_handshaking() && to_server.is_empty() {
            return (tunnel, server);
        }
    }
    panic!("the handshake did not finish in eight rounds");
}

/// One iteration's input for the tunnel: a tunnel past its handshake, the
/// server's records of [`TOTAL`] bytes of `pdu`-byte PDUs cut into the
/// relay's messages, and the offset in the records' stream at which each
/// PDU's records end, for [`records_cut`].
fn tls_session(frame: &[u8], pdu: usize) -> (Tunnel, Vec<Vec<u8>>, Vec<usize>) {
    let (tunnel, mut server) = connected(frame);
    let mut stream = Vec::new();
    let mut ends = Vec::with_capacity(TOTAL / pdu);
    for at in 0..TOTAL / pdu {
        // The server's PDU, a write of its own, as grd writes each one.
        server.write_plain(&vec![at as u8; pdu]);
        stream.extend(server.take_outgoing());
        ends.push(stream.len());
    }
    let messages = stream.chunks(CHUNK).map(<[u8]>::to_vec).collect();
    (tunnel, messages, ends)
}

/// How many of the relay's message boundaries fall inside a PDU's records,
/// which with one record a PDU is inside a record: the client is fed half a
/// record, decrypts nothing of it, and the read of that PDU waits for the
/// next message. Run once per PDU size outside the measurement, as
/// [`spanning_reads`] is, so that a message size that put every boundary
/// between records would fail here rather than measure only the easy case.
fn records_cut(frame: &[u8], pdu: usize) -> usize {
    let (_, messages, ends) = tls_session(frame, pdu);
    let mut boundary = 0;
    let mut cut = 0;
    // The last message ends with the stream, at a record's end.
    for message in &messages[..messages.len() - 1] {
        boundary += message.len();
        if ends.binary_search(&boundary).is_err() {
            cut += 1;
        }
    }
    cut
}

/// Queue the messages and read the stream back through the tunnel as
/// `pdu`-byte PDUs. The server asks for nothing after the handshake, so the
/// loop owes it nothing and the sink is never given a byte. What the
/// iteration built comes back, so that its drop is not measured.
fn tunnel_drain(
    mut tunnel: Tunnel,
    messages: Vec<Vec<u8>>,
    pdu: usize,
) -> (Tunnel, InboundTx, Inbound) {
    let (tx, mut inbound) = queued(messages);
    read_pdus(pdu, |n| {
        let got = tls_io::read_exact(&mut inbound, &mut tunnel, n, &mut |owed| {
            assert!(owed.is_empty(), "the server asked for nothing");
            Ok(())
        })
        .now_or_never()
        .expect("the whole stream is queued, so no read parks")
        .expect("the records decrypt");
        std::hint::black_box(got);
    });
    (tunnel, tx, inbound)
}

fn bench_tls_read_exact(c: &mut Criterion) {
    let frame = pinned_frame();
    let mut group = c.benchmark_group("tls_read_exact");
    group.throughput(Throughput::Bytes(TOTAL as u64));
    for pdu in PDUS {
        let cut = records_cut(&frame, pdu);
        assert!(
            cut > 0,
            "{pdu} B PDUs: no message ends inside a record, so the tunnel's \
             half-record path is not measured"
        );
        group.bench_function(format!("{}KiB_pdus", pdu / 1024), |b| {
            b.iter_batched(
                || {
                    let (tunnel, messages, _) = tls_session(&frame, pdu);
                    (tunnel, messages)
                },
                |(tunnel, messages)| tunnel_drain(tunnel, messages, pdu),
                BatchSize::LargeInput,
            );
        });
    }
    group.finish();
}

/// The browser's send path short of the socket: each `send` goes through the
/// tunnel as `WsTransport::send` sends it, its records one websocket
/// message, and the records are counted instead of handed to
/// `WebSocket.send`, which has no stand-in here, so what a send costs the
/// browser beyond its encryption is left out of the measurement. Reads come
/// from `inbox`, for the Attach User Confirm that sets the MCS user id.
struct TunnelSink {
    tunnel: Tunnel,
    inbox: Vec<u8>,
    /// Websocket messages sent, one a `send`, and the bytes of records they
    /// carried, shared so the bench can read them past the MCS client.
    sent: Rc<Cell<(usize, usize)>>,
}

#[async_trait(?Send)]
impl Transport for TunnelSink {
    async fn send(&mut self, data: &[u8]) -> Result<(), RdpError> {
        let records = self.tunnel.write(data)?;
        let (messages, bytes) = self.sent.get();
        self.sent.set((messages + 1, bytes + records.len()));
        Ok(())
    }

    async fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>, RdpError> {
        if self.inbox.len() < n {
            return Err(RdpError::Closed);
        }
        Ok(self.inbox.drain(..n).collect())
    }

    async fn close(&mut self) {}

    async fn start_tls(&mut self) -> Result<Vec<u8>, RdpError> {
        Ok(Vec::new())
    }
}

/// The static channel the answers go on, any channel but the I/O one.
const CLIPRDR: u16 = 1006;
/// grd's range: the kernel's 128 KiB readahead on its clipboard FUSE mount.
const RANGE: usize = 128 * 1024;
/// The data a static channel chunk carries (`CHANNEL_CHUNK_LENGTH`).
const CHUNK_DATA: usize = 1600;

/// A static channel message of `len` bytes cut as `virtual_channel_chunks`
/// cuts one: 1,600 bytes of it a chunk behind its CHANNEL_PDU_HEADER, FIRST
/// on the first, LAST on the last and SHOW_PROTOCOL on all (MS-RDPBCGR
/// 2.2.6.1.1).
fn message_chunks(len: usize) -> Vec<Vec<u8>> {
    let message = vec![0xA5; len];
    let parts: Vec<&[u8]> = message.chunks(CHUNK_DATA).collect();
    let last = parts.len() - 1;
    parts
        .iter()
        .enumerate()
        .map(|(at, part)| {
            let mut flags = 0x10;
            if at == 0 {
                flags |= 0x01;
            }
            if at == last {
                flags |= 0x02;
            }
            let mut chunk = (message.len() as u32).to_le_bytes().to_vec();
            chunk.extend_from_slice(&(flags as u32).to_le_bytes());
            chunk.extend_from_slice(part);
            chunk
        })
        .collect()
}

/// One CLIPRDR_FILECONTENTS_RESPONSE answering grd's range (MS-RDPECLIP
/// 2.2.5.4: an 8-byte header, the streamId, the range's data). 131,084
/// bytes is 81 whole chunks and a short last one, the shape the wire has.
fn file_range_chunks() -> Vec<Vec<u8>> {
    let chunks = message_chunks(8 + 4 + RANGE);
    assert_eq!(
        chunks.len(),
        82,
        "81 whole chunks, then the rest of the message"
    );
    assert_ne!(
        chunks[chunks.len() - 1].len(),
        8 + CHUNK_DATA,
        "a short last chunk"
    );
    chunks
}

/// A pasted text at the cap, core's `MAX_CLIPBOARD_TEXT_BYTES`, as the
/// server's request for it is answered: one Format Data Response
/// (MS-RDPECLIP 2.2.5.2: an 8-byte header and the text as CF_UNICODETEXT).
/// 1,048,584 bytes is 655 whole chunks and a short last one.
fn text_answer_chunks() -> Vec<Vec<u8>> {
    let chunks = message_chunks(8 + remo_core::MAX_CLIPBOARD_TEXT_BYTES);
    assert_eq!(
        chunks.len(),
        656,
        "655 whole chunks, then the rest of the message"
    );
    assert_ne!(
        chunks[chunks.len() - 1].len(),
        8 + CHUNK_DATA,
        "a short last chunk"
    );
    chunks
}

/// An MCS client past its Attach User Confirm over a [`TunnelSink`] past
/// its handshake: what `RdpSession` answers a range with.
fn sending_mcs(frame: &[u8]) -> (McsClient<TunnelSink>, Rc<Cell<(usize, usize)>>) {
    let (tunnel, _server) = connected(frame);
    let sent = Rc::default();
    let sink = TunnelSink {
        tunnel,
        inbox: remo_core::testing::attach_user_confirm(7),
        sent: Rc::clone(&sent),
    };
    let mut mcs = McsClient::new(X224::new(Tpkt::new(sink)));
    mcs.recv_attach_user_confirm()
        .now_or_never()
        .expect("the confirm is queued")
        .expect("the confirm parses");
    (mcs, sent)
}

/// One file range answer through the browser's send path: core's framing
/// of each chunk (MCS, X.224, TPKT) and the tunnel's encryption of every
/// send. The websocket messages one answer takes are said once, outside the
/// measurement, since that count is what the measurement depends on.
fn bench_tls_send_file_range(c: &mut Criterion) {
    let frame = pinned_frame();
    let chunks = file_range_chunks();
    let (mut once, sent) = sending_mcs(&frame);
    once.send_data_chunks(CLIPRDR, &chunks)
        .now_or_never()
        .expect("no send parks")
        .expect("the chunks go");
    let (messages, bytes) = sent.get();
    eprintln!("tls_send/file_range_128k: {messages} websocket messages, {bytes} bytes of records");

    let mut group = c.benchmark_group("tls_send");
    group.throughput(Throughput::Bytes(RANGE as u64));
    group.bench_function("file_range_128k", |b| {
        let (mut mcs, _) = sending_mcs(&frame);
        b.iter(|| {
            mcs.send_data_chunks(CLIPRDR, &chunks)
                .now_or_never()
                .expect("no send parks")
                .expect("the chunks go");
        });
    });
    group.finish();
}

/// A pasted text's answer through the same path: 1 MiB in one call, which
/// in the browser is one task of the page's main thread, where the sound is
/// scheduled too (docs/design/2026-11-23-a-paste-in-slices.md).
fn bench_tls_send_text_answer(c: &mut Criterion) {
    let frame = pinned_frame();
    let chunks = text_answer_chunks();
    let (mut once, sent) = sending_mcs(&frame);
    once.send_data_chunks(CLIPRDR, &chunks)
        .now_or_never()
        .expect("no send parks")
        .expect("the chunks go");
    let (messages, bytes) = sent.get();
    eprintln!("tls_send/text_answer_1m: {messages} websocket messages, {bytes} bytes of records");

    let mut group = c.benchmark_group("tls_send");
    group.throughput(Throughput::Bytes(
        remo_core::MAX_CLIPBOARD_TEXT_BYTES as u64,
    ));
    group.bench_function("text_answer_1m", |b| {
        let (mut mcs, _) = sending_mcs(&frame);
        b.iter(|| {
            mcs.send_data_chunks(CLIPRDR, &chunks)
                .now_or_never()
                .expect("no send parks")
                .expect("the chunks go");
        });
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_chunk_queue_recv_exact,
    bench_tls_read_exact,
    bench_tls_send_file_range,
    bench_tls_send_text_answer
);
criterion_main!(benches);
