//! Test-side encoders for the RDPGFX PDUs (MS-RDPEGFX 2.2.2.x) and the ZGFX
//! framing they travel in (2.2.5.1), shared by the rdpgfx integration tests
//! and benchmarks through `#[path]`.
//!
//! Everything here goes through the crate's public API only.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
// Each including file uses a different subset of these helpers.
#![allow(dead_code)]

pub const CMDID_WIRE_TO_SURFACE_1: u16 = 0x0001;
pub const CMDID_WIRE_TO_SURFACE_2: u16 = 0x0002;
pub const CMDID_SOLID_FILL: u16 = 0x0004;
pub const CMDID_SURFACE_TO_SURFACE: u16 = 0x0005;
pub const CMDID_SURFACE_TO_CACHE: u16 = 0x0006;
pub const CMDID_CACHE_TO_SURFACE: u16 = 0x0007;
pub const CMDID_EVICT_CACHE_ENTRY: u16 = 0x0008;
pub const CMDID_CREATE_SURFACE: u16 = 0x0009;
pub const CMDID_DELETE_SURFACE: u16 = 0x000A;
pub const CMDID_START_FRAME: u16 = 0x000B;
pub const CMDID_END_FRAME: u16 = 0x000C;
pub const CMDID_FRAME_ACKNOWLEDGE: u16 = 0x000D;
pub const CMDID_RESET_GRAPHICS: u16 = 0x000E;
pub const CMDID_MAP_SURFACE_TO_OUTPUT: u16 = 0x000F;
pub const CMDID_CACHE_IMPORT_OFFER: u16 = 0x0010;
pub const CMDID_CACHE_IMPORT_REPLY: u16 = 0x0011;
pub const CMDID_CAPS_ADVERTISE: u16 = 0x0012;
pub const CMDID_CAPS_CONFIRM: u16 = 0x0013;

pub const CODEC_UNCOMPRESSED: u16 = 0x0000;
pub const CODEC_AVC420: u16 = 0x000B;
pub const CODEC_AVC444: u16 = 0x000E;
pub const CODEC_AVC444V2: u16 = 0x000F;

pub const GFX_HEADER_SIZE: usize = 8;

/// An IDR slice NAL in Annex B framing.
pub const IDR: [u8; 8] = [0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00];
/// A P slice NAL in Annex B framing.
pub const P_SLICE: [u8; 6] = [0, 0, 0, 1, 0x41, 0x9A];

pub fn le16(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// RDPGFX_HEADER (2.2.1.5) in front of `body`.
pub fn pdu(cmd_id: u16, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(GFX_HEADER_SIZE + body.len());
    v.extend_from_slice(&cmd_id.to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(&((GFX_HEADER_SIZE + body.len()) as u32).to_le_bytes());
    v.extend_from_slice(body);
    v
}

/// A ZGFX single segment (descriptor 0xE0) without PACKET_COMPRESSED, its
/// header PACKET_COMPR_TYPE_RDP8 as MS-RDPEGFX 2.2.5.3 requires and as
/// FreeRDP's compressor, grd's, writes it.
pub fn zgfx_raw(payload: &[u8]) -> Vec<u8> {
    let mut v = vec![0xE0, 0x04];
    v.extend_from_slice(payload);
    v
}

/// A ZGFX multipart payload (descriptor 0xE1) of uncompressed segments.
pub fn zgfx_multipart(segments: &[&[u8]]) -> Vec<u8> {
    let mut v = vec![0xE1];
    v.extend_from_slice(&(segments.len() as u16).to_le_bytes());
    let total: usize = segments.iter().map(|s| s.len()).sum();
    v.extend_from_slice(&(total as u32).to_le_bytes());
    for seg in segments {
        v.extend_from_slice(&((seg.len() + 1) as u32).to_le_bytes());
        v.push(0x04); // PACKET_COMPR_TYPE_RDP8, not compressed
        v.extend_from_slice(seg);
    }
    v
}

pub fn create_surface(id: u16, w: u16, h: u16) -> Vec<u8> {
    let mut b = le16(&[id, w, h]);
    b.push(0x20); // PIXEL_FORMAT_XRGB_8888
    pdu(CMDID_CREATE_SURFACE, &b)
}

pub fn delete_surface(id: u16) -> Vec<u8> {
    pdu(CMDID_DELETE_SURFACE, &id.to_le_bytes())
}

pub fn map_surface(id: u16, ox: u32, oy: u32) -> Vec<u8> {
    let mut b = le16(&[id, 0]);
    b.extend_from_slice(&ox.to_le_bytes());
    b.extend_from_slice(&oy.to_le_bytes());
    pdu(CMDID_MAP_SURFACE_TO_OUTPUT, &b)
}

pub fn start_frame(frame_id: u32) -> Vec<u8> {
    let mut b = 0u32.to_le_bytes().to_vec();
    b.extend_from_slice(&frame_id.to_le_bytes());
    pdu(CMDID_START_FRAME, &b)
}

pub fn end_frame(frame_id: u32) -> Vec<u8> {
    pdu(CMDID_END_FRAME, &frame_id.to_le_bytes())
}

pub fn reset_graphics(w: u32, h: u32) -> Vec<u8> {
    let mut b = w.to_le_bytes().to_vec();
    b.extend_from_slice(&h.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&[0u8; 20]);
    pdu(CMDID_RESET_GRAPHICS, &b)
}

/// The FRAME_ACKNOWLEDGE (2.2.2.13) the handler is expected to send back.
pub fn frame_ack(frame_id: u32, queue_depth: u32, total_decoded: u32) -> Vec<u8> {
    let mut b = queue_depth.to_le_bytes().to_vec();
    b.extend_from_slice(&frame_id.to_le_bytes());
    b.extend_from_slice(&total_decoded.to_le_bytes());
    pdu(CMDID_FRAME_ACKNOWLEDGE, &b)
}

pub fn wts1(surface: u16, codec: u16, rect: (u16, u16, u16, u16), bmp: &[u8]) -> Vec<u8> {
    let mut b = le16(&[surface, codec]);
    b.push(0x20);
    b.extend(le16(&[rect.0, rect.1, rect.2, rect.3]));
    b.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
    b.extend_from_slice(bmp);
    pdu(CMDID_WIRE_TO_SURFACE_1, &b)
}

pub fn wts1_uncompressed(surface: u16, rect: (u16, u16, u16, u16), fill: u8) -> Vec<u8> {
    let (w, h) = (rect.2 - rect.0, rect.3 - rect.1);
    let pixels = vec![fill; w as usize * h as usize * 4];
    wts1(surface, CODEC_UNCOMPRESSED, rect, &pixels)
}

pub fn wts2(surface: u16, codec: u16, bmp: &[u8]) -> Vec<u8> {
    let mut b = le16(&[surface, codec]);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.push(0x20);
    b.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
    b.extend_from_slice(bmp);
    pdu(CMDID_WIRE_TO_SURFACE_2, &b)
}

pub fn solid_fill(surface: u16, rgb: (u8, u8, u8), rects: &[(u16, u16, u16, u16)]) -> Vec<u8> {
    let mut b = surface.to_le_bytes().to_vec();
    b.extend_from_slice(&[rgb.2, rgb.1, rgb.0, 0xFF]);
    b.extend_from_slice(&(rects.len() as u16).to_le_bytes());
    for r in rects {
        b.extend(le16(&[r.0, r.1, r.2, r.3]));
    }
    pdu(CMDID_SOLID_FILL, &b)
}

pub fn surface_to_surface(
    src: u16,
    dst: u16,
    rect: (u16, u16, u16, u16),
    points: &[(u16, u16)],
) -> Vec<u8> {
    let mut b = le16(&[
        src,
        dst,
        rect.0,
        rect.1,
        rect.2,
        rect.3,
        points.len() as u16,
    ]);
    for p in points {
        b.extend(le16(&[p.0, p.1]));
    }
    pdu(CMDID_SURFACE_TO_SURFACE, &b)
}

pub fn surface_to_cache(surface: u16, slot: u16, rect: (u16, u16, u16, u16)) -> Vec<u8> {
    let mut b = surface.to_le_bytes().to_vec();
    b.extend_from_slice(&[0; 8]);
    b.extend(le16(&[slot, rect.0, rect.1, rect.2, rect.3]));
    pdu(CMDID_SURFACE_TO_CACHE, &b)
}

pub fn cache_to_surface(slot: u16, surface: u16, points: &[(u16, u16)]) -> Vec<u8> {
    let mut b = le16(&[slot, surface, points.len() as u16]);
    for p in points {
        b.extend(le16(&[p.0, p.1]));
    }
    pdu(CMDID_CACHE_TO_SURFACE, &b)
}

pub fn evict_cache_entry(slot: u16) -> Vec<u8> {
    pdu(CMDID_EVICT_CACHE_ENTRY, &slot.to_le_bytes())
}

/// RDPGFX_AVC420_BITMAP_STREAM (2.2.4.4).
pub fn encode_avc420(regions: &[(u16, u16, u16, u16)], h264: &[u8]) -> Vec<u8> {
    let mut v = (regions.len() as u32).to_le_bytes().to_vec();
    for r in regions {
        v.extend(le16(&[r.0, r.1, r.2, r.3]));
    }
    v.extend(std::iter::repeat_n([0x16u8, 0x64], regions.len()).flatten());
    v.extend_from_slice(h264);
    v
}

/// RDPGFX_AVC444_BITMAP_STREAM (2.2.4.5).
pub fn encode_avc444(lc: u8, stream1: &[u8], stream2: &[u8]) -> Vec<u8> {
    let field = (u32::from(lc) << 30) | (stream1.len() as u32 & 0x3FFF_FFFF);
    let mut v = field.to_le_bytes().to_vec();
    v.extend_from_slice(stream1);
    v.extend_from_slice(stream2);
    v
}

pub fn lc0_packet(regions: &[(u16, u16, u16, u16)], h264: &[u8], aux: &[u8]) -> Vec<u8> {
    encode_avc444(
        0,
        &encode_avc420(regions, h264),
        &encode_avc420(regions, aux),
    )
}

pub fn lc1_packet(regions: &[(u16, u16, u16, u16)], h264: &[u8]) -> Vec<u8> {
    encode_avc444(1, &encode_avc420(regions, h264), &[])
}

pub fn lc2_packet(regions: &[(u16, u16, u16, u16)], aux: &[u8]) -> Vec<u8> {
    encode_avc444(2, &encode_avc420(regions, aux), &[])
}

/// Byte offsets of every PDU header in a stream of well-formed PDUs.
pub fn pdu_offsets(stream: &[u8]) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut off = 0;
    while off + GFX_HEADER_SIZE <= stream.len() {
        offsets.push(off);
        let len = u32::from_le_bytes(stream[off + 4..off + 8].try_into().unwrap()) as usize;
        off += len;
    }
    offsets
}
