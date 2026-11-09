//! Characterization of `RdpgfxHandler` through the crate's public API:
//! `process` over ZGFX-framed payloads, `on_channel_created` and the events
//! that come out (`Bitmap`, `H264NalEvent`, outgoing PDUs and the reset
//! size).

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod core_rdpgfx_wire;

use core_rdpgfx_wire as wire;
use remo_core::protocol::rdpgfx::RdpgfxHandler;
use wire::*;

fn rect_of(b: &remo_core::bitmap::Bitmap) -> (i32, i32, i32, i32, i32, i32) {
    (
        b.dest_left,
        b.dest_top,
        b.dest_right,
        b.dest_bottom,
        b.width,
        b.height,
    )
}

#[test]
fn channel_creation_advertises_capabilities_once() {
    let mut gfx = RdpgfxHandler::new();
    let pdus = gfx.on_channel_created();
    assert_eq!(pdus.len(), 1, "one CAPS_ADVERTISE, once");
    let caps = &pdus[0];
    assert_eq!(u16::from_le_bytes([caps[0], caps[1]]), CMDID_CAPS_ADVERTISE);
    assert_eq!(
        u32::from_le_bytes(caps[4..8].try_into().unwrap()) as usize,
        caps.len()
    );
    assert_eq!(u16::from_le_bytes([caps[8], caps[9]]), 11, "capsSetCount");
}

#[test]
fn a_whole_frame_produces_its_bitmaps_and_one_ack() {
    let mut gfx = RdpgfxHandler::default();
    let mut stream = reset_graphics(64, 48);
    stream.extend(create_surface(1, 64, 48));
    stream.extend(map_surface(1, 0, 0));
    stream.extend(start_frame(1));
    stream.extend(wts1_uncompressed(1, (0, 0, 4, 4), 0x11));
    stream.extend(solid_fill(1, (1, 2, 3), &[(10, 10, 12, 12)]));
    stream.extend(end_frame(1));

    let (bitmaps, nals, out, reset) = gfx.process(&zgfx_raw(&stream)).unwrap();
    assert_eq!(reset.map(|r| (r.width, r.height)), Some((64, 48)));
    assert!(nals.is_empty());
    assert_eq!(out, vec![frame_ack(1, 0, 1)]);
    assert_eq!(bitmaps.len(), 2);
    assert_eq!(rect_of(&bitmaps[0]), (0, 0, 3, 3, 4, 4));
    assert_eq!(bitmaps[0].bits_per_pixel, 32);
    assert_eq!(bitmaps[0].data, vec![0x11; 64]);
    assert_eq!(rect_of(&bitmaps[1]), (10, 10, 11, 11, 2, 2));
    assert_eq!(bitmaps[1].data, [3, 2, 1, 0xFF].repeat(4));

    let (_, _, out, reset) = gfx.process(&zgfx_raw(&end_frame(2))).unwrap();
    assert_eq!(
        out,
        vec![frame_ack(2, 0, 2)],
        "the frame count keeps running"
    );
    assert_eq!(reset, None, "the reset size is reported once");
}

#[test]
fn a_multipart_zgfx_payload_is_dispatched_as_one_stream() {
    let mut gfx = RdpgfxHandler::new();
    let setup = zgfx_multipart(&[&create_surface(1, 8, 8), &map_surface(1, 5, 5)]);
    gfx.process(&setup).unwrap();
    let frame = zgfx_multipart(&[&wts1_uncompressed(1, (0, 0, 2, 2), 0x22), &end_frame(3)]);
    let (bitmaps, _, out, _) = gfx.process(&frame).unwrap();
    assert_eq!(bitmaps.len(), 1);
    assert_eq!(rect_of(&bitmaps[0]), (5, 5, 6, 6, 2, 2));
    assert_eq!(out, vec![frame_ack(3, 0, 1)]);
}

#[test]
fn empty_payloads_produce_nothing_and_undecodable_ones_are_errors() {
    let mut gfx = RdpgfxHandler::new();
    for input in [&[][..], &zgfx_raw(&[])[..]] {
        let (b, h, o, reset) = gfx.process(input).unwrap();
        assert!(b.is_empty() && h.is_empty() && o.is_empty());
        assert_eq!(reset, None);
    }
    // A payload ZGFX cannot read whole loses the stream (DEC-REQ-004).
    for input in [&[0xE0][..], &[0xE1, 1, 0][..]] {
        let Err(remo_core::RdpError::Protocol(text)) = RdpgfxHandler::new().process(input) else {
            panic!("{input:?} was taken");
        };
        assert!(
            text.starts_with(remo_core::protocol::zgfx::STREAM_LOST),
            "{text}"
        );
    }
}

#[test]
fn surfaces_cache_and_copies_compose_across_calls() {
    let mut gfx = RdpgfxHandler::new();
    gfx.process(&zgfx_raw(&create_surface(1, 8, 8))).unwrap();
    gfx.process(&zgfx_raw(&create_surface(2, 8, 8))).unwrap();
    gfx.process(&zgfx_raw(&map_surface(2, 100, 100))).unwrap();
    gfx.process(&zgfx_raw(&solid_fill(1, (9, 8, 7), &[(0, 0, 2, 2)])))
        .unwrap();
    let (bitmaps, _, _, _) = gfx
        .process(&zgfx_raw(&surface_to_surface(
            1,
            2,
            (0, 0, 2, 2),
            &[(0, 0), (6, 6)],
        )))
        .unwrap();
    assert_eq!(bitmaps.len(), 2);
    assert_eq!(rect_of(&bitmaps[1]), (106, 106, 107, 107, 2, 2));
    assert_eq!(bitmaps[1].data, [7, 8, 9, 0xFF].repeat(4));

    gfx.process(&zgfx_raw(&surface_to_cache(2, 3, (6, 6, 8, 8))))
        .unwrap();
    let (bitmaps, _, _, _) = gfx
        .process(&zgfx_raw(&cache_to_surface(3, 2, &[(2, 2)])))
        .unwrap();
    assert_eq!(rect_of(&bitmaps[0]), (102, 102, 103, 103, 2, 2));
    assert_eq!(bitmaps[0].data, [7, 8, 9, 0xFF].repeat(4));

    gfx.process(&zgfx_raw(&evict_cache_entry(3))).unwrap();
    let (bitmaps, _, _, _) = gfx
        .process(&zgfx_raw(&cache_to_surface(3, 2, &[(2, 2)])))
        .unwrap();
    assert!(bitmaps.is_empty(), "evicted");

    gfx.process(&zgfx_raw(&delete_surface(2))).unwrap();
    let (bitmaps, _, _, _) = gfx
        .process(&zgfx_raw(&surface_to_surface(
            1,
            2,
            (0, 0, 2, 2),
            &[(0, 0)],
        )))
        .unwrap();
    assert!(bitmaps.is_empty(), "deleted");
}

#[test]
fn avc_frames_come_out_as_raw_nals_at_the_surface_origin() {
    let mut gfx = RdpgfxHandler::new();
    gfx.process(&zgfx_raw(&create_surface(1, 64, 64))).unwrap();
    gfx.process(&zgfx_raw(&map_surface(1, 30, 40))).unwrap();
    let idr = wts1(
        1,
        CODEC_AVC420,
        (16, 16, 48, 48),
        &encode_avc420(&[(16, 16, 48, 48)], &IDR),
    );
    let (bitmaps, nals, _, _) = gfx.process(&zgfx_raw(&idr)).unwrap();
    assert!(bitmaps.is_empty());
    assert_eq!(nals.len(), 1);
    assert_eq!((nals[0].dest_left, nals[0].dest_top), (30, 40));
    assert!(nals[0].is_key);
    assert_eq!(nals[0].data, IDR);

    let p = wts1(
        1,
        CODEC_AVC444,
        (0, 0, 64, 64),
        &lc1_packet(&[(0, 0, 64, 64)], &P_SLICE),
    );
    let (_, nals, _, _) = gfx.process(&zgfx_raw(&p)).unwrap();
    assert_eq!(nals.len(), 1);
    assert!(!nals[0].is_key);
    assert_eq!(nals[0].data, P_SLICE);

    let lc2 = wts1(
        1,
        CODEC_AVC444V2,
        (0, 0, 64, 64),
        &lc2_packet(&[(0, 0, 64, 64)], &P_SLICE),
    );
    let (_, nals, _, _) = gfx.process(&zgfx_raw(&lc2)).unwrap();
    assert!(
        nals.is_empty(),
        "LC=2 carries no picture a browser can decode"
    );
}

#[test]
fn a_copy_out_of_an_h264_surface_emits_no_bitmap() {
    let mut gfx = RdpgfxHandler::new();
    let mut stream = create_surface(1, 16, 16);
    stream.extend(create_surface(0, 16, 16));
    stream.extend(map_surface(0, 0, 0));
    stream.extend(wts1(
        1,
        CODEC_AVC420,
        (0, 0, 16, 16),
        &encode_avc420(&[(0, 0, 16, 16)], &IDR),
    ));
    stream.extend(surface_to_surface(1, 0, (0, 0, 16, 16), &[(0, 0)]));
    let (bitmaps, nals, _, _) = gfx.process(&zgfx_raw(&stream)).unwrap();
    assert_eq!(nals.len(), 1);
    assert!(bitmaps.is_empty());
}

/// `H264NalEvent` is `#[non_exhaustive]`, so outside the crate it is made
/// with `new` and placed through its public fields, which is how a
/// frontend's tests build one.
#[test]
fn an_h264_nal_event_is_made_from_its_bytes_and_placed_through_its_fields() {
    let idr = vec![0, 0, 0, 1, 0x65, 0x88];
    let mut event = remo_core::H264NalEvent::new(idr.clone());
    assert!(event.is_key, "read from the bytes, as core reads them");
    assert_eq!(event.data, idr);
    assert_eq!(
        (
            event.surface_id,
            event.dest_left,
            event.dest_top,
            event.visible_width,
            event.visible_height,
            event.frame_id,
        ),
        (0, 0, 0, 0, 0, 0),
        "where it arrived is core's to fill in"
    );
    assert!(
        !remo_core::H264NalEvent::new(vec![0, 0, 0, 1, 0x41, 0x9A]).is_key,
        "a P slice"
    );

    event.surface_id = 3;
    event.dest_left = -1;
    event.dest_top = 2;
    event.visible_width = 1280;
    event.visible_height = 720;
    event.frame_id = 9;
    event.is_key = false;
    assert_eq!(
        (
            event.surface_id,
            event.dest_left,
            event.dest_top,
            event.visible_width,
            event.visible_height,
            event.frame_id,
            event.is_key,
        ),
        (3, -1, 2, 1280, 720, 9, false)
    );
}
