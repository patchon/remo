//! The RDPGFX PDU dispatcher: the loop that walks an RDPGFX_HEADER-framed
//! command stream (MS-RDPEGFX 2.2.1.5) and hands each body to its command
//! handler — surface creation, WIRE_TO_SURFACE_1/2, SOLID_FILL, the cache
//! commands, RESET_GRAPHICS and the frame markers.
//!
//! inventory.md section 4 names `RdpgfxHandler::dispatch_pdus` as the entry
//! point and notes it needs `pub(crate)` raising. It is private, and this
//! crate does not own remo-core, so the dispatcher is reached through the
//! public `RdpgfxHandler::process`, which decompresses first: the input is
//! wrapped as one RDP_SEGMENTED_DATA single segment (descriptor 0xE0) whose
//! RDP8_BULK_ENCODED_DATA header has no PACKET_COMPRESSED flag (MS-RDPEGFX
//! 2.2.5.1, 2.2.5.3), which `ZgfxContext::decompress` copies through
//! unchanged, so `dispatch_pdus` sees exactly these bytes. Until 2026-10-23
//! the target skipped the wrapper and fed the bytes raw, relying on an
//! unknown descriptor passing through; CH-37 (2026-10-17) made the
//! decompressor refuse every descriptor but 0xE0 and 0xE1, and from then on
//! every input was dropped before the dispatcher (audit 2026-10-22, TST-003).
//! An uncompressed segment is held to 65,535 bytes (3.1.9.1.2), so a longer
//! input is cut there; the decompressor itself is the `zgfx` target's.
//!
//! No AVC decoder is installed, which is how the browser frontend runs: H.264
//! bodies come back out as `RdpEvent::H264Nal` and no codec is linked into
//! this target.

use remo_core::protocol::rdpgfx::RdpgfxHandler;

/// RDP_SEGMENTED_DATA's single-segment descriptor (MS-RDPEGFX 2.2.5.1).
const ZGFX_SINGLE: u8 = 0xE0;
/// RDP8_BULK_ENCODED_DATA's header for an uncompressed segment: type
/// PACKET_COMPR_TYPE_RDP8 (0x04) with no PACKET_COMPRESSED (0x20) flag
/// (MS-RDPEGFX 2.2.5.3).
const ZGFX_RDP8_UNCOMPRESSED: u8 = 0x04;
/// The most an uncompressed segment carries (MS-RDPEGFX 3.1.9.1.2).
const MAX_SEGMENT: usize = 65_535;

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    if data.is_empty() {
        return;
    }
    let mut payload = Vec::with_capacity(2 + data.len().min(MAX_SEGMENT));
    payload.push(ZGFX_SINGLE);
    payload.push(ZGFX_RDP8_UNCOMPRESSED);
    payload.extend_from_slice(&data[..data.len().min(MAX_SEGMENT)]);
    let mut gfx = RdpgfxHandler::new();
    // The stream is fed twice: surfaces, the bitmap cache and the frame
    // counters live in the handler across payloads, so the second pass is the
    // one where CACHE_TO_SURFACE finds a populated slot and SURFACE_TO_SURFACE
    // finds a surface to copy from.
    let _ = gfx.process(&payload);
    let _ = gfx.process(&payload);
}
