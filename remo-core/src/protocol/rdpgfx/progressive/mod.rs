//! The RemoteFX Progressive codec (MS-RDPEGFX 2.2.4.2, 3.3.8.2): what a
//! server with no H.264 encoder sends a desktop in, and what a Windows
//! server sends pictures in beside ClearCodec's text.
//!
//! A bitmap stream is a run of blocks. A region block names rectangles of
//! the surface, quantisation tables, and tiles of 64 x 64 pixels on the
//! surface's grid; each tile is three components (Y, Cb, Cr), each 4,096
//! wavelet coefficients, RLGR1 coded. A tile is decoded by entropy decoding
//! (`rlgr`), dequantising, the inverse transform (`dwt`) and the colour
//! conversion, and only what lies in the region's rectangles is painted.
//!
//! A tile's coefficients are kept from one stream to the next
//! ([`Progressive`], one a surface): a difference tile adds to them
//! (3.1.8.1.2), and an upgrade pass refines them.
//!
//! Decoded (docs/design/2026-11-16-a-picture-from-every-server.md, steps 2,
//! 3 and 5): a tile whole in one pass (RFX_PROGRESSIVE_TILE_SIMPLE), and a
//! tile in passes, a first one coarsely quantised (TILE_FIRST) and upgrades
//! that each add bits to it (TILE_UPGRADE), whole or a difference, under
//! either transform.
//!
//! Where the specifications leave the integer arithmetic open (the shift a
//! quantisation value means, the transforms' rounding, the colour
//! conversion's fixed point), this is FreeRDP's portable decoder's, which
//! `make gfx_replay` holds it to on recordings of real servers.
//!
//! # Attribution
//!
//! The structures and rules are the specifications'. The shift a
//! quantisation value and a bit position make, how an upgrade pass adds its
//! bits and reads its run-length stream, and the colour conversion's fixed
//! point are written after FreeRDP 3.33.1: `libfreerdp/codec/progressive.c`
//! (Copyright 2014 Marc-Andre Moreau, Copyright 2019 Armin Novak, Copyright
//! 2019 Thincast Technologies GmbH) and
//! `libfreerdp/primitives/prim_colors.c` (Copyright 2011 Stephen Erisman,
//! Copyright 2011 Norbert Federa, Copyright 2011 Martin Fleisz, (c)
//! Copyright 2012 Hewlett-Packard Development Company, L.P.). FreeRDP is
//! licensed under the Apache License, Version 2.0; its text and these
//! notices are in `tools/adapted-notices/` and in the notices the proxy
//! serves (`static/third-party-notices.txt`, Adapted code).

mod dwt;
mod rlgr;

use dwt::COEFFICIENTS;
use std::collections::{HashMap, HashSet};

/// blockType (2.2.4.2.1).
const BLOCK_SYNC: u16 = 0xCCC0;
const BLOCK_FRAME_BEGIN: u16 = 0xCCC1;
const BLOCK_FRAME_END: u16 = 0xCCC2;
const BLOCK_CONTEXT: u16 = 0xCCC3;
const BLOCK_REGION: u16 = 0xCCC4;
const BLOCK_TILE_SIMPLE: u16 = 0xCCC5;
const BLOCK_TILE_FIRST: u16 = 0xCCC6;
const BLOCK_TILE_UPGRADE: u16 = 0xCCC7;

/// RFX_DWT_REDUCE_EXTRAPOLATE (2.2.4.2.1.5, `flags`).
const REGION_REDUCE_EXTRAPOLATE: u8 = 0x01;
/// RFX_TILE_DIFFERENCE (2.2.4.2.1.5.3, `flags`).
const TILE_DIFFERENCE: u8 = 0x01;

/// A tile's side, the only one the codec has (2.2.4.2.1.4: `tileSize`
/// "MUST be set to 0x0040").
pub(super) const TILE: usize = 64;

/// The ten values of an RFX_COMPONENT_CODEC_QUANT (2.2.4.2.1.5.2), one a
/// band, in the order the coefficients come: HL1, LH1, HH1, HL2, LH2, HH2,
/// HL3, LH3, HH3, LL3. In a region's `quantVals` they are quantisation
/// factors; in a progressive quality table, the bit positions a pass
/// stops at ([`BitPos`]), "to be added to the quantization values".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Quant([u8; 10]);

/// A [`Quant`] of bit positions.
type BitPos = Quant;

impl Quant {
    /// From the structure's five bytes. Each byte is two values, the one
    /// drawn first in its low half: LL3 and HL3, LH3 and HH3, HL2 and LH2,
    /// HH2 and HL1, LH1 and HH1.
    fn parse(b: &[u8]) -> Self {
        let (lo, hi) = (|i: usize| b[i] & 0x0F, |i: usize| b[i] >> 4);
        let (ll3, hl3, lh3, hh3) = (lo(0), hi(0), lo(1), hi(1));
        let (hl2, lh2, hh2) = (lo(2), hi(2), lo(3));
        let (hl1, lh1, hh1) = (hi(3), lo(4), hi(4));
        Quant([hl1, lh1, hh1, hl2, lh2, hh2, hl3, lh3, hh3, ll3])
    }

    /// The left shift that undoes each band's quantisation at the bit
    /// position `at`. A factor is MS-RDPRFX 3.1.8.1.5's, whose scale is
    /// `1 << (factor - 6)`; a bit position is that many bits more; and the
    /// transforms and the colour conversion run with five fractional bits:
    /// `factor + position - 1` in all.
    fn shifts(self, at: BitPos) -> [u32; 10] {
        std::array::from_fn(|i| (u32::from(self.0[i]) + u32::from(at.0[i])).saturating_sub(1))
    }
}

/// The three components' bit positions of an RFX_PROGRESSIVE_CODEC_QUANT
/// (2.2.4.2.1.5.1), Y, Cb and Cr. Its `quality` byte "SHOULD be ignored".
type Quality = [BitPos; 3];

/// Where each band begins in a component's coefficients, and how long it
/// is: under the ordinary transform, and under Reduce-Extrapolate.
const BANDS: [(usize, usize); 10] = [
    (0, 1024),
    (1024, 1024),
    (2048, 1024),
    (3072, 256),
    (3328, 256),
    (3584, 256),
    (3840, 64),
    (3904, 64),
    (3968, 64),
    (4032, 64),
];
const BANDS_EXTRAPOLATED: [(usize, usize); 10] = [
    (0, 1023),
    (1023, 1023),
    (2046, 961),
    (3007, 272),
    (3279, 272),
    (3551, 256),
    (3807, 72),
    (3879, 72),
    (3951, 64),
    (4015, 81),
];

/// What a tile keeps between streams.
struct Tile {
    /// Each component's dequantised coefficients as last decoded, for a
    /// difference tile to add to and an upgrade to refine: the Sub-Band
    /// Diffing Tile Context of 3.3.1.3, kept as long as the surface.
    current: Box<[[i16; COEFFICIENTS]]>,
    /// The Progressive Tile Context of 3.3.1.2, while the tile is being
    /// sent in passes: made by a first pass, used by its upgrades.
    passes: Option<Box<Passes>>,
}

/// A tile's state between a first pass and its upgrades.
struct Passes {
    /// Each coefficient's sign as the passes so far have it, negative,
    /// zero or positive (3.3.8.2.1.1): an upgrade reads a coefficient
    /// already nonzero as raw bits and one still zero from the SRL stream.
    sign: Box<[[i16; COEFFICIENTS]]>,
    /// Each component's bit positions at the last pass: an upgrade reads
    /// the bits between them and its own.
    at: Quality,
}

/// A rectangle of a surface that a stream painted: its place on the
/// surface and its pixels, BGRA from the top row down.
pub(super) struct Painted {
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) pixels: Vec<u8>,
}

// Its place and size alone: the pixels are the remote screen.
impl std::fmt::Debug for Painted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Painted {}x{} at ({},{})",
            self.width, self.height, self.x, self.y
        )
    }
}

/// A surface's Progressive decoder: the tiles it has decoded, by their
/// place on the surface's grid.
#[derive(Default)]
pub(super) struct Progressive {
    tiles: HashMap<(u16, u16), Tile>,
    /// The graphics frame `shared`'s tiles were decoded in
    /// ([`decode_in_frame`](Self::decode_in_frame)); none outside a frame.
    frame: Option<u32>,
    /// The tiles decoded so far in that frame, each with whether its
    /// region's transform was Reduce-Extrapolate: what a later region of
    /// the frame paints from where its rectangles reach them and it
    /// carries no tile of its own there (2.2.4.2.1.5, "tiles are not
    /// repeated in successive RFX_PROGRESSIVE_REGION entries"). At most a
    /// surface's tiles.
    shared: HashMap<(u16, u16), bool>,
}

/// The bytes of a stream or a block, read from the front.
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

    /// The next block: its type and what follows its six bytes of header
    /// (2.2.4.2.1: `blockLen` counts the header too).
    fn block(&mut self) -> Option<Result<(u16, &'a [u8]), String>> {
        if self.0.is_empty() {
            return None;
        }
        let read = (|| {
            let kind = self.u16()?;
            let len = self.u32()?;
            Some((kind, self.take(len.checked_sub(6)?)?))
        })();
        Some(read.ok_or_else(|| "a block cut short".to_owned()))
    }
}

/// A region's rectangle (2.2.4.2.1.5, `rects`: x, y, width, height).
#[derive(Clone, Copy)]
struct Rect {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl Progressive {
    /// How many tiles' coefficients are kept.
    #[cfg(test)]
    pub(super) fn tiles(&self) -> usize {
        self.tiles.len()
    }

    /// Decode a Progressive bitmap stream for a surface `width` x `height`,
    /// and give what it paints.
    ///
    /// # Errors
    ///
    /// Why the stream is not one this decodes, in sizes and counts. What
    /// its earlier tiles left in the decoder stays, as the server's
    /// encoder has it.
    pub(super) fn decode(
        &mut self,
        stream: &[u8],
        width: usize,
        height: usize,
    ) -> Result<Vec<Painted>, String> {
        // A stream outside any frame shares no tile with another.
        self.frame = None;
        self.shared.clear();
        self.blocks(stream, width, height)
    }

    /// [`decode`](Self::decode) for a stream of the graphics channel's
    /// frame `frame` (MS-RDPEGFX 2.2.2.11 to 2.2.2.12). The regions of one
    /// frame share their tiles (2.2.4.2.1.5): a frame "is bracketed between
    /// the RDPGFX_START_FRAME_PDU and the RDPGFX_END_FRAME_PDU, and can
    /// span multiple" streams, and a region's rectangles are "completely
    /// covered by the tiles enumerated in the tiles field of this
    /// RFX_PROGRESSIVE_REGION entry and by tiles that were specified in
    /// RFX_PROGRESSIVE_REGION entries that previously appeared within the
    /// current frame". So each region is painted from its own tiles and,
    /// where its rectangles reach them, from those decoded earlier in the
    /// frame.
    ///
    /// # Errors
    ///
    /// As [`decode`](Self::decode).
    pub(super) fn decode_in_frame(
        &mut self,
        stream: &[u8],
        width: usize,
        height: usize,
        frame: u32,
    ) -> Result<Vec<Painted>, String> {
        if self.frame != Some(frame) {
            self.frame = Some(frame);
            self.shared.clear();
        }
        self.blocks(stream, width, height)
    }

    /// A stream's blocks, each region of it decoded and painted.
    fn blocks(
        &mut self,
        stream: &[u8],
        width: usize,
        height: usize,
    ) -> Result<Vec<Painted>, String> {
        let mut painted = Vec::new();
        let mut blocks = Reader(stream);
        while let Some(block) = blocks.block() {
            let (kind, body) = block?;
            match kind {
                // SYNC and FRAME_BEGIN carry nothing a decoder acts on; a
                // frame's regions are the blocks that follow it
                // (2.2.4.2.1.2: its `blockLen` leaves them out).
                BLOCK_SYNC | BLOCK_FRAME_BEGIN | BLOCK_FRAME_END => {}
                BLOCK_CONTEXT => {
                    let size = body.get(1..3).map(|b| u16::from_le_bytes([b[0], b[1]]));
                    if size.map(usize::from) != Some(TILE) {
                        return Err(format!("a context with tile size {size:?}"));
                    }
                }
                BLOCK_REGION => self.region(body, width, height, &mut painted)?,
                other => return Err(format!("block {other:#06x} outside a region")),
            }
        }
        Ok(painted)
    }

    /// An RFX_PROGRESSIVE_REGION (2.2.4.2.1.5): rectangles, quantisation
    /// tables and tiles.
    fn region(
        &mut self,
        body: &[u8],
        width: usize,
        height: usize,
        painted: &mut Vec<Painted>,
    ) -> Result<(), String> {
        let mut r = Reader(body);
        let header = (|| {
            Some((
                r.u8()?,
                r.u16()?,
                r.u8()?,
                r.u8()?,
                r.u8()?,
                r.u16()?,
                r.u32()?,
            ))
        })();
        let Some((tile_size, rects, quants, prog_quants, flags, tiles, tile_bytes)) = header else {
            return Err("a region's header cut short".to_owned());
        };
        if usize::from(tile_size) != TILE {
            return Err(format!("a region with tile size {tile_size}"));
        }
        let rects = r
            .take(usize::from(rects) * 8)
            .ok_or("a region's rectangles cut short")?;
        let rects: Vec<Rect> = rects
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| {
                let at = |i: usize| usize::from(u16::from_le_bytes([b[i], b[i + 1]]));
                Rect {
                    x: at(0),
                    y: at(2),
                    width: at(4),
                    height: at(6),
                }
            })
            .collect();
        let quants: Vec<Quant> = r
            .take(usize::from(quants) * 5)
            .ok_or("a region's quantisation tables cut short")?
            .as_chunks::<5>()
            .0
            .iter()
            .map(|b| Quant::parse(b))
            .collect();
        let qualities: Vec<Quality> = r
            .take(usize::from(prog_quants) * 16)
            .ok_or("a region's progressive quality tables cut short")?
            .as_chunks::<16>()
            .0
            .iter()
            .map(|b| {
                [
                    Quant::parse(&b[1..6]),
                    Quant::parse(&b[6..11]),
                    Quant::parse(&b[11..16]),
                ]
            })
            .collect();
        let mut tile_blocks = Reader(r.take(tile_bytes).ok_or("a region's tiles cut short")?);
        let region = Region {
            quants: &quants,
            qualities: &qualities,
            extrapolated: flags & REGION_REDUCE_EXTRAPOLATE != 0,
            rects: &rects,
            surface: (width, height),
        };
        let mut seen = 0usize;
        // The tiles this region carries itself, each painted as it is
        // decoded.
        let mut own = HashSet::new();
        while let Some(block) = tile_blocks.block() {
            let (kind, body) = block?;
            seen += 1;
            let at = match kind {
                BLOCK_TILE_SIMPLE | BLOCK_TILE_FIRST => {
                    self.first_pass(body, kind == BLOCK_TILE_FIRST, &region, painted)?
                }
                BLOCK_TILE_UPGRADE => self.upgrade(body, &region, painted)?,
                other => return Err(format!("block {other:#06x} among a region's tiles")),
            };
            own.insert(at);
            self.shared.insert(at, region.extrapolated);
        }
        if seen != usize::from(tiles) {
            return Err(format!("a region of {tiles} tiles with {seen} in it"));
        }
        self.paint_shared(&region, &own, painted);
        Ok(())
    }

    /// Paint, within `region`'s rectangles, the tiles decoded earlier in
    /// the frame that it carries none of its own for (2.2.4.2.1.5): each
    /// from the coefficients it holds, by the transform it was decoded
    /// with, which gives the pixels it was painted with then. In the
    /// grid's order, so that what a stream paints is the same every time.
    fn paint_shared(
        &self,
        region: &Region<'_>,
        own: &HashSet<(u16, u16)>,
        painted: &mut Vec<Painted>,
    ) {
        if self.shared.len() == own.len() {
            // Every tile of the frame so far is this region's own.
            return;
        }
        let mut earlier: Vec<((u16, u16), bool)> = self
            .shared
            .iter()
            .filter(|(at, _)| !own.contains(at))
            .map(|(&at, &extrapolated)| (at, extrapolated))
            .collect();
        earlier.sort_unstable_by_key(|&((x, y), _)| (y, x));
        for ((x, y), extrapolated) in earlier {
            let (Ok((left, top)), Some(tile)) = (region.place(x, y), self.tiles.get(&(x, y)))
            else {
                continue;
            };
            let reached = region.rects.iter().any(|r| {
                left < r.x + r.width
                    && r.x < left + TILE
                    && top < r.y + r.height
                    && r.y < top + TILE
            });
            if !reached {
                continue;
            }
            let mut planes = planes();
            let mut scratch = Box::new([0i16; COEFFICIENTS]);
            for c in 0..3 {
                planes[c] = tile.current[c];
                inverse(extrapolated, &mut planes[c], &mut scratch);
            }
            paint(
                colours(&planes),
                (left, top),
                region.rects,
                region.surface,
                painted,
            );
        }
    }

    /// An RFX_PROGRESSIVE_TILE_SIMPLE (2.2.4.2.1.5.3), the three components
    /// whole in one pass, or an RFX_PROGRESSIVE_TILE_FIRST (2.2.4.2.1.5.4),
    /// the same with a byte more in its header: the quality table its
    /// coefficients were quantised further by, and so the pass they are the
    /// first of.
    fn first_pass(
        &mut self,
        body: &[u8],
        progressive: bool,
        region: &Region<'_>,
        painted: &mut Vec<Painted>,
    ) -> Result<(u16, u16), String> {
        let mut r = Reader(body);
        let header = (|| {
            let quant = [r.u8()?, r.u8()?, r.u8()?];
            let (x, y, flags) = (r.u16()?, r.u16()?, r.u8()?);
            let quality = if progressive { r.u8()? } else { FULL_QUALITY };
            Some((
                quant,
                x,
                y,
                flags,
                quality,
                [r.u16()?, r.u16()?, r.u16()?],
                r.u16()?,
            ))
        })();
        let Some((quant, x, y, flags, quality, lens, _tail)) = header else {
            return Err("a tile's header cut short".to_owned());
        };
        let place = region.place(x, y)?;
        let at = region.quality(quality)?;
        let mut data = [&[][..]; 3];
        let mut quants = [Quant::default(); 3];
        for c in 0..3 {
            quants[c] = region.quant(quant[c])?;
            data[c] = r
                .take(usize::from(lens[c]))
                .ok_or("a tile's component cut short")?;
        }
        let difference = flags & TILE_DIFFERENCE != 0;
        let tile = self.tiles.entry((x, y)).or_insert_with(|| Tile {
            current: planes(),
            passes: None,
        });
        // A first pass begins the tile's passes over (3.3.8.2.1: the
        // persistent progressive state "MUST be cleared"); a tile sent whole
        // has none.
        tile.passes = progressive.then(|| Box::new(Passes { sign: planes(), at }));
        let mut planes = planes();
        let mut scratch = Box::new([0i16; COEFFICIENTS]);
        for c in 0..3 {
            rlgr::decode(data[c], &mut planes[c]);
            if let Some(passes) = tile.passes.as_mut() {
                // The sign of what the pass itself carried, before the low
                // band's deltas are summed: that band's is never read.
                passes.sign[c] = planes[c];
            }
            let bands = region.bands();
            // LL3 is sent as each value's difference from the one before
            // it, in a difference tile too (3.3.8.2.1.1).
            let (ll3, len) = bands[9];
            for i in ll3 + 1..ll3 + len {
                planes[c][i] = planes[c][i].wrapping_add(planes[c][i - 1]);
            }
            for (&(start, len), shift) in bands.iter().zip(quants[c].shifts(at[c])) {
                for v in &mut planes[c][start..start + len] {
                    *v = dwt::store(i32::from(*v) << shift.min(15));
                }
            }
            let current = &mut tile.current[c];
            if difference {
                for (now, new) in current.iter_mut().zip(planes[c].iter_mut()) {
                    *now = now.wrapping_add(*new);
                    *new = *now;
                }
            } else {
                current.copy_from_slice(&planes[c]);
            }
            region.inverse(&mut planes[c], &mut scratch);
        }
        paint(
            colours(&planes),
            place,
            region.rects,
            region.surface,
            painted,
        );
        Ok((x, y))
    }

    /// An RFX_PROGRESSIVE_TILE_UPGRADE (2.2.4.2.1.5.5): more bits of each
    /// coefficient of a tile whose first pass came before, down to the bit
    /// positions of the quality table it names (3.3.8.2.1.2).
    fn upgrade(
        &mut self,
        body: &[u8],
        region: &Region<'_>,
        painted: &mut Vec<Painted>,
    ) -> Result<(u16, u16), String> {
        let mut r = Reader(body);
        let header = (|| {
            let quant = [r.u8()?, r.u8()?, r.u8()?];
            let (x, y, quality) = (r.u16()?, r.u16()?, r.u8()?);
            let mut lens = [(0usize, 0usize); 3];
            for len in &mut lens {
                *len = (usize::from(r.u16()?), usize::from(r.u16()?));
            }
            Some((quant, x, y, quality, lens))
        })();
        let Some((quant, x, y, quality, lens)) = header else {
            return Err("an upgrade tile's header cut short".to_owned());
        };
        let place = region.place(x, y)?;
        let at = region.quality(quality)?;
        let Some(Tile {
            current,
            passes: Some(passes),
        }) = self.tiles.get_mut(&(x, y))
        else {
            return Err(format!(
                "an upgrade of tile ({x},{y}), which had no first pass"
            ));
        };
        let mut planes = planes();
        let mut scratch = Box::new([0i16; COEFFICIENTS]);
        for c in 0..3 {
            let quant = region.quant(quant[c])?;
            let (Some(srl), Some(raw)) = (r.take(lens[c].0), r.take(lens[c].1)) else {
                return Err("an upgrade tile's component cut short".to_owned());
            };
            refine(
                &mut current[c],
                &mut passes.sign[c],
                Pass {
                    bands: region.bands(),
                    shifts: quant.shifts(at[c]),
                    from: passes.at[c],
                    to: at[c],
                },
                &mut Srl::new(srl),
                &mut rlgr::Bits::new(raw),
            );
            passes.at[c] = at[c];
            planes[c] = current[c];
            region.inverse(&mut planes[c], &mut scratch);
        }
        paint(
            colours(&planes),
            place,
            region.rects,
            region.surface,
            painted,
        );
        Ok((x, y))
    }
}

/// What an upgrade pass reads of one component: where its bands lie, the
/// shift that undoes each band's quantisation at the pass's bit positions,
/// and the bit positions of the pass before and of this one.
#[derive(Clone, Copy)]
struct Pass {
    bands: &'static [(usize, usize); 10],
    shifts: [u32; 10],
    from: BitPos,
    to: BitPos,
}

/// An upgrade pass of one component (3.3.8.2.1.2): the bits between the
/// last pass's bit position and this one's of each coefficient, added to
/// `current`: LL3's (the last band) always raw and always added, any other
/// coefficient's by the sign `sign` holds for it so far, raw bits added to
/// a positive one and taken away from a negative one, and for one still
/// zero a value of the SRL stream, which then gives it its sign. A band
/// with no bits between the two positions is left as it is.
fn refine(
    current: &mut [i16; COEFFICIENTS],
    sign: &mut [i16; COEFFICIENTS],
    pass: Pass,
    srl: &mut Srl<'_>,
    raw: &mut rlgr::Bits<'_>,
) {
    for (band, &(start, len)) in pass.bands.iter().enumerate() {
        let bits = u32::from(pass.from.0[band].saturating_sub(pass.to.0[band]));
        if bits == 0 {
            continue;
        }
        let shift = pass.shifts[band].min(15);
        let values = &mut current[start..start + len];
        if band == 9 {
            for v in values {
                *v = v.wrapping_add(dwt::store(raw.bits(bits).cast_signed() << shift));
            }
            continue;
        }
        let signs = &mut sign[start..start + len];
        let mut i = 0;
        while let (Some(v), Some(&s)) = (values.get_mut(i), signs.get(i)) {
            if s != 0 {
                let input = raw.bits(bits).cast_signed();
                let input = if s > 0 { input } else { -input };
                *v = v.wrapping_add(dwt::store(input << shift));
                i += 1;
                continue;
            }
            // Inside a run of the SRL stream's zeros, each coefficient still
            // zero takes a 0, which leaves it as it is: the run is taken over
            // at once, up to the next coefficient that is not zero. Nearly
            // every coefficient an upgrade reaches is one of these (95 in
            // 100 of a Windows server's moving picture), and walked one at a
            // time they were most of an upgrade's cost.
            let run = srl.run();
            if run > 0 {
                let end = len.min(i.saturating_add(run));
                let next = i + signs.get(i..end).map_or(end - i, first_nonzero);
                srl.skip(next - i);
                i = next;
                continue;
            }
            let value = srl.read(bits);
            if value != 0 {
                if let Some(s) = signs.get_mut(i) {
                    *s = dwt::store(value);
                }
                *v = v.wrapping_add(dwt::store(value << shift));
            }
            i += 1;
        }
    }
}

/// Where the first value in `signs` that is not zero lies, or how many
/// there are where none is: sixteen at a time, each sixteen one test
/// where the target has vector instructions, since nearly all are zero.
fn first_nonzero(signs: &[i16]) -> usize {
    let (sixteens, rest) = signs.as_chunks::<16>();
    for (n, sixteen) in sixteens.iter().enumerate() {
        if sixteen.iter().fold(0, |any, &s| any | s) != 0 {
            return n * 16 + sixteen.iter().position(|&s| s != 0).unwrap_or(0);
        }
    }
    sixteens.len() * 16 + rest.iter().position(|&s| s != 0).unwrap_or(rest.len())
}

/// A tile's three components of coefficients, zeroed, on the heap: 24 KiB,
/// which is more than a stack frame should carry.
fn planes() -> Box<[[i16; COEFFICIENTS]]> {
    vec![[0i16; COEFFICIENTS]; 3].into_boxed_slice()
}

/// `progressiveQuality` 0xFF (2.2.4.2.1.5.4): "a full progressive quality
/// table", every bit position 0, which no table of the region holds.
const FULL_QUALITY: u8 = 0xFF;

/// What a region gives its tiles.
struct Region<'a> {
    quants: &'a [Quant],
    qualities: &'a [Quality],
    extrapolated: bool,
    rects: &'a [Rect],
    surface: (usize, usize),
}

impl Region<'_> {
    /// A tile's corner on the surface, from its place on the grid.
    fn place(&self, x: u16, y: u16) -> Result<(usize, usize), String> {
        let (left, top) = (usize::from(x) * TILE, usize::from(y) * TILE);
        if left >= self.surface.0 || top >= self.surface.1 {
            return Err(format!(
                "tile ({x},{y}) off its {}x{} surface",
                self.surface.0, self.surface.1
            ));
        }
        Ok((left, top))
    }

    fn quant(&self, index: u8) -> Result<Quant, String> {
        self.quants
            .get(usize::from(index))
            .copied()
            .ok_or_else(|| format!("quantisation table {index} of {}", self.quants.len()))
    }

    /// The bit positions `progressiveQuality` names.
    fn quality(&self, index: u8) -> Result<Quality, String> {
        if index == FULL_QUALITY {
            return Ok([BitPos::default(); 3]);
        }
        self.qualities
            .get(usize::from(index))
            .copied()
            .ok_or_else(|| {
                format!(
                    "progressive quality table {index} of {}",
                    self.qualities.len()
                )
            })
    }

    fn bands(&self) -> &'static [(usize, usize); 10] {
        if self.extrapolated {
            &BANDS_EXTRAPOLATED
        } else {
            &BANDS
        }
    }

    fn inverse(&self, plane: &mut [i16; COEFFICIENTS], scratch: &mut [i16; COEFFICIENTS]) {
        inverse(self.extrapolated, plane, scratch);
    }
}

/// The inverse transform of a tile's component: Reduce-Extrapolate's
/// (3.3.8.2.2) where the region that carried the tile said so, else the
/// ordinary one.
fn inverse(extrapolated: bool, plane: &mut [i16; COEFFICIENTS], scratch: &mut [i16; COEFFICIENTS]) {
    if extrapolated {
        dwt::inverse_extrapolated(plane, scratch);
    } else {
        dwt::inverse(plane, scratch);
    }
}

/// The Simplified Run-Length decoder of an upgrade pass (MS-RDPEGFX
/// 3.1.8.1.5): the coefficients that were still zero, as runs of zeros
/// (3.1.8.1.5.1) between values in unary (3.1.8.1.5.2). One runs through a
/// component's bands without a reset.
struct Srl<'a> {
    bits: rlgr::Bits<'a>,
    /// KP, eight times the run length's exponent K.
    kp: u32,
    /// Zeros of the run under way still to hand out.
    zeros: u32,
    /// Whether a value in unary is next, a run just ended.
    value_next: bool,
}

impl<'a> Srl<'a> {
    fn new(data: &'a [u8]) -> Self {
        Srl {
            bits: rlgr::Bits::new(data),
            kp: 8,
            zeros: 0,
            value_next: false,
        }
    }

    /// How many zeros of the run under way are still to hand out: the next
    /// that many coefficients are 0 whatever bits they read.
    fn run(&self) -> usize {
        usize::try_from(self.zeros).unwrap_or(usize::MAX)
    }

    /// `n` of the run's zeros handed out at once, as `n` reads would, `n`
    /// at most [`run`](Self::run).
    fn skip(&mut self, n: usize) {
        self.zeros -= u32::try_from(n).unwrap_or(u32::MAX).min(self.zeros);
    }

    /// The next coefficient, of a band that reads `bits` bits a pass: 0 for
    /// one inside a run, or a signed value of at most `(1 << bits) - 1`.
    fn read(&mut self, bits: u32) -> i32 {
        if self.zeros > 0 {
            self.zeros -= 1;
            return 0;
        }
        let k = self.kp / 8;
        if !self.value_next {
            if self.bits.bit() == 0 {
                // A whole run of 1 << K zeros, and K grows.
                self.zeros = (1u32 << k) - 1;
                self.kp = (self.kp + 4).min(80);
                return 0;
            }
            // The run's last part, K bits of it, then a value.
            self.zeros = self.bits.bits(k);
            self.value_next = true;
            if self.zeros > 0 {
                self.zeros -= 1;
                return 0;
            }
        }
        self.value_next = false;
        let negative = self.bits.bit() == 1;
        self.kp = self.kp.saturating_sub(6);
        // The magnitude less one in unary, 0s ended by a 1, and no
        // terminator at the largest a band's bits can hold.
        let (mut magnitude, most) = (1i32, (1i32 << bits.min(15)) - 1);
        while magnitude < most && self.bits.bit() == 0 {
            magnitude += 1;
        }
        if negative {
            -magnitude
        } else {
            magnitude
        }
    }
}

/// A tile's three components as its 64 x 64 pixels, BGRA: the inverse of
/// MS-RDPRFX 3.1.8.1.3's colour transform, on samples with five fractional
/// bits and luma centred on zero (4,096 is 128 in that form).
fn colours(planes: &[[i16; COEFFICIENTS]]) -> Vec<u8> {
    // The matrix's four coefficients, 1.402525, 0.343730, 0.714401 and
    // 1.769905, scaled by 65,536.
    const CR_R: i32 = 91_916;
    const CB_G: i32 = 22_527;
    const CR_G: i32 = 46_819;
    const CB_B: i32 = 115_992;
    let clip = |v: i32| u8::try_from((dwt::store(v) >> 5).clamp(0, 255)).unwrap_or(0);
    let mut pixels = vec![0xFFu8; TILE * TILE * 4];
    for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let y = (i32::from(planes[0][i]) + 4096) << 16;
        let (cb, cr) = (i32::from(planes[1][i]), i32::from(planes[2][i]));
        pixel[0] = clip((y.wrapping_add(cb.wrapping_mul(CB_B))) >> 16);
        pixel[1] = clip(
            (y.wrapping_sub(cb.wrapping_mul(CB_G))
                .wrapping_sub(cr.wrapping_mul(CR_G)))
                >> 16,
        );
        pixel[2] = clip((y.wrapping_add(cr.wrapping_mul(CR_R))) >> 16);
    }
    pixels
}

/// What of a decoded tile at (`left`, `top`) lies in each of the region's
/// rectangles and on the surface: the region's rectangles are the area a
/// stream updates (2.2.4.2.1.5), and a tile reaches past them. A tile that
/// lies whole in one rectangle, as nearly every tile of a screen does, is
/// handed on as it is and not copied a row at a time.
fn paint(
    tile: Vec<u8>,
    (left, top): (usize, usize),
    rects: &[Rect],
    (width, height): (usize, usize),
    painted: &mut Vec<Painted>,
) {
    let part = |rect: &Rect| {
        let x0 = left.max(rect.x);
        let y0 = top.max(rect.y);
        let x1 = (left + TILE).min(rect.x + rect.width).min(width);
        let y1 = (top + TILE).min(rect.y + rect.height).min(height);
        (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
    };
    let mut parts = rects.iter().filter_map(part);
    let (Some(first), more) = (parts.next(), parts.next()) else {
        return;
    };
    if more.is_none() && first == (left, top, left + TILE, top + TILE) {
        painted.push(Painted {
            x: left,
            y: top,
            width: TILE,
            height: TILE,
            pixels: tile,
        });
        return;
    }
    for (x0, y0, x1, y1) in rects.iter().filter_map(part) {
        let mut pixels = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
        for y in y0..y1 {
            let row = ((y - top) * TILE + (x0 - left)) * 4;
            pixels.extend_from_slice(&tile[row..row + (x1 - x0) * 4]);
        }
        painted.push(Painted {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
            pixels,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// A block: its type, its length with the header's six bytes, its body.
    fn block(kind: u16, body: &[u8]) -> Vec<u8> {
        let mut b = kind.to_le_bytes().to_vec();
        b.extend_from_slice(&(body.len() as u32 + 6).to_le_bytes());
        b.extend_from_slice(body);
        b
    }

    /// A region of one rectangle, one quantisation table of `quant` in
    /// every band, and `tiles`.
    fn region(rect: (u16, u16, u16, u16), quant: u8, flags: u8, tiles: &[Vec<u8>]) -> Vec<u8> {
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

    /// A simple tile at (`x`, `y`) whose three components are `data`.
    fn simple(x: u16, y: u16, flags: u8, data: [&[u8]; 3]) -> Vec<u8> {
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

    #[test]
    fn the_quantisation_values_are_read_in_the_progressive_order() {
        // LL3 1, HL3 2, LH3 3, HH3 4, HL2 5, LH2 6, HH2 7, HL1 8, LH1 9,
        // HH1 10, each the low or the high half of its byte as drawn.
        let quant = Quant::parse(&[0x21, 0x43, 0x65, 0x87, 0xA9]);
        assert_eq!(quant.0, [8, 9, 10, 5, 6, 7, 2, 3, 4, 1]);
        // The shift is the factor and the bit position less one, and never
        // below none.
        assert_eq!(
            quant.shifts(BitPos::default()),
            [7, 8, 9, 4, 5, 6, 1, 2, 3, 0]
        );
        assert_eq!(quant.shifts(Quant([1; 10]))[9], 1);
        assert_eq!(Quant::parse(&[0; 5]).shifts(BitPos::default()), [0; 10]);
    }

    #[test]
    fn a_tile_of_no_coefficients_is_mid_grey_inside_the_regions_rectangle() {
        // Every coefficient zero: luma 0 is 128 once centred, chroma none.
        let stream = region((10, 20, 30, 100), 6, 0, &[simple(0, 0, 0, [&[], &[], &[]])]);
        let mut codec = Progressive::default();
        let painted = codec.decode(&stream, 200, 100).unwrap();
        assert_eq!(painted.len(), 1);
        let p = &painted[0];
        // The tile is rows 0 to 63; the rectangle begins at row 20 and the
        // tile ends before the rectangle does.
        assert_eq!((p.x, p.y, p.width, p.height), (10, 20, 30, 44));
        assert!(p
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| *px == [128, 128, 128, 0xFF]));
        assert_eq!(codec.tiles(), 1);
    }

    /// MS-RDPEGFX 2.2.4.2.1.5: the regions of one frame "can share the
    /// tiles defined in the tiles field of each entry. In this scenario,
    /// tiles are not repeated in successive RFX_PROGRESSIVE_REGION
    /// entries", and a region's rectangles are "completely covered by the
    /// tiles enumerated in the tiles field of this RFX_PROGRESSIVE_REGION
    /// entry and by tiles that were specified in RFX_PROGRESSIVE_REGION
    /// entries that previously appeared within the current frame", where
    /// the frame is the graphics channel's, START_FRAME to END_FRAME, and
    /// "can span multiple" Progressive streams. Windows Server 2025 sends a
    /// playing video so (seen 2026-11-17): a row of tiles in one stream,
    /// under rectangles that cover a corner of them, and the rest of those
    /// tiles' area as a rectangle of the frame's next stream, which carries
    /// none of them. Painted from its own tiles alone, that rectangle kept
    /// the picture before.
    #[test]
    fn a_regions_rectangles_are_painted_from_the_tiles_of_the_frames_earlier_regions_too() {
        let luma = [0xA8, 0x62, 0x6D, 0xFF, 0xF7, 0x00];
        // Tile (0, 0) under a rectangle of its left 16 columns; then, in
        // another stream, tile (1, 0) under one that begins in tile (0, 0).
        let first = region((0, 0, 16, 64), 6, 0, &[simple(0, 0, 0, [&luma, &[], &[]])]);
        let second = region((16, 0, 112, 64), 6, 0, &[simple(1, 0, 0, [&[], &[], &[]])]);
        // The tile whole, as a region of all of it paints it.
        let whole = Progressive::default()
            .decode(
                &region((0, 0, 64, 64), 6, 0, &[simple(0, 0, 0, [&luma, &[], &[]])]),
                128,
                64,
            )
            .unwrap()
            .remove(0)
            .pixels;
        let columns = |from: usize, to: usize| {
            let mut out = Vec::new();
            for row in 0..64 {
                out.extend_from_slice(&whole[(row * 64 + from) * 4..(row * 64 + to) * 4]);
            }
            out
        };

        let mut codec = Progressive::default();
        let painted = codec.decode_in_frame(&first, 128, 64, 7).unwrap();
        assert_eq!(painted.len(), 1);
        assert_eq!((painted[0].x, painted[0].width), (0, 16));
        assert_eq!(painted[0].pixels, columns(0, 16));
        let painted = codec.decode_in_frame(&second, 128, 64, 7).unwrap();
        let rects: Vec<_> = painted
            .iter()
            .map(|p| (p.x, p.y, p.width, p.height))
            .collect();
        assert_eq!(
            rects,
            [(64, 0, 64, 64), (16, 0, 48, 64)],
            "its own tile, then the shared one"
        );
        assert_eq!(
            painted[1].pixels,
            columns(16, 64),
            "the earlier tile's own pixels"
        );

        // A tile of an earlier frame is not shared, nor one of a stream
        // outside any frame, and a tile the region carries itself is
        // painted once.
        for frames in [[Some(7), Some(8)], [None, None], [Some(7), None]] {
            let mut codec = Progressive::default();
            let mut go = |stream: &[u8], frame: Option<u32>| match frame {
                Some(frame) => codec.decode_in_frame(stream, 128, 64, frame).unwrap(),
                None => codec.decode(stream, 128, 64).unwrap(),
            };
            go(&first, frames[0]);
            let painted = go(&second, frames[1]);
            assert_eq!(painted.len(), 1, "{frames:?}");
            assert_eq!(painted[0].x, 64, "{frames:?}");
        }
        let mut codec = Progressive::default();
        codec.decode_in_frame(&first, 128, 64, 7).unwrap();
        let both = region(
            (16, 0, 112, 64),
            6,
            0,
            &[
                simple(0, 0, 0, [&[], &[], &[]]),
                simple(1, 0, 0, [&[], &[], &[]]),
            ],
        );
        let painted = codec.decode_in_frame(&both, 128, 64, 7).unwrap();
        let rects: Vec<_> = painted.iter().map(|p| (p.x, p.width)).collect();
        assert_eq!(rects, [(16, 48), (64, 64)], "each of its own tiles, once");
    }

    /// A shared tile is painted as it was decoded: by the transform of the
    /// region that carried it, whatever the region that shares it uses.
    #[test]
    fn a_shared_tile_keeps_the_transform_it_was_decoded_with() {
        let luma = [0xA8, 0x62, 0x6D, 0xFF, 0xF7, 0x00];
        for (own, sharing) in [
            (0, REGION_REDUCE_EXTRAPOLATE),
            (REGION_REDUCE_EXTRAPOLATE, 0),
        ] {
            let whole = Progressive::default()
                .decode(
                    &region(
                        (0, 0, 64, 64),
                        6,
                        own,
                        &[simple(0, 0, 0, [&luma, &[], &[]])],
                    ),
                    128,
                    64,
                )
                .unwrap()
                .remove(0)
                .pixels;
            let mut codec = Progressive::default();
            codec
                .decode_in_frame(
                    &region((0, 0, 1, 1), 6, own, &[simple(0, 0, 0, [&luma, &[], &[]])]),
                    128,
                    64,
                    3,
                )
                .unwrap();
            let painted = codec
                .decode_in_frame(
                    &region(
                        (0, 0, 128, 64),
                        6,
                        sharing,
                        &[simple(1, 0, 0, [&[], &[], &[]])],
                    ),
                    128,
                    64,
                    3,
                )
                .unwrap();
            assert_eq!(painted.len(), 2);
            assert_eq!(painted[1].pixels, whole, "own={own} sharing={sharing}");
        }
    }

    #[test]
    fn a_tiles_coefficients_are_kept_and_a_difference_tile_adds_to_them() {
        // MS-RDPEGFX 4.1.2.1.1's RLGR1 stream as the luma: -2 first, then
        // eight zeros, then 1, 3, 1, -7, 6, all in HL1. With a quantisation
        // value of 6 each is shifted by five.
        let luma = [0xA8, 0x62, 0x6D, 0xFF, 0xF7, 0x00];
        for extrapolate in [0, REGION_REDUCE_EXTRAPOLATE] {
            let mut codec = Progressive::default();
            let held = |codec: &Progressive| {
                let y = &codec.tiles[&(0, 0)].current[0];
                [y[0], y[9], y[12], y[13], y[14]]
            };
            let whole = region(
                (0, 0, 64, 64),
                6,
                extrapolate,
                &[simple(0, 0, 0, [&luma, &[], &[]])],
            );
            let painted = codec.decode(&whole, 64, 64).unwrap();
            assert_eq!(held(&codec), [-64, 32, -224, 192, 0]);
            assert_eq!((painted[0].width, painted[0].height), (64, 64));
            let first = painted[0].pixels.clone();
            // Grey (no chroma), and not flat: the coefficients show.
            assert!(first
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[0] == px[1] && px[1] == px[2]));
            assert!(first.as_chunks::<4>().0.iter().any(|px| px[0] != 128));
            // The same stream as a difference tile adds to what is held.
            let more = region(
                (0, 0, 64, 64),
                6,
                extrapolate,
                &[simple(0, 0, TILE_DIFFERENCE, [&luma, &[], &[]])],
            );
            let painted = codec.decode(&more, 64, 64).unwrap();
            assert_eq!(held(&codec), [-128, 64, -448, 384, 0]);
            assert_ne!(painted[0].pixels, first);
            // And whole again replaces it.
            let painted = codec.decode(&whole, 64, 64).unwrap();
            assert_eq!(held(&codec), [-64, 32, -224, 192, 0]);
            assert_eq!(painted[0].pixels, first);
        }
    }

    /// MS-RDPEGFX 4.1.2.1.2 and 4.1.2.1.5: the SRL streams of the
    /// specification's example and the values each was made from, with the
    /// bits a pass each band reads.
    #[test]
    fn the_specifications_srl_streams_decode_to_their_values() {
        let mut srl = Srl::new(&[0xA0, 0x01, 0x80, 0x00, 0xC9, 0x49, 0xE0]);
        let four: Vec<i32> = (0..4).map(|_| srl.read(4)).collect();
        let two: Vec<i32> = (0..4).map(|_| srl.read(2)).collect();
        assert_eq!((four, two), (vec![-13, 15, -3, 0], vec![0, -3, 2, -1]));
        let mut srl = Srl::new(&[0xB0]);
        assert_eq!([srl.read(1), srl.read(1), srl.read(1)], [-1, 1, 0]);
        // Past its data a stream is zeros.
        assert_eq!([srl.read(3), srl.read(3)], [0, 0]);
    }

    /// A first-pass tile: `simple` with the quality byte after its flags.
    fn first(x: u16, y: u16, quality: u8, data: [&[u8]; 3]) -> Vec<u8> {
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

    /// A region over one tile with one quantisation table of 6s and one
    /// quality table whose every bit position is `at`.
    fn region_at(at: u8, tiles: &[Vec<u8>]) -> Vec<u8> {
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

    #[test]
    fn an_upgrade_adds_bits_to_what_the_first_pass_left_by_each_coefficients_sign() {
        // The first pass: MS-RDPEGFX 4.1.2.1.1's stream as the luma, -2 at
        // the first coefficient, zeros to the ninth, then 1, 3, 1, -7, 6, at
        // bit position 2: each value stands for four times itself, and with
        // the quantisation of 6 is shifted by 2 + 5.
        let luma = [0xA8, 0x62, 0x6D, 0xFF, 0xF7, 0x00];
        let mut codec = Progressive::default();
        codec
            .decode(&region_at(2, &[first(0, 0, 0, [&luma, &[], &[]])]), 64, 64)
            .unwrap();
        let held = |codec: &Progressive| {
            let y = &codec.tiles[&(0, 0)].current[0];
            [y[0], y[1], y[9], y[12]]
        };
        assert_eq!(held(&codec), [-2 << 7, 0, 1 << 7, -7 << 7]);
        // The upgrade to bit position 0 (quality 0xFF) reads two bits a
        // coefficient: raw for the ones the first pass made nonzero, taken
        // away from a negative one and added to a positive one; SRL for the
        // ones still zero. Raw: 3 for the first (-2*4 - 3 = -11), then 1, 0,
        // 0, 2 (-7*4 - 2 = -30), 0. SRL: the second coefficient +1 ("1",
        // one bit of run 0, sign 0, "1"), then zeros to the stream's end.
        let raw = [0b1101_0000, 0b1000_0000];
        let srl = [0b1001_0000];
        let mut b = vec![0, 0, 0, 0, 0, 0, 0, 0xFF];
        for len in [srl.len() as u16, raw.len() as u16, 0, 0, 0, 0] {
            b.extend_from_slice(&len.to_le_bytes());
        }
        b.extend_from_slice(&srl);
        b.extend_from_slice(&raw);
        let painted = codec
            .decode(&region_at(2, &[block(BLOCK_TILE_UPGRADE, &b)]), 64, 64)
            .unwrap();
        assert_eq!(painted.len(), 1);
        assert_eq!(held(&codec), [-11 << 5, 1 << 5, 5 << 5, -30 << 5]);
        // A second upgrade to the same position has no bits to read.
        codec
            .decode(&region_at(2, &[block(BLOCK_TILE_UPGRADE, &b)]), 64, 64)
            .unwrap();
        assert_eq!(held(&codec), [-11 << 5, 1 << 5, 5 << 5, -30 << 5]);
    }

    #[test]
    fn a_stream_that_is_not_one_is_refused_by_what_is_wrong() {
        let tile = simple(0, 0, 0, [&[], &[], &[]]);
        let good = region((0, 0, 64, 64), 6, 0, std::slice::from_ref(&tile));
        let mut codec = Progressive::default();
        for cut in 1..good.len() {
            assert!(codec.decode(&good[..cut], 64, 64).is_err(), "cut at {cut}");
        }
        for (stream, said) in [
            (
                region((0, 0, 64, 64), 6, 0, &[simple(1, 0, 0, [&[], &[], &[]])]),
                "off its 64x64 surface",
            ),
            (block(BLOCK_TILE_SIMPLE, &[]), "outside a region"),
            (
                region(
                    (0, 0, 64, 64),
                    6,
                    0,
                    &[block(
                        BLOCK_TILE_UPGRADE,
                        &[
                            0, 0, 0, 0, 0, 0, 0, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                        ],
                    )],
                ),
                "which had no first pass",
            ),
            (
                region(
                    (0, 0, 64, 64),
                    6,
                    0,
                    &[block(
                        BLOCK_TILE_FIRST,
                        &[0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0],
                    )],
                ),
                "progressive quality table 3 of 0",
            ),
            (
                region((0, 0, 64, 64), 6, 0, &[block(BLOCK_SYNC, &[])]),
                "among a region's tiles",
            ),
        ] {
            let why = codec.decode(&stream, 64, 64).unwrap_err();
            assert!(why.contains(said), "{why}");
        }
        // A tile naming a quantisation table the region has not.
        let mut other = simple(0, 0, 0, [&[], &[], &[]]);
        other[6] = 3;
        let why = codec
            .decode(&region((0, 0, 64, 64), 6, 0, &[other]), 64, 64)
            .unwrap_err();
        assert!(why.contains("quantisation table 3 of 1"), "{why}");
        // The blocks around a region are read past.
        let mut framed = block(BLOCK_SYNC, &[0xCA, 0xAC, 0xCC, 0xCA, 0, 1]);
        framed.extend(block(BLOCK_CONTEXT, &[0, 0x40, 0, 0]));
        framed.extend(block(BLOCK_FRAME_BEGIN, &[0, 0, 0, 0, 1, 0]));
        framed.extend(good);
        framed.extend(block(BLOCK_FRAME_END, &[]));
        assert_eq!(codec.decode(&framed, 64, 64).unwrap().len(), 1);
    }

    /// An upgrade pass of one component as first written, a coefficient at
    /// a time by its index, which [`refine`] is held to.
    fn refine_by_index(
        current: &mut [i16; COEFFICIENTS],
        sign: &mut [i16; COEFFICIENTS],
        pass: &Pass,
        srl: &mut Srl<'_>,
        raw: &mut rlgr::Bits<'_>,
    ) {
        for (band, &(start, len)) in pass.bands.iter().enumerate() {
            let bits = u32::from(pass.from.0[band].saturating_sub(pass.to.0[band]));
            if bits == 0 {
                continue;
            }
            let shift = pass.shifts[band].min(15);
            for i in start..start + len {
                let input = if band == 9 || sign[i] > 0 {
                    raw.bits(bits).cast_signed()
                } else if sign[i] < 0 {
                    -raw.bits(bits).cast_signed()
                } else {
                    let value = srl.read(bits);
                    sign[i] = dwt::store(value);
                    value
                };
                current[i] = current[i].wrapping_add(dwt::store(input << shift));
            }
        }
    }

    /// Bytes with long runs of 0s and of 1s, as well as anything.
    fn stream(most: usize) -> impl Strategy<Value = Vec<u8>> {
        proptest::collection::vec(
            prop_oneof![Just(0x00u8), Just(0xFFu8), any::<u8>()],
            0..most,
        )
    }

    /// A component's 4,096 values, of every size or only of a picture's.
    fn component() -> impl Strategy<Value = Vec<i16>> {
        prop_oneof![
            proptest::collection::vec(any::<i16>(), COEFFICIENTS),
            proptest::collection::vec(-4096i16..4096, COEFFICIENTS),
        ]
    }

    fn array(values: &[i16]) -> [i16; COEFFICIENTS] {
        let mut a = [0i16; COEFFICIENTS];
        a.copy_from_slice(values);
        a
    }

    proptest! {
        #[test]
        fn an_upgrade_pass_refines_as_it_did_a_coefficient_at_a_time(
            current in component(),
            // Negative, zero and positive signs, zero the most often, as a
            // first pass leaves them.
            signs in proptest::collection::vec(prop_oneof![Just(0i16), Just(0), -3i16..=3], COEFFICIENTS),
            from in proptest::array::uniform10(0u8..16),
            down in proptest::array::uniform10(0u8..16),
            shifts in proptest::array::uniform10(0u32..20),
            extrapolated in any::<bool>(),
            srl_data in stream(200),
            raw_data in stream(400),
        ) {
            let pass = Pass {
                bands: if extrapolated { &BANDS_EXTRAPOLATED } else { &BANDS },
                shifts,
                from: Quant(from),
                to: Quant(std::array::from_fn(|i| from[i].saturating_sub(down[i]))),
            };
            let (mut got, mut got_sign) = (array(&current), array(&signs));
            let (mut want, mut want_sign) = (array(&current), array(&signs));
            refine(&mut got, &mut got_sign, pass, &mut Srl::new(&srl_data), &mut rlgr::Bits::new(&raw_data));
            refine_by_index(
                &mut want,
                &mut want_sign,
                &pass,
                &mut Srl::new(&srl_data),
                &mut rlgr::Bits::new(&raw_data),
            );
            prop_assert_eq!(got.as_slice(), want.as_slice());
            prop_assert_eq!(got_sign.as_slice(), want_sign.as_slice());
        }
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..400)) {
            let mut codec = Progressive::default();
            let _ = codec.decode(&data, 128, 128);
            // And as a tile's components, past the framing.
            let tile = simple(0, 0, 1, [&data, &data, &data]);
            for flags in [0, REGION_REDUCE_EXTRAPOLATE] {
                let painted = codec.decode(&region((0, 0, 128, 128), 6, flags, std::slice::from_ref(&tile)), 128, 128);
                prop_assert!(painted.is_ok());
            }
        }
    }
}
