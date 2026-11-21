//! Test-side writers of a ClearCodec bitmap stream's parts (MS-RDPEGFX
//! 2.2.4.1): the stream's header and its three layers, a band's header
//! (2.2.4.1.1.2.1.1) and a subcodec's (2.2.4.1.1.3.1.1), for the decoder's
//! unit tests in `src/protocol/rdpgfx/clear.rs` and the fuzz targets' seeds,
//! shared through `#[path]`.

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

/// A stream's two header bytes and its three layers.
pub fn stream(flags: u8, seq: u8, glyph: Option<u16>, layers: [&[u8]; 3]) -> Vec<u8> {
    let mut s = vec![flags, seq];
    if let Some(index) = glyph {
        s.extend_from_slice(&index.to_le_bytes());
    }
    for layer in layers {
        s.extend_from_slice(&(layer.len() as u32).to_le_bytes());
    }
    for layer in layers {
        s.extend_from_slice(layer);
    }
    s
}

/// A band's 11-byte header.
pub fn band(x: (u16, u16), y: (u16, u16), background: [u8; 3]) -> Vec<u8> {
    let mut b = Vec::new();
    for v in [x.0, x.1, y.0, y.1] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&background);
    b
}

/// A subcodec's 13-byte header and its bitmap.
pub fn subcodec(rect: (u16, u16, u16, u16), id: u8, bitmap: &[u8]) -> Vec<u8> {
    let mut s = Vec::new();
    for v in [rect.0, rect.1, rect.2, rect.3] {
        s.extend_from_slice(&v.to_le_bytes());
    }
    s.extend_from_slice(&(bitmap.len() as u32).to_le_bytes());
    s.push(id);
    s.extend_from_slice(bitmap);
    s
}
