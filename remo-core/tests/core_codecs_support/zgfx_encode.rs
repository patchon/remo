//! Test-side ZGFX encoder for the MS-RDPEGFX 2.2.5 data packaging structures
//! (RDP_SEGMENTED_DATA 2.2.5.1, RDP_DATA_SEGMENT 2.2.5.2 and
//! RDP8_BULK_ENCODED_DATA 2.2.5.3) carrying the RDP 8.0 bulk compression token
//! stream of 3.1.9.1.2.4.
//!
//! The crate ships only the decompressor, so the characterization tests and
//! the benchmark build their inputs here: literal tokens, match tokens,
//! unencoded blocks and the segment framing, plus a small greedy LZ77
//! compressor that only uses distances the decoder must resolve from the
//! bytes it already produced. The unit tests in `src/protocol/zgfx.rs`, the
//! integration tests and `benches/zgfx.rs` all include this file through
//! `#[path]`, so each of them uses only part of it.
#![allow(dead_code)]
// shared by several targets that each use a subset

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

/// Descriptor byte of a single-segment payload (2.2.5.1).
pub const DESCRIPTOR_SINGLE: u8 = 0xE0;
/// Descriptor byte of a multipart payload (2.2.5.1).
pub const DESCRIPTOR_MULTIPART: u8 = 0xE1;
/// Segment header: compression type RDP 8.0 (2.2.5.3 RDP8_BULK_ENCODED_DATA).
pub const HEADER_RDP8: u8 = 0x04;
/// Segment header flag: the payload is a token stream, not raw bytes.
pub const PACKET_COMPRESSED: u8 = 0x20;
/// Size of the decoder's history ring (3.1.9.1.2: 2 500 000 bytes).
pub const HISTORY_SIZE: usize = 2_500_000;
/// Largest byte count an unencoded block can carry: a 15-bit field.
pub const MAX_RAW_BLOCK: usize = 32_767;
/// Most uncompressed bytes one segment may carry (3.1.9.1.2: "maximum
/// number of uncompressed bytes in a single segment: 65,535"). Longer input
/// goes into a multipart payload, which is what 3.1.9.1.2.1 says MULTIPART
/// is for.
pub const MAX_SEGMENT_OUTPUT: usize = 65_535;

/// Match token rows, `(prefix_len, prefix_code, value_bits, value_base)`. The
/// normative table of MS-RDPEGFX 3.1.9.1.2.4 ends at prefix 189, "match
/// distance 2414240...2500000"; the last three rows, prefixes 380, 381 and
/// 382, are defined only by the sample decoder table of 4.2.1.2, which is
/// also where the decoder's own `TOKEN_TABLE` has them, so a test can build
/// the distances past the 2 500 000 byte history that the decoder must
/// refuse.
pub const MATCH_TOKENS: &[(u8, u16, u8, u32)] = &[
    (5, 17, 5, 0),
    (5, 18, 7, 32),
    (5, 19, 9, 160),
    (5, 20, 10, 672),
    (5, 21, 12, 1696),
    (6, 44, 14, 5792),
    (6, 45, 15, 22176),
    (7, 92, 18, 54944),
    (7, 93, 20, 317_088),
    (8, 188, 20, 1_365_664),
    (8, 189, 21, 2_414_240),
    (9, 380, 22, 4_511_392),
    (9, 381, 23, 8_705_696),
    (9, 382, 24, 17_094_304),
];

/// Literal token rows with an implicit value: `(prefix_len, prefix_code, byte)`.
pub const SHORT_LITERALS: &[(u8, u16, u8)] = &[
    (5, 24, 0x00),
    (5, 25, 0x01),
    (6, 52, 0x02),
    (6, 53, 0x03),
    (6, 54, 0xFF),
    (7, 110, 0x04),
    (7, 111, 0x05),
    (7, 112, 0x06),
    (7, 113, 0x07),
    (7, 114, 0x08),
    (7, 115, 0x09),
    (7, 116, 0x0A),
    (7, 117, 0x0B),
    (7, 118, 0x3A),
    (7, 119, 0x3B),
    (7, 120, 0x3C),
    (7, 121, 0x3D),
    (7, 122, 0x3E),
    (7, 123, 0x3F),
    (7, 124, 0x40),
    (7, 125, 0x80),
    (8, 252, 0x0C),
    (8, 253, 0x38),
    (8, 254, 0x39),
    (8, 255, 0x66),
];

/// MSB-first bit writer producing the body of a compressed segment.
#[derive(Default)]
pub struct BitWriter {
    bytes: Vec<u8>,
    bits: usize,
}

impl BitWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bits written so far, before padding.
    pub fn bit_len(&self) -> usize {
        self.bits
    }

    /// Append the low `n` bits of `value`, most significant first.
    pub fn push(&mut self, value: u32, n: u8) {
        for i in (0..n).rev() {
            let bit = (value >> i) & 1;
            if self.bits.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if bit != 0 {
                let last = self.bytes.len() - 1;
                self.bytes[last] |= 0x80 >> (self.bits % 8);
            }
            self.bits += 1;
        }
    }

    /// Zero-pad to the next byte boundary.
    pub fn align(&mut self) {
        while !self.bits.is_multiple_of(8) {
            self.push(0, 1);
        }
    }

    /// Append whole bytes; the writer must be byte aligned.
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        assert_eq!(self.bits % 8, 0, "push_bytes needs an aligned writer");
        self.bytes.extend_from_slice(bytes);
        self.bits += bytes.len() * 8;
    }

    /// Pad to a byte boundary and append the padding-bit count, as the last
    /// byte of an RDP8_BULK_ENCODED_DATA body carries it (3.1.9.1.2.4).
    pub fn finish(mut self) -> Vec<u8> {
        let padding = (8 - self.bits % 8) % 8;
        self.align();
        self.bytes.push(padding as u8);
        self.bytes
    }
}

/// Literal token: prefix `0` followed by the byte (3.1.9.1.2.4, first row).
pub fn literal(w: &mut BitWriter, byte: u8) {
    w.push(0, 1);
    w.push(u32::from(byte), 8);
}

/// Literal token using the implicit-value rows when the byte has one; falls
/// back to the 9-bit form otherwise.
pub fn literal_short(w: &mut BitWriter, byte: u8) {
    match SHORT_LITERALS.iter().find(|(_, _, b)| *b == byte) {
        Some((len, code, _)) => w.push(u32::from(*code), *len),
        None => literal(w, byte),
    }
}

/// Match length field (3.1.9.1.2.4): `0` means 3; otherwise a run of `k-1` ones
/// and a zero followed by `k` bits selects `2^k + bits`.
pub fn match_count(w: &mut BitWriter, count: u32) {
    assert!(count >= 3, "a match covers at least 3 bytes");
    if count == 3 {
        w.push(0, 1);
        return;
    }
    let k = 31 - count.leading_zeros();
    for _ in 0..k - 1 {
        w.push(1, 1);
    }
    w.push(0, 1);
    w.push(count - (1u32 << k), k as u8);
}

/// Match token: the row whose `value_base` range holds `distance`, then the
/// distance offset and the length field.
pub fn match_token(w: &mut BitWriter, distance: u32, count: u32) {
    let row = MATCH_TOKENS
        .iter()
        .rev()
        .find(|(_, _, _, base)| *base <= distance)
        .copied()
        .unwrap_or(MATCH_TOKENS[0]);
    let (len, code, value_bits, base) = row;
    let offset = distance - base;
    assert!(
        offset < (1u32 << value_bits),
        "distance {distance} does not fit token {code}"
    );
    w.push(u32::from(code), len);
    w.push(offset, value_bits);
    match_count(w, count);
}

/// Unencoded block (3.1.9.1.2.4): a match token with distance 0, a 15-bit byte
/// count, padding to the next byte and the bytes themselves.
pub fn raw_block(w: &mut BitWriter, bytes: &[u8]) {
    assert!(bytes.len() <= MAX_RAW_BLOCK, "raw block too long");
    w.push(17, 5);
    w.push(0, 5);
    w.push(bytes.len() as u32, 15);
    w.align();
    w.push_bytes(bytes);
}

/// A compressed RDP8_BULK_ENCODED_DATA segment around a finished bit stream.
pub fn segment_compressed(body: &[u8]) -> Vec<u8> {
    let mut seg = Vec::with_capacity(body.len() + 1);
    seg.push(HEADER_RDP8 | PACKET_COMPRESSED);
    seg.extend_from_slice(body);
    seg
}

/// An uncompressed segment: the payload is copied through and into history.
pub fn segment_uncompressed(payload: &[u8]) -> Vec<u8> {
    let mut seg = Vec::with_capacity(payload.len() + 1);
    seg.push(HEADER_RDP8);
    seg.extend_from_slice(payload);
    seg
}

/// Single-segment payload: descriptor 0xE0 then the segment (2.2.5.1).
pub fn single(segment: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(segment.len() + 1);
    out.push(DESCRIPTOR_SINGLE);
    out.extend_from_slice(segment);
    out
}

/// Multipart payload: descriptor 0xE1, segmentCount, uncompressedSize, then
/// each segment prefixed by its size (2.2.5.1, 2.2.5.2).
pub fn multipart(segments: &[Vec<u8>], uncompressed_size: u32) -> Vec<u8> {
    let mut out = vec![DESCRIPTOR_MULTIPART];
    out.extend_from_slice(&(segments.len() as u16).to_le_bytes());
    out.extend_from_slice(&uncompressed_size.to_le_bytes());
    for seg in segments {
        out.extend_from_slice(&(seg.len() as u32).to_le_bytes());
        out.extend_from_slice(seg);
    }
    out
}

/// A complete single-segment payload of plain 9-bit literals.
pub fn compress_literals(data: &[u8]) -> Vec<u8> {
    let mut w = BitWriter::new();
    for &b in data {
        literal(&mut w, b);
    }
    single(&segment_compressed(&w.finish()))
}

/// A complete single-segment payload that uses the implicit-value literal
/// rows wherever they apply.
pub fn compress_short_literals(data: &[u8]) -> Vec<u8> {
    let mut w = BitWriter::new();
    for &b in data {
        literal_short(&mut w, b);
    }
    single(&segment_compressed(&w.finish()))
}

/// A complete single-segment payload made of unencoded blocks.
pub fn compress_raw_blocks(data: &[u8]) -> Vec<u8> {
    let mut w = BitWriter::new();
    for chunk in data.chunks(MAX_RAW_BLOCK) {
        raw_block(&mut w, chunk);
    }
    single(&segment_compressed(&w.finish()))
}

/// A complete payload of unencoded blocks that stays inside the segment
/// maximum: one segment while `data` fits, otherwise a multipart payload of
/// 65 535 byte segments, the way a compliant compressor splits input too
/// large for one segment (3.1.9.1.2.1).
pub fn compress_raw_blocks_multipart(data: &[u8]) -> Vec<u8> {
    if data.len() <= MAX_SEGMENT_OUTPUT {
        return compress_raw_blocks(data);
    }
    let segments: Vec<Vec<u8>> = data
        .chunks(MAX_SEGMENT_OUTPUT)
        .map(|chunk| {
            let mut w = BitWriter::new();
            for block in chunk.chunks(MAX_RAW_BLOCK) {
                raw_block(&mut w, block);
            }
            segment_compressed(&w.finish())
        })
        .collect();
    multipart(&segments, data.len() as u32)
}

/// Greedy LZ77 over `data` alone: matches only point back into `data`, so a
/// fresh decoder context reproduces it exactly. Returns the token stream body
/// (without framing).
pub fn lz77_body(data: &[u8], max_distance: usize) -> Vec<u8> {
    const MIN_MATCH: usize = 3;
    let mut w = BitWriter::new();
    let mut i = 0;
    while i < data.len() {
        let mut best = (0usize, 0usize);
        if i + MIN_MATCH <= data.len() {
            let start = i.saturating_sub(max_distance);
            for j in (start..i).rev() {
                let mut len = 0;
                while i + len < data.len() && data[j + len] == data[i + len] {
                    len += 1;
                }
                if len > best.1 {
                    best = (i - j, len);
                }
                if len == data.len() - i {
                    break;
                }
            }
        }
        if best.1 >= MIN_MATCH {
            match_token(&mut w, best.0 as u32, best.1 as u32);
            i += best.1;
        } else {
            literal_short(&mut w, data[i]);
            i += 1;
        }
    }
    w.finish()
}

/// A complete single-segment LZ77 payload for `data`.
pub fn compress(data: &[u8]) -> Vec<u8> {
    single(&segment_compressed(&lz77_body(data, 4096)))
}

/// Deterministic pseudo-random bytes with runs and repeats, so LZ77 finds
/// matches the way it does on real RDPGFX traffic.
pub fn synthetic_stream(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut next = move || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as u32
    };
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        let r = next();
        match r % 4 {
            0 => {
                let run = 4 + (r >> 8) as usize % 32;
                let byte = (r >> 16) as u8;
                out.extend(std::iter::repeat_n(byte, run));
            }
            1 if out.len() > 64 => {
                let back = 1 + (r >> 8) as usize % 64;
                let run = 3 + (r >> 20) as usize % 24;
                let start = out.len() - back;
                for k in 0..run {
                    let b = out[start + k % back];
                    out.push(b);
                }
            }
            _ => out.push((r >> 8) as u8),
        }
    }
    out.truncate(len);
    out
}
