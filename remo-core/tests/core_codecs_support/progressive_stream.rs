//! Test-side writers of the Progressive codec's blocks (MS-RDPEGFX 2.2.4.2):
//! a block's header, a region, the three kinds of tile, and the sync,
//! context and frame blocks a Windows server sends around them, for the
//! decoder's unit tests in `src/protocol/rdpgfx/progressive/mod.rs` and the
//! fuzz targets' seeds, shared through `#[path]`.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
// Each including file uses a different subset of these.
#![allow(dead_code)]

/// The block types (2.2.4.2.1.1 to 2.2.4.2.1.5.5).
pub const BLOCK_SYNC: u16 = 0xCCC0;
pub const BLOCK_FRAME_BEGIN: u16 = 0xCCC1;
pub const BLOCK_FRAME_END: u16 = 0xCCC2;
pub const BLOCK_CONTEXT: u16 = 0xCCC3;
pub const BLOCK_REGION: u16 = 0xCCC4;
pub const BLOCK_TILE_SIMPLE: u16 = 0xCCC5;
pub const BLOCK_TILE_FIRST: u16 = 0xCCC6;
pub const BLOCK_TILE_UPGRADE: u16 = 0xCCC7;

/// MS-RDPEGFX 4.1.2.1.1's RLGR1 stream: -2 at the first coefficient, zeros
/// to the ninth, then 1, 3, 1, -7, 6.
pub const RLGR1_EXAMPLE: [u8; 6] = [0xA8, 0x62, 0x6D, 0xFF, 0xF7, 0x00];

/// A block: its type, its length with the header's six bytes, its body.
pub fn block(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut b = kind.to_le_bytes().to_vec();
    b.extend_from_slice(&(body.len() as u32 + 6).to_le_bytes());
    b.extend_from_slice(body);
    b
}

/// A region of one rectangle, one quantisation table of `quant` in every
/// band, and `tiles`.
pub fn region(rect: (u16, u16, u16, u16), quant: u8, flags: u8, tiles: &[Vec<u8>]) -> Vec<u8> {
    let tile_bytes: Vec<u8> = tiles.concat();
    let mut b = vec![0x40];
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&[1, 0, flags]);
    b.extend_from_slice(&(tiles.len() as u16).to_le_bytes());
    b.extend_from_slice(&(tile_bytes.len() as u32).to_le_bytes());
    for v in [rect.0, rect.1, rect.2, rect.3] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&[quant << 4 | quant; 5]);
    b.extend_from_slice(&tile_bytes);
    block(BLOCK_REGION, &b)
}

/// A region over one tile with one quantisation table of 6s and one quality
/// table whose every bit position is `at`.
pub fn region_at(at: u8, tiles: &[Vec<u8>]) -> Vec<u8> {
    let tile_bytes: Vec<u8> = tiles.concat();
    let mut b = vec![0x40, 1, 0, 1, 1, 0];
    b.extend_from_slice(&(tiles.len() as u16).to_le_bytes());
    b.extend_from_slice(&(tile_bytes.len() as u32).to_le_bytes());
    b.extend_from_slice(&[0, 0, 0, 0, 64, 0, 64, 0]);
    b.extend_from_slice(&[0x66; 5]);
    b.push(0);
    b.extend_from_slice(&[at << 4 | at; 15]);
    b.extend_from_slice(&tile_bytes);
    block(BLOCK_REGION, &b)
}

/// A simple tile at (`x`, `y`) whose three components are `data`.
pub fn simple(x: u16, y: u16, flags: u8, data: [&[u8]; 3]) -> Vec<u8> {
    let mut b = vec![0, 0, 0];
    b.extend_from_slice(&x.to_le_bytes());
    b.extend_from_slice(&y.to_le_bytes());
    b.push(flags);
    for d in data {
        b.extend_from_slice(&(d.len() as u16).to_le_bytes());
    }
    b.extend_from_slice(&0u16.to_le_bytes());
    for d in data {
        b.extend_from_slice(d);
    }
    block(BLOCK_TILE_SIMPLE, &b)
}

/// A first-pass tile: `simple` with the quality byte after its flags.
pub fn first(x: u16, y: u16, quality: u8, data: [&[u8]; 3]) -> Vec<u8> {
    let mut b = vec![0, 0, 0];
    b.extend_from_slice(&x.to_le_bytes());
    b.extend_from_slice(&y.to_le_bytes());
    b.extend_from_slice(&[0, quality]);
    for d in data {
        b.extend_from_slice(&(d.len() as u16).to_le_bytes());
    }
    b.extend_from_slice(&0u16.to_le_bytes());
    for d in data {
        b.extend_from_slice(d);
    }
    block(BLOCK_TILE_FIRST, &b)
}

/// An upgrade tile at (`x`, `y`) to `quality`: each component's run-length
/// data and raw bits, luma's first (2.2.4.2.1.5.5).
pub fn upgrade(x: u16, y: u16, quality: u8, data: [&[u8]; 6]) -> Vec<u8> {
    let mut b = vec![0, 0, 0];
    b.extend_from_slice(&x.to_le_bytes());
    b.extend_from_slice(&y.to_le_bytes());
    b.push(quality);
    for d in data {
        b.extend_from_slice(&(d.len() as u16).to_le_bytes());
    }
    for d in data {
        b.extend_from_slice(d);
    }
    block(BLOCK_TILE_UPGRADE, &b)
}

/// RFX_PROGRESSIVE_SYNC (2.2.4.2.1.1): its magic and version 1.0.
pub fn sync() -> Vec<u8> {
    let mut b = 0xCACC_ACCAu32.to_le_bytes().to_vec();
    b.extend_from_slice(&0x0100u16.to_le_bytes());
    block(BLOCK_SYNC, &b)
}

/// RFX_PROGRESSIVE_CONTEXT (2.2.4.2.1.4): its id, tiles of 64, `flags`.
pub fn context(id: u8, flags: u8) -> Vec<u8> {
    let mut b = vec![id];
    b.extend_from_slice(&64u16.to_le_bytes());
    b.push(flags);
    block(BLOCK_CONTEXT, &b)
}

/// RFX_PROGRESSIVE_FRAME_BEGIN (2.2.4.2.1.2) and its FRAME_END (2.2.4.2.1.3).
pub fn frame_begin(index: u32, regions: u16) -> Vec<u8> {
    let mut b = index.to_le_bytes().to_vec();
    b.extend_from_slice(&regions.to_le_bytes());
    block(BLOCK_FRAME_BEGIN, &b)
}

pub fn frame_end() -> Vec<u8> {
    block(BLOCK_FRAME_END, &[])
}
