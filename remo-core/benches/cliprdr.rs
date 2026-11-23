//! Criterion benchmarks for a text pasted to the remote desktop: what core
//! does with it between the frontend's offer and the last byte handed to the
//! transport.
//!
//! A paste is two steps (MS-RDPECLIP 1.3.2.2). `offer` is the first:
//! `RdpSession::share_clipboard_text` measures the text against the cap,
//! takes its digest for the echo rule, keeps it as CF_UNICODETEXT and sends
//! the Format List. `answer` is the second: the server's Format Data Request
//! for format 13 arrives and the session sends the text back as a Format
//! Data Response, cut into the static channel's chunks (MS-RDPBCGR
//! 3.1.5.2.1) and framed. gnome-remote-desktop asks as soon as the list
//! arrives, so in a browser the two run within milliseconds of each other on
//! the page's main thread, where the sound is scheduled too: a paste that
//! holds the thread longer than the sound buffered is heard
//! (docs/design/2026-11-23-a-paste-in-slices.md).
//!
//! The text is a megabyte on the wire, the largest a session took when the
//! bench was first run (its cases were named `at_the_cap` until the limit
//! became the connection's, 2 MiB unless set), and has the shape a pasted
//! text has rather than one that encodes evenly: lines of uneven
//! length ending in LF, each of which becomes CR-LF on the wire, most of them
//! ASCII, some with characters of two and three UTF-8 bytes, and some with
//! one outside the Basic Multilingual Plane, a surrogate pair in UTF-16. The
//! bench fails before it measures if the text has none of one of those.
//!
//! The transport is core's scripted one (`testing`), which keeps a copy of
//! every frame sent: that copy is in the `answer` numbers, the same before
//! and after any change to core, and the record is emptied outside the
//! measured part. The browser's encryption of the same frames is measured in
//! remo-wasm's `transport` bench (`tls_send`).
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use criterion::{criterion_group, criterion_main, BatchSize, Criterion, Throughput};
use remo_core::testing::{
    block_on, options, poll_once, static_channel, Harness, Script, Scripted, CLIPRDR_CHANNEL,
    GRD_CLIPRDR_CAPS, RDPECLIP_4_1_2, RDPECLIP_4_1_6,
};
use remo_core::{unicode_text_len, ClipboardDirection, ClipboardOffer, ClipboardText, RdpSession};
use std::task::Poll;

/// A text as near under `wire` bytes of CF_UNICODETEXT as whole lines get
/// it: numbered lines of uneven length, every seventh with Swedish letters
/// and a euro sign, every thirty-first with an emoji.
fn pasted_text(wire: usize) -> String {
    let mut text = String::new();
    // The closing NUL, then each line as it is added.
    let mut bytes = 2;
    for line in 0usize.. {
        let words = match line % 31 {
            30 => "a crab \u{1F980} walks sideways across the line",
            n if n % 7 == 6 => "räksmörgås på en söndag kostar 95 €",
            n if n % 3 == 0 => {
                "let total = items.iter().map(|item| item.price * item.count).sum::<u64>();"
            }
            n if n % 3 == 1 => "    return Ok(total);",
            _ => "}",
        };
        let next = format!("{line:06} {words}\n");
        let cost = unicode_text_len(&next) - 2;
        if bytes + cost > wire {
            break;
        }
        text.push_str(&next);
        bytes += cost;
    }
    text
}

/// How much the benches paste, on the wire: a megabyte, whatever a
/// session's limit is, so that a run is comparable with the runs before it.
const PASTED_BYTES: usize = 1 << 20;

/// The text the benches paste, checked for the shape its documentation
/// claims: a megabyte to within a line, with line ends to convert, and with
/// characters of every UTF-16 and UTF-8 length.
fn megabyte() -> ClipboardText {
    let text = pasted_text(PASTED_BYTES);
    let wire = unicode_text_len(&text);
    assert!(
        wire <= PASTED_BYTES && wire > PASTED_BYTES - 400,
        "{wire} bytes on the wire is not a megabyte"
    );
    let units = text.encode_utf16().count();
    assert!(wire > 2 * (units + 1), "no line end was converted");
    assert!(units > text.chars().count(), "no surrogate pair");
    assert!(text.len() > text.chars().count(), "no character past ASCII");
    ClipboardText::from(text)
}

/// CLIPRDR_HEADER (MS-RDPECLIP 2.2.1) and `body`.
fn pdu(msg_type: u16, msg_flags: u16, body: &[u8]) -> Vec<u8> {
    let mut p = msg_type.to_le_bytes().to_vec();
    p.extend_from_slice(&msg_flags.to_le_bytes());
    p.extend_from_slice(&(body.len() as u32).to_le_bytes());
    p.extend_from_slice(body);
    p
}

/// A session that shares the clipboard, with gnome-remote-desktop's
/// initialisation done and nothing in the record of what it sent.
fn ready() -> (RdpSession<Scripted>, Harness) {
    let (server, transport) = Harness::new(&Script::with_clipboard(true).complete());
    let mut o = options();
    o.clipboard = Some(ClipboardDirection::Both);
    let mut rdp = block_on(RdpSession::login(transport, &o)).expect("the scripted login");
    for pdu in [&GRD_CLIPRDR_CAPS[..], &RDPECLIP_4_1_2, &RDPECLIP_4_1_6] {
        server.push(&static_channel(CLIPRDR_CHANNEL, pdu));
    }
    until_it_waits(&mut rdp);
    server.drain_sent();
    (rdp, server)
}

/// Drive the session until it waits for the server: everything it has to
/// send for what it has read is then with the transport.
fn until_it_waits(rdp: &mut RdpSession<Scripted>) {
    loop {
        let mut event = Box::pin(rdp.recv_event());
        match poll_once(&mut event) {
            Poll::Ready(Ok(_)) => {}
            Poll::Ready(Err(e)) => panic!("recv_event failed: {e}"),
            Poll::Pending => return,
        }
    }
}

/// The bytes the client sent since the record was last emptied.
fn sent_bytes(server: &Harness) -> usize {
    server.sent().iter().map(Vec::len).sum()
}

fn bench_paste_text(c: &mut Criterion) {
    let text = megabyte();
    let wire = unicode_text_len(text.as_str());
    let mut group = c.benchmark_group("paste_text");
    group.throughput(Throughput::Bytes(wire as u64));

    // The offer: measured, digested, kept as CF_UNICODETEXT, and its Format
    // List sent. Each offer replaces the one before.
    let (mut rdp, server) = ready();
    group.bench_function("offer_1m", |b| {
        b.iter_batched(
            || server.drain_sent(),
            |_| {
                let outcome = block_on(rdp.share_clipboard_text(&text)).expect("the offer");
                assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
            },
            BatchSize::PerIteration,
        );
    });

    // The answer: the server asks for format 13 and the whole text leaves
    // as a Format Data Response (2.2.5.2), in chunks.
    let (mut rdp, server) = ready();
    let outcome = block_on(rdp.share_clipboard_text(&text)).expect("the offer");
    assert!(matches!(outcome, ClipboardOffer::Sent), "{outcome:?}");
    let request = static_channel(CLIPRDR_CHANNEL, &pdu(0x0004, 0, &13u32.to_le_bytes()));
    // The awkward case occurs: the answer is the text and more, not a FAIL.
    server.drain_sent();
    server.push(&request);
    until_it_waits(&mut rdp);
    assert!(
        sent_bytes(&server) > wire,
        "the request was answered with {} bytes for a text of {wire}",
        sent_bytes(&server)
    );
    group.bench_function("answer_1m", |b| {
        b.iter_batched(
            || {
                server.drain_sent();
                server.push(&request);
            },
            |()| until_it_waits(&mut rdp),
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

criterion_group!(benches, bench_paste_text);
criterion_main!(benches);
