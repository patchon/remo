//! The ZGFX decompressor: `ZgfxContext::decompress` (MS-RDPEGFX 2.2.5 and the
//! RDP 8.0 bulk token stream of 3.1.9.1.2).
//!
//! This is the first thing a byte off the `rdpgfx` dynamic channel touches, it
//! is a hand-written bit reader over a 2.5 MB history ring, and every length
//! and match distance in it is the server's. `docs/audit/inventory.md` section 4 ranks it
//! first for that reason.
//!
//! The payload is passed to the same context twice on purpose. A fresh
//! context has an empty history, so a match token whose distance reaches back
//! past the current segment resolves to nothing and the interesting branch is
//! never taken; the second call runs the same tokens against a history the
//! first call populated, which is the state every payload after the first one
//! on a real channel sees.

use remo_core::protocol::zgfx::ZgfxContext;

/// Most bytes one segment may decode to (MS-RDPEGFX 3.1.9.1.2: "maximum
/// number of uncompressed bytes in a single segment: 65,535"), and the cap
/// the crate puts on a whole multipart payload. Both constants are private to
/// `protocol::zgfx`, so they are restated here rather than reached for.
const MAX_SEGMENT_OUTPUT: usize = 65_535;
const MAX_PAYLOAD_OUTPUT: usize = 64 * 1024 * 1024;

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let mut ctx = ZgfxContext::new();
    let mut lost = false;
    for _ in 0..2 {
        // A payload the decoder cannot read whole loses the stream, and
        // every call after it is refused as well (DEC-REQ-004, audit
        // 2026-10-22): the history is no longer the server's.
        let Ok(out) = ctx.decompress(data) else {
            lost = true;
            continue;
        };
        assert!(!lost, "a payload was decoded after the stream was lost");
        // The documented bound on the return value. A single segment is
        // capped at MAX_SEGMENT_OUTPUT and a multipart payload at the
        // header's uncompressedSize, itself capped at MAX_PAYLOAD_OUTPUT;
        // nothing else decodes (an empty payload decodes to nothing).
        let bound = match data.first() {
            Some(0xE0) => MAX_SEGMENT_OUTPUT,
            Some(0xE1) => MAX_PAYLOAD_OUTPUT,
            _ => 0,
        };
        assert!(
            out.len() <= bound,
            "zgfx produced {} bytes for a {}-byte payload, past the {} byte bound",
            out.len(),
            data.len(),
            bound
        );
        // And a multipart payload decodes to exactly what its header said.
        if let [0xE1, _, _, a, b, c, d, ..] = data {
            assert_eq!(out.len(), u32::from_le_bytes([*a, *b, *c, *d]) as usize);
        }
    }
}
