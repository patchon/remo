//! The bitmap RLE decoder: `core::rle::decompress` (MS-RDPBCGR 3.1.9.2 for
//! the interleaved form, 3.1.9.1.4 for the 32-bpp planar one).
//!
//! The decoder is written to be total — malformed input leaves the rest of
//! the tile at zero rather than erroring — so what this target looks for is a
//! panic in the scanline arithmetic and an allocation that does not respect
//! the 32 MiB tile cap.
//!
//! Input shape, as inventory.md section 4 specifies it: the first three bytes
//! choose the tile geometry the way a Bitmap Update's header would, and the
//! rest is the compressed stream. The dimensions are taken modulo 64 rather
//! than used raw because a 65535x65535 tile is rejected by the size cap
//! before a single opcode is read, which would make almost every input a
//! no-op; the cap itself is covered by the two fixed cases below.

use remo_core::core::rle::decompress;

/// The depths the decoder supports, plus one it does not, so the reject path
/// stays covered.
const DEPTHS: [usize; 6] = [8, 15, 16, 24, 32, 12];

fn bpp_bytes(bpp: usize) -> usize {
    match bpp {
        8 => 1,
        15 | 16 => 2,
        24 => 3,
        _ => 4,
    }
}

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let Some((head, stream)) = data.split_at_checked(3) else {
        return;
    };
    let width = 1 + head[0] as usize % 64;
    let height = 1 + head[1] as usize % 64;
    let bpp = DEPTHS[head[2] as usize % DEPTHS.len()];

    let out = decompress(stream, width, height, bpp);
    // Either the decoder refused the request (unsupported depth, or a tile
    // over MAX_TILE_BYTES) or it returned a fully sized tile. A short buffer
    // would be a caller-visible defect: the browser indexes it by pixel.
    assert!(
        out.is_empty() || out.len() == width * height * bpp_bytes(bpp),
        "{bpp} bpp {width}x{height} tile came back as {} bytes",
        out.len()
    );

    // The 32 MiB cap, which the bounded geometry above never reaches. A
    // server may claim 65535x65535 (MS-RDPBCGR 2.2.9.1.1.3.1.2.2); the answer
    // must be an empty Vec and not 17 GB of zeros.
    assert!(decompress(stream, 65_535, 65_535, bpp).is_empty());
    assert!(decompress(stream, usize::MAX, usize::MAX, bpp).is_empty());
}
