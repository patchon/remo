//! ClearCodec (MS-RDPEGFX 2.2.4.1, 3.3.8.1): the codec a Windows server
//! sends text, icons and menus in.
//!
//! A bitmap stream is up to three layers painted one over the other onto
//! the rectangle it is for: runs of one colour (the residual layer,
//! 2.2.4.1.1.1), bands of pixel columns that are mostly fetched from two
//! caches (2.2.4.1.1.2), and rectangles in a subcodec of their own, raw,
//! NSCodec or a palette with runs (2.2.4.1.1.3). A small rectangle can be
//! kept whole as a glyph and sent again as its index alone.
//!
//! The caches are a session's (3.3.1.9 to 3.3.1.13), so one [`ClearCodec`]
//! decodes every stream of a graphics channel, in the order they came.
//! Every count is the server's and is checked against the bytes and the
//! rectangle before it is used; a stream that fails a check is refused with
//! what was wrong, sizes alone, and what it painted until then is the
//! caller's to throw away.
//!
//! # Attribution
//!
//! The decoder is written from the specification. Where that says nothing
//! (a pixel no layer covers, a stored column of another height than its
//! band, the sequence number after the graphics are reset) it does what
//! FreeRDP 3.33.1's `libfreerdp/codec/clear.c` does (Copyright 2014
//! Marc-Andre Moreau, Copyright 2016 Armin Novak, Copyright 2016 Thincast
//! Technologies GmbH; Apache License, Version 2.0). The licence's text and
//! these notices are in `tools/adapted-notices/` and in the notices the
//! proxy serves (`static/third-party-notices.txt`, Adapted code).

use std::collections::HashMap;

/// CLEARCODEC_FLAG_GLYPH_INDEX (2.2.4.1): `glyphIndex` follows.
const FLAG_GLYPH_INDEX: u8 = 0x01;
/// CLEARCODEC_FLAG_GLYPH_HIT: the rectangle is the glyph already stored.
const FLAG_GLYPH_HIT: u8 = 0x02;
/// CLEARCODEC_FLAG_CACHE_RESET: both V-Bar cursors go back to 0 first.
const FLAG_CACHE_RESET: u8 = 0x04;

/// The Decompressor Glyph Storage's slots (3.3.1.9), and the most pixels a
/// glyph has (2.2.4.1, CLEARCODEC_FLAG_GLYPH_INDEX).
const GLYPH_SLOTS: u16 = 4000;
const GLYPH_MAX_PIXELS: usize = 1024;
/// The V-Bar Storage's and the Short V-Bar Storage's slots (3.3.1.10,
/// 3.3.1.12; the short cursor's wrap is 4.1.1.4's).
const VBAR_SLOTS: usize = 32_768;
const SHORT_VBAR_SLOTS: usize = 16_384;
/// The most rows a band has (2.2.4.1.1.2.1).
const BAND_MAX_HEIGHT: usize = 52;
/// The most colours an RLEX palette has (2.2.4.1.1.3.1.1).
const RLEX_MAX_PALETTE: usize = 127;

/// A session's ClearCodec decoder: the sequence number it expects next and
/// the three storages of MS-RDPEGFX 3.3.1.9 to 3.3.1.13.
pub(super) struct ClearCodec {
    /// The `seqNumber` the next stream carries (2.2.4.1): 0 for the first,
    /// one more each stream, wrapping after 0xFF.
    next_seq: u8,
    /// Whether the next stream may also begin the count again at 0: the
    /// graphics were reset since the last one ([`ClearCodec::graphics_reset`]).
    may_restart: bool,
    /// A glyph by its index: `width * height` BGRA pixels of at most
    /// [`GLYPH_MAX_PIXELS`], "with no implied dimensions" (4.1.1.5).
    glyphs: HashMap<u16, Vec<u8>>,
    /// The V-Bar Storage: a column of a band as BGR triplets, the band's
    /// height of them. Empty until written.
    vbars: Vec<Vec<u8>>,
    /// The Short V-Bar Storage: the part of a column that is not the
    /// band's background, as BGR triplets.
    short_vbars: Vec<Vec<u8>>,
    vbar_cursor: usize,
    short_cursor: usize,
}

/// The bytes of a stream, read from the front.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Option<usize> {
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }

    /// A run length as the residual layer and RLEX write it (2.2.4.1.1.1.1,
    /// 2.2.4.1.1.3.1.1.2): one byte, or 0xFF and two, or 0xFFFF and four.
    fn run_length(&mut self) -> Option<usize> {
        match self.u8()? {
            0xFF => match self.u16()? {
                0xFFFF => self.u32(),
                factor => Some(usize::from(factor)),
            },
            factor => Some(usize::from(factor)),
        }
    }
}

/// Write one opaque pixel of a `width`-wide BGRA canvas. A place outside
/// the canvas is left alone.
fn put(canvas: &mut [u8], width: usize, x: usize, y: usize, bgr: &[u8]) {
    if x >= width {
        return;
    }
    let Some(at) = y.checked_mul(width).and_then(|row| row.checked_add(x)) else {
        return;
    };
    if let Some(pixel) = canvas.get_mut(at * 4..at * 4 + 4) {
        pixel[..3].copy_from_slice(&bgr[..3]);
        pixel[3] = 0xFF;
    }
}

impl ClearCodec {
    pub(super) fn new() -> Self {
        ClearCodec {
            next_seq: 0,
            may_restart: false,
            glyphs: HashMap::new(),
            vbars: vec![Vec::new(); VBAR_SLOTS],
            short_vbars: vec![Vec::new(); SHORT_VBAR_SLOTS],
            vbar_cursor: 0,
            short_cursor: 0,
        }
    }

    /// The server reset the graphics (MS-RDPEGFX 2.2.2.14). The
    /// specification counts streams from "the first ClearCodec message in
    /// the remote session" and says nothing of a reset, while FreeRDP's
    /// client begins its count again there; so the next stream is taken
    /// with either number, the one due or 0.
    pub(super) fn graphics_reset(&mut self) {
        self.may_restart = true;
    }

    /// Paint a ClearCodec bitmap stream onto `canvas`, the `width` x
    /// `height` rectangle it is for as BGRA from the top row down, holding
    /// what the surface holds there: a pixel no layer covers stays as it
    /// is.
    ///
    /// # Errors
    ///
    /// Why the stream is not one this decodes, in sizes and counts. The
    /// canvas may be partly painted by then, and the storages keep what the
    /// stream put in them before it went wrong, as the server's keep it.
    pub(super) fn decode(
        &mut self,
        stream: &[u8],
        width: usize,
        height: usize,
        canvas: &mut [u8],
    ) -> Result<(), String> {
        let pixels = width
            .checked_mul(height)
            .filter(|n| n.checked_mul(4) == Some(canvas.len()))
            .ok_or_else(|| format!("a canvas of {} bytes for {width}x{height}", canvas.len()))?;
        let mut r = Reader(stream);
        let (Some(flags), Some(seq)) = (r.u8(), r.u8()) else {
            return Err(format!("a stream of {} bytes, too short", stream.len()));
        };
        // 2.2.4.1: each stream's seqNumber is the one before it plus one. A
        // stream out of turn means one was missed, and with it what it put
        // in the storages; it is refused, and the count taken up from it.
        let expected = self.next_seq;
        let restarted = std::mem::take(&mut self.may_restart) && seq == 0;
        self.next_seq = seq.wrapping_add(1);
        if seq != expected && !restarted {
            return Err(format!("sequence number {seq} where {expected} was due"));
        }

        let glyph = if flags & FLAG_GLYPH_INDEX != 0 {
            if pixels > GLYPH_MAX_PIXELS {
                return Err(format!(
                    "a glyph of {width}x{height}, past {GLYPH_MAX_PIXELS} pixels"
                ));
            }
            let index = r.u16().ok_or("a glyph flag with no glyph index")?;
            if index >= GLYPH_SLOTS {
                return Err(format!("glyph index {index}, past {GLYPH_SLOTS} slots"));
            }
            Some(index)
        } else {
            None
        };
        if flags & FLAG_CACHE_RESET != 0 {
            self.vbar_cursor = 0;
            self.short_cursor = 0;
        }
        if flags & FLAG_GLYPH_HIT != 0 {
            let index = glyph.ok_or("a glyph hit with no glyph index")?;
            let stored = self
                .glyphs
                .get(&index)
                .filter(|g| g.len() >= canvas.len())
                .ok_or_else(|| {
                    format!("a hit on glyph {index}, which holds no {width}x{height}")
                })?;
            canvas.copy_from_slice(&stored[..canvas.len()]);
            return Ok(());
        }

        // 2.2.4.1.1: three counts, then the three layers in their order.
        let (Some(residual), Some(bands), Some(subcodecs)) = (r.u32(), r.u32(), r.u32()) else {
            return Err("no composite payload".to_owned());
        };
        let (Some(residual), Some(bands), Some(subcodecs)) =
            (r.take(residual), r.take(bands), r.take(subcodecs))
        else {
            return Err(format!(
                "layers of {residual}, {bands} and {subcodecs} bytes in a stream of {}",
                stream.len()
            ));
        };
        Self::residual(residual, pixels, canvas)?;
        self.bands(bands, width, height, canvas)?;
        Self::subcodecs(subcodecs, width, height, canvas)?;

        if let Some(index) = glyph {
            self.glyphs.insert(index, canvas.to_vec());
        }
        Ok(())
    }

    /// The residual layer (2.2.4.1.1.1): runs of one colour, left to right
    /// and then top to bottom from the rectangle's first pixel, covering no
    /// more than the rectangle.
    fn residual(data: &[u8], pixels: usize, canvas: &mut [u8]) -> Result<(), String> {
        let mut r = Reader(data);
        let mut at = 0usize;
        while !r.0.is_empty() {
            let (Some(bgr), Some(run)) = (r.take(3), r.run_length()) else {
                return Err("a residual run cut short".to_owned());
            };
            let end = at
                .checked_add(run)
                .filter(|&end| end <= pixels)
                .ok_or_else(|| format!("residual runs past the rectangle's {pixels} pixels"))?;
            for pixel in canvas[at * 4..end * 4].as_chunks_mut::<4>().0 {
                *pixel = [bgr[0], bgr[1], bgr[2], 0xFF];
            }
            at = end;
        }
        Ok(())
    }

    /// The bands layer (2.2.4.1.1.2): each band a row of V-Bars, one for
    /// each x from `xStart` to `xEnd`, each a column of the band's height.
    fn bands(
        &mut self,
        data: &[u8],
        width: usize,
        height: usize,
        canvas: &mut [u8],
    ) -> Result<(), String> {
        let mut r = Reader(data);
        while !r.0.is_empty() {
            let (Some(x_start), Some(x_end), Some(y_start), Some(y_end), Some(background)) =
                (r.u16(), r.u16(), r.u16(), r.u16(), r.take(3))
            else {
                return Err("a band's header cut short".to_owned());
            };
            let (x_start, x_end) = (usize::from(x_start), usize::from(x_end));
            let (y_start, y_end) = (usize::from(y_start), usize::from(y_end));
            if x_end < x_start || y_end < y_start || y_end - y_start >= BAND_MAX_HEIGHT {
                return Err(format!(
                    "a band from ({x_start},{y_start}) to ({x_end},{y_end}), which is none"
                ));
            }
            if x_end >= width || y_end >= height {
                return Err(format!(
                    "a band to ({x_end},{y_end}) outside its {width}x{height} rectangle"
                ));
            }
            let band_height = y_end - y_start + 1;
            for x in x_start..=x_end {
                let slot = self.vbar(&mut r, band_height, background)?;
                // A stored column of another height is drawn as far as it
                // and the band both go (2.2.4.1.1.2.1.1.1 has them equal).
                let column = &self.vbars[slot];
                for (row, bgr) in column
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .take(band_height)
                    .enumerate()
                {
                    put(canvas, width, x, y_start + row, bgr);
                }
            }
        }
        Ok(())
    }

    /// Read one CLEARCODEC_VBAR (2.2.4.1.1.2.1.1) of a band `band_height`
    /// high, put what it stores into the storages, and give the V-Bar
    /// Storage slot that now holds its column.
    fn vbar(
        &mut self,
        r: &mut Reader<'_>,
        band_height: usize,
        background: &[u8],
    ) -> Result<usize, String> {
        let header = r.u16().ok_or("a V-Bar's header cut short")?;
        // The three forms by the header's top bits: 1 a V-Bar hit, 01 a
        // Short V-Bar hit, 00 a Short V-Bar miss (the examples of 4.1.1.3
        // and 4.1.1.4 settle which bits the diagrams' columns are).
        if header & 0x8000 != 0 {
            let slot = usize::from(header & 0x7FFF);
            // Windows servers hit slots they never stored anything in, for
            // example after a cache reset. The specification has no word for
            // it; FreeRDP stores a black column of the band's height there.
            if self.vbars[slot].is_empty() {
                self.vbars[slot] = vec![0; band_height * 3];
            }
            return Ok(slot);
        }
        let (short_slot, y_on) = if header & 0x4000 != 0 {
            let y_on = usize::from(r.u8().ok_or("a Short V-Bar hit cut short")?);
            (usize::from(header & 0x3FFF), y_on)
        } else {
            let (y_on, y_off) = (
                usize::from(header & 0x00FF),
                usize::from((header >> 8) & 0x3F),
            );
            if y_off < y_on {
                return Err(format!("a Short V-Bar from row {y_on} to row {y_off}"));
            }
            let pixels = r
                .take((y_off - y_on) * 3)
                .ok_or("a Short V-Bar's pixels cut short")?;
            let slot = self.short_cursor;
            self.short_vbars[slot] = pixels.to_vec();
            self.short_cursor = (slot + 1) % SHORT_VBAR_SLOTS;
            (slot, y_on)
        };
        // 2.2.4.1.1.2.1.1.2: the band's background above the Short V-Bar,
        // its pixels, the background below, the band's height in all.
        let short = &self.short_vbars[short_slot];
        let short_rows = short.len() / 3;
        if y_on > band_height || short_rows > band_height - y_on {
            return Err(format!(
                "a Short V-Bar of {short_rows} rows from row {y_on} in a band of {band_height}"
            ));
        }
        let mut column = Vec::with_capacity(band_height * 3);
        for _ in 0..y_on {
            column.extend_from_slice(background);
        }
        column.extend_from_slice(short);
        for _ in y_on + short_rows..band_height {
            column.extend_from_slice(background);
        }
        let slot = self.vbar_cursor;
        self.vbars[slot] = column;
        self.vbar_cursor = (slot + 1) % VBAR_SLOTS;
        Ok(slot)
    }

    /// The subcodec layer (2.2.4.1.1.3): rectangles inside the bitmap, each
    /// in a coding of its own.
    fn subcodecs(
        data: &[u8],
        width: usize,
        height: usize,
        canvas: &mut [u8],
    ) -> Result<(), String> {
        let mut r = Reader(data);
        while !r.0.is_empty() {
            let (Some(x), Some(y), Some(w), Some(h), Some(len), Some(id)) =
                (r.u16(), r.u16(), r.u16(), r.u16(), r.u32(), r.u8())
            else {
                return Err("a subcodec's header cut short".to_owned());
            };
            let (x, y, w, h) = (
                usize::from(x),
                usize::from(y),
                usize::from(w),
                usize::from(h),
            );
            let bitmap = r
                .take(len)
                .ok_or_else(|| format!("a subcodec bitmap of {len} bytes cut short"))?;
            if x + w > width || y + h > height {
                return Err(format!(
                    "a subcodec rectangle {w}x{h} at ({x},{y}) outside its {width}x{height} bitmap"
                ));
            }
            match id {
                // Raw pixels, blue first, left to right and top to bottom.
                0x00 => {
                    if bitmap.len() != w * h * 3 {
                        return Err(format!("{} raw bytes for {w}x{h}", bitmap.len()));
                    }
                    for (i, bgr) in bitmap.as_chunks::<3>().0.iter().enumerate() {
                        put(canvas, width, x + i % w.max(1), y + i / w.max(1), bgr);
                    }
                }
                0x01 => {
                    let decoded =
                        crate::client::nscodec::decode_nscodec(bitmap, w, h).map_err(|fault| {
                            format!("an NSCodec subcodec bitmap refused: {fault:?}")
                        })?;
                    for (i, bgra) in decoded.as_chunks::<4>().0.iter().take(w * h).enumerate() {
                        put(canvas, width, x + i % w.max(1), y + i / w.max(1), bgra);
                    }
                }
                0x02 => Self::rlex(bitmap, (x, y, w, h), width, canvas)?,
                other => return Err(format!("subcodec {other:#04x}, which is none")),
            }
        }
        Ok(())
    }

    /// CLEARCODEC_SUBCODEC_RLEX (2.2.4.1.1.3.1.1): a palette, then segments
    /// that each paint a run of one palette colour and then the colours
    /// after it up to the segment's stop index, one pixel each (4.1.1.2).
    fn rlex(
        data: &[u8],
        (x, y, w, h): (usize, usize, usize, usize),
        width: usize,
        canvas: &mut [u8],
    ) -> Result<(), String> {
        let mut r = Reader(data);
        let count = usize::from(r.u8().ok_or("an RLEX bitmap with no palette count")?);
        if count == 0 || count > RLEX_MAX_PALETTE {
            return Err(format!("an RLEX palette of {count} colours"));
        }
        let palette = r
            .take(count * 3)
            .ok_or_else(|| format!("an RLEX palette of {count} colours cut short"))?;
        // floor(log2(paletteCount - 1)) + 1 bits of stop index, the rest of
        // the byte the suite's depth; one bit for a palette of one colour.
        let bits = (usize::BITS - (count - 1).leading_zeros()).max(1);
        let (pixels, mut at) = (w * h, 0usize);
        while !r.0.is_empty() {
            let (Some(first), Some(run)) = (r.u8(), r.run_length()) else {
                return Err("an RLEX segment cut short".to_owned());
            };
            let stop = usize::from(first) & ((1 << bits) - 1);
            let depth = usize::from(first) >> bits;
            if stop >= count || depth > stop {
                return Err(format!(
                    "an RLEX segment to colour {stop} over {depth} in a palette of {count}"
                ));
            }
            let start = stop - depth;
            let end = at
                .checked_add(run)
                .and_then(|n| n.checked_add(depth + 1))
                .filter(|&end| end <= pixels)
                .ok_or_else(|| format!("RLEX segments past the rectangle's {pixels} pixels"))?;
            for i in at..end {
                // The start colour for the run, then one step a pixel.
                let colour = start + i.saturating_sub(at + run);
                put(
                    canvas,
                    width,
                    x + i % w,
                    y + i / w,
                    &palette[colour * 3..colour * 3 + 3],
                );
            }
            at = end;
        }
        Ok(())
    }

    /// A decoder that takes its first stream with `seq`, for a fixture cut
    /// from the middle of a session.
    #[cfg(test)]
    fn expecting(seq: u8) -> Self {
        let mut codec = Self::new();
        codec.next_seq = seq;
        codec
    }
}

// The specification's worked example, which the codecs' bench decodes too.
#[cfg(test)]
#[path = "../../../tests/core_codecs_support/clearcodec_example.rs"]
mod example;

// The writers of a stream's parts, which the fuzz targets' seeds use too.
#[cfg(test)]
#[path = "../../../tests/core_codecs_support/clearcodec_stream.rs"]
mod builders;

#[cfg(test)]
mod tests {
    use super::builders::{band, stream, subcodec};
    use super::*;
    use proptest::prelude::*;

    /// A canvas of `pixels` pixels, each `fill`.
    fn canvas(pixels: usize, fill: [u8; 4]) -> Vec<u8> {
        fill.repeat(pixels)
    }

    fn pixel(canvas: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
        let at = (y * width + x) * 4;
        [canvas[at], canvas[at + 1], canvas[at + 2], canvas[at + 3]]
    }

    use super::example::EXAMPLE_2;

    #[test]
    fn the_specifications_second_example_decodes_to_its_picture() {
        let (w, h) = (78usize, 17usize);
        let mut out = canvas(w * h, [0, 0, 0, 0]);
        ClearCodec::expecting(13)
            .decode(&EXAMPLE_2, w, h, &mut out)
            .unwrap();
        let palette = &EXAMPLE_2[28..28 + 14 * 3];
        let index = |x: usize, y: usize| {
            let p = pixel(&out, w, x, y);
            assert_eq!(p[3], 0xFF, "({x},{y}) is opaque");
            palette
                .as_chunks::<3>()
                .0
                .iter()
                .position(|c| c[..] == p[..3])
                .expect("a palette colour")
        };
        // The page's own partial results: the first segment is five of
        // colour 0 and then colour 1, and its sixteenth is 7, 8, 9, which is
        // where row 8 begins.
        assert_eq!(
            (0..6).map(|x| index(x, 0)).collect::<Vec<_>>(),
            [0, 0, 0, 0, 0, 1]
        );
        assert_eq!((0..3).map(|x| index(x, 8)).collect::<Vec<_>>(), [7, 8, 9]);
        // Row 6 as its 37 segments make it, and the two rows that close the
        // picture: one whole row of colour 13, then one of colour 0.
        assert_eq!(
            (0..6).map(|x| index(x, 6)).collect::<Vec<_>>(),
            [2, 3, 1, 1, 4, 1]
        );
        assert!((0..w).all(|x| index(x, 15) == 13));
        assert!((0..w).all(|x| index(x, 16) == 0));
        // Column 5 is colour 1 from the top down to the two closing rows.
        assert!((0..15).all(|y| index(5, y) == 1));
    }

    #[test]
    fn the_residual_layer_paints_runs_from_the_first_pixel() {
        // MS-RDPEGFX 4.1.1.3's first run segment is `fe fe fe ff 80 05`, 1408
        // pixels through the two-byte factor; here on a 64 x 24 rectangle
        // with the example's two runs of 64 after it.
        let mut residual = vec![0xFE, 0xFE, 0xFE, 0xFF, 0x80, 0x05];
        residual.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0x40, 0x01, 0x02, 0x03, 0x40]);
        let (w, h) = (64usize, 24usize);
        let mut out = canvas(w * h, [9, 9, 9, 9]);
        ClearCodec::new()
            .decode(&stream(0, 0, None, [&residual, &[], &[]]), w, h, &mut out)
            .unwrap();
        assert_eq!(pixel(&out, w, 0, 0), [0xFE, 0xFE, 0xFE, 0xFF]);
        assert_eq!(pixel(&out, w, 63, 21), [0xFE, 0xFE, 0xFE, 0xFF]);
        assert_eq!(pixel(&out, w, 0, 22), [0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(pixel(&out, w, 63, 23), [0x01, 0x02, 0x03, 0xFF]);
    }

    #[test]
    fn a_run_through_the_four_byte_factor_and_one_past_the_rectangle() {
        let (w, h) = (300usize, 300usize);
        let mut long = vec![1, 2, 3, 0xFF, 0xFF, 0xFF];
        long.extend_from_slice(&70_000u32.to_le_bytes());
        let mut out = canvas(w * h, [0; 4]);
        ClearCodec::new()
            .decode(&stream(0, 0, None, [&long, &[], &[]]), w, h, &mut out)
            .unwrap();
        assert_eq!(pixel(&out, w, 69_999 % w, 69_999 / w), [1, 2, 3, 0xFF]);
        assert_eq!(pixel(&out, w, 70_000 % w, 70_000 / w), [0; 4]);

        let mut out = canvas(4, [0; 4]);
        let why = ClearCodec::new()
            .decode(
                &stream(0, 0, None, [&[1, 2, 3, 5], &[], &[]]),
                2,
                2,
                &mut out,
            )
            .unwrap_err();
        assert!(why.contains("past the rectangle's 4 pixels"), "{why}");
    }

    #[test]
    fn a_pixel_no_layer_covers_stays_as_the_surface_had_it() {
        let mut out = canvas(4, [7, 7, 7, 7]);
        ClearCodec::new()
            .decode(
                &stream(0, 0, None, [&[1, 2, 3, 1], &[], &[]]),
                2,
                2,
                &mut out,
            )
            .unwrap();
        assert_eq!(pixel(&out, 2, 0, 0), [1, 2, 3, 0xFF]);
        assert_eq!(pixel(&out, 2, 1, 1), [7, 7, 7, 7]);
    }

    #[test]
    fn a_band_is_built_from_short_v_bars_and_then_fetched_from_both_storages() {
        // A band three rows high over two columns. Each column is a Short
        // V-Bar miss: column 0 one pixel at row 1 (yOn 1, yOff 2), column 1
        // two pixels from row 0 (yOn 0, yOff 2); the band's background
        // fills the rest.
        let bkg = [10, 20, 30];
        let mut first = band((0, 1), (1, 3), bkg);
        first.extend_from_slice(&[0x01, 0x02, 0xA1, 0xA2, 0xA3]);
        first.extend_from_slice(&[0x00, 0x02, 0xB1, 0xB2, 0xB3, 0xC1, 0xC2, 0xC3]);
        let (w, h) = (4usize, 5usize);
        let mut codec = ClearCodec::new();
        let mut out = canvas(w * h, [0; 4]);
        codec
            .decode(&stream(0, 0, None, [&[], &first, &[]]), w, h, &mut out)
            .unwrap();
        let bk = [10, 20, 30, 0xFF];
        assert_eq!(
            [
                pixel(&out, w, 0, 1),
                pixel(&out, w, 0, 2),
                pixel(&out, w, 0, 3)
            ],
            [bk, [0xA1, 0xA2, 0xA3, 0xFF], bk]
        );
        assert_eq!(
            [
                pixel(&out, w, 1, 1),
                pixel(&out, w, 1, 2),
                pixel(&out, w, 1, 3)
            ],
            [[0xB1, 0xB2, 0xB3, 0xFF], [0xC1, 0xC2, 0xC3, 0xFF], bk]
        );
        assert_eq!(pixel(&out, w, 0, 0), [0; 4], "above the band");
        assert_eq!(pixel(&out, w, 2, 2), [0; 4], "beside the band");
        assert_eq!((codec.vbar_cursor, codec.short_cursor), (2, 2));

        // The same band two columns to the right in the next stream: V-Bar
        // 1 by a V-Bar hit, then Short V-Bar 0 placed a row lower over
        // another background, which makes V-Bar 2.
        let other = [1, 1, 1];
        let mut second = band((2, 3), (1, 3), other);
        second.extend_from_slice(&0x8001u16.to_le_bytes());
        second.extend_from_slice(&[0x00, 0x40, 0x02]);
        let mut out = canvas(w * h, [0; 4]);
        codec
            .decode(&stream(0, 1, None, [&[], &second, &[]]), w, h, &mut out)
            .unwrap();
        assert_eq!(
            [
                pixel(&out, w, 2, 1),
                pixel(&out, w, 2, 2),
                pixel(&out, w, 2, 3)
            ],
            [[0xB1, 0xB2, 0xB3, 0xFF], [0xC1, 0xC2, 0xC3, 0xFF], bk]
        );
        assert_eq!(
            [
                pixel(&out, w, 3, 1),
                pixel(&out, w, 3, 2),
                pixel(&out, w, 3, 3)
            ],
            [[1, 1, 1, 0xFF], [1, 1, 1, 0xFF], [0xA1, 0xA2, 0xA3, 0xFF]]
        );
        assert_eq!((codec.vbar_cursor, codec.short_cursor), (3, 2));

        // CLEARCODEC_FLAG_CACHE_RESET puts both cursors back at 0, and the
        // storages keep what they hold.
        codec
            .decode(
                &stream(FLAG_CACHE_RESET, 2, None, [&[], &[], &[]]),
                w,
                h,
                &mut out,
            )
            .unwrap();
        assert_eq!((codec.vbar_cursor, codec.short_cursor), (0, 0));
        assert!(!codec.vbars[1].is_empty());
    }

    /// A V-Bar hit on a slot nothing was stored in, which Windows servers
    /// send, for example after a cache reset, is a black column of the
    /// band's height, as FreeRDP has it, and the slot holds it from then on.
    /// A Short V-Bar hit on an empty slot is a column of the background.
    #[test]
    fn a_hit_on_an_empty_v_bar_is_a_black_column() {
        let bkg = [10, 20, 30];
        let mut empty = band((0, 1), (0, 1), bkg);
        empty.extend_from_slice(&0x8005u16.to_le_bytes());
        empty.extend_from_slice(&[0x03, 0x40, 0x01]);
        let mut codec = ClearCodec::new();
        let mut out = canvas(2 * 3, [7; 4]);
        codec
            .decode(&stream(0, 0, None, [&[], &empty, &[]]), 2, 3, &mut out)
            .unwrap();
        let (black, bk) = ([0, 0, 0, 0xFF], [10, 20, 30, 0xFF]);
        assert_eq!([pixel(&out, 2, 0, 0), pixel(&out, 2, 0, 1)], [black; 2]);
        assert_eq!([pixel(&out, 2, 1, 0), pixel(&out, 2, 1, 1)], [bk; 2]);
        assert_eq!(pixel(&out, 2, 0, 2), [7; 4], "under the band");

        assert_eq!(codec.vbars[5], [0; 6]);
        assert_eq!(codec.vbar_cursor, 1, "a hit moves no cursor");
    }

    #[test]
    fn a_band_that_is_none_is_refused() {
        let mut out = canvas(100 * 100, [0; 4]);
        for (header, said) in [
            (band((3, 2), (0, 0), [0; 3]), "which is none"),
            (band((0, 0), (5, 4), [0; 3]), "which is none"),
            // 53 rows: one more than a band has.
            (band((0, 0), (0, 52), [0; 3]), "which is none"),
            (band((0, 100), (0, 0), [0; 3]), "outside its 100x100"),
        ] {
            let why = ClearCodec::new()
                .decode(&stream(0, 0, None, [&[], &header, &[]]), 100, 100, &mut out)
                .unwrap_err();
            assert!(why.contains(said), "{why}");
        }
        // A Short V-Bar that does not fit its band, and one that ends
        // before it begins.
        let mut tall = band((0, 0), (0, 1), [0; 3]);
        tall.extend_from_slice(&[0x00, 0x03, 1, 1, 1, 2, 2, 2, 3, 3, 3]);
        let mut backwards = band((0, 0), (0, 1), [0; 3]);
        backwards.extend_from_slice(&[0x02, 0x01]);
        for bands in [tall, backwards] {
            assert!(ClearCodec::new()
                .decode(&stream(0, 0, None, [&[], &bands, &[]]), 100, 100, &mut out)
                .is_err());
        }
    }

    #[test]
    fn a_raw_subcodec_paints_its_rectangle_inside_the_bitmap() {
        let raw: Vec<u8> = (1..=12).collect();
        let layer = subcodec((1, 1, 2, 2), 0, &raw);
        let mut out = canvas(16, [0; 4]);
        ClearCodec::new()
            .decode(&stream(0, 0, None, [&[], &[], &layer]), 4, 4, &mut out)
            .unwrap();
        assert_eq!(pixel(&out, 4, 1, 1), [1, 2, 3, 0xFF]);
        assert_eq!(pixel(&out, 4, 2, 2), [10, 11, 12, 0xFF]);
        assert_eq!(pixel(&out, 4, 0, 0), [0; 4]);

        for (layer, said) in [
            (subcodec((3, 3, 2, 2), 0, &raw), "outside its 4x4"),
            (subcodec((0, 0, 2, 2), 0, &raw[..11]), "11 raw bytes"),
            (subcodec((0, 0, 2, 2), 9, &raw), "which is none"),
        ] {
            let why = ClearCodec::new()
                .decode(&stream(0, 0, None, [&[], &[], &layer]), 4, 4, &mut out)
                .unwrap_err();
            assert!(why.contains(said), "{why}");
        }
    }

    #[test]
    fn an_rlex_segment_outside_its_palette_or_its_rectangle_is_refused() {
        let mut out = canvas(16, [0; 4]);
        // Two colours: one bit of stop index. Stop 1 over depth 2; then a
        // run of 17 in 16 pixels; then a palette of none and of 128.
        let two = [2, 0, 0, 0, 9, 9, 9];
        for (bitmap, said) in [
            ([&two[..], &[0b101, 0]].concat(), "over 2 in a palette of 2"),
            (
                [&two[..], &[0, 16]].concat(),
                "past the rectangle's 16 pixels",
            ),
            (vec![0], "palette of 0 colours"),
            (vec![128], "palette of 128 colours"),
        ] {
            let layer = subcodec((0, 0, 4, 4), 2, &bitmap);
            let why = ClearCodec::new()
                .decode(&stream(0, 0, None, [&[], &[], &layer]), 4, 4, &mut out)
                .unwrap_err();
            assert!(why.contains(said), "{why}");
        }
    }

    #[test]
    fn a_glyph_is_kept_whole_and_comes_back_by_its_index() {
        let mut codec = ClearCodec::new();
        let mut out = canvas(4, [5, 5, 5, 5]);
        codec
            .decode(
                &stream(FLAG_GLYPH_INDEX, 0, Some(7), [&[1, 2, 3, 3], &[], &[]]),
                2,
                2,
                &mut out,
            )
            .unwrap();
        // The glyph is the rectangle as it stands after the stream: what the
        // run painted and the pixel it left.
        let drawn = out.clone();
        assert_eq!(pixel(&drawn, 2, 1, 1), [5, 5, 5, 5]);
        let mut again = canvas(4, [0; 4]);
        codec
            .decode(
                &[FLAG_GLYPH_INDEX | FLAG_GLYPH_HIT, 1, 7, 0],
                2,
                2,
                &mut again,
            )
            .unwrap();
        assert_eq!(again, drawn);

        for (bytes, seq, size, said) in [
            (
                vec![FLAG_GLYPH_INDEX | FLAG_GLYPH_HIT, 2, 8, 0],
                2u8,
                (2, 2),
                "glyph 8, which holds no",
            ),
            (vec![FLAG_GLYPH_HIT, 3], 3, (2, 2), "no glyph index"),
            (
                vec![FLAG_GLYPH_INDEX, 4, 0xA0, 0x0F],
                4,
                (2, 2),
                "past 4000 slots",
            ),
            (
                vec![FLAG_GLYPH_INDEX, 5, 0, 0],
                5,
                (33, 32),
                "past 1024 pixels",
            ),
        ] {
            let mut out = canvas(size.0 * size.1, [0; 4]);
            let why = codec.decode(&bytes, size.0, size.1, &mut out).unwrap_err();
            assert!(why.contains(said), "{seq}: {why}");
        }
    }

    #[test]
    fn a_stream_out_of_turn_is_refused_and_the_count_taken_up_from_it() {
        let mut codec = ClearCodec::new();
        let mut out = canvas(4, [0; 4]);
        let empty = |seq| stream(0, seq, None, [&[], &[], &[]]);
        codec.decode(&empty(0), 2, 2, &mut out).unwrap();
        let why = codec.decode(&empty(5), 2, 2, &mut out).unwrap_err();
        assert_eq!(why, "sequence number 5 where 1 was due");
        codec.decode(&empty(6), 2, 2, &mut out).unwrap();
        // 0x00 follows 0xFF.
        let mut codec = ClearCodec::expecting(0xFF);
        codec.decode(&empty(0xFF), 2, 2, &mut out).unwrap();
        codec.decode(&empty(0), 2, 2, &mut out).unwrap();
        // After a reset of the graphics the next stream may count on or
        // begin again; the one after it may not.
        for first in [1u8, 0] {
            let mut codec = ClearCodec::new();
            codec.decode(&empty(0), 2, 2, &mut out).unwrap();
            codec.graphics_reset();
            codec.decode(&empty(first), 2, 2, &mut out).unwrap();
            codec.decode(&empty(first + 1), 2, 2, &mut out).unwrap();
            assert!(codec.decode(&empty(0), 2, 2, &mut out).is_err());
        }
    }

    #[test]
    fn a_stream_cut_short_is_refused_wherever_it_is_cut() {
        let mut layer = band((0, 1), (0, 1), [0; 3]);
        layer.extend_from_slice(&[0x00, 0x01, 1, 2, 3, 0x00, 0x01, 4, 5, 6]);
        let whole = stream(
            0,
            0,
            None,
            [
                &[1, 2, 3, 4],
                &layer,
                &subcodec((0, 0, 1, 1), 0, &[7, 8, 9]),
            ],
        );
        let mut out = canvas(4, [0; 4]);
        ClearCodec::new().decode(&whole, 2, 2, &mut out).unwrap();
        for cut in 0..whole.len() {
            assert!(
                ClearCodec::new()
                    .decode(&whole[..cut], 2, 2, &mut out)
                    .is_err(),
                "cut at {cut}"
            );
        }
        // A canvas that is not the rectangle's is the caller's mistake, said.
        assert!(ClearCodec::new().decode(&whole, 3, 2, &mut out).is_err());
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic_and_paint_inside_the_canvas(
            streams in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..200), 1..6),
            width in 1usize..40,
            height in 1usize..40,
        ) {
            let mut codec = ClearCodec::new();
            for (seq, mut bytes) in streams.into_iter().enumerate() {
                // Past the sequence check, so the layers are reached.
                if bytes.len() > 1 {
                    bytes[1] = seq as u8;
                }
                let mut out = canvas(width * height, [0; 4]);
                let _ = codec.decode(&bytes, width, height, &mut out);
                prop_assert_eq!(out.len(), width * height * 4);
                codec.next_seq = (seq + 1) as u8;
            }
        }
    }
}
