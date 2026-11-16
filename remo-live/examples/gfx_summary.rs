//! What a graphics capture holds, counted: `cargo run -p remo-live --example
//! gfx_summary -- FILE...` for files `make live_capture` wrote.
//!
//! One line a kind of thing a server sent: each graphics command, each codec
//! of a WireToSurface, and inside the three codecs core is to decode
//! (`docs/design/2026-11-16-a-picture-from-every-server.md`) the features
//! that decide how much of their specification a decoder needs: ClearCodec's
//! glyph flags, layers and subcodecs (MS-RDPEGFX 2.2.4.1), Planar's format
//! header (MS-RDPEGDI 2.2.2.5.1), Progressive's blocks, tile kinds and flags
//! (MS-RDPEGFX 2.2.4.2). Counts and sizes alone: nothing of a picture.

use remo_core::gfx_capture;
use remo_core::protocol::zgfx::ZgfxContext;
use std::collections::BTreeMap;
use std::io::Write as _;

#[derive(Default)]
struct Counts(BTreeMap<String, (usize, usize)>);

impl Counts {
    /// One more of `what`, of `bytes` bytes.
    fn add(&mut self, what: impl Into<String>, bytes: usize) {
        let entry = self.0.entry(what.into()).or_default();
        entry.0 += 1;
        entry.1 += bytes;
    }
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*d.get(at..)?.first_chunk()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(*d.get(at..)?.first_chunk()?) as usize)
}

/// MS-RDPEGFX 2.2.2: the commands by their cmdId.
fn command_name(id: u16) -> String {
    let name = match id {
        0x0001 => "WireToSurface1",
        0x0002 => "WireToSurface2",
        0x0003 => "DeleteEncodingContext",
        0x0004 => "SolidFill",
        0x0005 => "SurfaceToSurface",
        0x0006 => "SurfaceToCache",
        0x0007 => "CacheToSurface",
        0x0008 => "EvictCacheEntry",
        0x0009 => "CreateSurface",
        0x000A => "DeleteSurface",
        0x000B => "StartFrame",
        0x000C => "EndFrame",
        0x000E => "ResetGraphics",
        0x000F => "MapSurfaceToOutput",
        0x0011 => "CacheImportReply",
        0x0013 => "CapsConfirm",
        0x0015 => "MapSurfaceToWindow",
        0x0017 => "MapSurfaceToScaledOutput",
        0x0018 => "MapSurfaceToScaledWindow",
        _ => return format!("command 0x{id:04X}"),
    };
    name.to_owned()
}

/// MS-RDPEGFX 2.2.2.1: codecId.
fn codec_name(id: u16) -> String {
    let name = match id {
        0x0000 => "Uncompressed",
        0x0003 => "RemoteFX",
        0x0008 => "ClearCodec",
        0x0009 => "Progressive",
        0x000A => "Planar",
        0x000B => "AVC420",
        0x000C => "Alpha",
        0x000E => "AVC444",
        0x000F => "AVC444v2",
        _ => return format!("codec 0x{id:04X}"),
    };
    name.to_owned()
}

/// A ClearCodec bitmap stream (MS-RDPEGFX 2.2.4.1).
fn clearcodec(d: &[u8], counts: &mut Counts) -> Option<()> {
    let flags = *d.first()?;
    let mut at = 2;
    for (bit, name) in [
        (0x01, "GLYPH_INDEX"),
        (0x02, "GLYPH_HIT"),
        (0x04, "CACHE_RESET"),
    ] {
        if flags & bit != 0 {
            counts.add(format!("  ClearCodec flag {name}"), 0);
        }
    }
    if flags & 0x01 != 0 {
        at += 2;
    }
    if flags & 0x02 != 0 {
        return Some(());
    }
    if d.len() == at {
        counts.add("  ClearCodec with no composite payload", 0);
        return Some(());
    }
    let (residual, bands, subcodec) = (u32_at(d, at)?, u32_at(d, at + 4)?, u32_at(d, at + 8)?);
    at += 12;
    if residual > 0 {
        counts.add("  ClearCodec residual layer", residual);
    }
    if bands > 0 {
        counts.add("  ClearCodec bands layer", bands);
    }
    let mut sub = d.get(at + residual + bands..)?.get(..subcodec)?;
    while !sub.is_empty() {
        let len = u32_at(sub, 8)?;
        let id = *sub.get(12)?;
        let name = match id {
            0 => "raw",
            1 => "NSCodec",
            2 => "RLEX",
            _ => "unknown",
        };
        counts.add(format!("  ClearCodec subcodec {name}"), len);
        sub = sub.get(13 + len..)?;
    }
    Some(())
}

/// A Planar bitmap stream's format header (MS-RDPEGDI 2.2.2.5.1).
fn planar(d: &[u8], counts: &mut Counts) {
    let Some(&header) = d.first() else { return };
    counts.add(
        format!(
            "  Planar header: colour loss level {}, chroma subsampled {}, RLE {}, no alpha plane {}",
            header & 0x07,
            header & 0x08 != 0,
            header & 0x10 != 0,
            header & 0x20 != 0
        ),
        d.len(),
    );
}

/// A Progressive bitmap stream's blocks (MS-RDPEGFX 2.2.4.2.1).
fn progressive(mut d: &[u8], counts: &mut Counts) -> Option<()> {
    while d.len() >= 6 {
        let (kind, len) = (u16_at(d, 0)?, u32_at(d, 2)?);
        let block = d.get(..len)?;
        match kind {
            0xCCC0 => counts.add("  Progressive SYNC", len),
            0xCCC1 => counts.add("  Progressive FRAME_BEGIN", len),
            0xCCC2 => counts.add("  Progressive FRAME_END", len),
            0xCCC3 => {
                let flags = *block.get(9)?;
                counts.add(
                    format!(
                        "  Progressive CONTEXT: tile size {}, sub-band diffing {}",
                        u16_at(block, 7)?,
                        flags & 0x01 != 0
                    ),
                    len,
                );
            }
            0xCCC4 => {
                let (rects, quants, prog_quants) = (
                    usize::from(u16_at(block, 7)?),
                    *block.get(9)?,
                    *block.get(10)?,
                );
                let flags = *block.get(11)?;
                counts.add(
                    format!(
                        "  Progressive REGION: reduce-extrapolate {}, {} progressive quality tables",
                        flags & 0x01 != 0,
                        prog_quants
                    ),
                    len,
                );
                let tiles_at =
                    18 + rects * 8 + usize::from(quants) * 5 + usize::from(prog_quants) * 16;
                tiles(block.get(tiles_at..)?, counts)?;
            }
            _ => counts.add(format!("  Progressive block 0x{kind:04X}"), len),
        }
        if len < 6 {
            return None;
        }
        d = &d[len..];
    }
    Some(())
}

/// The tile blocks of a region (MS-RDPEGFX 2.2.4.2.1.5.1 to .3).
fn tiles(mut d: &[u8], counts: &mut Counts) -> Option<()> {
    while d.len() >= 6 {
        let (kind, len) = (u16_at(d, 0)?, u32_at(d, 2)?);
        let block = d.get(..len)?;
        match kind {
            0xCCC5 => counts.add(
                format!("    tile SIMPLE, difference {}", block.get(13)? & 0x01 != 0),
                len,
            ),
            0xCCC6 => counts.add(
                format!(
                    "    tile FIRST, difference {}, quality {}",
                    block.get(13)? & 0x01 != 0,
                    block.get(14)?
                ),
                len,
            ),
            0xCCC7 => counts.add(format!("    tile UPGRADE, quality {}", block.get(13)?), len),
            _ => counts.add(format!("    tile block 0x{kind:04X}"), len),
        }
        if len < 6 {
            return None;
        }
        d = &d[len..];
    }
    Some(())
}

fn summarise(file: &[u8]) -> Result<Counts, String> {
    let mut counts = Counts::default();
    let mut zgfx = ZgfxContext::new();
    for message in gfx_capture::messages(file)? {
        let data = zgfx.decompress(message).map_err(|e| e.to_string())?;
        let mut d = &data[..];
        while d.len() >= 8 {
            let (id, len) = (u16_at(d, 0).unwrap_or(0), u32_at(d, 4).unwrap_or(0));
            let Some(body) = d.get(8..len) else { break };
            counts.add(command_name(id), len);
            match id {
                0x0001 if body.len() >= 17 => {
                    let codec = u16_at(body, 2).unwrap_or(0);
                    let stream = &body[17..];
                    counts.add(format!(" {}", codec_name(codec)), stream.len());
                    match codec {
                        0x0008 if clearcodec(stream, &mut counts).is_none() => {
                            counts.add("  ClearCodec stream the summary could not walk", 0);
                        }
                        0x000A => planar(stream, &mut counts),
                        _ => {}
                    }
                }
                0x0002 if body.len() >= 13 => {
                    counts.add(" Progressive", body.len() - 13);
                    if progressive(&body[13..], &mut counts).is_none() {
                        counts.add("  Progressive stream the summary could not walk", 0);
                    }
                }
                _ => {}
            }
            d = &d[len..];
        }
    }
    Ok(counts)
}

fn main() {
    let mut out = std::io::stdout().lock();
    for path in std::env::args().skip(1) {
        let said = match std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|f| summarise(&f))
        {
            Ok(counts) => counts
                .0
                .iter()
                .map(|(what, (n, bytes))| format!("{n:>7} {bytes:>10} B  {what}\n"))
                .collect::<String>(),
            Err(why) => format!("{why}\n"),
        };
        // A closed pipe ends the listing; there is nobody left to tell.
        if write!(out, "== {path}\n{said}").is_err() {
            return;
        }
    }
}
