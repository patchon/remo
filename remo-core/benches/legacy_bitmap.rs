//! Criterion benchmarks for the legacy bitmap path, through
//! `RdpSession::recv_event` over the scripted transport: what a whole
//! picture costs from the bytes a server sends to the `Bitmap` a frontend
//! paints. grd never takes this path (it sends RDPGFX), but a server that
//! does not do RDPGFX paints every picture through it, and the row flip
//! every uncompressed picture goes through is PERF-002 in
//! docs/audit/2026-10-22-overnight/backlog.md.
//!
//! The inputs are the shapes the wire has:
//!
//! * A Set Surface Bits command (MS-RDPBCGR 2.2.9.2.1) of raw pixels
//!   (codecID 0, TS_BITMAP_DATA_EX 2.2.9.2.1.1) of a whole 1280x800 32-bpp
//!   desktop, the page's own default size, between a BEGIN and an END frame
//!   marker (2.2.9.2.3), in one TS_FP_SURFCMDS update (2.2.9.1.2.1.10). At
//!   4 MB it is far past one fast-path PDU, so it comes as a FIRST, NEXT
//!   and LAST fragment chain (2.2.9.1.2.1), each fragment 16,363 bytes, the
//!   size FreeRDP's server cuts an update at (FreeRDP 3.32.2,
//!   libfreerdp/core/fastpath.c, `fastpath_send_update_pdu`: `maxLength =
//!   FASTPATH_MAX_PACKET_SIZE - 20`, 0x3FFF - 20), so the last one is short.
//! * The same chain with a codecID this client does not decode, followed by
//!   a pointer-hide update so that `recv_event` returns: everything the
//!   first row does but the decode, which is the scripted transport's read
//!   and the reassembly. What the first row costs over this one is what
//!   making the picture costs.
//! * A 1366x768 desktop (a common laptop panel) at 24 bpp as uncompressed
//!   64x64 TS_BITMAP_DATA tiles (2.2.9.1.1.3.1.2.2), one tile to a
//!   fast-path bitmap update (2.2.9.1.2.1.2), as a server repaints without
//!   compression. 1366 is 21 whole tiles and a 22-pixel column, whose
//!   66-byte rows carry two bytes of padding each, as 2.2.9.1.1.3.1.2.2
//!   pads every row to four bytes: the padded rows are where a flip that
//!   steps by the pixels alone went wrong (BUG-052).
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
use remo_core::{RdpEvent, RdpSession};
use std::hint::black_box;

/// The page's default desktop, and so the size of a full repaint.
const W: u16 = 1280;
const H: u16 = 800;

/// The tiled desktop: 21 whole 64-pixel tiles and a 22-pixel column across,
/// 12 tiles down.
const TILED_W: u16 = 1366;
const TILED_H: u16 = 768;
const TILE: u16 = 64;

/// The bytes of one fast-path update fragment FreeRDP's server sends
/// (`FASTPATH_MAX_PACKET_SIZE - 20`).
const FRAGMENT: usize = 0x3FFF - 20;

/// TS_FP_UPDATE updateCodes (MS-RDPBCGR 2.2.9.1.2.1).
const FASTPATH_UPDATETYPE_BITMAP: u8 = 0x1;
const FASTPATH_UPDATETYPE_SURFCMDS: u8 = 0x4;
const FASTPATH_UPDATETYPE_PTR_NULL: u8 = 0x5;
/// TS_FP_UPDATE fragmentation values (2.2.9.1.2.1).
const FASTPATH_FRAGMENT_SINGLE: u8 = 0x0;
const FASTPATH_FRAGMENT_LAST: u8 = 0x1;
const FASTPATH_FRAGMENT_FIRST: u8 = 0x2;
const FASTPATH_FRAGMENT_NEXT: u8 = 0x3;

/// Pixels that are neither constant nor a pattern the optimiser can fold
/// away, from a multiplicative generator rather than from a file.
fn pixels(len: usize, seed: u32) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) as u8
        })
        .collect()
}

fn u16s(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// One fast-path update PDU (MS-RDPBCGR 2.2.9.1.2) holding one TS_FP_UPDATE
/// (2.2.9.1.2.1) of `code`, `fragmentation` and `data`.
fn fastpath_pdu(code: u8, fragmentation: u8, data: &[u8]) -> Vec<u8> {
    let mut update = vec![code | (fragmentation << 4)];
    update.extend_from_slice(&(data.len() as u16).to_le_bytes());
    update.extend_from_slice(data);
    // fpOutputHeader, then the two-byte length, which counts the header.
    let length = update.len() + 3;
    assert!(length < 0x8000, "a fast-path PDU of {length} bytes");
    let mut pdu = vec![0x00];
    pdu.extend_from_slice(&(0x8000 | length as u16).to_be_bytes());
    pdu.extend_from_slice(&update);
    pdu
}

/// `payload` as one update of `code`: a fragment chain of [`FRAGMENT`]-byte
/// pieces, one to a PDU, when it does not fit one.
fn fragmented(code: u8, payload: &[u8]) -> Vec<u8> {
    let pieces: Vec<&[u8]> = payload.chunks(FRAGMENT).collect();
    if pieces.len() == 1 {
        return fastpath_pdu(code, FASTPATH_FRAGMENT_SINGLE, payload);
    }
    let last = pieces.len() - 1;
    pieces
        .iter()
        .enumerate()
        .flat_map(|(i, piece)| {
            let fragmentation = match i {
                0 => FASTPATH_FRAGMENT_FIRST,
                i if i == last => FASTPATH_FRAGMENT_LAST,
                _ => FASTPATH_FRAGMENT_NEXT,
            };
            fastpath_pdu(code, fragmentation, piece)
        })
        .collect()
}

/// A TS_FRAME_MARKER (MS-RDPBCGR 2.2.9.2.3).
fn frame_marker(action: u16, frame_id: u32) -> Vec<u8> {
    let mut out = u16s(&[0x0004, action]);
    out.extend_from_slice(&frame_id.to_le_bytes());
    out
}

/// The surfaceCommands of one repaint: BEGIN, a Set Surface Bits command
/// of the whole desktop at 32 bpp under `codec_id` (TS_BITMAP_DATA_EX with
/// no exBitmapDataHeader), END. Raw pixels are bottom-up, as FreeRDP's
/// client reads them (`FREERDP_FLIP_VERTICAL` in `gdi_surface_bits`).
fn surface_repaint(codec_id: u8) -> Vec<u8> {
    let data = pixels(usize::from(W) * usize::from(H) * 4, 0x9E37_79B9);
    let mut cmds = frame_marker(0x0000, 1);
    // cmdType SET_SURFACE_BITS, destRect, exclusive right and bottom.
    cmds.extend_from_slice(&u16s(&[0x0001, 0, 0, W, H]));
    cmds.extend_from_slice(&[32, 0, 0, codec_id]); // bpp, flags, reserved, codecID
    cmds.extend_from_slice(&u16s(&[W, H]));
    cmds.extend_from_slice(&(data.len() as u32).to_le_bytes());
    cmds.extend_from_slice(&data);
    cmds.extend_from_slice(&frame_marker(0x0001, 1));
    cmds
}

/// One fast-path bitmap update per uncompressed 24-bpp tile of the
/// [`TILED_W`] x [`TILED_H`] desktop, each tile a TS_BITMAP_DATA whose
/// bottom-up rows are padded to four bytes (MS-RDPBCGR 2.2.9.1.1.3.1.2.2),
/// and how many tiles there are.
fn tiled_repaint() -> (Vec<u8>, usize) {
    let mut wire = Vec::new();
    let mut tiles = 0;
    for top in (0..TILED_H).step_by(usize::from(TILE)) {
        for left in (0..TILED_W).step_by(usize::from(TILE)) {
            let width = TILE.min(TILED_W - left);
            let height = TILE.min(TILED_H - top);
            let row = usize::from(width) * 3;
            let stream = pixels(
                row.next_multiple_of(4) * usize::from(height),
                (u32::from(left) << 16) | u32::from(top),
            );
            // updateType UPDATETYPE_BITMAP, numberRectangles, then the rect.
            let mut update = u16s(&[0x0001, 1]);
            update.extend_from_slice(&u16s(&[
                left,
                top,
                left + width - 1,
                top + height - 1,
                width,
                height,
                24,
                0,
                stream.len() as u16,
            ]));
            update.extend_from_slice(&stream);
            wire.extend_from_slice(&fragmented(FASTPATH_UPDATETYPE_BITMAP, &update));
            tiles += 1;
        }
    }
    (wire, tiles)
}

/// A logged-in session past its `Ready`, and the server side that feeds
/// it.
fn session() -> (RdpSession<Scripted>, Harness) {
    let (harness, transport) = Harness::new(&Script::default().complete());
    let mut session = block_on(RdpSession::login(transport, &options()))
        .expect("the scripted login reaches a ready session");
    // The login's own event, before anything the server paints.
    assert!(matches!(
        block_on(session.recv_event()),
        Ok(RdpEvent::Ready)
    ));
    harness.drain_sent();
    (session, harness)
}

/// The rects of the next event, which must be a bitmap update.
fn next_bitmaps(session: &mut RdpSession<Scripted>) -> usize {
    match block_on(session.recv_event()).expect("the scripted update reads") {
        RdpEvent::Bitmap(bitmaps) => black_box(bitmaps).len(),
        _ => panic!("the update is not a bitmap"),
    }
}

fn bench_legacy_bitmap(c: &mut Criterion) {
    let mut group = c.benchmark_group("legacy_bitmap");

    let raw = fragmented(FASTPATH_UPDATETYPE_SURFCMDS, &surface_repaint(0));
    let (mut s, h) = session();
    h.push(&raw);
    assert_eq!(next_bitmaps(&mut s), 1, "one picture from the repaint");
    group.throughput(Throughput::Bytes(raw.len() as u64));
    group.bench_function("surface_bits_raw_32bpp_1280x800", |b| {
        let (mut session, harness) = session();
        b.iter_batched(
            || {
                harness.drain_sent(); // the END marker's acknowledgement
                harness.push(&raw);
            },
            |()| next_bitmaps(&mut session),
            BatchSize::PerIteration,
        );
    });

    // codecID 7 is none this client advertises, so the command is walked
    // over undecoded; the pointer-hide update after it gives `recv_event`
    // an event to return.
    let mut unread = fragmented(FASTPATH_UPDATETYPE_SURFCMDS, &surface_repaint(7));
    unread.extend_from_slice(&fastpath_pdu(
        FASTPATH_UPDATETYPE_PTR_NULL,
        FASTPATH_FRAGMENT_SINGLE,
        &[],
    ));
    group.throughput(Throughput::Bytes(unread.len() as u64));
    group.bench_function("surface_bits_undecoded_1280x800", |b| {
        let (mut session, harness) = session();
        b.iter_batched(
            || {
                harness.drain_sent();
                harness.push(&unread);
            },
            |()| match block_on(session.recv_event()).expect("the scripted update reads") {
                RdpEvent::Pointer(pointer) => black_box(pointer),
                _ => panic!("the update is not the pointer hide"),
            },
            BatchSize::PerIteration,
        );
    });

    let (tiled, tiles) = tiled_repaint();
    let (mut s, h) = session();
    h.push(&tiled);
    let painted: usize = (0..tiles).map(|_| next_bitmaps(&mut s)).sum();
    assert_eq!(painted, tiles, "every tile painted");
    group.throughput(Throughput::Bytes(tiled.len() as u64));
    group.bench_function("bitmap_tiles_24bpp_1366x768", |b| {
        let (mut session, harness) = session();
        b.iter_batched(
            || harness.push(&tiled),
            |()| {
                (0..tiles)
                    .map(|_| next_bitmaps(&mut session))
                    .sum::<usize>()
            },
            BatchSize::PerIteration,
        );
    });

    group.finish();
}

criterion_group!(benches, bench_legacy_bitmap);
criterion_main!(benches);
