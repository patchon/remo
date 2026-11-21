//! Core's bitmap decoders against FreeRDP's, on recordings of real servers
//! (`docs/design/2026-11-16-a-picture-from-every-server.md`, The tests).
//!
//! A recording (`gfx_capture`, made by `make live_capture`) is replayed into
//! a handler, each ClearCodec, Planar and Progressive bitmap stream it reads
//! is decoded by the decoder the handler uses, and the SHA-256 of the
//! result is compared with the one `make gfx_oracle` wrote beside the
//! recording from FreeRDP's decoding of the same stream. The three codecs
//! are exact integer arithmetic, so the comparison is equality.
//!
//! A recording holds the remote screen, so none is in the tree: the test
//! reads the directory `REMO_GFX_CAPTURES` names and is ignored without it
//! (`make gfx_replay`).

use super::{RdpgfxHandler, WireEvent};
use crate::gfx_capture;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::rc::Rc;

/// MS-RDPEGFX 2.2.2.1's codecId for the three codecs compared.
const CLEARCODEC: u16 = 0x0008;
const PROGRESSIVE: u16 = 0x0009;
const PLANAR: u16 = 0x000A;

/// What a replay heard that the comparison needs, in order: the surfaces
/// coming and going, as the oracle is told of them, and the bitmap streams.
enum Heard {
    Surface {
        id: u16,
        width: u16,
        height: u16,
    },
    /// A frame began: the oracle hands its id to FreeRDP's Progressive
    /// decoder, whose regions share their tiles within a frame.
    Frame {
        id: u32,
    },
    DeleteSurface {
        id: u16,
    },
    Reset,
    Stream(Stream),
}

/// A bitmap stream of a recording, kept past the replay that read it.
struct Stream {
    surface: u16,
    codec: u16,
    width: u16,
    height: u16,
    bytes: Vec<u8>,
}

/// The name `tools/gfx_oracle` gives a codec in its `.expected` lines.
fn oracle_name(codec: u16) -> &'static str {
    match codec {
        CLEARCODEC => "clear",
        PLANAR => "planar",
        _ => "progressive",
    }
}

/// The SHA-256, in hex, of BGRA pixels as the oracle hashes them: blue,
/// green and red, the fourth byte left out.
fn hash_bgr(bgra: &[u8]) -> String {
    let mut sha = Sha256::new();
    for pixel in bgra.as_chunks::<4>().0 {
        sha.update(&pixel[..3]);
    }
    sha.finalize().iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

#[test]
fn the_hash_leaves_the_fourth_byte_out() {
    assert_eq!(
        hash_bgr(&[1, 2, 3, 0, 4, 5, 6, 0]),
        hash_bgr(&[1, 2, 3, 255, 4, 5, 6, 9])
    );
    assert_ne!(hash_bgr(&[1, 2, 3, 0]), hash_bgr(&[3, 2, 1, 0]));
    // SHA-256 of the three bytes 01 02 03.
    assert_eq!(
        hash_bgr(&[1, 2, 3, 0]),
        "039058c6f2c0cb492c533b0a4d14ef77cc0f78abccced5287d84a1a2011cfb81"
    );
}

/// What a recording holds for the comparison, in the order the handler
/// read it.
fn heard(file: &[u8]) -> Result<Vec<Heard>, String> {
    let found = Rc::new(RefCell::new(Vec::new()));
    let into = Rc::clone(&found);
    let mut gfx = RdpgfxHandler::new();
    gfx.set_wire_tap(Box::new(move |event| {
        let item = match event {
            WireEvent::Surface { id, width, height } => Heard::Surface { id, width, height },
            WireEvent::DeleteSurface { id } => Heard::DeleteSurface { id },
            WireEvent::Reset => Heard::Reset,
            WireEvent::Frame { id } => Heard::Frame { id },
            WireEvent::Stream {
                surface,
                codec: codec @ (CLEARCODEC | PROGRESSIVE | PLANAR),
                width,
                height,
                stream,
                ..
            } => Heard::Stream(Stream {
                surface,
                codec,
                width,
                height,
                bytes: stream.to_vec(),
            }),
            _ => return,
        };
        into.borrow_mut().push(item);
    }));
    for message in gfx_capture::messages(file)? {
        gfx.process(message).map_err(|e| e.to_string())?;
    }
    drop(gfx);
    Ok(Rc::try_unwrap(found).map_or_else(|_| Vec::new(), RefCell::into_inner))
}

/// A surface as the oracle keeps it for Progressive: the decoder, and
/// what Progressive streams alone have painted, from black.
struct ProgressiveSurface {
    decoder: super::progressive::Progressive,
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

/// The decoders that keep something from one stream to the next, as a
/// handler keeps them for its channel.
struct Decoders {
    clear: super::clear::ClearCodec,
    surfaces: std::collections::HashMap<u16, ProgressiveSurface>,
    /// The frame that began last, 0 before any: what the oracle hands
    /// FreeRDP's Progressive decoder with each stream.
    frame: u32,
}

/// What core decodes one stream to, hashed as the oracle hashes it, or
/// `None` for a stream core does not decode.
fn decoded(decoders: &mut Decoders, stream: &Stream) -> Option<String> {
    decoded_and_kept(decoders, stream, None).ok()
}

/// [`decoded`], with the pixels hashed written to `keep` as well: for
/// finding where they differ from FreeRDP's. They are the remote screen's,
/// so `keep` is a path beside the capture, under `recordings/`. A stream
/// core refuses is its reason, which names sizes and counts alone.
fn decoded_and_kept(
    decoders: &mut Decoders,
    stream: &Stream,
    keep: Option<&std::path::Path>,
) -> Result<String, String> {
    let kept = |pixels: &[u8]| {
        if let Some(path) = keep {
            std::fs::write(path, pixels).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        }
    };
    let (width, height) = (usize::from(stream.width), usize::from(stream.height));
    match stream.codec {
        // Onto black, as the oracle's rectangle begins.
        CLEARCODEC => {
            let mut canvas = vec![0u8; width * height * 4];
            decoders
                .clear
                .decode(&stream.bytes, width, height, &mut canvas)?;
            kept(&canvas);
            Ok(hash_bgr(&canvas))
        }
        PLANAR => {
            let pixels =
                super::planar_pixels(&stream.bytes, width, height).ok_or("planar: refused")?;
            kept(&pixels);
            Ok(hash_bgr(&pixels))
        }
        // The whole surface after the stream, as the oracle hashes it.
        _ => {
            let surface = decoders
                .surfaces
                .get_mut(&stream.surface)
                .ok_or("progressive: a surface the capture did not make")?;
            let painted = surface.decoder.decode_in_frame(
                &stream.bytes,
                surface.width,
                surface.height,
                decoders.frame,
            )?;
            for p in painted {
                for row in 0..p.height {
                    let at = ((p.y + row) * surface.width + p.x) * 4;
                    surface.pixels[at..at + p.width * 4]
                        .copy_from_slice(&p.pixels[row * p.width * 4..(row + 1) * p.width * 4]);
                }
            }
            kept(&surface.pixels);
            Ok(hash_bgr(&surface.pixels))
        }
    }
}

/// Compare one recording with its `.expected`: how many streams of each
/// codec match, and the first that does not.
fn compare(name: &str, file: &[u8], expected: &str) -> Result<String, String> {
    let heard = heard(file).map_err(|e| format!("{name}: {e}"))?;
    let lines: Vec<&str> = expected.lines().collect();
    let count = heard
        .iter()
        .filter(|h| matches!(h, Heard::Stream(_)))
        .count();
    if lines.len() != count {
        return Err(format!(
            "{name}: {count} streams and {} expected lines: run make gfx_oracle again",
            lines.len()
        ));
    }
    // codec -> (matching, all, the first that differs)
    let mut tally: BTreeMap<&str, (usize, usize, Option<String>)> = BTreeMap::new();
    let mut decoders = Decoders {
        clear: super::clear::ClearCodec::new(),
        surfaces: std::collections::HashMap::new(),
        frame: 0,
    };
    let mut index = 0usize;
    for item in &heard {
        let stream = match item {
            Heard::Surface { id, width, height } => {
                let (width, height) = (usize::from(*width), usize::from(*height));
                decoders.surfaces.insert(
                    *id,
                    ProgressiveSurface {
                        decoder: super::progressive::Progressive::default(),
                        width,
                        height,
                        pixels: vec![0; width * height * 4],
                    },
                );
                continue;
            }
            Heard::DeleteSurface { id } => {
                decoders.surfaces.remove(id);
                continue;
            }
            Heard::Reset => {
                decoders.surfaces.clear();
                continue;
            }
            Heard::Frame { id } => {
                decoders.frame = *id;
                continue;
            }
            Heard::Stream(stream) => stream,
        };
        let line = lines[index];
        let codec = oracle_name(stream.codec);
        let want = line
            .strip_prefix(&format!("{index} {codec} "))
            .ok_or_else(|| format!("{name}: expected line {index} is not this stream's: {line}"))?;
        let entry = tally.entry(codec).or_default();
        entry.1 += 1;
        let got = decoded(&mut decoders, stream);
        index += 1;
        match got {
            Some(got) if got == want => entry.0 += 1,
            got => {
                entry.2.get_or_insert_with(|| {
                    format!(
                        "stream {}, {}x{}, {} bytes: {}",
                        index - 1,
                        stream.width,
                        stream.height,
                        stream.bytes.len(),
                        if got.is_some() {
                            "decoded differently"
                        } else {
                            "not decoded"
                        }
                    )
                });
            }
        }
    }
    let mut said = String::new();
    let mut all_match = true;
    for (codec, (matching, all, first)) in &tally {
        let _ = write!(said, "\n  {name}: {codec} {matching}/{all}");
        if let Some(first) = first {
            all_match = false;
            let _ = write!(said, " (first: {first})");
        }
    }
    if all_match {
        Ok(said)
    } else {
        Err(said)
    }
}

#[test]
#[ignore = "needs recordings of real servers: make gfx_replay"]
fn recordings_decode_as_freerdp_decodes_them() {
    let dir = std::env::var("REMO_GFX_CAPTURES").expect("REMO_GFX_CAPTURES: a directory");
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{dir}: {e}"))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|x| x == "gfx"))
        .collect();
    names.sort();
    // Every recording's tally is said when one differs, the matching ones
    // too: what already decodes right is half of what a failure tells.
    let (mut compared, mut differs, mut report) = (0, false, String::new());
    for path in names {
        let Ok(expected) = std::fs::read_to_string(path.with_extension("gfx.expected")) else {
            continue;
        };
        let file = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        compared += 1;
        match compare(&name, &file, &expected) {
            Ok(said) => report.push_str(&said),
            Err(said) => {
                differs = true;
                report.push_str(&said);
            }
        }
    }
    assert!(
        compared > 0,
        "{dir} holds no recording with its .expected: make gfx_oracle"
    );
    assert!(
        !differs,
        "streams core does not decode as FreeRDP does:{report}"
    );
}

/// The kinds of answer the two decoders can give one fuzzed stream.
fn kind(got: Option<&str>, want: &str) -> &'static str {
    match (got, want == "refused") {
        (Some(got), false) if got == want => "same",
        (Some(_), false) => "decoded differently",
        (None, true) => "both refused",
        (Some(_), true) => "core decodes, FreeRDP refuses",
        (None, false) => "FreeRDP decodes, core refuses",
    }
}

/// The fuzz targets' graphics inputs, each made a capture of the messages
/// it sends (the fuzzing campaign of 2026-11-21), against what FreeRDP
/// decodes each stream to, `tools/gfx_oracle` over each capture: every
/// stream sorted by whether the two decode it and to what, and the first
/// of each kind named. A capture's decoders keep state from stream to stream
/// (ClearCodec's storages, Progressive's tiles), so after the first stream
/// the two treat differently every later one of that capture may differ
/// for that reason alone: the first of each capture is tallied apart, and
/// those are the ones named. FreeRDP paints a Progressive stream's tiles as
/// it reads them, so one it then refuses may have painted, where core
/// refuses a stream whole: the first differences with no stream refused
/// before them in their capture are tallied apart again, and named first.
/// A report, not a check: a stream made by a fuzzer that the two treat
/// differently is read before it is anyone's fault. It is written beside
/// the captures as `report.txt`, counts and sizes alone, since core's
/// sources print nothing (`tests/no_direct_output.rs`). With
/// `REMO_GFX_DUMP` naming a directory, the pixels core decoded each stream
/// to are written there as `<capture>.<stream>.core`.
#[test]
#[ignore = "needs captures made of fuzz inputs and their .expected: REMO_GFX_DIFF"]
fn fuzzed_streams_against_freerdp() {
    let dir = std::env::var("REMO_GFX_DIFF").expect("REMO_GFX_DIFF: a directory");
    let dump = std::env::var("REMO_GFX_DUMP").ok();
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{dir}: {e}"))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|x| x == "gfx"))
        .collect();
    names.sort();
    let mut tally: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut first: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut unrefused: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut unrefused_named: Vec<String> = Vec::new();
    let mut examples: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let (mut captures, mut skipped) = (0, 0);
    for path in names {
        let Ok(expected) = std::fs::read_to_string(path.with_extension("gfx.expected")) else {
            skipped += 1;
            continue;
        };
        let file = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let Ok(heard) = heard(&file) else {
            skipped += 1;
            continue;
        };
        let lines: Vec<&str> = expected.lines().collect();
        let count = heard
            .iter()
            .filter(|h| matches!(h, Heard::Stream(_)))
            .count();
        if lines.len() != count {
            skipped += 1;
            continue;
        }
        captures += 1;
        let mut decoders = Decoders {
            clear: super::clear::ClearCodec::new(),
            surfaces: std::collections::HashMap::new(),
            frame: 0,
        };
        let mut index = 0usize;
        let mut agreed = true;
        let mut refused_before = false;
        for item in &heard {
            let stream = match item {
                Heard::Surface { id, width, height } => {
                    let (width, height) = (usize::from(*width), usize::from(*height));
                    decoders.surfaces.insert(
                        *id,
                        ProgressiveSurface {
                            decoder: super::progressive::Progressive::default(),
                            width,
                            height,
                            pixels: vec![0; width * height * 4],
                        },
                    );
                    continue;
                }
                Heard::DeleteSurface { id } => {
                    decoders.surfaces.remove(id);
                    continue;
                }
                Heard::Reset => {
                    decoders.surfaces.clear();
                    continue;
                }
                Heard::Frame { id } => {
                    decoders.frame = *id;
                    continue;
                }
                Heard::Stream(stream) => stream,
            };
            let codec = oracle_name(stream.codec);
            let want = lines[index]
                .strip_prefix(&format!("{index} {codec} "))
                .unwrap_or("");
            let keep = dump
                .as_ref()
                .map(|d| std::path::Path::new(d).join(format!("{name}.{index}.core")));
            let got = decoded_and_kept(&mut decoders, stream, keep.as_deref());
            let k = kind(got.as_deref().ok(), want);
            *tally.entry((codec, k)).or_default() += 1;
            let differs = k != "same" && k != "both refused";
            let said = examples.entry(k).or_default();
            if differs && agreed && !refused_before {
                *unrefused.entry((codec, k)).or_default() += 1;
                if k == "decoded differently" && unrefused_named.len() < 64 {
                    unrefused_named.push(format!(
                        "{name} stream {index}: {codec}, {} bytes",
                        stream.bytes.len()
                    ));
                }
            }
            if differs && agreed {
                *first.entry((codec, k)).or_default() += 1;
                if let Err(why) = &got {
                    // The reason with its numbers left out, so that one
                    // rule's refusals are counted together.
                    let rule: String = why
                        .chars()
                        .map(|c| if c.is_ascii_digit() { '#' } else { c })
                        .collect();
                    *reasons.entry(format!("{codec}: {rule}")).or_default() += 1;
                }
            }
            if differs && agreed && said.len() < 12 {
                said.push(format!(
                    "{name} stream {index}: {codec} {}x{} on surface {}, {} bytes",
                    stream.width,
                    stream.height,
                    stream.surface,
                    stream.bytes.len()
                ));
            }
            agreed &= !differs;
            refused_before |= want == "refused" || got.is_err();
            index += 1;
        }
    }
    let mut report = format!("{captures} captures compared, {skipped} skipped\n");
    for ((codec, k), n) in &tally {
        let _ = writeln!(report, "  {codec}: {k}: {n}");
    }
    report.push_str("the first the two treat differently in a capture:\n");
    for ((codec, k), n) in &first {
        let _ = writeln!(report, "  {codec}: {k}: {n}");
    }
    report.push_str("of those, with no stream refused before them in the capture:\n");
    for ((codec, k), n) in &unrefused {
        let _ = writeln!(report, "  {codec}: {k}: {n}");
    }
    for s in &unrefused_named {
        let _ = writeln!(report, "    {s}");
    }
    report.push_str("why core refused the first FreeRDP decodes:\n");
    let mut by_count: Vec<_> = reasons.iter().collect();
    by_count.sort_by(|a, b| b.1.cmp(a.1));
    for (rule, n) in by_count.iter().take(16) {
        let _ = writeln!(report, "  {n} {rule}");
    }
    for (k, said) in &examples {
        if *k != "same" && *k != "both refused" {
            let _ = writeln!(report, "{k}:");
            for s in said {
                let _ = writeln!(report, "  {s}");
            }
        }
    }
    let out = std::path::Path::new(&dir).join("report.txt");
    std::fs::write(&out, report).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
}
