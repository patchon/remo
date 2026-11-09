//! Characterization of `DrdynvcHandler` through the crate's public API
//! (MS-RDPEDYC 2.2): the dynamic virtual channel exchange as a frontend
//! drives it, from CAPABILITIES to CLOSE.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod core_rdpgfx_wire;

use proptest::prelude::*;
use remo_core::protocol::drdynvc::{DrdynvcHandler, DvcOutput};
use remo_core::protocol::rdpgfx::RdpgfxHandler;

const GFX: &str = "Microsoft::Windows::RDS::Graphics";
const AUDIO: &str = "AUDIO_PLAYBACK_DVC";
const VOR_CONTROL: &str = "Microsoft::Windows::RDS::Video::Control::v08.01";

fn header(cmd: u8, sp: u8, cb: u8) -> u8 {
    (cmd << 4) | ((sp & 3) << 2) | (cb & 3)
}

fn put(buf: &mut Vec<u8>, value: u32, width_code: u8) {
    match width_code {
        0 => buf.push(value as u8),
        1 => buf.extend_from_slice(&(value as u16).to_le_bytes()),
        _ => buf.extend_from_slice(&value.to_le_bytes()),
    }
}

fn create_req(cb: u8, ch_id: u32, name: &str) -> Vec<u8> {
    let mut p = vec![header(0x01, 0, cb)];
    put(&mut p, ch_id, cb);
    p.extend_from_slice(name.as_bytes());
    p.push(0);
    p
}

fn create_rsp(cb: u8, ch_id: u32, status: u32) -> Vec<u8> {
    let mut p = vec![header(0x01, 0, cb)];
    put(&mut p, ch_id, cb);
    p.extend_from_slice(&status.to_le_bytes());
    p
}

fn data_first(cb: u8, sp: u8, ch_id: u32, total: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![header(0x02, sp, cb)];
    put(&mut p, ch_id, cb);
    put(&mut p, total, sp);
    p.extend_from_slice(payload);
    p
}

fn data(cb: u8, ch_id: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![header(0x03, 0, cb)];
    put(&mut p, ch_id, cb);
    p.extend_from_slice(payload);
    p
}

fn close(cb: u8, ch_id: u32) -> Vec<u8> {
    let mut p = vec![header(0x04, 0, cb)];
    put(&mut p, ch_id, cb);
    p
}

/// RDPSND Training request; the audio channel confirms it byte for byte.
const TRAINING: [u8; 8] = [0x06, 0x00, 0x04, 0x00, 0x34, 0x12, 0x00, 0x04];

/// ZGFX uncompressed single segment (PACKET_COMPR_TYPE_RDP8) around an
/// RDPGFX END_FRAME.
fn zgfx_end_frame(frame_id: u32) -> Vec<u8> {
    let mut p = vec![0xE0, 0x04, 0x0C, 0x00, 0x00, 0x00, 12, 0, 0, 0];
    p.extend_from_slice(&frame_id.to_le_bytes());
    p
}

fn replies(out: &DvcOutput) -> &Vec<Vec<u8>> {
    &out.outgoing
}

#[test]
fn capabilities_are_negotiated_down_to_version_two() {
    // Version 3 would allow compressed data, which is not decompressed
    // (CH-9); this test pinned the answer of 3.
    let mut h = DrdynvcHandler::new();
    let out = h.process(&[0x50, 0x00, 0x05, 0x00]).unwrap();
    assert_eq!(replies(&out), &vec![vec![0x50, 0x00, 0x02, 0x00]]);
}

#[test]
fn creating_the_gfx_channel_yields_ok_and_a_caps_advertise() {
    let mut h = DrdynvcHandler::new();
    let out = h.process(&create_req(0, 4, GFX)).unwrap();
    let mut advertise = data(0, 4, &[]);
    advertise.extend_from_slice(&RdpgfxHandler::new().on_channel_created().remove(0));
    assert_eq!(replies(&out), &vec![create_rsp(0, 4, 0), advertise]);
}

#[test]
fn gfx_end_frame_is_acknowledged_with_a_wrapped_frame_ack() {
    let mut h = DrdynvcHandler::new();
    h.process(&create_req(0, 4, GFX)).unwrap();
    let out = h.process(&data(0, 4, &zgfx_end_frame(0x42))).unwrap();
    let reply = &replies(&out)[0];
    assert_eq!(&reply[..2], &[0x30, 4]);
    assert_eq!(&reply[2..4], &[0x0D, 0x00], "FRAME_ACKNOWLEDGE");
    assert_eq!(&reply[14..18], &0x42u32.to_le_bytes());
}

#[test]
fn video_optimized_remoting_channels_are_refused() {
    let mut h = DrdynvcHandler::new();
    let out = h.process(&create_req(0, 5, VOR_CONTROL)).unwrap();
    assert_eq!(replies(&out), &vec![create_rsp(0, 5, 0x8000_4005)]);
}

/// BUG-024: the dynamic channels grd opens that this client does not read
/// (Telemetry, MS-RDPEI's Input and MS-RDPECAM's enumerator) are refused
/// with E_FAIL (MS-RDPEDYC 2.2.2.2), and what the server sends on one
/// anyway is dropped unanswered, as on a channel never created.
#[test]
fn channels_this_client_does_not_read_are_refused() {
    let mut h = DrdynvcHandler::new();
    for (ch_id, name) in [
        "Microsoft::Windows::RDS::Telemetry",
        "Microsoft::Windows::RDS::Input",
        "RDCamera_Device_Enumerator",
    ]
    .into_iter()
    .enumerate()
    {
        let ch_id = 6 + ch_id as u32;
        let out = h.process(&create_req(0, ch_id, name)).unwrap();
        assert_eq!(
            replies(&out),
            &vec![create_rsp(0, ch_id, 0x8000_4005)],
            "{name}"
        );
        let out = h.process(&data(0, ch_id, &TRAINING)).unwrap();
        assert!(replies(&out).is_empty(), "{name}");
        let out = h.process(&close(0, ch_id)).unwrap();
        assert!(replies(&out).is_empty(), "{name}: no channel to close");
    }
    // The channels it reads are still taken.
    let out = h.process(&create_req(0, 4, GFX)).unwrap();
    assert_eq!(replies(&out)[0], create_rsp(0, 4, 0));
}

#[test]
fn audio_data_is_reassembled_and_answered_on_the_same_channel() {
    let mut h = DrdynvcHandler::new();
    let out = h.process(&create_req(1, 0x300, AUDIO)).unwrap();
    assert_eq!(replies(&out), &vec![create_rsp(1, 0x300, 0)]);

    let out = h
        .process(&data_first(1, 0, 0x300, 8, &TRAINING[..5]))
        .unwrap();
    assert!(replies(&out).is_empty());
    let out = h.process(&data(1, 0x300, &TRAINING[5..])).unwrap();
    assert_eq!(replies(&out), &vec![data(1, 0x300, &TRAINING)]);
    assert!(out.audio.is_empty(), "training carries no audio");

    // The close of an open channel is answered with a DYNVC_CLOSE naming it
    // (MS-RDPEDYC 3.2.5.2); a closed channel's data is dropped unanswered.
    let out = h.process(&close(1, 0x300)).unwrap();
    assert_eq!(replies(&out), &vec![close(1, 0x300)]);
    let out = h.process(&data(1, 0x300, &TRAINING)).unwrap();
    assert!(replies(&out).is_empty(), "closed channel");
}

/// grd sends StartFrame, the surface command, one SurfaceToSurface per
/// region and EndFrame each as a DVC message of its own
/// (`grd-rdp-dvc-graphics-pipeline.c`), and the channel hands the graphics
/// handler one message at a time. After a ResetGraphics the frame of a
/// padded monitor, drawn into an unmapped render surface, must still land
/// where the copy in the next message puts it, on its monitor, and its frame
/// be acknowledged once the frontend reports it: item 7's desk check found
/// it at (0, 0), on no monitor, where the page dropped it.
#[test]
fn a_padded_monitors_frame_lands_where_the_copy_in_a_later_message_puts_it() {
    use core_rdpgfx_wire as gfx;
    let mut h = DrdynvcHandler::new();
    h.set_ack_frames_when_decoded(true);
    h.process(&create_req(0, 4, GFX)).unwrap();
    let message = |pdus: &[Vec<u8>]| data(0, 4, &gfx::zgfx_raw(&pdus.concat()));

    // Item 7's answered layout: the tab's monitor, 2800x1738 at (0, 424),
    // drawn through render surface 9, padded to 1792 rows and unmapped.
    let out = h
        .process(&message(&[
            gfx::reset_graphics(6640, 2162),
            gfx::create_surface(8, 2800, 1738),
            gfx::create_surface(9, 2800, 1792),
            gfx::map_surface(8, 0, 424),
        ]))
        .unwrap();
    assert!(out.reset.is_some());

    let region = (0, 0, 2800, 1738);
    let mut nals = Vec::new();
    let mut acks = Vec::new();
    for pdu in [
        gfx::start_frame(1),
        gfx::wts1(
            9,
            gfx::CODEC_AVC420,
            region,
            &gfx::encode_avc420(&[region], &gfx::IDR),
        ),
        gfx::surface_to_surface(9, 8, region, &[(0, 0)]),
        gfx::end_frame(1),
    ] {
        let out = h.process(&message(&[pdu])).unwrap();
        nals.extend(
            out.h264_nals
                .iter()
                .map(|n| (n.surface_id, n.dest_left, n.dest_top, n.frame_id)),
        );
        acks.extend(out.outgoing);
    }
    assert_eq!(nals, [(9, 0, 424, 1)], "on its monitor, once");
    assert!(acks.is_empty(), "not reported yet, so not acknowledged");
    assert_eq!(h.frame_decoded(1).len(), 1, "acknowledged once reported");
}

#[test]
fn soft_sync_is_answered() {
    let mut h = DrdynvcHandler::default();
    let out = h.process(&[0x80, 0, 12, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    // MS-RDPEDYC 2.2.5.2: header, Pad, NumberOfTunnels (4 bytes) of 0.
    assert_eq!(replies(&out), &vec![vec![0x90, 0x00, 0, 0, 0, 0]]);
}

proptest! {
    #[test]
    fn arbitrary_pdu_sequences_never_panic(
        pdus in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..96), 0..12),
    ) {
        let mut h = DrdynvcHandler::new();
        h.process(&create_req(0, 4, GFX)).unwrap();
        h.process(&create_req(0, 5, AUDIO)).unwrap();
        for p in &pdus {
            // Random bytes on the graphics channel may well lose its ZGFX
            // stream, the one error the handler returns (DEC-REQ-004).
            let out = match h.process(p) {
                Ok(out) => out,
                Err(remo_core::RdpError::Protocol(text)) => {
                    prop_assert!(text.starts_with(remo_core::protocol::zgfx::STREAM_LOST), "{}", text);
                    continue;
                }
                Err(e) => return Err(TestCaseError::fail(format!("{e:?}"))),
            };
            let bytes: usize = replies(&out).iter().map(Vec::len).sum();
            prop_assert!(bytes <= 1 << 20);
        }
    }
}
