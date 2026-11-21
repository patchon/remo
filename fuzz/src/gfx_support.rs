//! What the graphics targets share (`gfx_ops` and the three codec targets):
//! a reader of the input, the wire's builders, and the model every output
//! of the handler is held to.
//!
//! The model is the handler's documented contract, checked after each call,
//! so that a target finds a picture shown that was never kept as well as a
//! panic:
//!
//! - a bitmap of the graphics channel is 32 bpp, at least a pixel, its
//!   inclusive right and bottom edges `width - 1` and `height - 1` past its
//!   corner (`Bitmap::dest_right`), and its data exactly its pixels;
//! - an H.264 event holds a NAL unit as `annexb::nal_units` finds them
//!   (`H264NalEvent::data`), names its regions, at most
//!   `MAX_PICTURE_REGIONS` of them (`H264NalEvent::regions`), and carries a
//!   ticket only from a handler that acknowledges frames once decoded, and
//!   then with a region (`H264NalEvent::kept`);
//! - a kept picture is shown at most once and released at most once, never
//!   shown once released, and every step names a ticket an event carried,
//!   at a place among the call's bitmaps that does not go back
//!   (`take_picture_steps`);
//! - a read names a kept picture not yet released, with an even corner and
//!   a size (`Readback`, the design's 4:2:0 chroma grid), and while one is
//!   awaited no message is dispatched (`awaits_picture`).
//!
//! And it does with each picture what the wasm does before the page sees
//! it (`remo-wasm/src/events.rs`): the parts of the desktop the last
//! ResetGraphics named, by `served_parts` as `resize_parts` makes them,
//! the picture's clip to them (`picture_clip`) and its regions cut to that
//! clip (`PictureClip::painted`), the server's numbers all of them. A clip
//! is never empty and lies in its part, or the desktop with none; every
//! rectangle painted lies in the clip.

use remo_core::avc::annexb;
use remo_core::bitmap::Bitmap;
use remo_core::display::monitors::{picture_clip, served_parts, DesktopPart};
use remo_core::protocol::rdpgfx::{
    GfxOutput, GraphicsReset, H264NalEvent, PictureStep, RdpgfxHandler, Readback,
};
use remo_core::Monitor;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

#[path = "../../remo-core/tests/core_rdpgfx_wire/mod.rs"]
pub(crate) mod wire;

/// MS-RDPEGFX 2.2.4.4's regionRects, as many as an event names before core
/// hands on their bounding box instead (`MAX_PICTURE_REGIONS`).
const MAX_PICTURE_REGIONS: usize = 256;

/// The input, read from the front; every read past its end is `None`, which
/// ends the run.
pub(crate) struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self(data)
    }

    pub(crate) fn u8(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }

    pub(crate) fn u16(&mut self) -> Option<u16> {
        let (b, rest) = self.0.split_first_chunk::<2>()?;
        self.0 = rest;
        Some(u16::from_le_bytes(*b))
    }

    pub(crate) fn u32(&mut self) -> Option<u32> {
        let (b, rest) = self.0.split_first_chunk::<4>()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*b))
    }

    /// The next `len` bytes, or as many as are left.
    pub(crate) fn up_to(&mut self, len: usize) -> &'a [u8] {
        let (now, rest) = self.0.split_at(len.min(self.0.len()));
        self.0 = rest;
        now
    }

    /// Whatever is left.
    pub(crate) fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.0)
    }
}

/// The handler's messages, each as the graphics channel carries it: one
/// uncompressed ZGFX segment, or several where a message is longer than
/// one holds (MS-RDPEGFX 2.2.5.1, 2.2.5.3).
pub(crate) fn message(pdus: &[u8]) -> Vec<u8> {
    const SEGMENT: usize = 65_535;
    if pdus.len() <= SEGMENT {
        wire::zgfx_raw(pdus)
    } else {
        wire::zgfx_multipart(&pdus.chunks(SEGMENT).collect::<Vec<_>>())
    }
}

/// What the model knows of one handler's tickets and its read.
pub(crate) struct Model {
    /// Whether the handler acknowledges frames once decoded, which is when
    /// pictures are kept.
    decode: bool,
    given: HashSet<u32>,
    shown: HashSet<u32>,
    released: HashSet<u32>,
    /// The read awaited, if one is.
    pub(crate) waiting: Option<Readback>,
    /// The frame ids the H.264 events carried, for the frontend's reports.
    pub(crate) frames: Vec<u32>,
    /// A digest of every output so far, in order, for the second run.
    digest: DefaultHasher,
    /// The desktop and its parts as the last ResetGraphics named them.
    desktop: (u16, u16),
    parts: Vec<Option<DesktopPart>>,
}

impl Model {
    pub(crate) fn new(decode: bool) -> Self {
        Self {
            decode,
            given: HashSet::new(),
            shown: HashSet::new(),
            released: HashSet::new(),
            waiting: None,
            frames: Vec::new(),
            digest: DefaultHasher::new(),
            desktop: (0, 0),
            parts: Vec::new(),
        }
    }

    pub(crate) fn digest(&self) -> u64 {
        self.digest.finish()
    }

    /// The output of a `process` (`dispatch` true) or a `picture_pixels`
    /// call, and the steps, read and pictures it left in the handler.
    pub(crate) fn after(&mut self, gfx: &mut RdpgfxHandler, out: GfxOutput, dispatch: bool) {
        let (bitmaps, nals, _responses, reset) = out;
        let steps = gfx.take_picture_steps();
        let read = gfx.take_picture_read();
        let painted = gfx.take_painted();

        if dispatch && self.waiting.is_some() {
            // Nothing is dispatched while a read is awaited, and a message
            // can only queue behind it: the wait ends at an answer, or past
            // MAX_QUEUED_BYTES, which no input of this target reaches.
            assert!(
                gfx.awaits_picture(),
                "a message ended the wait for picture {:?}",
                self.waiting
            );
            assert!(
                bitmaps.is_empty() && nals.is_empty() && steps.is_empty() && read.is_none(),
                "a message was dispatched while picture {:?} was awaited: {} bitmaps, {} \
                 events, {} steps",
                self.waiting,
                bitmaps.len(),
                nals.len(),
                steps.len()
            );
        }

        for b in &bitmaps {
            check_bitmap(b);
            (b.dest_left, b.dest_top, b.width, b.height).hash(&mut self.digest);
            b.data.hash(&mut self.digest);
        }
        if let Some(r) = &reset {
            self.resized(r);
        }
        for nal in &nals {
            self.clip(nal);
            assert!(
                annexb::nal_units(&nal.data).next().is_some(),
                "an H.264 event of {} bytes holds no NAL unit",
                nal.data.len()
            );
            let regions = nal
                .regions
                .as_ref()
                .expect("the handler names an event's regions");
            assert!(
                regions.len() <= MAX_PICTURE_REGIONS,
                "an event names {} regions",
                regions.len()
            );
            if let Some(ticket) = nal.kept {
                assert!(
                    self.decode,
                    "picture {ticket} kept by a handler that decodes nothing"
                );
                assert!(!regions.is_empty(), "picture {ticket} kept with no region");
                assert!(self.given.insert(ticket), "ticket {ticket} given twice");
            }
            self.frames.push(nal.frame_id);
            (nal.surface_id, nal.frame_id, nal.kept, &nal.data).hash(&mut self.digest);
            for r in regions {
                (r.left, r.top, r.right, r.bottom).hash(&mut self.digest);
            }
        }

        let mut at = 0;
        for &(index, step) in &steps {
            assert!(
                index >= at && index <= bitmaps.len(),
                "step {step:?} at {index}, after one at {at}, of {} bitmaps",
                bitmaps.len()
            );
            at = index;
            match step {
                PictureStep::Show(t) => {
                    assert!(self.given.contains(&t), "picture {t} shown, never kept");
                    assert!(
                        !self.released.contains(&t),
                        "picture {t} shown once released"
                    );
                    assert!(self.shown.insert(t), "picture {t} shown twice");
                }
                PictureStep::Release(t) => {
                    assert!(self.given.contains(&t), "picture {t} released, never kept");
                    assert!(self.released.insert(t), "picture {t} released twice");
                }
                _ => {}
            }
        }
        // The order of releases on different surfaces is no part of the
        // contract, so the digest takes the steps as a set.
        let mut sorted: Vec<String> = steps.iter().map(|s| format!("{s:?}")).collect();
        sorted.sort();
        sorted.hash(&mut self.digest);

        if let Some(r) = read {
            assert!(
                self.given.contains(&r.ticket) && !self.released.contains(&r.ticket),
                "a read of picture {}, which is not kept",
                r.ticket
            );
            assert!(
                r.left % 2 == 0 && r.top % 2 == 0 && r.width > 0 && r.height > 0,
                "a read of {r:?}"
            );
            assert!(gfx.awaits_picture(), "a read asked and not awaited: {r:?}");
            format!("{r:?}").hash(&mut self.digest);
            self.waiting = Some(r);
        } else if !gfx.awaits_picture() {
            self.waiting = None;
        }
        (painted.pictures, reset.map(|r| format!("{r:?}"))).hash(&mut self.digest);
    }

    /// The parts of the desktop a ResetGraphics names, as the wasm makes
    /// them for `onResize` with no layout asked for (`resize_parts`).
    fn resized(&mut self, reset: &GraphicsReset) {
        let as_served: Vec<Monitor> = reset
            .monitors
            .iter()
            .map(|m| Monitor {
                left: m.left,
                top: m.top,
                width: m.width,
                height: m.height,
                primary: m.primary,
                scale: None,
            })
            .collect();
        self.parts = served_parts(&as_served, &reset.monitors);
        self.desktop = (reset.width, reset.height);
    }

    /// A picture's clip and what of it is painted, as the wasm hands them
    /// to the page (`picture_rects`, `clip_fields`).
    fn clip(&self, nal: &H264NalEvent) {
        let origin = (nal.dest_left, nal.dest_top);
        let visible = (nal.visible_width, nal.visible_height);
        let Some(clip) = picture_clip(&self.parts, self.desktop, origin, visible) else {
            return;
        };
        let bound = match clip.part {
            Some(i) => self.parts[i].expect("the part holding the picture"),
            None => DesktopPart {
                origin: (0, 0),
                size: self.desktop,
            },
        };
        assert!(
            clip.area.size.0 > 0 && clip.area.size.1 > 0 && within(&clip.area, &bound),
            "a picture at {origin:?} of {visible:?} clipped to {:?} in {bound:?}",
            clip.area
        );
        let regions = nal.regions.iter().flatten();
        for rect in clip.painted(origin, regions.map(|r| (r.left, r.top, r.right, r.bottom))) {
            assert!(
                within(&rect, &clip.area),
                "a picture at {origin:?} paints {rect:?} past its clip {:?}",
                clip.area
            );
        }
    }
}

/// Whether `inner` lies in `outer`.
fn within(inner: &DesktopPart, outer: &DesktopPart) -> bool {
    let span = |p: &DesktopPart, axis: usize| {
        let (from, len) = if axis == 0 {
            (p.origin.0, p.size.0)
        } else {
            (p.origin.1, p.size.1)
        };
        (i64::from(from), i64::from(from) + i64::from(len))
    };
    (0..2).all(|axis| {
        let (a, b) = (span(inner, axis), span(outer, axis));
        a.0 >= b.0 && a.1 <= b.1
    })
}

/// A bitmap of the graphics channel: core paints it from a surface, 32 bpp.
fn check_bitmap(b: &Bitmap) {
    assert!(
        b.bits_per_pixel == 32 && b.width > 0 && b.height > 0,
        "a bitmap of {}x{} at {} bpp",
        b.width,
        b.height,
        b.bits_per_pixel
    );
    let edge = |from: i32, size: i32| i64::from(from) + i64::from(size) - 1;
    assert!(
        i64::from(b.dest_right) == edge(b.dest_left, b.width)
            && i64::from(b.dest_bottom) == edge(b.dest_top, b.height),
        "a bitmap of {}x{} from ({}, {}) to ({}, {})",
        b.width,
        b.height,
        b.dest_left,
        b.dest_top,
        b.dest_right,
        b.dest_bottom
    );
    let pixels = usize::try_from(b.width).unwrap_or(0) * usize::try_from(b.height).unwrap_or(0);
    assert_eq!(
        b.data.len(),
        pixels * 4,
        "a bitmap of {}x{} with {} bytes",
        b.width,
        b.height,
        b.data.len()
    );
}
