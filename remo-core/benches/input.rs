//! Criterion benchmark for client input: what one second of using a desktop
//! costs on the wire, and what it costs to encode.
//!
//! It measures both input paths (MS-RDPBCGR 2.2.8.1.2). On the slow path every
//! event is a `TS_INPUT_EVENT` inside a `TS_INPUT_PDU_DATA` inside a `PDUTYPE2_INPUT`
//! Data PDU inside an MCS Send Data Request inside a TPKT frame, and
//! fast-path replaces all five layers with a two-byte header. So the thing
//! worth measuring is bytes on the wire, and the measurement has to run
//! through the real send path rather than the builders alone -- the builders
//! are the part fast-path changes *least*.
//!
//! **The burst is one PDU per event on purpose, because that is what the wire
//! has.** `RdpSession::send_input_event` wraps exactly one event
//! (`wrap_input_pdu(&[event])`), so the per-event framing is not amortised
//! over a batch anywhere, and a bench that packed all 70 events into one PDU
//! would measure a shape this client never sends. [`assert_one_pdu_per_event`]
//! checks that before anything is measured, so the day someone adds batching
//! this bench fails instead of quietly measuring the wrong thing.
//!
//! **The mix is a second of a real session.** Pointer movement dominates
//! upstream traffic: the browser coalesces moves to one per animation frame
//! (`coalesce_mouse_moves` in remo-wasm), so a drag is about 60 moves a
//! second, against a click and a handful of keystrokes. Keyboard and pointer
//! events are measured separately as well, because they do not shrink by the
//! same factor -- a fast-path keyboard event is 2 bytes where a pointer event
//! is 7.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use criterion::{criterion_group, criterion_main, BatchSize, Criterion, Throughput};
use remo_core::testing::{block_on, options, Harness, Script, Scripted};
use remo_core::RdpSession;

/// Pointer moves in one second of dragging: the browser coalesces them to one
/// per animation frame, so this is a 60 Hz display's worth.
const MOVES: usize = 60;
/// Key presses and releases in the same second: a fast typist at ~4 keys.
const KEYS: usize = 8;
/// A press and its release.
const BUTTONS: usize = 2;
/// Everything one iteration sends.
const EVENTS: usize = MOVES + KEYS + BUTTONS;

/// A logged-in session and the server that recorded what it sent.
///
/// `fastpath` is what the scripted server advertises in its Input Capability
/// Set. A real server says yes -- the annotated Demand Active in MS-RDPBCGR
/// 2.2.1.13.1 does, and so does the gnome-remote-desktop this tree is tested
/// against -- so that is the case the headline number measures. The other is
/// kept because it is still reachable: an RDP 5.1 server, or one whose
/// capability set this client could not read, and it is what the client did
/// for every server before fast-path input landed.
fn session_with(fastpath: bool) -> (RdpSession<Scripted>, Harness) {
    let script = Script {
        fastpath_input: fastpath,
        ..Script::default()
    };
    let (harness, transport) = Harness::new(&script.complete());
    let session = block_on(RdpSession::login(transport, &options()))
        .expect("the scripted login reaches a ready session");
    harness.drain_sent(); // the login's own frames are not input
    (session, harness)
}

/// The session a real server gives: one that takes fast-path input.
fn session() -> (RdpSession<Scripted>, Harness) {
    session_with(true)
}

/// One second of using a desktop, in the order the events happen.
fn burst(session: &mut RdpSession<Scripted>) {
    for i in 0..MOVES {
        block_on(session.send_mouse_move(100 + i as u16, 200 + i as u16)).unwrap();
    }
    block_on(session.send_mouse_button(1, true, 160, 260)).unwrap();
    block_on(session.send_mouse_button(1, false, 160, 260)).unwrap();
    for i in 0..KEYS {
        // 0x1E..0x25 are the home row; the flags are a plain unextended key.
        block_on(session.send_key_down(0, 0x1E + i as u8)).unwrap();
    }
}

/// The wire bytes one burst produces, and the frame count behind them.
fn measure(fastpath: bool) -> (usize, usize) {
    let (mut session, harness) = session_with(fastpath);
    burst(&mut session);
    let sent = harness.sent();
    (sent.iter().map(Vec::len).sum(), sent.len())
}

/// One PDU per event is the shape this bench claims to measure. If core ever
/// batches input, the per-event framing stops being the whole cost and these
/// numbers stop meaning what the module docs say they mean.
fn assert_one_pdu_per_event(frames: usize) {
    assert_eq!(
        frames, EVENTS,
        "input is no longer one PDU per event; this bench measures the wrong shape"
    );
}

fn bench_input(c: &mut Criterion) {
    let (slow_bytes, slow_frames) = measure(false);
    let (bytes, frames) = measure(true);
    assert_one_pdu_per_event(slow_frames);
    assert_one_pdu_per_event(frames);
    eprintln!(
        "input burst, slow-path: {EVENTS} events in {slow_frames} PDUs, \
         {slow_bytes} bytes on the wire, {:.1} bytes/event",
        slow_bytes as f64 / EVENTS as f64
    );
    eprintln!(
        "input burst, fast-path: {EVENTS} events in {frames} PDUs, \
         {bytes} bytes on the wire, {:.1} bytes/event ({:.1}x smaller)",
        bytes as f64 / EVENTS as f64,
        slow_bytes as f64 / bytes as f64
    );

    let mut group = c.benchmark_group("input");
    group.throughput(Throughput::Bytes(bytes as u64));
    group.bench_function("one_second_burst", |b| {
        b.iter_batched_ref(
            session,
            |(session, _harness)| burst(session),
            BatchSize::SmallInput,
        );
    });
    group.finish();

    // The two event kinds separately: they do not shrink by the same factor.
    for (name, events) in [("pointer_move", MOVES), ("key_down", KEYS)] {
        let (mut s, h) = session();
        for i in 0..events {
            if name == "pointer_move" {
                block_on(s.send_mouse_move(i as u16, i as u16)).unwrap();
            } else {
                block_on(s.send_key_down(0, 0x1E)).unwrap();
            }
        }
        let total: usize = h.sent().iter().map(Vec::len).sum();
        eprintln!("  {name}: {:.1} bytes/event", total as f64 / events as f64);
    }
}

criterion_group!(benches, bench_input);
criterion_main!(benches);
