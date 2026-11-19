//! Criterion benchmarks for the bitmap codecs core decodes in the graphics
//! channel (docs/design/2026-11-16-a-picture-from-every-server.md, section
//! 6): Progressive and ClearCodec, through `RdpgfxHandler::process`, so each
//! number is a message's whole cost, the decoding, the blit into the surface
//! and the bitmap handed on.
//!
//! Two kinds of input:
//!
//! - Made here, so the bench runs anywhere: a first frame of a 1280 x 800
//!   desktop as 260 simple Progressive tiles, with no coefficients (the floor:
//!   the transforms, the colour conversion and the painting), with about
//!   the bytes a tile a real first frame has, and with the bytes a tile of
//!   a scrolled page has; and 300 rectangles of text in
//!   ClearCodec, each the specification's own example.
//! - Recordings of real servers (`make live_capture`), when
//!   `REMO_GFX_CAPTURES` names their directory: each replayed whole into a
//!   fresh handler, which is the shape the wire has. A recording holds the
//!   remote screen, so none is in the tree, and without the variable that
//!   group measures nothing.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use remo_core::gfx_capture;
use remo_core::protocol::rdpgfx::RdpgfxHandler;

#[path = "../tests/core_rdpgfx_wire/mod.rs"]
mod wire;
use wire::*;

#[path = "../tests/core_codecs_support/clearcodec_example.rs"]
mod example;

/// MS-RDPEGFX 2.2.2.1: the codecIds benchmarked.
const CLEARCODEC: u16 = 0x0008;
const PROGRESSIVE: u16 = 0x0009;

const W: u16 = 1280;
const H: u16 = 800;

/// A Progressive block (2.2.4.2.1): its type, its length with the header.
fn block(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut b = kind.to_le_bytes().to_vec();
    b.extend_from_slice(&(body.len() as u32 + 6).to_le_bytes());
    b.extend_from_slice(body);
    b
}

/// Bytes that look like nothing, the same on every run.
fn noise(len: usize, mut seed: u32) -> Vec<u8> {
    (0..len)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as u8
        })
        .collect()
}

/// A WireToSurface2 of one Progressive region over the whole `W` x `H`
/// surface: a simple tile at every place of the grid, each component
/// `component_bytes` bytes of RLGR1 data, under the transform `flags`
/// names (0x01 is Reduce-Extrapolate).
fn first_frame(flags: u8, component_bytes: usize) -> Vec<u8> {
    let (across, down) = (W.div_ceil(64), H.div_ceil(64));
    let mut tiles = Vec::new();
    for y in 0..down {
        for x in 0..across {
            let data: Vec<Vec<u8>> = (0..3)
                .map(|c| noise(component_bytes, u32::from(y * across + x) * 3 + c + 1))
                .collect();
            let mut b = vec![0, 0, 0];
            b.extend_from_slice(&x.to_le_bytes());
            b.extend_from_slice(&y.to_le_bytes());
            b.push(0);
            for d in &data {
                b.extend_from_slice(&(d.len() as u16).to_le_bytes());
            }
            b.extend_from_slice(&0u16.to_le_bytes());
            for d in &data {
                b.extend_from_slice(d);
            }
            tiles.extend(block(0xCCC5, &b));
        }
    }
    let mut region = vec![0x40];
    region.extend_from_slice(&1u16.to_le_bytes());
    region.extend_from_slice(&[1, 0, flags]);
    region.extend_from_slice(&(across * down).to_le_bytes());
    region.extend_from_slice(&(tiles.len() as u32).to_le_bytes());
    region.extend(le16(&[0, 0, W, H]));
    // Quantisation factors of 6 to 9, as MS-RDPRFX 4.2.3's example has them.
    region.extend_from_slice(&[0x66, 0x66, 0x77, 0x88, 0x98]);
    region.extend(tiles);
    let message = wts2(1, PROGRESSIVE, &block(0xCCC4, &region));
    // An uncompressed segment holds 65,535 bytes at most (MS-RDPEGFX
    // 2.2.5.3), so a longer message goes as several.
    if message.len() <= 65_535 {
        zgfx_raw(&message)
    } else {
        zgfx_multipart(&message.chunks(65_535).collect::<Vec<_>>())
    }
}

/// A handler with one `W` x `H` surface mapped at the origin.
fn desktop() -> RdpgfxHandler {
    let mut gfx = RdpgfxHandler::new();
    let mut setup = create_surface(1, W, H);
    setup.extend(map_surface(1, 0, 0));
    gfx.process(&zgfx_raw(&setup)).unwrap();
    gfx
}

/// A whole 1280 x 800 desktop in one Progressive message, 260 tiles: what a
/// gnome-remote-desktop with no hardware encoder, or xrdp, sends first.
fn bench_progressive_first_frame(c: &mut Criterion) {
    // No coefficients at all; then 40 bytes a component, about the 100 bytes
    // a tile of the recorded first frames (51,832 bytes for 520 tiles); then
    // 280 bytes a component, what a tile has while a page with a video in
    // it scrolls on a gnome-remote-desktop with no hardware encoder
    // (100,568,196 bytes for 120,750 tiles, recorded 2026-11-18: SC-22 of
    // docs/audit/2026-11-16-server-compatibility.md), which is every tile of
    // the screen 30 times a second. Reduce-Extrapolate, which xrdp's tiles
    // are, in each of the three shapes too: with no coefficients its inverse
    // transform is the larger share of the cost.
    for (name, flags, bytes) in [
        ("progressive_1280x800_no_coefficients", 0u8, 0usize),
        ("progressive_1280x800_ordinary", 0, 40),
        ("progressive_1280x800_scrolled", 0, 280),
        (
            "progressive_1280x800_reduce_extrapolate_no_coefficients",
            1,
            0,
        ),
        ("progressive_1280x800_reduce_extrapolate", 1, 40),
        ("progressive_1280x800_reduce_extrapolate_scrolled", 1, 280),
    ] {
        let message = first_frame(flags, bytes);
        let mut gfx = desktop();
        c.bench_function(name, |b| {
            b.iter(|| {
                let (bitmaps, _, _, _) = gfx.process(&message).unwrap();
                // The 260 tiles together: one rectangle, the screen.
                assert_eq!(bitmaps.len(), 1);
            })
        });
    }
}

/// 300 rectangles of 78 x 17 in ClearCodec, each MS-RDPEGFX 4.1.1.2's
/// example (a palette and runs, the RLEX subcodec), in one message: about a
/// screen of lines of text as a Windows server sends them.
fn bench_clearcodec_text(c: &mut Criterion) {
    let streams = 300u16;
    // One handler a batch: a stream's sequence number is the one before it
    // plus one, from 0 for a session's first, so a message can be decoded
    // once by a handler.
    let mut message = Vec::new();
    for i in 0..streams {
        let mut stream = example::EXAMPLE_2.to_vec();
        stream[1] = i as u8;
        let (x, y) = ((i % 15) * 80, (i / 15) * 20);
        message.extend(wts1(1, CLEARCODEC, (x, y, x + 78, y + 17), &stream));
    }
    let message = zgfx_raw(&message);
    c.bench_function("clearcodec_300_text_rectangles", |b| {
        b.iter_batched(
            desktop,
            |mut gfx| {
                let (bitmaps, _, _, _) = gfx.process(&message).unwrap();
                assert_eq!(bitmaps.len(), usize::from(streams));
            },
            BatchSize::LargeInput,
        )
    });
}

/// Every recording of `REMO_GFX_CAPTURES`, replayed whole: a session's
/// first seconds as the server sent them.
fn bench_recordings(c: &mut Criterion) {
    let Ok(dir) = std::env::var("REMO_GFX_CAPTURES") else {
        return;
    };
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{dir}: {e}"))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|x| x == "gfx"))
        .collect();
    paths.sort();
    for path in paths {
        let file = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let messages =
            gfx_capture::messages(&file).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let name = path
            .file_stem()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        c.bench_function(&format!("recording_{name}"), |b| {
            b.iter_batched(
                RdpgfxHandler::new,
                |mut gfx| {
                    for message in &messages {
                        gfx.process(message).unwrap();
                    }
                },
                BatchSize::LargeInput,
            )
        });
    }
}

criterion_group!(
    benches,
    bench_progressive_first_frame,
    bench_clearcodec_text,
    bench_recordings
);
criterion_main!(benches);
