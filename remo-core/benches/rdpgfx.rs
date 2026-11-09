//! Criterion benchmarks for the rdpgfx copy commands, ranked 4 in
//! docs/audit/inventory.md section 3. They drive `RdpgfxHandler::process`
//! through the public API, and the commit body of every perf change quotes
//! these numbers as measured.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use criterion::{criterion_group, criterion_main, Criterion};
use remo_core::protocol::rdpgfx::RdpgfxHandler;

#[path = "../tests/core_rdpgfx_wire/mod.rs"]
mod wire;
use wire::*;

const W: u16 = 1920;
const H: u16 = 1080;

/// Rank 4: `on_surface_to_surface`, a full-screen copy to one destination
/// point; a mapped point costs one frame-sized copy, the bitmap's own (CP-10).
fn bench_surface_to_surface_1080p(c: &mut Criterion) {
    let mut gfx = RdpgfxHandler::new();
    let mut setup = create_surface(1, W, H);
    setup.extend(create_surface(2, W, H));
    setup.extend(map_surface(2, 0, 0));
    setup.extend(solid_fill(1, (1, 2, 3), &[(0, 0, W, H)]));
    gfx.process(&zgfx_raw(&setup)).unwrap();
    let copy = zgfx_raw(&surface_to_surface(1, 2, (0, 0, W, H), &[(0, 0)]));
    c.bench_function("surface_to_surface_1080p", |b| {
        b.iter(|| {
            let (bitmaps, _, _, _) = gfx.process(&copy).unwrap();
            assert_eq!(bitmaps.len(), 1);
        })
    });
    let cache = zgfx_raw(&surface_to_cache(1, 1, (0, 0, W, H)));
    gfx.process(&cache).unwrap();
    let replay = zgfx_raw(&cache_to_surface(1, 2, &[(0, 0)]));
    c.bench_function("cache_to_surface_1080p", |b| {
        b.iter(|| {
            let (bitmaps, _, _, _) = gfx.process(&replay).unwrap();
            assert_eq!(bitmaps.len(), 1);
        })
    });
}

/// An AVC444 LC=0 picture (MS-RDPEGFX 2.2.4.5) the size of a 1080p
/// keyframe: a 200,003-byte main view and a 100,003-byte auxiliary view, odd
/// sizes as the wire has them. The raw path hands the main view on and only
/// logs the auxiliary one, so what this measures is the cost of reading a
/// packet whose second half nobody uses.
fn bench_avc444_lc0_1080p(c: &mut Criterion) {
    let mut gfx = RdpgfxHandler::new();
    let mut setup = create_surface(1, W, H);
    setup.extend(map_surface(1, 0, 0));
    gfx.process(&zgfx_raw(&setup)).unwrap();
    let mut main = vec![0, 0, 0, 1, 0x65];
    main.resize(200_003, 0xAB);
    let mut aux = vec![0, 0, 0, 1, 0x41];
    aux.resize(100_003, 0xCD);
    let packet = lc0_packet(&[(0, 0, W, H)], &main, &aux);
    // A ZGFX segment holds at most 65,535 bytes (MS-RDPEGFX 2.2.5.1), so a
    // picture this size comes as a multipart message, as from grd.
    let pdu = wts1(1, CODEC_AVC444, (0, 0, W, H), &packet);
    let segments: Vec<&[u8]> = pdu.chunks(65_535).collect();
    let frame = zgfx_multipart(&segments);
    c.bench_function("avc444_lc0_1080p", |b| {
        b.iter(|| {
            let (_, nals, _, _) = gfx.process(&frame).unwrap();
            assert_eq!(nals.len(), 1);
        })
    });
}

/// What a monitor's surfaces cost to make, as gnome-remote-desktop makes
/// them at every ResetGraphics: the mapped output surface the size of the
/// desktop and the unmapped render surface padded to a multiple of 64 rows,
/// into which every H.264 picture goes and out of which core never reads a
/// pixel (`Surface::pixels_held`). Each iteration resets, which frees the
/// previous pair, so what is timed is the allocation of two buffers, 34 MB
/// each at 3880x2192, and their release. In the browser the same two buffers
/// were the whole of the wasm memory's growth at that size (74.6 MB against
/// 12.5 at 1280x800, perf_session.py, 2026-10-29).
fn bench_create_surfaces(c: &mut Criterion) {
    let mut group = c.benchmark_group("create_surfaces");
    for (name, w, h) in [("1280x800", 1280u16, 800u16), ("3880x2192", 3880, 2192)] {
        let padded = h.div_ceil(64) * 64;
        let mut message = reset_graphics(u32::from(w), u32::from(h));
        message.extend(create_surface(1, w, padded));
        message.extend(create_surface(0, w, h));
        message.extend(map_surface(0, 0, 0));
        let frame = zgfx_raw(&message);
        let mut gfx = RdpgfxHandler::new();
        group.bench_function(name, |b| {
            b.iter(|| {
                let (_, _, _, reset) = gfx.process(&frame).unwrap();
                assert!(reset.is_some());
            })
        });
    }
    group.finish();
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(20);
    targets = bench_surface_to_surface_1080p, bench_avc444_lc0_1080p, bench_create_surfaces
}
criterion_main!(benches);
