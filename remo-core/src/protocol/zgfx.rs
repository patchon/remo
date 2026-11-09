//! ZGFX (RDP8 Bulk Compression) decompressor.
//! Ported from grdp's `plugin/rdpgfx/zgfx.go` (nakagami/grdp).
//!
//! The history a payload is decoded against lasts the whole connection
//! (MS-RDPEGFX 3.1.9.1), so a payload this decoder cannot read whole leaves
//! it short of the server's, and every later back-reference reads the wrong
//! bytes. Such a payload is an error starting with [`STREAM_LOST`], and so
//! is every payload after it: what the session does then is the caller's,
//! and the browser's ends (CLAUDE.md, "Virtual channels"; audit 2026-10-22,
//! BUG-007 and DEC-REQ-004).

use crate::error::RdpError;

const HISTORY_SIZE: usize = 2_500_000;
/// Most uncompressed bytes one segment may produce (MS-RDPEGFX 3.1.9.1.2
/// compressor limits, "maximum number of uncompressed bytes in a single
/// segment: 65,535", and 3.1.9.1.2.4: "a single compressed segment MUST NOT
/// translate to more than 65,535 uncompressed bytes"). The match length
/// table stops at 32768...65535 for the same reason. Every path that
/// appends to a segment's output holds this bound: match, literal,
/// unencoded block and the copy of a segment without PACKET_COMPRESSED.
const MAX_SEGMENT_OUTPUT: usize = 65_535;
/// Most uncompressed bytes one multipart payload may produce. The segment
/// cap alone is not a payload cap: RDP_SEGMENTED_DATA (MS-RDPEGFX 2.2.5.1)
/// carries up to 65 535 segments, so 13 bytes per segment could still ask
/// for 4.29 GB from one PDU, and the uncompressedSize field that is meant
/// to bound the sum is a u32 the server chooses. 64 MiB holds an
/// uncompressed BGRA WIRE_TO_SURFACE_1 of a 5120x2880 surface (56 MiB) and
/// anything a codec-compressed frame decodes to, while a hostile header
/// can no longer name our allocation (CP-02).
const MAX_PAYLOAD_OUTPUT: usize = 64 * 1024 * 1024;

/// RDP8_BULK_ENCODED_DATA's compression type for RDP 8.0 bulk compression,
/// the only one RDPGFX carries (MS-RDPEGFX 2.2.5.3).
const PACKET_COMPR_TYPE_RDP8: u8 = 0x04;
/// RDP8_BULK_ENCODED_DATA's flag for a segment the token decoder reads; a
/// segment without it is its bytes as they are (MS-RDPEGFX 2.2.5.3).
const PACKET_COMPRESSED: u8 = 0x20;

/// What the text of every error [`ZgfxContext::decompress`] returns starts
/// with. The page reads it to say what happened (`explainFailure` in
/// `static/input.mjs`), so the words stay as they are.
pub const STREAM_LOST: &str = "ZGFX: the graphics stream cannot be decoded past this payload";

/// The error for a payload the history is lost at, saying why.
fn lost(why: impl std::fmt::Display) -> RdpError {
    RdpError::Protocol(format!("{STREAM_LOST}: {why}"))
}

// Token types
const TOKEN_LITERAL: u8 = 0;
const TOKEN_MATCH: u8 = 1;

#[derive(Copy, Clone, Default)]
struct TokenLutEntry {
    prefix_len: u8,
    value_bits: u8,
    token_type: u8,
    value_base: u32,
}

struct ZgfxTokenDef {
    prefix_len: u8,
    prefix_code: u16,
    value_bits: u8,
    token_type: u8,
    value_base: u32,
}

static TOKEN_TABLE: &[ZgfxTokenDef] = &[
    ZgfxTokenDef {
        prefix_len: 1,
        prefix_code: 0,
        value_bits: 8,
        token_type: TOKEN_LITERAL,
        value_base: 0,
    },
    ZgfxTokenDef {
        prefix_len: 5,
        prefix_code: 17,
        value_bits: 5,
        token_type: TOKEN_MATCH,
        value_base: 0,
    },
    ZgfxTokenDef {
        prefix_len: 5,
        prefix_code: 18,
        value_bits: 7,
        token_type: TOKEN_MATCH,
        value_base: 32,
    },
    ZgfxTokenDef {
        prefix_len: 5,
        prefix_code: 19,
        value_bits: 9,
        token_type: TOKEN_MATCH,
        value_base: 160,
    },
    ZgfxTokenDef {
        prefix_len: 5,
        prefix_code: 20,
        value_bits: 10,
        token_type: TOKEN_MATCH,
        value_base: 672,
    },
    ZgfxTokenDef {
        prefix_len: 5,
        prefix_code: 21,
        value_bits: 12,
        token_type: TOKEN_MATCH,
        value_base: 1696,
    },
    ZgfxTokenDef {
        prefix_len: 5,
        prefix_code: 24,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x00,
    },
    ZgfxTokenDef {
        prefix_len: 5,
        prefix_code: 25,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x01,
    },
    ZgfxTokenDef {
        prefix_len: 6,
        prefix_code: 44,
        value_bits: 14,
        token_type: TOKEN_MATCH,
        value_base: 5792,
    },
    ZgfxTokenDef {
        prefix_len: 6,
        prefix_code: 45,
        value_bits: 15,
        token_type: TOKEN_MATCH,
        value_base: 22176,
    },
    ZgfxTokenDef {
        prefix_len: 6,
        prefix_code: 52,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x02,
    },
    ZgfxTokenDef {
        prefix_len: 6,
        prefix_code: 53,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x03,
    },
    ZgfxTokenDef {
        prefix_len: 6,
        prefix_code: 54,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0xFF,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 92,
        value_bits: 18,
        token_type: TOKEN_MATCH,
        value_base: 54944,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 93,
        value_bits: 20,
        token_type: TOKEN_MATCH,
        value_base: 317088,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 110,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x04,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 111,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x05,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 112,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x06,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 113,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x07,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 114,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x08,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 115,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x09,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 116,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x0A,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 117,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x0B,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 118,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x3A,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 119,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x3B,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 120,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x3C,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 121,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x3D,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 122,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x3E,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 123,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x3F,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 124,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x40,
    },
    ZgfxTokenDef {
        prefix_len: 7,
        prefix_code: 125,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x80,
    },
    ZgfxTokenDef {
        prefix_len: 8,
        prefix_code: 188,
        value_bits: 20,
        token_type: TOKEN_MATCH,
        value_base: 1365664,
    },
    ZgfxTokenDef {
        prefix_len: 8,
        prefix_code: 189,
        value_bits: 21,
        token_type: TOKEN_MATCH,
        value_base: 2414240,
    },
    ZgfxTokenDef {
        prefix_len: 8,
        prefix_code: 252,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x0C,
    },
    ZgfxTokenDef {
        prefix_len: 8,
        prefix_code: 253,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x38,
    },
    ZgfxTokenDef {
        prefix_len: 8,
        prefix_code: 254,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x39,
    },
    ZgfxTokenDef {
        prefix_len: 8,
        prefix_code: 255,
        value_bits: 0,
        token_type: TOKEN_LITERAL,
        value_base: 0x66,
    },
    ZgfxTokenDef {
        prefix_len: 9,
        prefix_code: 380,
        value_bits: 22,
        token_type: TOKEN_MATCH,
        value_base: 4511392,
    },
    ZgfxTokenDef {
        prefix_len: 9,
        prefix_code: 381,
        value_bits: 23,
        token_type: TOKEN_MATCH,
        value_base: 8705696,
    },
    ZgfxTokenDef {
        prefix_len: 9,
        prefix_code: 382,
        value_bits: 24,
        token_type: TOKEN_MATCH,
        value_base: 17094304,
    },
];

fn build_lut() -> Box<[TokenLutEntry; 512]> {
    let mut lut = Box::new([TokenLutEntry::default(); 512]);
    for t in TOKEN_TABLE {
        let shift = 9u32 - u32::from(t.prefix_len);
        let base = u32::from(t.prefix_code) << shift;
        let span = 1u32 << shift;
        for j in 0..span {
            let idx = (base | j) as usize;
            if idx < 512 && lut[idx].prefix_len == 0 {
                lut[idx] = TokenLutEntry {
                    prefix_len: t.prefix_len,
                    value_bits: t.value_bits,
                    token_type: t.token_type,
                    value_base: t.value_base,
                };
            }
        }
    }
    lut
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_pos: u8, // bits remaining in current byte (8..1)
    bits_remaining: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        if data.len() < 2 {
            return BitReader {
                data: &[],
                byte_pos: 0,
                bit_pos: 8,
                bits_remaining: 0,
            };
        }
        let padding_bits = u32::from(data[data.len() - 1]);
        // The bit count is a u32: a segment long enough to overflow it is not
        // one this decoder could hold anyway, and saturating leaves the
        // reader with more bits than it has data, which every read checks.
        let total_bits = u32::try_from(data.len() - 1)
            .unwrap_or(u32::MAX)
            .saturating_mul(8);
        let bits_remaining = total_bits.saturating_sub(padding_bits);
        BitReader {
            data: &data[..data.len() - 1],
            byte_pos: 0,
            bit_pos: 8,
            bits_remaining,
        }
    }

    fn has_bits_remaining(&self) -> bool {
        self.bits_remaining > 0
    }

    /// Peek up to 9 bits MSB-first. Returns (val, avail) where avail is clamped to bits_remaining.
    fn peek9(&self) -> (u32, u8) {
        if self.byte_pos >= self.data.len() {
            return (0, 0);
        }
        let mask = (1u32 << self.bit_pos) - 1;
        let mut bits = u32::from(self.data[self.byte_pos]) & mask;
        let mut avail = self.bit_pos;
        let mut idx = self.byte_pos + 1;
        while avail < 9 && idx < self.data.len() {
            bits = (bits << 8) | u32::from(self.data[idx]);
            avail += 8;
            idx += 1;
        }
        let val = if avail >= 9 {
            let v = (bits >> (u32::from(avail) - 9)) & 0x1FF;
            avail = 9;
            v
        } else if avail > 0 {
            bits << (9 - avail)
        } else {
            0
        };
        // What is left in the segment caps what the peek can offer; avail is
        // at most 9, so the conversion only ever narrows a smaller number.
        avail = avail.min(u8::try_from(self.bits_remaining).unwrap_or(u8::MAX));
        (val, avail)
    }

    fn consume_bits(&mut self, n: u8) {
        // Never consume past the end of the segment; `n` is a prefix or value
        // width, so it is small and the saturation below cannot bite.
        let n = n.min(u8::try_from(self.bits_remaining).unwrap_or(u8::MAX));
        self.bits_remaining -= u32::from(n);
        let mut n = n;
        while n >= self.bit_pos {
            n -= self.bit_pos;
            self.byte_pos += 1;
            self.bit_pos = 8;
        }
        // The loop leaves `n < bit_pos`, so the position never lands on a
        // byte's end here and `bit_pos` stays in 1..=8.
        self.bit_pos -= n;
    }

    fn get_bit(&mut self) -> u32 {
        if self.byte_pos >= self.data.len() {
            return 0;
        }
        self.bit_pos -= 1;
        let bit = u32::from((self.data[self.byte_pos] >> self.bit_pos) & 1);
        if self.bit_pos == 0 {
            self.byte_pos += 1;
            self.bit_pos = 8;
        }
        bit
    }

    /// Read `n` bits MSB-first, at most as many per step as the current byte
    /// still holds. This is [`Self::get_bit`] `n` times with the same result
    /// and the same end state, including past the end of the segment, where
    /// the missing bits read as zero and the position does not move.
    ///
    /// Taking a byte's worth at a time rather than a bit at a time is what
    /// makes it worth writing out: the common literal token is a 1-bit prefix
    /// followed by an 8-bit value, so `n` is 8 while `bit_pos` is 7, which
    /// used to miss the single-byte fast path and fall into eight rounds of
    /// `get_bit`, one bounds check each. Match distances ask for up to 20 bits
    /// and missed it always.
    fn get_bits(&mut self, n: u8) -> u32 {
        let mut result = 0u32;
        let mut left = n;
        while left > 0 {
            if self.byte_pos >= self.data.len() {
                // Out of data: `get_bit` yields zeros without advancing, so
                // the bits already read keep shifting up and the rest are 0.
                return result.checked_shl(u32::from(left)).unwrap_or(0);
            }
            // `bit_pos` is 1..=8 everywhere in this reader, so `take` is at
            // least 1 and the loop cannot spin.
            debug_assert!((1..=8).contains(&self.bit_pos));
            let take = left.min(self.bit_pos);
            self.bit_pos -= take;
            let chunk = (u32::from(self.data[self.byte_pos]) >> self.bit_pos) & ((1 << take) - 1);
            result = (result << take) | chunk;
            left -= take;
            if self.bit_pos == 0 {
                self.byte_pos += 1;
                self.bit_pos = 8;
            }
        }
        result
    }
}

/// The decompressor's persistent state: the 2.5 MB history window matches are
/// copied from, and the prebuilt token lookup table.
///
/// ZGFX matches can reach back into bytes from *earlier* PDUs, so one context
/// belongs to one channel for the whole session. Creating a fresh one
/// part-way through, or sharing one between channels, makes every
/// back-reference resolve against the wrong bytes and the output is garbage
/// rather than an error.
pub struct ZgfxContext {
    history: Vec<u8>,
    history_idx: usize,
    lut: Box<[TokenLutEntry; 512]>,
    /// A payload could not be read whole, so the history is no longer the
    /// server's and nothing after it can be decoded.
    lost: bool,
}

impl Default for ZgfxContext {
    fn default() -> Self {
        Self::new()
    }
}

impl ZgfxContext {
    /// A context with a zeroed history window and the token table built.
    /// Allocates the full history up front — 2.5 MB — so decompression never
    /// grows it later.
    pub fn new() -> Self {
        ZgfxContext {
            history: vec![0u8; HISTORY_SIZE],
            history_idx: 0,
            lut: build_lut(),
            lost: false,
        }
    }

    /// Append `data` to the circular history window, which is what later
    /// back-references match against.
    ///
    /// Uncompressed ZGFX segments still have to go through here: the history
    /// is shared between compressed and uncompressed data, so skipping this
    /// for a segment that needed no decompression desynchronises every match
    /// that follows.
    pub(crate) fn history_write(&mut self, data: &[u8]) {
        let n = data.len();
        if n == 0 {
            return;
        }
        if n >= HISTORY_SIZE {
            let start = n - HISTORY_SIZE;
            self.history.copy_from_slice(&data[start..]);
            self.history_idx = 0;
            return;
        }
        let end = self.history_idx + n;
        if end <= HISTORY_SIZE {
            self.history[self.history_idx..end].copy_from_slice(data);
            self.history_idx = end;
            if self.history_idx == HISTORY_SIZE {
                self.history_idx = 0;
            }
        } else {
            let first = HISTORY_SIZE - self.history_idx;
            self.history[self.history_idx..].copy_from_slice(&data[..first]);
            self.history[..n - first].copy_from_slice(&data[first..]);
            self.history_idx = n - first;
        }
    }

    fn output_literal(&mut self, b: u8, out: &mut Vec<u8>) {
        self.history[self.history_idx] = b;
        self.history_idx += 1;
        if self.history_idx == HISTORY_SIZE {
            self.history_idx = 0;
        }
        out.push(b);
    }

    /// Copy `count` bytes starting `distance` bytes back in the history
    /// (MS-RDPEGFX 3.1.9.1.2 (maximum match distance 2,500,000) and
    /// 3.1.9.1.2.4 (match token table)). Loses the stream when the token
    /// cannot refer into the 2 500 000 byte ring at all; the ring subtraction below is
    /// only defined for `distance <= HISTORY_SIZE`, while `TOKEN_TABLE`
    /// continues past that limit (largest token prefix 382, base
    /// 17 094 304, as in the sample decoder table of 4.2.1.2), so a stream
    /// can name a distance the ring cannot hold (CP-01). Also loses it
    /// when the copy would take the segment past `MAX_SEGMENT_OUTPUT`:
    /// `count` is attacker-controlled and the only token that produces more
    /// bytes than it consumes, so without this bound a few bytes of stream
    /// could demand any allocation (CP-02).
    fn output_match(
        &mut self,
        distance: usize,
        count: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), RdpError> {
        if distance > HISTORY_SIZE {
            return Err(lost(format_args!(
                "match distance {distance} exceeds the {HISTORY_SIZE} byte history"
            )));
        }
        if distance == 0 || count == 0 {
            return Ok(());
        }
        let base = out.len();
        if base.saturating_add(count) > MAX_SEGMENT_OUTPUT {
            return Err(lost(format_args!(
                "match length {count} at output offset {base} exceeds the \
                 {MAX_SEGMENT_OUTPUT} byte segment limit"
            )));
        }
        out.resize(base + count, 0);

        let src_idx = if self.history_idx >= distance {
            self.history_idx - distance
        } else {
            HISTORY_SIZE + self.history_idx - distance
        };

        if count <= distance {
            let end = src_idx + count;
            if end <= HISTORY_SIZE {
                out[base..base + count].copy_from_slice(&self.history[src_idx..end]);
            } else {
                let first = HISTORY_SIZE - src_idx;
                out[base..base + first].copy_from_slice(&self.history[src_idx..]);
                out[base + first..base + count].copy_from_slice(&self.history[..count - first]);
            }
        } else {
            let end = src_idx + distance;
            if end <= HISTORY_SIZE {
                out[base..base + distance].copy_from_slice(&self.history[src_idx..end]);
            } else {
                let first = HISTORY_SIZE - src_idx;
                out[base..base + first].copy_from_slice(&self.history[src_idx..]);
                out[base + first..base + distance]
                    .copy_from_slice(&self.history[..distance - first]);
            }
            for i in distance..count {
                out[base + i] = out[base + i - distance];
            }
        }

        self.history_write(&out[base..base + count]);
        Ok(())
    }

    /// Decode the match length that follows a match token (MS-RDPEGFX
    /// 3.1.9.1.2.4): `0` is length 3, otherwise `k-1` ones and a zero
    /// announce `k` value bits and a base of `2^k`. The table ends at
    /// `k = 15` (lengths 32768...65535) because a segment never decodes to
    /// more than `MAX_SEGMENT_OUTPUT` bytes, so a longer run of ones is not
    /// a length at all and yields `None` rather than a doubling `count`
    /// that only the stream length would bound (CP-02).
    ///
    /// A count the segment ends inside is `None` too: the bits after
    /// `bits_remaining` are padding, not the count (CH-35).
    fn decode_match_count(&self, br: &mut BitReader) -> Option<usize> {
        let next_bit = |br: &mut BitReader| {
            if br.bits_remaining == 0 {
                return None;
            }
            br.bits_remaining -= 1;
            Some(br.get_bit())
        };
        if next_bit(br)? == 0 {
            return Some(3);
        }

        let mut count: usize = 4;
        let mut extra: u8 = 2;

        while next_bit(br)? == 1 {
            count <<= 1;
            if count > MAX_SEGMENT_OUTPUT {
                return None;
            }
            extra += 1;
        }

        if br.bits_remaining < u32::from(extra) {
            return None;
        }
        count += br.get_bits(extra) as usize;
        br.bits_remaining = br.bits_remaining.saturating_sub(u32::from(extra));
        Some(count)
    }

    /// Decode one compressed segment's token stream (MS-RDPEGFX 3.1.9.1.2.4).
    /// The segment never yields more than `MAX_SEGMENT_OUTPUT` bytes: the
    /// stream is attacker-controlled, so every token that appends is bounded,
    /// not just the match token, and the first one that would cross the
    /// limit loses the stream (CP-02), as does a stream that ends inside a
    /// token. The same bound sizes the buffer, since
    /// `data` is a whole PDU and tripling its length would let a large
    /// segment name a much larger allocation than it can ever fill.
    fn decompress_raw(&mut self, data: &[u8]) -> Result<Vec<u8>, RdpError> {
        // The last byte counts the unused bits of the one before it, so it
        // can name no more bits than the segment holds.
        let Some((&padding, stream)) = data.split_last() else {
            return Err(lost("a compressed segment without its padding byte"));
        };
        if usize::from(padding) > stream.len().saturating_mul(8) {
            return Err(lost(format_args!(
                "a padding byte of {padding} unused bits in a stream of {} bytes",
                stream.len()
            )));
        }
        let mut br = BitReader::new(data);
        let mut out = Vec::with_capacity(data.len().saturating_mul(3).min(MAX_SEGMENT_OUTPUT));

        while br.has_bits_remaining() {
            if out.len() >= MAX_SEGMENT_OUTPUT {
                return Err(lost(format_args!(
                    "tokens left after the {MAX_SEGMENT_OUTPUT} byte segment limit"
                )));
            }
            let (val, avail) = br.peek9();
            let e = self.lut[val as usize];
            if avail == 0 || e.prefix_len == 0 || avail < e.prefix_len {
                return Err(lost(format_args!(
                    "{} bits at output offset {} are no token",
                    br.bits_remaining,
                    out.len()
                )));
            }

            br.consume_bits(e.prefix_len);

            if e.token_type == TOKEN_LITERAL {
                if br.bits_remaining < u32::from(e.value_bits) {
                    return Err(lost("the stream ends inside a literal"));
                }
                let value = e.value_base + br.get_bits(e.value_bits);
                br.bits_remaining = br.bits_remaining.saturating_sub(u32::from(e.value_bits));
                // A literal token decodes to one byte (MS-RDPEGFX 3.1.8.1);
                // anything else means the table and the stream disagree.
                let Ok(literal) = u8::try_from(value) else {
                    return Err(lost(format_args!("a literal of value {value}")));
                };
                self.output_literal(literal, &mut out);
            } else {
                if br.bits_remaining < u32::from(e.value_bits) {
                    return Err(lost("the stream ends inside a match distance"));
                }
                let distance = (e.value_base + br.get_bits(e.value_bits)) as usize;
                br.bits_remaining = br.bits_remaining.saturating_sub(u32::from(e.value_bits));

                if distance != 0 {
                    let Some(count) = self.decode_match_count(&mut br) else {
                        return Err(lost(
                            "a match length runs past the length table or the segment",
                        ));
                    };
                    self.output_match(distance, count, &mut out)?;
                } else {
                    // Raw unencoded block
                    if br.bits_remaining < 15 {
                        return Err(lost("the stream ends inside an unencoded block's count"));
                    }
                    let raw_count = br.get_bits(15) as usize;
                    br.bits_remaining = br.bits_remaining.saturating_sub(15);
                    // Byte-align
                    if br.bit_pos < 8 {
                        br.bits_remaining = br.bits_remaining.saturating_sub(u32::from(br.bit_pos));
                        br.byte_pos += 1;
                        br.bit_pos = 8;
                    }
                    if out.len() + raw_count > MAX_SEGMENT_OUTPUT {
                        return Err(lost(format_args!(
                            "unencoded block of {raw_count} bytes at output offset {} \
                             exceeds the {MAX_SEGMENT_OUTPUT} byte segment limit",
                            out.len()
                        )));
                    }
                    let raw_bits = u32::try_from(raw_count)
                        .unwrap_or(u32::MAX)
                        .saturating_mul(8);
                    if br.byte_pos + raw_count > br.data.len() || raw_bits > br.bits_remaining {
                        return Err(lost(format_args!(
                            "unencoded block of {raw_count} bytes runs past the segment"
                        )));
                    }
                    let raw = br.data[br.byte_pos..br.byte_pos + raw_count].to_vec();
                    br.byte_pos += raw_count;
                    br.bits_remaining = br.bits_remaining.saturating_sub(raw_bits);
                    self.history_write(&raw);
                    out.extend_from_slice(&raw);
                }
            }
        }

        Ok(out)
    }
    fn decompress_segment(&mut self, seg: &[u8]) -> Result<Vec<u8>, RdpError> {
        let Some((&header, payload)) = seg.split_first() else {
            return Err(lost("a segment without its header byte"));
        };
        // RDP8_BULK_ENCODED_DATA (MS-RDPEGFX 2.2.5.3): the low four bits are
        // the compression type, which MUST be PACKET_COMPR_TYPE_RDP8, and the
        // high four the flags (PACKET_COMPRESSED). FreeRDP's compressor,
        // gnome-remote-desktop's, writes 0x04 on every segment.
        let kind = header & 0x0F;
        if kind != PACKET_COMPR_TYPE_RDP8 {
            return Err(lost(format_args!(
                "a segment of compression type 0x{kind:02X}, not RDP8's 0x04"
            )));
        }
        if header & PACKET_COMPRESSED != 0 {
            self.decompress_raw(payload)
        } else {
            // A segment without PACKET_COMPRESSED is copied through, and the
            // 65 535 byte segment maximum of 3.1.9.1.2 binds it too (CP-02).
            // A longer one is refused whole rather than cut: the server's
            // history holds all of it.
            if payload.len() > MAX_SEGMENT_OUTPUT {
                return Err(lost(format_args!(
                    "uncompressed segment of {} bytes exceeds the {MAX_SEGMENT_OUTPUT} byte \
                     segment limit",
                    payload.len()
                )));
            }
            self.history_write(payload);
            Ok(payload.to_vec())
        }
    }

    /// Walk the segment table of an RDP_SEGMENTED_DATA multipart payload
    /// (MS-RDPEGFX 2.2.5.1, whose segmentArray holds RDP_DATA_SEGMENT
    /// structures, 2.2.5.2) and concatenate the segments. The header's
    /// uncompressedSize is the sum the server promised, so a walk that
    /// would carry the output past it, or ends short of it, loses the
    /// stream; the field itself is held to `MAX_PAYLOAD_OUTPUT` first, since
    /// the server picks both numbers (CP-02).
    fn decompress_multipart(&mut self, data: &[u8]) -> Result<Vec<u8>, RdpError> {
        let Some(header) = data.get(..6) else {
            return Err(lost(format_args!(
                "a multipart header of {} bytes, short of 6",
                data.len()
            )));
        };
        let seg_count = u16::from_le_bytes([header[0], header[1]]) as usize;
        let uncomp_size = u32::from_le_bytes([header[2], header[3], header[4], header[5]]) as usize;
        if uncomp_size > MAX_PAYLOAD_OUTPUT {
            return Err(lost(format_args!(
                "multipart uncompressedSize {uncomp_size} exceeds the {MAX_PAYLOAD_OUTPUT} byte \
                 payload budget"
            )));
        }
        // `offset <= data.len()` holds throughout, so every comparison is a
        // subtraction from what is left: `offset + seg_size` with a
        // segmentSize near u32::MAX wraps on wasm32 (CH-1).
        let mut offset = 6;
        let mut result = Vec::new();
        for index in 0..seg_count {
            let Some(size_field) = data.get(offset..offset + 4) else {
                return Err(lost(format_args!(
                    "multipart payload ends after {index} of {seg_count} segments"
                )));
            };
            let seg_size =
                u32::from_le_bytes([size_field[0], size_field[1], size_field[2], size_field[3]])
                    as usize;
            offset += 4;
            let left = data.len() - offset;
            if seg_size > left {
                return Err(lost(format_args!(
                    "multipart segment {index} of {seg_size} bytes runs past the {left} bytes left"
                )));
            }
            let decompressed = self.decompress_segment(&data[offset..offset + seg_size])?;
            offset += seg_size;
            if result.len() + decompressed.len() > uncomp_size {
                return Err(lost(format_args!(
                    "multipart segment of {} bytes at output offset {} exceeds \
                     uncompressedSize {uncomp_size}",
                    decompressed.len(),
                    result.len()
                )));
            }
            result.extend_from_slice(&decompressed);
        }
        if result.len() != uncomp_size {
            return Err(lost(format_args!(
                "multipart payload decoded to {} bytes, not its uncompressedSize {uncomp_size}",
                result.len()
            )));
        }
        Ok(result)
    }

    /// Lose the stream for a reason found outside the decoder, such as a
    /// payload that never reached it, and return the error saying why.
    /// Every later [`decompress`](Self::decompress) is refused as after a
    /// payload the decoder could not read.
    pub(crate) fn lose(&mut self, why: &str) -> RdpError {
        self.lost = true;
        lost(why)
    }

    /// Decompress a full ZGFX payload (including the descriptor byte):
    /// at most `MAX_SEGMENT_OUTPUT` bytes for a single segment, and exactly
    /// the header's uncompressedSize, itself capped at `MAX_PAYLOAD_OUTPUT`,
    /// for a multipart payload. An empty payload carries nothing and decodes
    /// to nothing.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`], its text starting with [`STREAM_LOST`], for a
    /// payload that cannot be read whole: a descriptor that is neither
    /// single nor multipart, a segment cut short or naming more than the
    /// spec allows, or a multipart payload whose segments do not add up to
    /// its uncompressedSize. The history is then short of the server's, so
    /// every later call returns the same error, whatever it is given.
    pub fn decompress(&mut self, data: &[u8]) -> Result<Vec<u8>, RdpError> {
        if self.lost {
            return Err(lost("an earlier payload was lost, and the history with it"));
        }
        let Some((&descriptor, rest)) = data.split_first() else {
            return Ok(Vec::new());
        };
        let decoded = match descriptor {
            0xE0 => self.decompress_segment(rest),
            0xE1 => self.decompress_multipart(rest),
            // 2.2.5.1: the descriptor MUST be one of the two, so anything
            // else is not RDPGFX data and is refused rather than read as
            // plaintext PDUs (CH-37).
            _ => Err(lost(format_args!(
                "descriptor 0x{descriptor:02X} is neither single (0xE0) nor multipart (0xE1)"
            ))),
        };
        self.lost = decoded.is_err();
        decoded
    }
}

#[cfg(test)]
#[path = "../../tests/core_codecs_support/zgfx_encode.rs"]
mod zgfx_encode;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_log;

    use super::zgfx_encode as enc;

    /// Body bytes (with the trailing padding count) of one token stream.
    fn body(build: impl FnOnce(&mut enc::BitWriter)) -> Vec<u8> {
        let mut w = enc::BitWriter::new();
        build(&mut w);
        w.finish()
    }

    /// The decoder refused `got` as a lost stream (DEC-REQ-004): a protocol
    /// error whose text starts with `STREAM_LOST` and names `says`.
    #[track_caller]
    fn assert_lost<T: std::fmt::Debug>(got: Result<T, RdpError>, says: &str) {
        match got {
            Err(RdpError::Protocol(text)) => {
                assert!(text.starts_with(STREAM_LOST), "{text}");
                assert!(text.contains(says), "{text:?} does not say {says:?}");
            }
            other => panic!("not a lost stream: {other:?}"),
        }
    }

    #[test]
    fn test_caps_confirm_decompress() {
        let input = [
            0xE0u8, 0x24, 0x09, 0xE3, 0x18, 0x0A, 0x44, 0x8C, 0xF1, 0xE9, 0x8D, 0xD1, 0x43, 0x4C,
            0x63, 0x00, 0x05,
        ];
        let mut ctx = ZgfxContext::new();
        let result = ctx.decompress(&input).unwrap();
        assert_eq!(result[0], 0x13);
        assert_eq!(result[1], 0x00);
    }

    #[test]
    fn caps_confirm_decodes_to_the_full_pdu() {
        // RDPGFX_CAPS_CONFIRM_PDU (MS-RDPEGFX 2.2.2.19): header cmdId 0x13,
        // flags 0, pduLength 20; capsSet version 0x000A0701 (CAPVERSION_107),
        // capsDataLength 4, flags 0x00000002.
        let input = [
            0xE0u8, 0x24, 0x09, 0xE3, 0x18, 0x0A, 0x44, 0x8C, 0xF1, 0xE9, 0x8D, 0xD1, 0x43, 0x4C,
            0x63, 0x00, 0x05,
        ];
        let out = ZgfxContext::default().decompress(&input).unwrap();
        assert_eq!(
            out,
            [
                0x13, 0x00, 0x00, 0x00, 0x14, 0x00, 0x00, 0x00, 0x01, 0x07, 0x0A, 0x00, 0x04, 0x00,
                0x00, 0x00, 0x02, 0x00, 0x00, 0x00
            ]
        );
    }

    #[test]
    fn lut_maps_every_token_and_leaves_the_spec_gaps() {
        let lut = build_lut();
        for t in TOKEN_TABLE {
            let idx = (t.prefix_code as usize) << (9 - t.prefix_len as usize);
            let e = lut[idx];
            assert_eq!(e.prefix_len, t.prefix_len, "code {}", t.prefix_code);
            assert_eq!(e.value_bits, t.value_bits);
            assert_eq!(e.token_type, t.token_type);
            assert_eq!(e.value_base, t.value_base);
        }
        for (idx, e) in lut.iter().enumerate() {
            // 1_0000_xxxx (5-bit code 16) and 1_0111_1111 are not in the table.
            let gap = (256..272).contains(&idx) || idx == 383;
            assert_eq!(e.prefix_len == 0, gap, "index {idx:#b}");
        }
        assert!(lut[..256].iter().all(|e| e.prefix_len == 1));
    }

    #[test]
    fn bit_reader_needs_two_bytes() {
        for data in [&[][..], &[0xFF][..]] {
            let br = BitReader::new(data);
            assert!(!br.has_bits_remaining());
            assert_eq!(br.peek9(), (0, 0));
        }
    }

    #[test]
    fn bit_reader_honours_the_padding_byte() {
        let br = BitReader::new(&[0xFF, 0x00]);
        assert_eq!(br.bits_remaining, 8);
        assert_eq!(br.peek9(), (0x1FE, 8));

        let br = BitReader::new(&[0xFF, 0x03]);
        assert_eq!(br.bits_remaining, 5);
        assert_eq!(br.peek9(), (0x1FE, 5));

        let br = BitReader::new(&[0xFF, 0xFF, 200]);
        assert_eq!(br.bits_remaining, 0);
        assert!(!br.has_bits_remaining());
    }

    #[test]
    fn bit_reader_peeks_across_bytes_and_consumes() {
        let mut br = BitReader::new(&[0b1010_1010, 0b1100_0000, 0]);
        assert_eq!(br.peek9(), (0b1_0101_0101, 9));
        br.consume_bits(9);
        assert_eq!((br.byte_pos, br.bit_pos, br.bits_remaining), (1, 7, 7));
        assert_eq!(br.peek9(), (0b100_0000 << 2, 7));
        br.consume_bits(7);
        assert_eq!((br.byte_pos, br.bit_pos, br.bits_remaining), (2, 8, 0));
        assert_eq!(br.peek9(), (0, 0));
        // Consuming past the end clamps to what is left.
        br.consume_bits(5);
        assert_eq!(br.bits_remaining, 0);
    }

    #[test]
    fn bit_reader_get_bits_fast_and_slow_paths() {
        let mut br = BitReader::new(&[0b1011_0011, 0b0110_1111, 0]);
        assert_eq!(br.get_bits(0), 0);
        assert_eq!(br.get_bits(3), 0b101); // within the first byte
        assert_eq!(br.get_bits(5), 0b1_0011); // exactly to the byte end
        assert_eq!((br.byte_pos, br.bit_pos), (1, 8));
        br.bit_pos = 3;
        br.byte_pos = 0;
        assert_eq!(br.get_bits(6), 0b011_011); // crosses the boundary
        assert_eq!((br.byte_pos, br.bit_pos), (1, 5));
        assert_eq!(br.get_bits(5), 0b0_1111);
        // Past the end every bit reads as 0.
        assert_eq!(br.get_bit(), 0);
        assert_eq!(br.get_bits(4), 0);
    }

    #[test]
    fn bit_reader_get_bits_is_get_bit_repeated() {
        // `get_bits` takes a byte's worth at a time rather than a bit at a
        // time, which is only allowed if it is indistinguishable from the
        // loop it replaces -- in the value it returns and in where it leaves
        // the reader, including the case that runs out of data halfway, where
        // the bits already read keep shifting up and the position stops.
        // The state space is small enough to check all of it.
        let bytes = [0b1011_0011u8, 0b0110_1111, 0];
        for byte_pos in 0..=2usize {
            for bit_pos in 1..=8u8 {
                for n in 0..=20u8 {
                    let mut fast = BitReader::new(&bytes);
                    fast.byte_pos = byte_pos;
                    fast.bit_pos = bit_pos;
                    let mut slow = BitReader::new(&bytes);
                    slow.byte_pos = byte_pos;
                    slow.bit_pos = bit_pos;

                    let got = fast.get_bits(n);
                    let mut want = 0u32;
                    for _ in 0..n {
                        want = (want << 1) | slow.get_bit();
                    }
                    let at = format!("at ({byte_pos}, {bit_pos}) reading {n}");
                    assert_eq!(got, want, "{at}");
                    assert_eq!(fast.byte_pos, slow.byte_pos, "{at}: byte_pos");
                    assert_eq!(fast.bit_pos, slow.bit_pos, "{at}: bit_pos");
                }
            }
        }
    }

    #[test]
    fn history_write_appends_and_wraps() {
        let mut ctx = ZgfxContext::new();
        ctx.history_write(&[]);
        assert_eq!(ctx.history_idx, 0);
        ctx.history_write(&[1, 2, 3]);
        assert_eq!(ctx.history_idx, 3);
        assert_eq!(&ctx.history[..3], &[1, 2, 3]);

        // Filling exactly to the end wraps the index to zero.
        ctx.history_idx = HISTORY_SIZE - 2;
        ctx.history_write(&[7, 8]);
        assert_eq!(ctx.history_idx, 0);
        assert_eq!(&ctx.history[HISTORY_SIZE - 2..], &[7, 8]);

        // Crossing the end splits the write.
        ctx.history_idx = HISTORY_SIZE - 1;
        ctx.history_write(&[9, 10, 11]);
        assert_eq!(ctx.history_idx, 2);
        assert_eq!(ctx.history[HISTORY_SIZE - 1], 9);
        assert_eq!(&ctx.history[..2], &[10, 11]);
    }

    #[test]
    fn history_write_of_a_full_ring_keeps_the_tail() {
        let mut ctx = ZgfxContext::new();
        ctx.history_idx = 17;
        let data: Vec<u8> = (0..HISTORY_SIZE + 5).map(|i| (i % 251) as u8).collect();
        ctx.history_write(&data);
        assert_eq!(ctx.history_idx, 0);
        assert_eq!(&ctx.history[..], &data[5..]);

        let exact = vec![0xABu8; HISTORY_SIZE];
        ctx.history_idx = 3;
        ctx.history_write(&exact);
        assert_eq!(ctx.history_idx, 0);
        assert!(ctx.history.iter().all(|&b| b == 0xAB));
    }

    #[test]
    fn output_literal_wraps_the_history_index() {
        let mut ctx = ZgfxContext::new();
        let mut out = Vec::new();
        ctx.history_idx = HISTORY_SIZE - 1;
        ctx.output_literal(0x5A, &mut out);
        assert_eq!(out, [0x5A]);
        assert_eq!(ctx.history[HISTORY_SIZE - 1], 0x5A);
        assert_eq!(ctx.history_idx, 0);
    }

    #[test]
    fn output_match_copies_and_overlaps() {
        let mut ctx = ZgfxContext::new();
        let mut out = Vec::new();
        ctx.history_write(b"abcd");

        ctx.output_match(0, 3, &mut out).unwrap();
        ctx.output_match(3, 0, &mut out).unwrap();
        assert!(out.is_empty());

        // count <= distance: a plain copy.
        ctx.output_match(4, 4, &mut out).unwrap();
        assert_eq!(out, b"abcd");
        // count > distance: the run repeats itself.
        ctx.output_match(2, 5, &mut out).unwrap();
        assert_eq!(out, b"abcdcdcdc");
        assert_eq!(&ctx.history[..13], b"abcdabcdcdcdc");
        assert_eq!(ctx.history_idx, 13);
    }

    #[test]
    fn output_match_rejects_a_distance_beyond_the_history() {
        // CP-01: the largest MATCH token can name a distance past the ring;
        // the copy must refuse it instead of underflowing the source index.
        let mut ctx = ZgfxContext::new();
        ctx.history_write(b"abcd");
        let mut out = Vec::new();
        ctx.output_match(HISTORY_SIZE, 2, &mut out).unwrap();
        assert_eq!(out, [0, 0]);
        assert_lost(
            ctx.output_match(HISTORY_SIZE + 1, 2, &mut out),
            "match distance 2500001",
        );
        assert_lost(
            ctx.output_match(17_094_304, 3, &mut out),
            "the 2500000 byte history",
        );
        assert_eq!(out, [0, 0]);
        assert_eq!(ctx.history_idx, 6);
    }

    #[test]
    fn decompress_raw_refuses_a_match_beyond_the_history() {
        // Literal 'a', then MATCH token 382 (24 value bits, base 17 094 304),
        // then a literal 'b' that must not be reached.
        let mut ctx = ZgfxContext::new();
        let data = body(|w| {
            enc::literal(w, b'a');
            w.push(382, 9);
            w.push(0, 24);
            enc::match_count(w, 3);
            enc::literal(w, b'b');
        });
        assert_lost(ctx.decompress_raw(&data), "match distance 17094304");
        assert_eq!(ctx.history_idx, 1);
    }

    #[test]
    fn output_match_rejects_a_run_past_the_segment_limit() {
        // CP-02: a length may not carry the segment past 65 535 bytes
        // (MS-RDPEGFX 3.1.9.1.2.4); the copy is refused before it resizes.
        let mut ctx = ZgfxContext::new();
        ctx.history_write(b"ab");
        let mut out = Vec::new();
        ctx.output_match(2, MAX_SEGMENT_OUTPUT, &mut out).unwrap();
        assert_eq!(out.len(), MAX_SEGMENT_OUTPUT);
        assert_lost(ctx.output_match(2, 1, &mut out), "65535");
        assert_eq!(out.len(), MAX_SEGMENT_OUTPUT);
        let mut out = vec![0u8; 10];
        assert_lost(
            ctx.output_match(2, MAX_SEGMENT_OUTPUT - 9, &mut out),
            "match length 65526 at output offset 10",
        );
        assert_lost(ctx.output_match(1, 4 << 27, &mut out), "65535");
        assert_eq!(out.len(), 10);
    }

    #[test]
    fn decompress_raw_refuses_a_run_past_the_segment_limit() {
        // Literal, then distance 1 with 28 ones in the length prefix
        // (count would be 4 << 27), then a literal that must not be reached.
        let mut ctx = ZgfxContext::new();
        let data = body(|w| {
            enc::literal(w, b'a');
            enc::match_token(w, 1, 3);
            w.push(17, 5);
            w.push(1, 5);
            for _ in 0..28 {
                w.push(1, 1);
            }
            w.push(0, 1);
            w.push(0, 30);
            enc::literal(w, b'b');
        });
        assert_lost(ctx.decompress_raw(&data), "match length");
        assert_eq!(ctx.history_idx, 4);

        // A valid length that overruns the limit stops the segment too.
        let mut ctx = ZgfxContext::new();
        let data = body(|w| {
            enc::literal(w, b'a');
            enc::match_token(w, 1, 65_535);
            enc::literal(w, b'b');
        });
        assert_lost(ctx.decompress_raw(&data), "65535");

        // Exactly the limit is fine.
        let mut ctx = ZgfxContext::new();
        let data = body(|w| {
            enc::literal(w, b'a');
            enc::match_token(w, 1, 65_534);
        });
        let out = ctx.decompress_raw(&data).unwrap();
        assert_eq!(out.len(), MAX_SEGMENT_OUTPUT);
        assert!(out.iter().all(|&b| b == b'a'));
    }

    #[test]
    fn output_match_reads_across_the_ring_boundary() {
        let mut ctx = ZgfxContext::new();
        ctx.history_idx = HISTORY_SIZE - 3;
        ctx.history_write(b"xyz12");
        assert_eq!(ctx.history_idx, 2);

        // count <= distance, source crossing the end of the ring.
        let mut out = Vec::new();
        ctx.output_match(5, 4, &mut out).unwrap();
        assert_eq!(out, b"xyz1");

        // count > distance, source crossing the end of the ring.
        let mut ctx = ZgfxContext::new();
        ctx.history_idx = HISTORY_SIZE - 3;
        ctx.history_write(b"xyz12");
        let mut out = Vec::new();
        ctx.output_match(5, 8, &mut out).unwrap();
        assert_eq!(out, b"xyz12xyz");

        // Source before the write position but behind the ring start.
        let mut ctx = ZgfxContext::new();
        ctx.history_idx = 1;
        ctx.history[HISTORY_SIZE - 1] = b'q';
        ctx.history[0] = b'r';
        let mut out = Vec::new();
        ctx.output_match(2, 2, &mut out).unwrap();
        assert_eq!(out, b"qr");
    }

    #[test]
    fn decode_match_count_follows_the_length_table() {
        let ctx = ZgfxContext::new();
        for count in [3u32, 4, 5, 7, 8, 15, 16, 100, 1023, 1024, 32_768, 65_535] {
            let bytes = body(|w| enc::match_count(w, count));
            let mut br = BitReader::new(&bytes);
            assert_eq!(ctx.decode_match_count(&mut br), Some(count as usize));
            assert_eq!(br.bits_remaining, 0, "count {count} left bits");
        }
    }

    #[test]
    fn decode_match_count_rejects_a_prefix_past_the_length_table() {
        // CP-02: the table's last row is 14 ones (lengths 32768...65535);
        // a 15th one would name a length no segment may produce, and an
        // unbounded run of ones used to double `count` per bit.
        let ctx = ZgfxContext::new();
        for ones in [15u32, 28, 60, 300] {
            let bytes = body(|w| {
                for _ in 0..ones {
                    w.push(1, 1);
                }
                w.push(0, 1);
                w.push(0, 15);
            });
            let mut br = BitReader::new(&bytes);
            assert_eq!(ctx.decode_match_count(&mut br), None, "{ones} ones");
        }
        // 14 ones is still the last valid row.
        let bytes = body(|w| enc::match_count(w, 65_535));
        let mut br = BitReader::new(&bytes);
        assert_eq!(ctx.decode_match_count(&mut br), Some(65_535));
    }

    #[test]
    fn decode_match_count_cut_short_is_no_count() {
        // CH-35: the missing bits used to be read from the padding, so a
        // count cut short came back as its base (this test pinned that).
        let ctx = ZgfxContext::new();
        // "110" announces 3 extra bits but the stream ends there.
        let bytes = body(|w| w.push(0b110, 3));
        let mut br = BitReader::new(&bytes);
        assert_eq!(ctx.decode_match_count(&mut br), None);
        // Only the leading 1, then the end of the stream.
        let bytes = body(|w| w.push(1, 1));
        let mut br = BitReader::new(&bytes);
        assert_eq!(ctx.decode_match_count(&mut br), None);
        // Nothing at all.
        let bytes = body(|_| {});
        let mut br = BitReader::new(&bytes);
        assert_eq!(ctx.decode_match_count(&mut br), None);
    }

    #[test]
    fn a_match_at_the_end_of_a_segment_without_its_count_is_refused() {
        // CH-35: 'A', then a distance-1 match token the stream ends after,
        // decoded to "AAAA" from the padding, then to "A" alone, which left
        // the history one match short of the server's.
        let mut ctx = ZgfxContext::new();
        let bytes = body(|w| {
            enc::literal(w, b'A');
            w.push(17, 5);
            w.push(1, 5);
        });
        assert_lost(ctx.decompress_raw(&bytes), "match length");
    }

    #[test]
    fn decompress_raw_decodes_every_token_kind() {
        let mut ctx = ZgfxContext::new();
        let bytes = body(|w| {
            enc::literal(w, b'h');
            enc::literal_short(w, 0x00);
            enc::literal_short(w, 0x66);
            enc::match_token(w, 3, 6);
            enc::raw_block(w, b"RAW");
            enc::match_token(w, 3, 3);
        });
        assert_eq!(
            ctx.decompress_raw(&bytes).unwrap(),
            b"h\x00\x66h\x00\x66h\x00\x66RAWRAW"
        );
    }

    #[test]
    fn decompress_raw_refuses_a_short_stream() {
        let mut ctx = ZgfxContext::new();
        assert_lost(ctx.decompress_raw(&[]), "padding byte");
        // A padding byte naming more bits than there are.
        assert_lost(ctx.decompress_raw(&[0x24]), "36 unused bits");
        assert_lost(ctx.decompress_raw(&[0xAB, 9]), "9 unused bits");
        // A literal prefix without its 8 value bits.
        assert_lost(ctx.decompress_raw(&body(|w| w.push(0, 1))), "literal");
        // A match prefix without its distance bits.
        assert_lost(ctx.decompress_raw(&body(|w| w.push(17, 5))), "match");
        // An unassigned 9-bit code.
        assert_lost(ctx.decompress_raw(&body(|w| w.push(383, 9))), "token");
        // Fewer bits than the shortest prefix that would match.
        let mut bytes = body(|w| w.push(0b1011, 4));
        let last = bytes.len() - 1;
        bytes[last] = 4;
        assert_lost(ctx.decompress_raw(&bytes), "token");
        assert_eq!(ctx.history_idx, 0);
        // A stream of no bits at all is an empty segment, not a lost one.
        assert_eq!(ctx.decompress_raw(&[0]).unwrap(), b"");
        assert_eq!(ctx.decompress_raw(&[0xFF, 8]).unwrap(), b"");
    }

    #[test]
    fn decompress_raw_refuses_a_bad_raw_block() {
        let mut ctx = ZgfxContext::new();
        // Count field missing entirely.
        let bytes = body(|w| {
            w.push(17, 5);
            w.push(0, 5);
        });
        assert_lost(ctx.decompress_raw(&bytes), "unencoded block");
        // Count claims more bytes than the segment holds.
        let bytes = body(|w| {
            enc::literal(w, b'a');
            w.push(17, 5);
            w.push(0, 5);
            w.push(9, 15);
            w.align();
            w.push_bytes(b"12");
        });
        assert_lost(ctx.decompress_raw(&bytes), "unencoded block of 9 bytes");
        // Bytes are present but the padding count disowns them.
        let mut bytes = body(|w| {
            w.push(17, 5);
            w.push(0, 5);
            w.push(2, 15);
            w.align();
            w.push_bytes(b"12");
        });
        let last = bytes.len() - 1;
        bytes[last] = 8 + 1;
        assert_lost(ctx.decompress_raw(&bytes), "unencoded block of 2 bytes");
        // The block itself decodes when it ends exactly on the last byte.
        let mut ctx = ZgfxContext::new();
        let bytes = body(|w| {
            w.push(17, 5);
            w.push(0, 5);
            w.push(2, 15);
            w.align();
            w.push_bytes(b"12");
        });
        assert_eq!(ctx.decompress_raw(&bytes).unwrap(), b"12");
    }

    /// The two boundaries of an unencoded block's framing: a count that is
    /// the segment's last 15 bits is a whole count (cargo-mutants,
    /// 2026-10-30: `< 15` read as `<= 15` lived), and a count that ends on a
    /// byte boundary is followed by the block's bytes at once, no byte
    /// skipped to align (`bit_pos < 8` read as `<= 8` lived).
    #[test]
    fn an_unencoded_block_at_the_segments_last_bits_and_on_a_byte_boundary() {
        // 'a' (9 bits), the block token (10) and a count of 0 as the last
        // 15 bits: a whole, empty block.
        let mut ctx = ZgfxContext::new();
        let bytes = body(|w| {
            enc::literal(w, b'a');
            w.push(17, 5);
            w.push(0, 5);
            w.push(0, 15);
        });
        assert_eq!(ctx.decompress_raw(&bytes).unwrap(), b"a");
        // Seven literals (63 bits), the token (10) and the count (15) end
        // exactly at byte 11, where the block's two bytes begin.
        let mut ctx = ZgfxContext::new();
        let bytes = body(|w| {
            for _ in 0..7 {
                enc::literal(w, b'a');
            }
            w.push(17, 5);
            w.push(0, 5);
            w.push(2, 15);
            w.align();
            w.push_bytes(b"12");
        });
        assert_eq!(
            bytes.len(),
            14,
            "11 bytes of tokens, the block, the padding byte"
        );
        assert_eq!(ctx.decompress_raw(&bytes).unwrap(), b"aaaaaaa12");
    }

    #[test]
    fn decompress_segment_copies_uncompressed_payloads_into_history() {
        let mut ctx = ZgfxContext::new();
        assert_lost(ctx.decompress_segment(&[]), "header byte");
        assert_eq!(ctx.decompress_segment(&[enc::HEADER_RDP8]).unwrap(), b"");
        assert_eq!(
            ctx.decompress_segment(&enc::segment_uncompressed(b"hi"))
                .unwrap(),
            b"hi"
        );
        assert_eq!(&ctx.history[..2], b"hi");
        assert_eq!(ctx.history_idx, 2);
        let compressed = enc::segment_compressed(&body(|w| enc::match_token(w, 2, 4)));
        assert_eq!(ctx.decompress_segment(&compressed).unwrap(), b"hihi");
    }

    /// The unencoded block's own check: a block that starts under the
    /// segment maximum and would end past it.
    #[test]
    fn an_unencoded_block_crossing_the_segment_maximum_is_refused() {
        let mut ctx = ZgfxContext::new();
        let bytes = body(|w| {
            enc::literal(w, b'a');
            enc::match_token(w, 1, 65_500);
            enc::raw_block(w, &[b'z'; 100]);
        });
        assert_lost(
            ctx.decompress_raw(&bytes),
            "unencoded block of 100 bytes at output offset 65501",
        );
    }

    /// MS-RDPEGFX 2.2.5.3: the RDP8_BULK_ENCODED_DATA header's low four bits
    /// are the compression type, which MUST be PACKET_COMPR_TYPE_RDP8
    /// (0x04), compressed or not (PROTO-006, audit 2026-10-22). Any other
    /// is a format this decoder does not speak, and the stream is lost.
    #[test]
    fn a_segment_of_another_compression_type_is_refused() {
        for header in [0x04, 0x24] {
            let mut ctx = ZgfxContext::new();
            let mut seg = vec![header];
            seg.extend_from_slice(&body(|w| enc::literal(w, b'a')));
            let out = ctx.decompress_segment(&seg).unwrap();
            assert_eq!(out.len(), if header == 0x24 { 1 } else { seg.len() - 1 });
        }
        for kind in (0x00u8..=0x0F).filter(|&k| k != 0x04) {
            for header in [kind, kind | 0x20] {
                let mut ctx = ZgfxContext::new();
                assert_lost(
                    ctx.decompress_segment(&[header, b'x', 0]),
                    &format!("compression type 0x{kind:02X}"),
                );
                assert_eq!(ctx.history_idx, 0, "header 0x{header:02X}");
            }
        }
    }

    /// A literal token decodes to exactly one byte (MS-RDPEGFX 3.1.8.1), so
    /// no literal entry in the spec's table can name a value past 0xFF. This
    /// is what makes the decoder's `u8::try_from` guard unreachable for a
    /// conforming table, and it is the invariant that guard defends.
    #[test]
    fn every_literal_token_in_the_table_names_a_single_byte() {
        let mut literals = 0;
        for t in TOKEN_TABLE.iter().filter(|t| t.token_type == TOKEN_LITERAL) {
            literals += 1;
            let widest = t.value_base + ((1u32 << u32::from(t.value_bits)) - 1);
            assert!(
                u8::try_from(widest).is_ok(),
                "literal prefix {} reaches {widest}",
                t.prefix_code
            );
        }
        assert_eq!(literals, 26, "the 2.2.4.1 literal tokens");
    }

    /// And what the guard does if a table and a stream ever disagree: the
    /// segment stops there. Storing the low octet instead would hand the
    /// frontend a byte the stream never encoded, and the history would
    /// diverge from the server's for every later match token.
    #[test]
    fn a_literal_token_whose_value_is_not_a_byte_is_refused() {
        let two = body(|w| {
            enc::literal(w, b'a');
            enc::literal(w, b'b');
        });
        let mut ctx = ZgfxContext::new();
        assert_eq!(
            ctx.decompress_raw(&two).unwrap(),
            b"ab",
            "the conforming table"
        );

        // The 8-bit literal token is the whole lower half of the LUT (its
        // prefix is one zero bit). Rebase it past a byte, the one way a
        // table and a stream can disagree, and nothing is output at all.
        let mut ctx = ZgfxContext::new();
        for e in ctx.lut[..256].iter_mut() {
            e.value_base = 0x100;
        }
        assert_lost(ctx.decompress_raw(&two), "literal");
        assert_eq!(ctx.history_idx, 0, "nothing reached the history either");
    }

    #[test]
    fn no_token_carries_a_segment_past_the_segment_maximum() {
        // CP-02: "maximum number of uncompressed bytes in a single segment:
        // 65,535" (MS-RDPEGFX 3.1.9.1.2). A literal token, an unencoded
        // block and a segment without PACKET_COMPRESSED are each refused at
        // the limit, the way the match token is.
        let filled = |w: &mut enc::BitWriter| {
            enc::literal(w, b'a');
            enc::match_token(w, 1, 65_534);
        };
        let mut ctx = ZgfxContext::new();
        let literals = body(|w| {
            filled(w);
            enc::literal(w, b'z');
        });
        assert_lost(ctx.decompress_raw(&literals), "65535");
        let mut ctx = ZgfxContext::new();
        let block = body(|w| {
            filled(w);
            enc::raw_block(w, &[b'z'; 8]);
        });
        assert_lost(ctx.decompress_raw(&block), "65535");
        // An uncompressed segment too long is refused before any of it is
        // recorded: keeping the first 65,535 bytes left the history short
        // of the server's.
        let mut ctx = ZgfxContext::new();
        let long = vec![b'u'; MAX_SEGMENT_OUTPUT + 1];
        assert_lost(
            ctx.decompress_segment(&enc::segment_uncompressed(&long)),
            "uncompressed segment of 65536 bytes",
        );
        assert_eq!(ctx.history_idx, 0);
        assert_eq!(ctx.history[0], 0);
    }

    #[test]
    fn decompress_multipart_walks_the_segment_table() {
        let mut ctx = ZgfxContext::new();
        assert_lost(ctx.decompress_multipart(&[0, 0, 0, 0, 0]), "5 bytes");
        // No segments and nothing promised: an empty payload.
        assert_eq!(ctx.decompress_multipart(&[0, 0, 0, 0, 0, 0]).unwrap(), b"");
        // Count says one segment but no size field follows.
        assert_lost(
            ctx.decompress_multipart(&[1, 0, 0, 0, 0, 0, 1, 2]),
            "0 of 1 segments",
        );
        let mut ctx = ZgfxContext::new();
        let payload = enc::multipart(
            &[
                enc::segment_uncompressed(b"ab"),
                enc::segment_compressed(&body(|w| enc::match_token(w, 2, 6))),
            ],
            8,
        );
        assert_eq!(
            ctx.decompress_multipart(&payload[1..]).unwrap(),
            b"abababab"
        );
    }

    #[test]
    fn decompress_multipart_refuses_segments_past_the_declared_uncompressed_size() {
        // CP-02: a segment that would carry the sum past uncompressedSize
        // (MS-RDPEGFX 2.2.5.1) is not appended, and the payload is lost.
        let segments = [
            enc::segment_uncompressed(b"abc"),
            enc::segment_uncompressed(b"def"),
            enc::segment_uncompressed(b"ghi"),
        ];
        for (size, says) in [
            (6, "at output offset 6 exceeds uncompressedSize 6"),
            (5, "at output offset 3 exceeds uncompressedSize 5"),
            (0, "at output offset 0 exceeds uncompressedSize 0"),
        ] {
            let mut ctx = ZgfxContext::new();
            let payload = enc::multipart(&segments, size);
            assert_lost(ctx.decompress_multipart(&payload[1..]), says);
        }
        let mut ctx = ZgfxContext::new();
        let payload = enc::multipart(&segments, 9);
        assert_eq!(
            ctx.decompress_multipart(&payload[1..]).unwrap(),
            b"abcdefghi"
        );
    }

    #[test]
    fn decompress_multipart_refuses_a_segment_size_past_the_data() {
        // CH-1: a segmentSize near u32::MAX used to be added to the offset
        // unchecked, which wraps on wasm32 and panicked in the slice. The
        // walk must refuse it on every pointer width and say so.
        let mut payload = enc::multipart(&[enc::segment_uncompressed(b"ab")], 6);
        payload[1] = 2;
        payload.extend_from_slice(&u32::MAX.to_le_bytes());
        payload.extend_from_slice(&[0x04, 1, 2, 3]);
        let mut ctx = ZgfxContext::new();
        assert_lost(ctx.decompress(&payload), "4294967295");

        // The inventory's wasm32 reproducer, the size field alone.
        let mut ctx = ZgfxContext::new();
        let wrap = [
            0xE1, 1, 0, 0x10, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 4, 1, 2, 3,
        ];
        assert_lost(ctx.decompress(&wrap), "4294967295");
    }

    #[test]
    fn decompress_multipart_refuses_a_walk_that_falls_short() {
        // CH-36: fewer segments than segmentCount, or output shorter than
        // uncompressedSize, is a cut payload, and the history is short of
        // the server's after it.
        let mut ctx = ZgfxContext::new();
        let mut payload = enc::multipart(&[enc::segment_uncompressed(b"ab")], 2);
        payload[1] = 3;
        assert_lost(ctx.decompress(&payload), "1 of 3");

        let mut ctx = ZgfxContext::new();
        let payload = enc::multipart(&[enc::segment_uncompressed(b"ab")], 5);
        assert_lost(ctx.decompress(&payload), "uncompressedSize 5");

        test_log::install();
        let mut ctx = ZgfxContext::new();
        let payload = enc::multipart(&[enc::segment_uncompressed(b"ab")], 2);
        assert_eq!(ctx.decompress(&payload).unwrap(), b"ab");
        assert!(test_log::records_above_trace().is_empty());
    }

    #[test]
    fn decompress_multipart_rejects_an_uncompressed_size_over_the_budget() {
        // CP-02: the header field is attacker-controlled too, so it is
        // bounded by MAX_PAYLOAD_OUTPUT before the segment table is walked.
        let segments = [enc::segment_uncompressed(b"ok")];
        let mut ctx = ZgfxContext::new();
        let payload = enc::multipart(&segments, MAX_PAYLOAD_OUTPUT as u32 + 1);
        assert_lost(
            ctx.decompress_multipart(&payload[1..]),
            "uncompressedSize 67108865 exceeds the 67108864 byte payload budget",
        );
        assert_eq!(ctx.history_idx, 0, "refused before any segment");
        // At the budget the walk runs, and two bytes are not what it said.
        let mut ctx = ZgfxContext::new();
        let payload = enc::multipart(&segments, MAX_PAYLOAD_OUTPUT as u32);
        assert_lost(
            ctx.decompress_multipart(&payload[1..]),
            "multipart payload decoded to 2 bytes, not its uncompressedSize 67108864",
        );
    }

    #[test]
    fn decompress_dispatches_on_the_descriptor() {
        test_log::install();
        let mut ctx = ZgfxContext::new();
        // Nothing sent, nothing lost.
        assert_eq!(ctx.decompress(&[]).unwrap(), b"");
        assert_eq!(
            ctx.decompress(&enc::compress_literals(b"ok")).unwrap(),
            b"ok"
        );
        assert_eq!(
            ctx.decompress(&enc::multipart(&[enc::segment_uncompressed(b"mp")], 2))
                .unwrap(),
            b"mp"
        );
        assert!(test_log::records_above_trace().is_empty());
        for (payload, says) in [
            (&[0xE0][..], "header byte"),
            (&[0xE1, 0, 0, 0, 0, 0][..], "5 bytes"),
            // CH-37: an unknown descriptor used to pass the payload through.
            (&[0x42, 1, 2][..], "descriptor 0x42"),
        ] {
            let mut ctx = ZgfxContext::new();
            assert_lost(ctx.decompress(payload), says);
        }
    }

    #[test]
    fn decompress_runs_the_lz77_round_trip() {
        let data = enc::synthetic_stream(50_000, 21);
        let mut ctx = ZgfxContext::new();
        assert_eq!(ctx.decompress(&enc::compress(&data)).unwrap(), data);
    }

    /// The page reads these words to say what ended the session
    /// (`explainFailure` in `static/input.mjs`), so changing them is a
    /// change to the page as well.
    #[test]
    fn the_page_reads_the_lost_streams_words() {
        assert!(STREAM_LOST.starts_with("ZGFX: the graphics stream cannot be decoded"));
        let text = ZgfxContext::new()
            .decompress(&[0x42])
            .unwrap_err()
            .to_string();
        assert!(
            text.starts_with("Protocol error: ZGFX: the graphics stream cannot be decoded"),
            "{text}"
        );
    }

    /// DEC-REQ-004: once a payload is lost the history no longer matches the
    /// server's, so every payload after it is refused, a good one included,
    /// and none of them touches the history.
    #[test]
    fn a_lost_stream_refuses_every_payload_after_it() {
        let mut ctx = ZgfxContext::new();
        assert_eq!(
            ctx.decompress(&enc::compress_literals(b"ab")).unwrap(),
            b"ab"
        );
        assert_lost(ctx.decompress(&[0x42]), "descriptor 0x42");
        let at = ctx.history_idx;
        for later in [enc::compress_literals(b"cd"), Vec::new()] {
            assert_lost(ctx.decompress(&later), "an earlier payload");
        }
        assert_eq!(ctx.history_idx, at);
    }
}
