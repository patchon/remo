//! Copy counts of the RDPGFX copy commands (CP-10): SURFACE_TO_SURFACE
//! (MS-RDPEGFX 2.2.2.5) and CACHE_TO_SURFACE (2.2.2.7) sit on the display
//! path, and a `Bitmap` owns its pixels, so the least a mapped destination
//! point can cost is one frame-sized buffer. These tests pin that floor by
//! counting heap allocations of at least the frame size while `process`
//! runs, which is deterministic where a timing would not be.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod core_rdpgfx_wire;
mod rdpgfx_allocs;

use core_rdpgfx_wire as wire;
use remo_core::protocol::rdpgfx::RdpgfxHandler;
use wire::*;

const W: u16 = 64;
const H: u16 = 64;
const FRAME_BYTES: usize = W as usize * H as usize * 4;

/// Run `process` on `pdu` and return the number of bitmaps it emitted
/// together with the number of frame-sized allocations it made.
fn process_counting(gfx: &mut RdpgfxHandler, pdu: &[u8]) -> (usize, usize) {
    let ((bitmaps, ..), allocs) =
        rdpgfx_allocs::counting(FRAME_BYTES, || gfx.process(pdu).unwrap());
    (bitmaps.len(), allocs)
}

/// Surface 1 is filled, surface 2 is the mapped destination. Both are
/// written once here: a surface's buffer is made at its first write, not at
/// CREATE_SURFACE, so the counts below are a copy's own and not the
/// destination's one-time buffer (`first_write_onto_a_fresh_surface_costs_its_buffer_once`).
fn two_surfaces() -> RdpgfxHandler {
    let mut gfx = RdpgfxHandler::new();
    let mut setup = create_surface(1, W, H);
    setup.extend(create_surface(2, W, H));
    setup.extend(map_surface(2, 0, 0));
    setup.extend(solid_fill(1, (1, 2, 3), &[(0, 0, W, H)]));
    setup.extend(solid_fill(2, (0, 0, 0), &[(0, 0, 1, 1)]));
    gfx.process(&zgfx_raw(&setup)).unwrap();
    gfx
}

#[test]
fn first_write_onto_a_fresh_surface_costs_its_buffer_once() {
    // CREATE_SURFACE allocates nothing (an H.264 surface is never written,
    // docs/audit/2026-10-29-performance-worklog.md, F5); the first copy onto a fresh mapped surface
    // pays for its buffer, frame-sized, and the next copy does not.
    let _serial = rdpgfx_allocs::serial();
    let mut gfx = RdpgfxHandler::new();
    let mut setup = create_surface(1, W, H);
    setup.extend(create_surface(2, W, H));
    setup.extend(map_surface(2, 0, 0));
    setup.extend(solid_fill(1, (1, 2, 3), &[(0, 0, W, H)]));
    gfx.process(&zgfx_raw(&setup)).unwrap();
    let copy = zgfx_raw(&surface_to_surface(1, 2, (0, 0, W, H), &[(0, 0)]));
    assert_eq!(
        process_counting(&mut gfx, &copy),
        (1, 2),
        "the destination's buffer and the bitmap's own"
    );
    assert_eq!(
        process_counting(&mut gfx, &copy),
        (1, 1),
        "the buffer is there now: the bitmap's own alone"
    );
}

#[test]
fn rdpgfx_surface_to_surface_single_point_no_clone() {
    let _serial = rdpgfx_allocs::serial();
    let mut gfx = two_surfaces();
    let copy = zgfx_raw(&surface_to_surface(1, 2, (0, 0, W, H), &[(0, 0)]));
    let (bitmaps, allocs) = process_counting(&mut gfx, &copy);
    assert_eq!(bitmaps, 1);
    assert_eq!(
        allocs, 1,
        "one dest point needs exactly one frame-sized buffer, the bitmap's own"
    );
}

#[test]
fn rdpgfx_cache_to_surface_single_point_no_clone() {
    let _serial = rdpgfx_allocs::serial();
    let mut gfx = two_surfaces();
    gfx.process(&zgfx_raw(&surface_to_cache(1, 1, (0, 0, W, H))))
        .unwrap();
    let replay = zgfx_raw(&cache_to_surface(1, 2, &[(0, 0)]));
    let (bitmaps, allocs) = process_counting(&mut gfx, &replay);
    assert_eq!(bitmaps, 1);
    assert_eq!(
        allocs, 1,
        "one dest point needs exactly one frame-sized buffer, the bitmap's own"
    );
}

#[test]
fn rdpgfx_overlapping_dest_points_cost_one_frame_buffer() {
    // CH-5: points that overlap go out as their bounding box, read back
    // from the surface, rather than a frame-sized bitmap each (this test
    // used to pin one per point, which let 65,535 points ask for 65,535
    // frames). The copy stages its region once; the replay blits from the
    // entry in place.
    let _serial = rdpgfx_allocs::serial();
    let mut gfx = two_surfaces();
    let copy = zgfx_raw(&surface_to_surface(
        1,
        2,
        (0, 0, W, H),
        &[(0, 0), (0, 0), (0, 0)],
    ));
    assert_eq!(process_counting(&mut gfx, &copy), (1, 2));

    gfx.process(&zgfx_raw(&surface_to_cache(1, 1, (0, 0, W, H))))
        .unwrap();
    let replay = zgfx_raw(&cache_to_surface(1, 2, &[(0, 0), (0, 0), (0, 0)]));
    assert_eq!(process_counting(&mut gfx, &replay), (1, 1));
}

#[test]
fn rdpgfx_copies_onto_an_unmapped_surface_emit_nothing_and_clone_nothing() {
    let _serial = rdpgfx_allocs::serial();
    let mut gfx = RdpgfxHandler::new();
    let mut setup = create_surface(1, W, H);
    setup.extend(create_surface(2, W, H));
    setup.extend(solid_fill(1, (1, 2, 3), &[(0, 0, W, H)]));
    // Written once, so the destination's buffer is not what is counted.
    setup.extend(solid_fill(2, (0, 0, 0), &[(0, 0, 1, 1)]));
    gfx.process(&zgfx_raw(&setup)).unwrap();

    let copy = zgfx_raw(&surface_to_surface(1, 2, (0, 0, W, H), &[(0, 0)]));
    let (bitmaps, allocs) = process_counting(&mut gfx, &copy);
    assert_eq!(bitmaps, 0);
    assert!(
        allocs <= 1,
        "an unmapped copy may stage the region once but never clones it"
    );

    gfx.process(&zgfx_raw(&surface_to_cache(1, 1, (0, 0, W, H))))
        .unwrap();
    let replay = zgfx_raw(&cache_to_surface(1, 2, &[(0, 0)]));
    assert_eq!(
        process_counting(&mut gfx, &replay),
        (0, 0),
        "a cache replay onto an unmapped surface blits straight from the entry"
    );
}
