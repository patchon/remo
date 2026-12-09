//! The graphics pipeline (MS-RDPEGFX).
//!
//! The modern display path: the server draws into off-screen *surfaces*, maps
//! them onto the output, and sends their contents as wire-to-surface commands
//! in one of several codecs. This client draws uncompressed data itself and
//! hands H.264, in its AVC420, AVC444 and AVC444v2 forms, to the frontend
//! undecoded ([`H264NalEvent`]); RemoteFX, ClearCodec, Planar, Alpha and
//! Progressive are said once a channel and not drawn. Most of it
//! arrives ZGFX-compressed
//! ([`zgfx`](crate::protocol::zgfx)) inside the `rdpgfx` dynamic channel.
//!
//! Frames are flow-controlled: the server will stop sending unless each frame
//! is acknowledged, which is why the session queues acks it could not send
//! rather than dropping them.

use crate::avc::annexb;
use crate::bitmap::{Bitmap, BitmapCodecs, Painted};
use crate::core::lines::{log_per_message, PerMessage};
use crate::error::RdpError;
use crate::protocol::zgfx::ZgfxContext;
use std::cell::Cell;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::rc::Rc;

mod blit;
mod cache;
mod clear;
mod codec;
mod pdu;
mod progressive;
mod regions;
#[cfg(test)]
mod replay;
mod reset;
// The Planar encoder the codec's own tests are written against.
#[cfg(test)]
use crate::core::rle::rle_encode;

use blit::{
    blit_into_surface, clip_rect_to_surface, clip_to, extract_region, fill_surface, make_bitmap,
};
use cache::{bound_for, BitmapCache, Refused};
use codec::{avc_regions_bounds, is_h264_keyframe, parse_avc420, parse_avc444, AvcRect};
// Re-exported so `crate::protocol::rdpgfx::build_caps_advertise` keeps naming
// it after the split; it stays crate-private (CP-13).
pub(crate) use pdu::build_caps_advertise;
use pdu::confirmed_caps;
use pdu::{
    build_frame_ack, parse_window_mapping, CMDID_CACHE_IMPORT_OFFER, CMDID_CACHE_TO_SURFACE,
    CMDID_CAPS_ADVERTISE, CMDID_CAPS_CONFIRM, CMDID_CREATE_SURFACE, CMDID_DELETE_ENCODING_CONTEXT,
    CMDID_DELETE_SURFACE, CMDID_END_FRAME, CMDID_EVICT_CACHE_ENTRY, CMDID_MAP_SURFACE_TO_OUTPUT,
    CMDID_MAP_SURFACE_TO_SCALED_OUTPUT, CMDID_MAP_SURFACE_TO_SCALED_WINDOW,
    CMDID_MAP_SURFACE_TO_WINDOW, CMDID_QOE_FRAME_ACKNOWLEDGE, CMDID_RESET_GRAPHICS,
    CMDID_SOLID_FILL, CMDID_START_FRAME, CMDID_SURFACE_TO_CACHE, CMDID_SURFACE_TO_SURFACE,
    CMDID_WIRE_TO_SURFACE_1, CMDID_WIRE_TO_SURFACE_2, CODEC_AVC420, CODEC_AVC444, CODEC_AVC444V2,
    CODEC_CAPROGRESSIVE, CODEC_CLEARCODEC, CODEC_PLANAR, CODEC_UNCOMPRESSED, GFX_HEADER_SIZE,
    WINDOW_MAPPING_LEN,
};
pub use reset::{GraphicsReset, MonitorArea};

/// Raw H.264 NAL packet with screen position, for the frontend to decode
/// (the browser with WebCodecs): core links no codec.
///
/// Every wire-to-surface command names the surface it draws into
/// (MS-RDPEGFX 2.2.2.1 and 2.2.2.2 `surfaceId`), and gnome-remote-desktop
/// encodes one H.264 stream per surface and makes one surface per monitor
/// (`docs/design/2026-09-23-multi-monitor.md`). So the events of one
/// [`surface_id`](Self::surface_id) are one stream, to be fed to a decoder
/// of its own in the order received, and the events of one `recv_event` can
/// belong to several: fed to one decoder, two surfaces' pictures break each
/// other's reference frames.
///
/// The decoded picture always covers the whole surface, so `dest_left`/`dest_top`
/// are the surface's output origin, not the dirty rectangle. Frames are emitted
/// for unmapped surfaces too: gnome-remote-desktop renders a surface whose
/// height is not a multiple of 64 into an unmapped one padded to it and copies
/// that to the mapped one, a copy the raw-NAL frontend cannot replay -- on that
/// path core holds no pixels for the source surface, so `on_surface_to_surface`
/// returns before it blits anything. Such a frame is placed where the latest
/// copy out of its surface showed it, which is exact whenever the copies
/// translate the surface whole: every one grd has
/// been seen to send (2026-09-22 with one monitor, where it is the identity;
/// 2026-09-23 with two, the second at (1600, 0)). A server that copied parts of
/// a surface to different offsets would need the copies replayed, which no
/// frontend does; core names each such command at debug, once a channel
/// (`Unhonoured`).
///
/// The copy can come in a later message than the frame: grd sends
/// StartFrame, the surface command, one SurfaceToSurface per region and
/// EndFrame each as a DVC message of its own
/// (`grd-rdp-dvc-graphics-pipeline.c`), and `process` reads one message a
/// call. So inside a frame (MS-RDPEGFX 2.2.2.11 and 2.2.2.12) an event of an
/// unmapped surface no copy has placed yet is held back, across calls, and
/// handed on by the call that reads the copy, or a Surface to Output
/// Mapping of its surface, which places it as a copy does; by the one that reads its
/// END_FRAME, since the frame is shown then (3.3.5.12), or, by this
/// client's choice, the next START_FRAME if its END_FRAME never comes; or
/// by the one in which its surface goes, a ResetGraphics included. A later
/// event of a surface with one held waits behind it, so a surface's events
/// keep the order sent, and no more than 16 such events are held
/// (`MAX_HELD_EVENTS`, one for each monitor a layout can have), past which
/// the oldest goes out without its copy. The first frame
/// after every ResetGraphics is such a frame. One no copy or mapping placed
/// by then, or one outside a frame whose message placed it neither way,
/// sits at (0, 0), the primary's origin, which is why
/// the origin cannot say which stream a frame belongs to and `surface_id`
/// does.
///
/// `#[non_exhaustive]`, so a field added later is not a breaking change:
/// outside this crate an event is made with [`new`](Self::new) and its public
/// fields set, not with a struct literal.
#[non_exhaustive]
pub struct H264NalEvent {
    /// The RDPGFX surface (the wire-to-surface command's `surfaceId`) whose
    /// stream this access unit continues: the key for choosing its decoder.
    pub surface_id: u16,
    /// X of the surface's output origin, in desktop pixels — see the note
    /// above: this is the surface origin, not the dirty rectangle's.
    pub dest_left: i32,
    /// Y of the surface's output origin, in desktop pixels.
    pub dest_top: i32,
    /// The surface's width: how much of the decoded picture, from its
    /// top-left corner, lies on the surface. H.264 codes whole macroblocks,
    /// so the picture can be wider (grd's 1800x2098 monitor decodes to
    /// 1808x2112), and what lies past this is the codec's padding. Set from
    /// the surface, and never from the WTS1 `destRect`, which grd sends as
    /// the bounding box of what changed.
    ///
    /// It is the surface's size and not the monitor's. For a monitor grd
    /// renders into an unmapped surface padded to a multiple of 64 rows
    /// (1280x768 behind a 1280x720 monitor) it includes that padding, which
    /// is not desktop either, so a frontend also clips to the monitor it
    /// draws: the server's monitors come in
    /// [`RdpEvent::Resize`](crate::RdpEvent::Resize).
    pub visible_width: u32,
    /// The surface's height, likewise; for a padded, unmapped surface it
    /// counts the padding rows.
    pub visible_height: u32,
    /// True when this access unit contains an IDR. A frontend starting or
    /// restarting its decoder has to wait for one of these; feeding it
    /// anything else first produces nothing.
    pub is_key: bool,
    /// One H.264 access unit in Annex B form (start-code prefixed NAL units),
    /// ready to hand to a decoder. From the RDPGFX handler it always holds
    /// a NAL unit as [`annexb::nal_units`] finds them: a picture whose bytes
    /// hold none is not handed on.
    pub data: Vec<u8>,
    /// The RDPGFX frame (MS-RDPEGFX 2.2.2.11 frameId) this belongs to, which
    /// a session with `LoginOptions::ack_frames_when_decoded` waits to hear
    /// back through `RdpSession::frame_decoded` before acknowledging it.
    pub frame_id: u32,
    /// What of the decoded picture is to be painted: the stream's
    /// regionRects (MS-RDPEGFX 2.2.4.4, "the regions of the frame that are
    /// to be updated"), in the picture's own pixels from its top-left
    /// corner. Only these are the server's picture. A Windows server codes
    /// a video's rectangle alone and leaves the rest of the picture
    /// whatever the decoder makes of nothing, green, while it draws the
    /// desktop around it in other codecs onto the same surface (seen
    /// 2026-11-17 on Windows Server 2025, SC-19 of
    /// docs/audit/2026-11-16-server-compatibility.md); gnome-remote-desktop
    /// names its damage and codes the whole frame, so there the rectangles
    /// and the whole picture paint the same. A picture overtaken before it
    /// was painted leaves its rectangles to the next, whose decoded
    /// picture holds them too. `None` is the whole picture, for an event
    /// not made from such a stream ([`new`](Self::new)); the handler always
    /// gives a list, empty for a stream that names none, which paints
    /// nothing.
    pub regions: Option<Vec<PictureRegion>>,
    /// Set when the frontend is to keep this picture for core under the
    /// ticket it names (`docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`):
    /// its surface is one core composes. The frontend decodes it as any
    /// other and keeps the decoded picture, draws it in its
    /// [`regions`](Self::regions) only at [`PictureStep::Show`] of the
    /// ticket, in its place among the bitmaps, hands core its pixels when a
    /// [`Readback`] asks for them, and lets it go at
    /// [`PictureStep::Release`]. `None` for every picture the frontend
    /// draws as it decodes it, and always for a session without
    /// `LoginOptions::ack_frames_when_decoded`.
    pub kept: Option<u32>,
}

/// What a frontend keeping a picture for core ([`H264NalEvent::kept`]) is
/// told to do with it, in the order of the bitmaps around it
/// (`RdpEvent::Pictures`): core composes the surface, and the frontend
/// holds what core never decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PictureStep {
    /// Draw the kept picture of this ticket in its regions, now: after the
    /// bitmaps before this step and before those after it. A picture the
    /// decoder gave nothing for draws nothing.
    Show(u32),
    /// Core no longer needs the kept picture of this ticket: nothing of it
    /// is left on its surface that a later picture, a paint or a read has
    /// not taken over. The frontend closes it.
    Release(u32),
}

/// What core asks of a kept picture ([`H264NalEvent::kept`],
/// `RdpEvent::PictureRead`): the pixels of one rectangle of it, whose
/// corner is on even coordinates, the chroma grid of a 4:2:0 picture, red
/// first, four bytes each, answered with
/// [`RdpSession::picture_pixels`](crate::RdpSession::picture_pixels) under
/// the same ticket, once, whether or not the decoder gave any. Core asks
/// only when a command takes pixels from what is kept of the picture, and
/// dispatches nothing more of the graphics channel until the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Readback {
    /// The kept picture's ticket, which the answer is given under.
    pub ticket: u32,
    /// The rectangle's leftmost column, in the picture's own pixels.
    pub left: u16,
    /// Its topmost row.
    pub top: u16,
    /// Its width.
    pub width: u16,
    /// Its height.
    pub height: u16,
}

/// One rectangle of a picture that is to be painted
/// ([`H264NalEvent::regions`]): an RDPGFX_RECT16 (MS-RDPEGFX 2.2.1.2), its
/// right and bottom bounds exclusive, in the picture's own pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureRegion {
    /// The leftmost column.
    pub left: u16,
    /// The topmost row.
    pub top: u16,
    /// The column past the last.
    pub right: u16,
    /// The row past the last.
    pub bottom: u16,
}

/// The most rectangles a picture hands on as they came; a stream that
/// names more hands on their bounding box, so a frontend's clip stays a
/// path it can make at a picture's pace. A Windows server names a few.
const MAX_PICTURE_REGIONS: usize = 256;

/// The rectangles a stream named, as an event carries them: those that
/// hold a pixel, or past [`MAX_PICTURE_REGIONS`] of them the one that
/// bounds them all.
fn picture_regions(regions: &[AvcRect]) -> Vec<PictureRegion> {
    let kept: Vec<PictureRegion> = regions
        .iter()
        .filter(|r| r.right > r.left && r.bottom > r.top)
        .map(|r| PictureRegion {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
        .collect();
    if kept.len() <= MAX_PICTURE_REGIONS {
        return kept;
    }
    avc_regions_bounds(regions)
        .map(|(left, top, right, bottom)| PictureRegion {
            left,
            top,
            right,
            bottom,
        })
        .into_iter()
        .collect()
}

impl H264NalEvent {
    /// The event for the access unit `data`, with [`is_key`](Self::is_key)
    /// read from it the way the RDPGFX handler reads it, and every other
    /// field zero: surface 0, at the desktop's origin, with a visible size
    /// of zero, in frame 0.
    ///
    /// Those are facts about where the access unit arrived, which the
    /// handler fills in from its surface and frame. A frontend building one
    /// for a test sets the public fields it needs afterwards. Only the bytes
    /// are an argument so that a field added later gets its value here and
    /// this signature stays as it is, which is what `#[non_exhaustive]` is
    /// for.
    pub fn new(data: Vec<u8>) -> Self {
        H264NalEvent {
            surface_id: 0,
            dest_left: 0,
            dest_top: 0,
            visible_width: 0,
            visible_height: 0,
            is_key: is_h264_keyframe(&data),
            data,
            frame_id: 0,
            regions: None,
            kept: None,
        }
    }
}

/// The most decompressed bytes of the graphics channel kept behind a
/// read of a kept picture's pixels ([`RdpgfxHandler::picture_pixels`]). A
/// server sends a few frames past its last acknowledgement and no more,
/// and none is acknowledged while one waits, so a frontend that answers
/// never comes near this; past it the picture is given up as lost.
const MAX_QUEUED_BYTES: usize = 64 * 1024 * 1024;

/// The most pictures one surface keeps in the frontend's hands
/// ([`H264NalEvent::kept`]). A Windows server names the same rectangle in
/// every picture of a video, so each lets the one before it go and a
/// surface keeps one; Windows 10 also codes a small rectangle beside its
/// video, two (the scroll recordings of 2026-11-17). Past the bound the
/// oldest is read and let go, so a frontend never holds more decoded
/// frames than this a surface.
const MAX_KEPT_PICTURES: usize = 4;

/// The most rectangles what is left of a kept picture is kept as, exactly
/// (`regions::Regions::exact`): a picture comes as at most
/// [`MAX_PICTURE_REGIONS`] of them, and each paint over it can cut one into
/// four. Past the bound it is let go, and what was left of it is nothing
/// core holds (`Surface::take_from_kept`): a region made coarser would put
/// the picture over what core painted since, and one kept exactly however
/// it is cut would let a message of many small paints make work without
/// bound. A Windows server's next picture covers the last, which lets it go
/// long before.
const MAX_KEPT_RECTS: usize = 2 * MAX_PICTURE_REGIONS;

/// The most bytes of bitmaps an open frame holds for its END_FRAME
/// ([`RdpgfxHandler::frame_bitmaps`]): two 4K monitors repainted whole, with
/// room to spare. Past it what is held goes out at once, a frame shown in
/// part rather than memory held without bound for a server that never ends
/// its frames.
const MAX_FRAME_HELD_BYTES: usize = 128 * 1024 * 1024;

/// A message of the graphics channel, decompressed, and how far it has
/// been dispatched.
struct QueuedMessage {
    data: Vec<u8>,
    /// Where its next PDU begins.
    offset: usize,
    /// Whether its first PDU has been dispatched: a message's budgets
    /// start once.
    begun: bool,
}

/// A kept picture whose pixels core waits for.
struct Waiting {
    ticket: u32,
    surface: u16,
    /// The rectangle asked, in the surface's pixels: the bound of what is
    /// kept of the picture, its corner on the chroma grid.
    left: usize,
    top: usize,
    width: usize,
    height: usize,
}

/// A picture the frontend keeps for core ([`H264NalEvent::kept`]): its
/// ticket and what of its surface is still its.
struct Kept {
    ticket: u32,
    region: regions::Regions,
}

/// How many frames of H.264 may wait for their decode report before the
/// oldest is acknowledged anyway. gnome-remote-desktop stops sending a few
/// frames past the last acknowledgement (docs/design/2026-09-23-frame-acks.md),
/// so a frontend that keeps up never comes near this; one that loses reports
/// costs back-pressure instead of memory.
const MAX_FRAMES_AWAITING_DECODE: usize = 256;

/// How many H.264 events may be held for the copy that places their surface
/// (`RdpgfxHandler::held`) before the oldest goes out without it. grd sends
/// each monitor one surface command a frame, and a layout has at most 16
/// monitors (MS-RDPBCGR 2.2.1.3.6), so a frame of grd's holds at most 16; the
/// bound caps what a server sending more can make core keep.
const MAX_HELD_EVENTS: usize = 16;

/// Ceiling on any pixel buffer the handler allocates from wire-supplied
/// dimensions (a surface, a cache slot, a fill or copy scratch buffer). 256 MiB
/// holds an 8K desktop (7680x4320x4 = 127 MiB) or four 4K monitors on one
/// surface and still fits comfortably in a wasm32 address space; anything
/// larger is memory pressure from the server, not a desktop, so the PDU is
/// dropped instead of honoured (CP-04, CP-05).
const MAX_PIXEL_BUFFER_BYTES: usize = 256 * 1024 * 1024;

/// Ceiling on the pixel buffers of every surface together (CH-4): one
/// surface is held to `MAX_PIXEL_BUFFER_BYTES`, but a server could make
/// sixteen and exhaust wasm32's 4 GiB. 1 GiB holds four 8192x8192 monitors
/// (grd's largest side, one surface each) or eight 8K UHD ones, more than
/// any layout grd serves, and leaves room for the bitmap cache.
const MAX_SURFACE_BYTES: usize = 4 * MAX_PIXEL_BUFFER_BYTES;

/// How many surfaces are kept at once. MS-RDPEGFX bounds them by the UINT16
/// surfaceId alone (2.2.2.9), and one of 0x0 takes nothing of
/// `MAX_SURFACE_BYTES`, so a server could make all 65,536, and every fill or
/// copy command, which asks whether the frontend's pictures cover its
/// surface (`RdpgfxHandler::pictures_cover`), walked them all: 20,000
/// SOLIDFILLs took 3.0 s against 65,536 surfaces, 6.7 ms against 256 and
/// 0.8 ms against one, natively (release review 2026-11-06, R1-65). grd
/// makes at most two a monitor and a layout has at most 16 monitors
/// (MS-RDPBCGR 2.2.1.3.6), 32 in all; 256 leaves room for a server that
/// keeps more.
const MAX_SURFACES: usize = 256;

/// One rect on a surface in its own coordinates: left, top, width, height.
type SurfaceRect = (i32, i32, usize, usize);

/// Byte size of a `width` x `height` block of `bytes_per_pixel` pixels, or
/// `None` when the product overflows `usize` (32-bit on wasm32) or exceeds
/// `MAX_PIXEL_BUFFER_BYTES`. Every allocation sized from wire fields goes
/// through here so the bound and the overflow handling live in one place.
fn pixel_buffer_size(width: usize, height: usize, bytes_per_pixel: usize) -> Option<usize> {
    width
        .checked_mul(height)?
        .checked_mul(bytes_per_pixel)
        .filter(|&n| n <= MAX_PIXEL_BUFFER_BYTES)
}

/// The Surface to Output Mapping origin (MS-RDPEGFX 3.3.1.8) as the signed
/// coordinate the rest of the client works in, or `None` when the PDU's
/// UINT32 does not fit one.
///
/// `as i32` turned an origin of 0x8000_0000 or more into a negative one and
/// mapped the surface off the top left of the desktop. No output this client
/// can draw on reaches 2^31 pixels, so a mapping that claims to is refused
/// rather than wrapped.
fn output_origin(ox: u32, oy: u32) -> Option<(i32, i32)> {
    Some((i32::try_from(ox).ok()?, i32::try_from(oy).ok()?))
}

/// One side of a ResetGraphics size, if MS-RDPEGFX 2.2.2.14 allows it: the
/// Graphics Output Buffer is at most 32766 pixels either way.
fn reset_side(side: u32) -> Option<u16> {
    u16::try_from(side).ok().filter(|&side| side <= 32_766)
}

/// Where a picture of `surface` made while it had no place goes once it has
/// one: its Surface to Output Mapping when one has come since (MS-RDPEGFX
/// 3.3.1.8, the mapping in force when the frame shows), else where a copy
/// out of it showed it (`Surface::shown_at`), else nowhere yet. The one rule the
/// hold and the unplaced pictures of a message share (audit 2026-10-22,
/// BUG-004: a mapping after the picture left it at (0, 0)).
fn placed_at(surfaces: &HashMap<u16, Surface>, surface: u16) -> Option<(i32, i32)> {
    let s = surfaces.get(&surface)?;
    if s.mapped {
        Some((s.output_x, s.output_y))
    } else {
        s.shown_at
    }
}

/// An H.264 event of an unmapped surface that no copy had placed when it
/// arrived, held back until one does (`RdpgfxHandler::held`).
struct Held {
    surface: u16,
    event: H264NalEvent,
}

/// The raw H.264 events held for the copy that places their surface, oldest
/// first.
#[derive(Default)]
struct HeldEvents {
    nals: VecDeque<Held>,
    /// Whether this channel has said the hold went past `MAX_HELD_EVENTS`.
    past_bound_said: bool,
}

impl HeldEvents {
    /// Whether an event of `surface` is held, which a later one waits behind.
    fn holds(&self, surface: u16) -> bool {
        self.nals.iter().any(|h| h.surface == surface)
    }

    /// Hand on every held event of a surface `lets_go` picks.
    fn let_go(
        &mut self,
        surfaces: &HashMap<u16, Surface>,
        lets_go: impl Fn(u16) -> bool,
        nals: &mut Vec<H264NalEvent>,
    ) {
        let_go(&mut self.nals, surfaces, &lets_go, nals);
    }
}

/// Hand `held` on to `out`: where its surface is placed now ([`placed_at`]),
/// or, with no place, where it was when it was held, its surface's origin.
fn hand_on(held: Held, surfaces: &HashMap<u16, Surface>, out: &mut Vec<H264NalEvent>) {
    let Held { surface, mut event } = held;
    if let Some(at) = placed_at(surfaces, surface) {
        (event.dest_left, event.dest_top) = at;
    }
    out.push(event);
}

/// Hand on to `out`, oldest first, every held event of a surface `lets_go`
/// picks. The others stay held, in their order.
fn let_go(
    held: &mut VecDeque<Held>,
    surfaces: &HashMap<u16, Surface>,
    lets_go: impl Fn(u16) -> bool,
    out: &mut Vec<H264NalEvent>,
) {
    for event in std::mem::take(held) {
        if lets_go(event.surface) {
            hand_on(event, surfaces, out);
        } else {
            held.push_back(event);
        }
    }
}

/// Hold `event` in `held`, handing the oldest there on to `out` first when
/// `held` is full, so that no more than `MAX_HELD_EVENTS` are ever kept and
/// the one let out is older than every event of its surface still held.
/// Answers whether one was let out.
fn hold(
    held: &mut VecDeque<Held>,
    surfaces: &HashMap<u16, Surface>,
    event: Held,
    out: &mut Vec<H264NalEvent>,
) -> bool {
    let full = held.len() >= MAX_HELD_EVENTS;
    if full {
        if let Some(oldest) = held.pop_front() {
            hand_on(oldest, surfaces, out);
        }
    }
    held.push_back(event);
    full
}

struct Surface {
    width: u16,
    height: u16,
    /// BGRA pixels, `width * height * 4` bytes once anything has been
    /// written, and empty until then: gnome-remote-desktop makes two
    /// surfaces a monitor at every ResetGraphics and sends every picture
    /// into them as H.264, which the frontend decodes and core never puts
    /// here, so a buffer made at CREATE_SURFACE was 34 MB a surface of wasm
    /// memory at 3880x2192 that nothing read (docs/audit/2026-10-29-performance-worklog.md). A
    /// read of an empty buffer gives the zeros a fresh surface holds
    /// (`extract_region` leaves rows the source lacks zero); the first write
    /// allocates it whole ([`Surface::pixels_mut`]). The budget counts the
    /// size either way ([`Surface::bytes`]).
    data: Vec<u8>,
    /// Where the surface is drawn on the output, from MS-RDPEGFX 2.2.2.15
    /// or 2.2.2.22. The PDUs carry a UINT32, but every coordinate below this
    /// point -- `Bitmap`, `H264NalEvent`, the frontend -- is an i32, so the
    /// origin is converted once where it is parsed and an origin that does
    /// not fit is refused there. Adding a destination point
    /// to it saturates: the point is a UINT16 wire field, so an accepted
    /// origin near `i32::MAX` would otherwise overflow the sum.
    output_x: i32,
    output_y: i32,
    mapped: bool,
    /// Whether `data` holds what the server put on the surface. It stops
    /// once core hands an H.264 picture of the surface to the frontend to
    /// draw, since core never fills the buffer with it, and once a copy or a
    /// cache entry without pixels lands on the surface; only a surface made
    /// again holds its pixels again. Core never takes pixels from a surface
    /// that does not hold them: a SurfaceToSurface or SurfaceToCache out of
    /// it would take the black of a buffer nobody filled and draw it over the
    /// frontend's picture.
    pixels_held: bool,
    /// Where this surface's origin appears on the desktop when it is not
    /// mapped but copied into a surface that is: grd decodes H.264 into an
    /// unmapped surface padded to a multiple of 64 rows and SurfaceToSurface's
    /// the picture into the mapped one. Learnt from the latest such copy, so
    /// an H.264 picture of this surface (which never reaches its buffer) is
    /// shown where the copy would have put it.
    shown_at: Option<(i32, i32)>,
    /// The mapped surface that copy put it on, over which the frontend
    /// draws this surface's pictures while it draws them
    /// (`pictures_cover`).
    shown_on: Option<u16>,
    /// Whether the frontend draws H.264 pictures of this surface where the
    /// surface shows: set by its first (`take_path`). Unlike `pixels_held`
    /// it says nothing of copies, which draw no picture.
    frontend_pictures: bool,
    /// The part of the surface whose pixels are the frontend's: the
    /// rectangles its H.264 pictures named (MS-RDPEGFX 2.2.4.4's
    /// regionRects), less whatever core has painted over them since. Core's
    /// buffer does not hold what is there, so nothing is taken from it
    /// where a rectangle meets this ([`holds`](Self::holds)); the rest of
    /// the surface is core's as before. A Windows server codes a video's
    /// rectangle this way on the surface it draws the desktop on (SC-19 of
    /// docs/audit/2026-11-16-server-compatibility.md); a picture that names
    /// the whole surface, as gnome-remote-desktop's first does, loses the
    /// whole (`pixels_held`).
    frontend: regions::Regions,
    /// The pictures the frontend keeps for core on this surface, oldest
    /// first, each with what of the surface is still its: out of what the
    /// buffer holds, as `frontend` is, but known, and read from the
    /// frontend before a command takes from it
    /// (`RdpgfxHandler::read_before`). Their regions do not meet.
    kept: Vec<Kept>,
    /// The kept pictures nothing is left of since the handler last looked:
    /// to be let go (`PictureStep::Release`).
    released: Vec<u32>,
}

impl Surface {
    /// Whether `data` holds what the server put on the `w` x `h` pixels at
    /// (`x`, `y`): the surface holds its pixels and none of them is the
    /// frontend's, kept or not.
    fn holds(&self, x: usize, y: usize, w: usize, h: usize) -> bool {
        let rect = surface_rect(x, y, w, h);
        self.pixels_held
            && !self.frontend.meets(rect)
            && !self.kept.iter().any(|k| k.region.meets(rect))
    }

    /// The oldest kept picture that holds a pixel of `rect`, if any.
    fn kept_in(&self, rect: regions::Rect) -> Option<u32> {
        self.kept
            .iter()
            .find(|k| k.region.meets(rect))
            .map(|k| k.ticket)
    }

    /// `rect` is no kept picture's any more: core painted it or lost it.
    /// A picture nothing is left of is released, and so is one cut into
    /// more than `MAX_KEPT_RECTS` pieces, what was left of it nothing core
    /// holds (`frontend`), as a lost picture's rectangles are.
    fn take_from_kept(&mut self, rect: regions::Rect) {
        for k in &mut self.kept {
            k.region.subtract(rect);
        }
        let (released, frontend) = (&mut self.released, &mut self.frontend);
        self.kept.retain(|k| {
            if k.region.len() > MAX_KEPT_RECTS {
                for &piece in k.region.rects() {
                    frontend.add(piece);
                }
            } else if !k.region.is_empty() {
                return true;
            }
            released.push(k.ticket);
            false
        });
    }

    /// Core painted `rect`: what the buffer holds there is what the server
    /// put, whatever picture of the frontend's, kept or not, was there.
    fn paint_over(&mut self, rect: regions::Rect) {
        self.frontend.subtract(rect);
        self.take_from_kept(rect);
    }

    /// What lies in `rect` is nothing core saw (`frontend`), nor any kept
    /// picture's: a copy or a cache entry without pixels landed there.
    fn lose(&mut self, rect: regions::Rect) {
        self.frontend.add(rect);
        self.take_from_kept(rect);
    }

    /// The bytes the surface's pixels take, held or not: what the surfaces'
    /// budget counts for it, and what the first write allocates. A surface
    /// is made only when this fits the pixel buffer budget, so the product
    /// cannot overflow a stored one.
    fn bytes(&self) -> usize {
        pixel_buffer_size(usize::from(self.width), usize::from(self.height), 4).unwrap_or(0)
    }

    /// The buffer no longer says what any of the surface holds
    /// (`pixels_held`): all of it is out of core's hands (`frontend`) until
    /// something core paints gives a part back, which is what lets a
    /// surface come back to core piece by piece
    /// (`RdpgfxHandler::read_back`).
    fn lose_whole(&mut self) {
        self.pixels_held = false;
        self.frontend
            .add((0, 0, i32::from(self.width), i32::from(self.height)));
    }

    /// The pixel buffer, for a write: allocated and zeroed whole the first
    /// time, which is the black the surface held until then.
    fn pixels_mut(&mut self) -> &mut [u8] {
        if self.data.is_empty() {
            self.data = vec![0u8; self.bytes()];
        }
        &mut self.data
    }
}

/// A rectangle of a surface as [`regions::Regions`] takes one: its corner
/// and size as exclusive bounds, held to what an `i32` holds.
fn surface_rect(x: usize, y: usize, w: usize, h: usize) -> regions::Rect {
    let at = |v: usize| i32::try_from(v).unwrap_or(i32::MAX);
    (
        at(x),
        at(y),
        at(x.saturating_add(w)),
        at(y.saturating_add(h)),
    )
}

/// A graphics command the raw H.264 path does not honour. It hands each
/// H.264 picture to the frontend, which draws it whole where its surface
/// shows: exact for what gnome-remote-desktop sends (a picture of its render
/// surface, then one SurfaceToSurface per damage rect, each to its own
/// place), and for nothing that composes an H.264 surface otherwise. So that
/// a server which does shows in a log rather than mis-rendering in silence,
/// each kind is named at debug, once a channel (`UnhonouredSaid::say`). Out
/// of a surface, an "H.264 surface" is one whose pixels core does not hold
/// (`Surface::pixels_held`); onto one, it is one the frontend draws H.264
/// pictures over (`RdpgfxHandler::pictures_cover`), the next of which covers
/// what the command drew. A surface that lost its pixels only to a copy or a
/// cache entry without them is the first and not the second: nothing the
/// frontend draws covers core's bitmap there.
///
/// A picture's regionRects (2.2.4.4) are not applied either, and have no
/// kind here: grd carries its damage rects there and encodes the whole
/// frame, so a line for them came once in every grd session, where it could
/// not tell grd from a server that composes.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Unhonoured {
    /// SurfaceToSurface (MS-RDPEGFX 2.2.2.5) out of an H.264 surface to one
    /// point, which draws nothing, where the frontend's picture does not go
    /// with it. It goes only from an unmapped surface whose pictures the
    /// frontend draws onto a mapped one, and only for a copy in place or of
    /// the whole surface (`shown_at` then shows it there); a copy of a
    /// surface onto itself in place changes nothing. A mapped surface's
    /// picture stays at its mapping, and a surface that lost its pixels to a
    /// copy has no picture of its own.
    Unfollowed,
    /// SurfaceToSurface of an H.264 surface to more than one point: the
    /// picture is drawn once.
    ManyPoints,
    /// SurfaceToSurface onto an H.264 surface, which its next picture
    /// covers.
    CopyOnto,
    /// SolidFill (2.2.2.4) onto an H.264 surface.
    SolidFill,
    /// SurfaceToCache (2.2.2.6) out of an H.264 surface: the entry has no
    /// pixels.
    CacheFrom,
    /// CacheToSurface (2.2.2.7) onto an H.264 surface, or of an entry with
    /// no pixels anywhere.
    CacheOnto,
    /// Uncompressed data (2.2.2.1, 2.2.2.2) onto an H.264 surface.
    Uncompressed,
}

impl Unhonoured {
    /// The command and what of it is not honoured.
    fn what(self) -> &'static str {
        match self {
            Self::Unfollowed => {
                "SURFACE_TO_SURFACE out of an H.264 surface that its picture cannot follow"
            }
            Self::ManyPoints => "SURFACE_TO_SURFACE of an H.264 surface to more than one point",
            Self::CopyOnto => "SURFACE_TO_SURFACE onto an H.264 surface",
            Self::SolidFill => "SOLIDFILL onto an H.264 surface",
            Self::CacheFrom => "SURFACE_TO_CACHE out of an H.264 surface",
            Self::CacheOnto => {
                "CACHE_TO_SURFACE onto an H.264 surface or of an entry taken from one"
            }
            Self::Uncompressed => "WIRE_TO_SURFACE of uncompressed data onto an H.264 surface",
        }
    }

    /// This kind's bit in `UnhonouredSaid`.
    fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// The kinds of `Unhonoured` a channel has said, a bit each.
#[derive(Default)]
struct UnhonouredSaid(u8);

impl UnhonouredSaid {
    fn has(&self, what: Unhonoured) -> bool {
        self.0 & what.bit() != 0
    }

    /// Say, once a channel, that `what` on `surface` is not honoured. Once
    /// is enough: a server that composes this way does so throughout, and a
    /// line a picture would flood a debug log at 30 to 60 a second. Each kind
    /// has its own once, so that one a server sends early does not hide
    /// another.
    fn say(&mut self, what: Unhonoured, surface: u16) {
        if self.has(what) {
            return;
        }
        self.0 |= what.bit();
        log::debug!(
            "[rdpgfx] {} (surface {surface}) is not honoured: the frontend draws each \
             H.264 picture where its surface shows (said once a channel)",
            what.what()
        );
    }
}

/// What the paint commands may write to surfaces in one message
/// (`RdpgfxHandler::paint`): charged with each fill's, copy's or replay's
/// clipped size before the write, and once spent the rest of the message
/// paints nothing, with one warning. `MAX_SURFACE_BYTES` a message lets
/// every surface be painted whole once, which grd's damage rects never
/// reach; what it bounds is the 65,535-rect multiplier, not one fill of a
/// whole surface, which the protocol needs and a 50-byte message can still
/// ask of four 256 MiB surfaces. A surface whose paint was skipped no
/// longer holds what the server drew (`Surface::pixels_held`).
struct PaintBudget {
    /// A field only so that tests can reach it without allocating a gigabyte.
    budget: usize,
    bytes: usize,
    said: bool,
}

impl PaintBudget {
    fn new(budget: usize) -> Self {
        Self {
            budget,
            bytes: 0,
            said: false,
        }
    }

    /// A new message: the budget is whole again, the warning unsaid.
    fn start_message(&mut self) {
        self.bytes = 0;
        self.said = false;
    }

    /// Charge `bytes` of writes: `true` when they fit, `false` when they
    /// would not, the warning said once a message.
    fn take(&mut self, bytes: usize) -> bool {
        if bytes > self.budget.saturating_sub(self.bytes) {
            if !self.said {
                self.said = true;
                log::warn!(
                    "[rdpgfx] the paints of one message would write more than {} bytes to its \
                     surfaces, painting nothing more of it",
                    self.budget
                );
            }
            return false;
        }
        self.bytes += bytes;
        true
    }
}

/// A codec's name for a log line (MS-RDPEGFX 2.2.2.1, codecId).
fn codec_name(codec: u16) -> &'static str {
    match codec {
        0x0003 => "RemoteFX",
        CODEC_CLEARCODEC => "ClearCodec",
        CODEC_CAPROGRESSIVE => "Progressive",
        CODEC_PLANAR => "Planar",
        0x000C => "Alpha",
        _ => "unknown",
    }
}

/// The pixels of a Planar bitmap stream (MS-RDPEGFX 2.2.4.3, whose stream is
/// MS-RDPEGDI 2.2.2.5.1's), `width` x `height` as BGRA from the top row
/// down, or `None` for a stream that is not decoded.
///
/// The stream is the one the legacy bitmap path decodes (`core::rle`), with
/// one difference: there a bitmap's scan lines come bottom row first
/// (MS-RDPBCGR 2.2.9.1.1.3.1.2.2), here top row first, as every bitmap of
/// this channel does, so the rows the decoder wrote are turned over.
/// Not decoded: a stream with no format header, and one whose planes are
/// YCoCg (a colour loss level or chroma subsampling in the header), which
/// `core::rle` does not decode either (CH-38).
fn planar_pixels(stream: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    // FormatHeader: CLL in the low three bits, CS in 0x08.
    let header = *stream.first()?;
    if header & 0x0F != 0 {
        return None;
    }
    let (mut pixels, fault) = crate::core::rle::decode_tile(stream, width, height, 32);
    let row = width.checked_mul(4)?;
    if fault.is_some() || row == 0 || pixels.len() != row.checked_mul(height)? {
        return None;
    }
    let (mut top, mut bottom) = (0, height.saturating_sub(1));
    while top < bottom {
        let (upper, lower) = pixels.split_at_mut(bottom * row);
        upper[top * row..(top + 1) * row].swap_with_slice(&mut lower[..row]);
        top += 1;
        bottom -= 1;
    }
    Some(pixels)
}

/// What a harness hears of a session's bitmap streams, each as its command
/// is read and before anything is decoded
/// ([`RdpgfxHandler::set_wire_tap`]): enough to hand the same streams, in
/// the same order and with the same surfaces behind them, to another
/// decoder (`tools/gfx_oracle`). For a harness alone, as a capture is.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireEvent<'a> {
    /// A surface was made (MS-RDPEGFX 2.2.2.9).
    Surface {
        /// Its surfaceId.
        id: u16,
        /// Its width in pixels.
        width: u16,
        /// Its height in pixels.
        height: u16,
    },
    /// A surface was deleted (2.2.2.10).
    DeleteSurface {
        /// Its surfaceId.
        id: u16,
    },
    /// Every surface went (2.2.2.14).
    Reset,
    /// A frame began (2.2.2.11).
    Frame {
        /// Its frameId.
        id: u32,
    },
    /// A bitmap stream came: a WireToSurface1's (2.2.2.1), with its
    /// rectangle, or a WireToSurface2's (2.2.2.2), with its codec context
    /// and an empty rectangle, which its stream carries itself.
    Stream {
        /// The surface it is for.
        surface: u16,
        /// Its codecId.
        codec: u16,
        /// A WireToSurface2's codecContextId; 0 for a WireToSurface1.
        context: u32,
        /// destRect's left edge.
        left: u16,
        /// destRect's top edge.
        top: u16,
        /// destRect's width.
        width: u16,
        /// destRect's height.
        height: u16,
        /// The bitmap stream, as sent.
        stream: &'a [u8],
    },
    /// A codec context was deleted (2.2.2.3).
    DeleteContext {
        /// The surface it belonged to.
        surface: u16,
        /// Its codecContextId.
        context: u32,
    },
}

/// A harness's ear for [`WireEvent`]s.
#[cfg(any(test, feature = "testing"))]
pub type WireTap = Box<dyn FnMut(WireEvent<'_>)>;

/// The RDPEGFX state machine: surfaces, the bitmap cache, the ZGFX history
/// and the H.264 events held for their placement.
///
/// One of these lives per `rdpgfx` dynamic channel, and a session keeps one
/// such channel open (`DrdynvcHandler` closes the one before when the
/// server opens another: Q1-03 of `docs/audit/2026-11-06-release-review/`),
/// so its bounds are the session's. It owns everything a server-sent PDU
/// can allocate, so dropping it frees the session's graphics memory.
///
/// Every PDU it handles is untrusted: a wire-supplied surface or cache size
/// is checked against a 256 MiB ceiling before anything is allocated, and a
/// PDU that would exceed it is dropped with a warning rather than honoured.
/// The bitmap cache as a whole is held to the slots and bytes MS-RDPEGFX
/// 3.3.1.4 gives the connection (`cache`), so a server cannot make it keep a
/// surface-sized entry in every one of 65,536 slots.
pub struct RdpgfxHandler {
    surfaces: HashMap<u16, Surface>,
    /// The bytes of every surface's pixel buffer, at most `MAX_SURFACE_BYTES`.
    surface_bytes: usize,
    /// The bitmap bytes the copy commands (SOLIDFILL, SURFACE_TO_SURFACE,
    /// CACHE_TO_SURFACE) may emit in one message: `MAX_SURFACE_BYTES`, every
    /// surface repainted whole once, since those commands cost the server a
    /// few bytes a rect whatever its size (CH-5). A field only so that tests
    /// can reach it without allocating a gigabyte.
    copy_budget: usize,
    /// The surface bytes the same commands may write in one message, the
    /// other half of that amplification: a SOLIDFILL of 65,535 full-surface
    /// rects is 512 KB on the wire and 16 TiB of writes, hours of the main
    /// thread, where `copy_budget` bounds only what is emitted (audit
    /// 2026-10-22, BUG-003).
    paint: PaintBudget,
    /// What the copy commands have emitted in this message so far.
    copy_bytes: usize,
    /// Whether this message has said that the copy budget bit.
    copy_budget_said: bool,
    /// Whether this channel has said it acknowledged a frame the frontend
    /// never reported: once it does, every later frame may go so, at the
    /// server's rate (audit 2026-10-22).
    never_reported_said: bool,
    /// The codecs this channel has said it does not decode, at most one
    /// entry for each u16 (CH-14).
    unsupported_said: std::collections::HashSet<u16>,
    /// The codecs core decodes of which a stream it could not decode has
    /// been said: once a channel each (`say_refused`).
    refused_said: std::collections::HashSet<u16>,
    /// The channel's ClearCodec decoder, with the storages MS-RDPEGFX
    /// 3.3.1.9 to 3.3.1.13 give a session; made at the first ClearCodec
    /// stream, since a server that sends none (gnome-remote-desktop, xrdp)
    /// should not pay for 49,152 empty slots.
    clear: Option<Box<clear::ClearCodec>>,
    /// Each surface's Progressive decoder: its tiles' coefficients, which
    /// MS-RDPEGFX 3.3.1.3 has kept until the surface is deleted. A tile is
    /// three components of 4,096 16-bit values, on the surface's grid alone,
    /// so a decoder holds at most six bytes for each pixel of a surface
    /// that is itself within the surfaces' budget.
    progressive: HashMap<u16, progressive::Progressive>,
    cache: BitmapCache,
    zgfx: ZgfxContext,
    /// The lines this message has written of each kind: each PDU's warning
    /// or debug step goes out at most `core::lines::LINES_A_KIND` times a
    /// message, then one line counts the rest (BUG-006).
    lines: PerMessage,
    frames_decoded: u32,
    /// Acknowledge a frame of raw H.264 only once the frontend has decoded it
    /// (`set_ack_frames_when_decoded`).
    ack_when_decoded: bool,
    /// The frame START_FRAME opened, how many H.264 events it has made, and
    /// how many of those the frontend reported before END_FRAME.
    current_frame: u32,
    frame_nals: u32,
    frame_reported: u32,
    /// Frames ended and not yet acknowledged: the id their events carry
    /// (START_FRAME's), the id their acknowledgement names (END_FRAME's,
    /// the same from a server that follows 2.2.2.11 and 2.2.2.12), and how
    /// many of their H.264 events the frontend has still to report.
    awaiting_decode: VecDeque<(u32, u32, u32)>,
    /// Acknowledgements that became due outside `process`.
    ready_acks: Vec<Vec<u8>>,
    last_reset: Option<GraphicsReset>,
    /// H.264 events of this dispatch on unmapped surfaces, placed at its end
    /// once every SurfaceToSurface in it has been seen: (index into the
    /// events, surface).
    unplaced_nals: Vec<(usize, u16)>,
    /// Between a START_FRAME and its END_FRAME (MS-RDPEGFX 2.2.2.11 and
    /// 2.2.2.12), when the copy that places an unmapped surface may yet
    /// come: a SurfaceToSurface is part of the logical frame (3.2.5.5), and
    /// the frame is shown at its END_FRAME (3.3.5.12).
    frame_open: bool,
    /// H.264 events of unmapped surfaces no copy had placed when they
    /// arrived in an open frame. grd sends a frame's surface
    /// command and the SurfaceToSurface that places its surface as DVC
    /// messages of their own (`grd-rdp-dvc-graphics-pipeline.c`), and
    /// `process` is called once a message, so the copy comes a call later.
    held: HeldEvents,
    /// The kinds of `Unhonoured` said on this channel.
    unhonoured: UnhonouredSaid,
    /// Whether a picture with no NAL unit (no H.264 bytes, or none that
    /// form one) has been said: once a channel, since a server that sends
    /// one sends them throughout.
    empty_picture_said: bool,
    /// Whether a bitmap has gone to the frontend since the last picture
    /// was counted, in the open frame or outside one, and the codecs
    /// decoded since then ([`Painted`]).
    frame_painted: bool,
    frame_codecs: BitmapCodecs,
    /// The pictures counted and not yet taken
    /// ([`take_painted`](Self::take_painted)).
    painted: Painted,
    /// What the open frame has painted onto mapped surfaces, in the order
    /// painted, held for its END_FRAME: the frame is copied to "the
    /// end-user visible output bitmap" then (MS-RDPEGFX 3.3.5.12, 3.3.1.7),
    /// and a server may spread it over many messages (SC-25).
    frame_bitmaps: Vec<Bitmap>,
    /// How many bytes `frame_bitmaps` holds, and past how many it goes out
    /// at once (`MAX_FRAME_HELD_BYTES`; a field only so that tests can reach
    /// it without allocating 128 MiB), and whether that was said.
    frame_held_bytes: usize,
    frame_held_budget: usize,
    frame_held_said: bool,
    /// The steps of the kept pictures the open frame shows and lets go
    /// (`PictureStep`), held with its bitmaps for its END_FRAME, each at
    /// the number of `frame_bitmaps` before it.
    frame_steps: Vec<(usize, PictureStep)>,
    /// The steps the command being dispatched made, which go after what it
    /// painted (`place_command_steps`).
    command_steps: Vec<PictureStep>,
    /// The steps handed on by this call of [`process`](Self::process) or
    /// [`picture_pixels`](Self::picture_pixels), each at the number of the
    /// call's bitmaps before it ([`take_picture_steps`](Self::take_picture_steps)).
    steps: Vec<(usize, PictureStep)>,
    /// The read this call asked, if it asked one
    /// ([`take_picture_read`](Self::take_picture_read)).
    read: Option<Readback>,
    /// Whether this channel has kept a picture: until it has, no surface
    /// is looked at for pictures to release after each command.
    any_kept: bool,
    /// The messages not yet dispatched whole: the one a read stopped in
    /// the middle of, and those that came after
    /// ([`picture_pixels`](Self::picture_pixels)).
    queued: VecDeque<QueuedMessage>,
    /// How many bytes `queued` holds, at most `MAX_QUEUED_BYTES` while a
    /// read is waited for.
    queued_bytes: usize,
    /// The kept picture whose pixels are awaited: nothing is dispatched
    /// while there is one.
    waiting: Option<Waiting>,
    /// The ticket the next kept picture is given: the session's count,
    /// shared with the graphics handler that follows this one
    /// ([`share_tickets`](Self::share_tickets)), so an answer to a channel
    /// that has gone is never taken for one this channel waits for.
    next_ticket: Rc<Cell<u32>>,
    /// Whether a wait given up for `MAX_QUEUED_BYTES` was said.
    gave_up_said: bool,
    /// A harness's ear on the bitmap streams (`set_wire_tap`).
    #[cfg(any(test, feature = "testing"))]
    wire_tap: Option<WireTap>,
}

/// Everything one RDPGFX payload can produce, in this order: bitmaps, raw
/// H.264 NAL events, PDUs to send back, and what a ResetGraphics said the
/// desktop now is.
pub type GfxOutput = (
    Vec<Bitmap>,
    Vec<H264NalEvent>,
    Vec<Vec<u8>>,
    Option<GraphicsReset>,
);

impl Default for RdpgfxHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl RdpgfxHandler {
    /// Create a handler with no surfaces, which hands H.264 on raw.
    pub fn new() -> Self {
        RdpgfxHandler {
            surfaces: HashMap::new(),
            surface_bytes: 0,
            copy_budget: MAX_SURFACE_BYTES,
            paint: PaintBudget::new(MAX_SURFACE_BYTES),
            copy_bytes: 0,
            copy_budget_said: false,
            never_reported_said: false,
            unsupported_said: std::collections::HashSet::new(),
            refused_said: std::collections::HashSet::new(),
            clear: None,
            progressive: HashMap::new(),
            cache: BitmapCache::new(),
            zgfx: ZgfxContext::new(),
            lines: PerMessage::default(),
            frames_decoded: 0,
            ack_when_decoded: false,
            current_frame: 0,
            frame_nals: 0,
            frame_reported: 0,
            awaiting_decode: VecDeque::new(),
            ready_acks: Vec::new(),
            last_reset: None,
            unplaced_nals: Vec::new(),
            frame_open: false,
            held: HeldEvents::default(),
            unhonoured: UnhonouredSaid::default(),
            empty_picture_said: false,
            frame_painted: false,
            frame_codecs: BitmapCodecs::default(),
            painted: Painted::default(),
            frame_bitmaps: Vec::new(),
            frame_held_bytes: 0,
            frame_held_budget: MAX_FRAME_HELD_BYTES,
            frame_held_said: false,
            frame_steps: Vec::new(),
            command_steps: Vec::new(),
            steps: Vec::new(),
            read: None,
            any_kept: false,
            queued: VecDeque::new(),
            queued_bytes: 0,
            waiting: None,
            next_ticket: Rc::new(Cell::new(0)),
            gave_up_said: false,
            #[cfg(any(test, feature = "testing"))]
            wire_tap: None,
        }
    }

    /// Hand each bitmap stream, and what happens to the surfaces and codec
    /// contexts behind it, to `tap` as its command is read. For a harness
    /// alone (the `testing` feature): a stream is the remote screen.
    #[cfg(any(test, feature = "testing"))]
    pub fn set_wire_tap(&mut self, tap: WireTap) {
        self.wire_tap = Some(tap);
    }

    /// Whether a frame is open: a START_FRAME came and its END_FRAME has
    /// not (MS-RDPEGFX 2.2.2.11, 2.2.2.12). For a harness alone: the test
    /// suite's replay holds a session only between frames, where a picture
    /// is whole (`docs/design/2026-11-17-the-test-suite.md`, 3).
    #[cfg(any(test, feature = "testing"))]
    pub fn frame_open(&self) -> bool {
        self.frame_open
    }

    #[cfg(any(test, feature = "testing"))]
    fn tap(&mut self, event: WireEvent<'_>) {
        if let Some(tap) = self.wire_tap.as_mut() {
            tap(event);
        }
    }

    /// Hold the acknowledgement of each frame that carried raw H.264 until
    /// [`frame_decoded`](Self::frame_decoded) has been called once for each
    /// of its H.264 events. A frame without any is acknowledged at its end, as
    /// always. For a frontend that decodes H.264 itself, asynchronously: the
    /// acknowledgement is what paces the server (MS-RDPEGFX 2.2.2.13,
    /// docs/design/2026-09-23-frame-acks.md).
    pub fn set_ack_frames_when_decoded(&mut self, on: bool) {
        self.ack_when_decoded = on;
    }

    /// The frontend has finished with one H.264 event of frame `frame_id`:
    /// decoded it, or dropped it. Once every event of that frame is reported,
    /// its acknowledgement is ready in `take_ready_acks`.
    /// A report for the frame still open counts against it when it ends:
    /// nothing keeps a frame's PDUs in one message, so its H.264 can reach the
    /// frontend, and be dropped there, before core has seen END_FRAME. A frame
    /// not waiting (unknown, already acknowledged, or with the option off) is
    /// ignored.
    pub fn frame_decoded(&mut self, frame_id: u32) {
        let Some(at) = self
            .awaiting_decode
            .iter()
            .position(|(id, _, _)| *id == frame_id)
        else {
            if self.ack_when_decoded
                && frame_id == self.current_frame
                && self.frame_reported < self.frame_nals
            {
                self.frame_reported += 1;
                return;
            }
            log::trace!("[rdpgfx] decode report for frame {frame_id}, which is not waiting");
            return;
        };
        let (_, ack_id, remaining) = &mut self.awaiting_decode[at];
        let ack_id = *ack_id;
        *remaining = remaining.saturating_sub(1);
        if *remaining == 0 {
            self.awaiting_decode.remove(at);
            self.frames_decoded = self.frames_decoded.wrapping_add(1);
            self.ready_acks
                .push(build_frame_ack(ack_id, 0, self.frames_decoded));
        }
    }

    /// Acknowledgements that became due since the last call, to send on the
    /// graphics channel.
    pub(crate) fn take_ready_acks(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.ready_acks)
    }

    /// Process a raw RDPGFX payload (ZGFX-compressed).
    /// Returns (bitmaps, raw H.264 NAL events, outgoing PDUs to send back via
    /// DVC, the payload's last ResetGraphics as a `GraphicsReset` if it held
    /// one).
    ///
    /// # Errors
    ///
    /// The ZGFX decoder's [`RdpError::Protocol`] for a payload it cannot read
    /// whole, and for every payload after one (`zgfx::STREAM_LOST`): its
    /// history is no longer the server's, so no later picture would be the
    /// one sent. The session cannot go on showing pictures.
    pub fn process(&mut self, data: &[u8]) -> Result<GfxOutput, RdpError> {
        self.steps.clear();
        self.read = None;
        // Decompressed as it comes, whatever waits: ZGFX's history is in
        // the order the messages were sent.
        let decompressed = self.zgfx.decompress(data)?;
        if decompressed.is_empty() {
            return Ok((vec![], vec![], vec![], None));
        }
        let (bitmaps, h264_nals, responses) = self.dispatch_message(decompressed);
        let reset = self.last_reset.take();
        Ok((bitmaps, h264_nals, responses, reset))
    }

    /// The pixels of the kept picture a [`Readback`] asked for under
    /// `ticket`: `width` x `height` of them, red first, four bytes each, or
    /// `None` where the decoder gave none (the picture was dropped, refused
    /// or lost). They are put on what is kept of the picture on its
    /// surface, which is core's from then on, and nothing is drawn of them:
    /// the frontend shows the picture itself. Then what waited is
    /// dispatched, the command that asked first, as far as the next read:
    /// the output is as [`process`](Self::process)'s, with its steps and
    /// read. A ticket that is not waited for, or pixels of another size,
    /// change nothing but the wait's end.
    pub fn picture_pixels(&mut self, ticket: u32, pixels: Option<&[u8]>) -> GfxOutput {
        let Some(waiting) = self.waiting.take_if(|w| w.ticket == ticket) else {
            log::trace!("[rdpgfx] pixels for picture {ticket}, which is not waited for");
            return (vec![], vec![], vec![], None);
        };
        self.steps.clear();
        self.read = None;
        self.put_read(&waiting, pixels);
        // The picture's release goes before whatever the dispatch below
        // paints, and in the open frame after whatever showed it.
        self.place_command_steps(if self.frame_open { None } else { Some(0) });
        let (bitmaps, h264_nals, responses) = self.run();
        (bitmaps, h264_nals, responses, self.last_reset.take())
    }

    /// The steps of the kept pictures this call showed and let go, each at
    /// the number of the call's bitmaps before it: what the frontend does
    /// with them goes between those bitmaps, in this order. Called after
    /// each [`process`](Self::process) and
    /// [`picture_pixels`](Self::picture_pixels), whose next call forgets
    /// them.
    pub fn take_picture_steps(&mut self) -> Vec<(usize, PictureStep)> {
        std::mem::take(&mut self.steps)
    }

    /// The read this call asked, if it asked one: nothing more of the
    /// channel is dispatched until its answer
    /// ([`picture_pixels`](Self::picture_pixels)).
    pub fn take_picture_read(&mut self) -> Option<Readback> {
        self.read.take()
    }

    /// Count this channel's tickets on `tickets`, the session's count, as
    /// every graphics channel of one session does.
    pub(crate) fn share_tickets(&mut self, tickets: Rc<Cell<u32>>) {
        self.next_ticket = tickets;
    }

    /// Whether a kept picture's pixels are awaited: nothing of the channel
    /// is dispatched until [`picture_pixels`](Self::picture_pixels) brings
    /// them.
    pub fn awaits_picture(&self) -> bool {
        self.waiting.is_some()
    }

    /// Put `pixels`, the browser's red-first answer for `waiting`, on what
    /// is kept of the picture, blue first as a surface holds them, which
    /// takes it from the picture to core (`Surface::paint_over`). Without
    /// pixels, what was kept of it is nothing core holds
    /// (`Surface::frontend`): a copy out of it draws nothing. Either way
    /// nothing is left of the picture, which is released.
    fn put_read(&mut self, waiting: &Waiting, pixels: Option<&[u8]>) {
        let Some(s) = self.surfaces.get_mut(&waiting.surface) else {
            return;
        };
        let Some(at) = s.kept.iter().position(|k| k.ticket == waiting.ticket) else {
            return;
        };
        let expected = waiting
            .width
            .saturating_mul(waiting.height)
            .saturating_mul(4);
        let Some(pixels) = pixels.filter(|p| p.len() == expected && expected > 0) else {
            log::debug!(
                "[rdpgfx] no pixels came back for the picture kept on surface {}",
                waiting.surface
            );
            let gone = s.kept.remove(at);
            for &rect in gone.region.rects() {
                s.frontend.add(rect);
            }
            s.released.push(gone.ticket);
            return;
        };
        let rects = s.kept[at].region.rects().to_vec();
        for (x0, y0, x1, y1) in rects {
            let (Ok(left), Ok(top), Ok(right), Ok(bottom)) = (
                usize::try_from(x0),
                usize::try_from(y0),
                usize::try_from(x1),
                usize::try_from(y1),
            ) else {
                continue;
            };
            // The rectangle lies in the one asked, by how that was made; one
            // that does not is left out rather than read past.
            let (Some(from_x), Some(from_y)) =
                (left.checked_sub(waiting.left), top.checked_sub(waiting.top))
            else {
                continue;
            };
            let (w, h) = (right.saturating_sub(left), bottom.saturating_sub(top));
            if w == 0 || h == 0 || from_x + w > waiting.width || from_y + h > waiting.height {
                continue;
            }
            // Red first as the browser gives them, blue first as a surface
            // holds them; opaque, whatever the fourth byte says.
            let mut region = vec![0u8; w * h * 4];
            for (row, out) in (from_y..from_y + h).zip(region.chunks_exact_mut(w * 4)) {
                let start = (row * waiting.width + from_x) * 4;
                let from = pixels[start..start + w * 4].as_chunks::<4>().0;
                for (to, from) in out.as_chunks_mut::<4>().0.iter_mut().zip(from) {
                    *to = [from[2], from[1], from[0], 0xFF];
                }
            }
            blit_into_surface(s, x0, y0, w, h, &region);
        }
        // Whatever the blits left of it (a rectangle past the one asked),
        // the picture is done with.
        if let Some(at) = s.kept.iter().position(|k| k.ticket == waiting.ticket) {
            let gone = s.kept.remove(at);
            for &rect in gone.region.rects() {
                s.frontend.add(rect);
            }
            s.released.push(gone.ticket);
        }
    }

    /// The pictures of bitmaps that ended since this was last called, and
    /// the codecs decoded for them: a frame that sent the frontend any
    /// bitmap, counted at its END_FRAME (MS-RDPEGFX 2.2.2.12; "the frame is
    /// shown" then, 3.3.5.12) or at the START_FRAME that follows a frame
    /// left open, and what a message painted outside any frame, counted at
    /// that message's end. A frame of H.264 alone is none: the frontend
    /// that decodes it counts it. Called after each [`process`](Self::process).
    pub fn take_painted(&mut self) -> Painted {
        std::mem::take(&mut self.painted)
    }

    /// Count the picture painted since the last, if anything was.
    fn end_picture(&mut self) {
        if std::mem::take(&mut self.frame_painted) {
            self.painted
                .add(Painted::one(std::mem::take(&mut self.frame_codecs)));
        }
    }

    /// A message of this channel was lost before it got here, in the DVC
    /// reassembly: a ZGFX payload the server's history holds and ours never
    /// will, so the stream is lost as if the decoder had refused it, and
    /// every later payload is refused (DEC-REQ-004). The error says so.
    pub(crate) fn message_lost(&mut self) -> RdpError {
        self.zgfx
            .lose("a graphics message was lost before it was decoded")
    }

    /// Called when the DVC channel was just created.
    /// Returns CAPS_ADVERTISE PDU(s) to send.
    pub fn on_channel_created(&mut self) -> Vec<Vec<u8>> {
        vec![build_caps_advertise()]
    }

    // ── PDU dispatcher ─────────────────────────────────────────────────────────

    /// Dispatch a decompressed message: behind whatever waits, and as far
    /// as a read lets it go
    /// ([`picture_pixels`](Self::picture_pixels) goes on from there).
    fn dispatch_message(
        &mut self,
        data: Vec<u8>,
    ) -> (Vec<Bitmap>, Vec<H264NalEvent>, Vec<Vec<u8>>) {
        self.queued_bytes = self.queued_bytes.saturating_add(data.len());
        // The message is kept as it was decompressed, never copied: it is
        // dispatched from where it lies, at once when nothing waits.
        self.queued.push_back(QueuedMessage {
            data,
            offset: 0,
            begun: false,
        });
        if self.queued_bytes > MAX_QUEUED_BYTES {
            if let Some(waiting) = self.waiting.take() {
                // The frontend owes an answer for every read; one that never
                // comes must not hold the session's graphics for ever.
                if !std::mem::replace(&mut self.gave_up_said, true) {
                    log::warn!(
                        "[rdpgfx] no pixels came back for a picture of surface {} while {} bytes \
                         of the channel waited, going on without it (said once a channel)",
                        waiting.surface,
                        self.queued_bytes
                    );
                }
                self.put_read(&waiting, None);
                self.place_command_steps(if self.frame_open { None } else { Some(0) });
            }
        }
        self.run()
    }

    /// [`dispatch_message`](Self::dispatch_message) for a message a test
    /// built.
    #[cfg(test)]
    fn dispatch_pdus(&mut self, data: &[u8]) -> (Vec<Bitmap>, Vec<H264NalEvent>, Vec<Vec<u8>>) {
        self.dispatch_message(data.to_vec())
    }

    /// Dispatch what is queued, message after message, until a read is
    /// asked or nothing is left.
    fn run(&mut self) -> (Vec<Bitmap>, Vec<H264NalEvent>, Vec<Vec<u8>>) {
        let mut bitmaps = Vec::new();
        let mut h264_nals = Vec::new();
        let mut outgoing = Vec::new();
        while self.waiting.is_none() {
            let Some(mut message) = self.queued.pop_front() else {
                break;
            };
            if !std::mem::replace(&mut message.begun, true) {
                self.copy_bytes = 0;
                self.copy_budget_said = false;
                self.paint.start_message();
            }
            if !self.dispatch_from(&mut message, &mut bitmaps, &mut h264_nals, &mut outgoing) {
                // A read is waited for: the rest of the message with it.
                self.queued.push_front(message);
                break;
            }
            self.queued_bytes = self.queued_bytes.saturating_sub(message.data.len());
            // What was painted outside a frame is this message's picture.
            if !self.frame_open {
                self.end_picture();
            }
            self.place_unmapped_frames(&mut h264_nals);
            // A copy or a mapping in this message may have placed a surface
            // whose frame waits.
            let surfaces = &self.surfaces;
            self.held.let_go(
                surfaces,
                |surface| placed_at(surfaces, surface).is_some(),
                &mut h264_nals,
            );
            // What this message did not write, counted (BUG-006).
            self.lines.finish("rdpgfx");
        }
        (bitmaps, h264_nals, outgoing)
    }

    /// Dispatch `message`'s PDUs from where it stands. False when a read
    /// stopped it before its end: before a command that takes from a kept
    /// picture, which runs once the pixels are in, or after a command that
    /// kept one picture too many.
    fn dispatch_from(
        &mut self,
        message: &mut QueuedMessage,
        bitmaps: &mut Vec<Bitmap>,
        h264_nals: &mut Vec<H264NalEvent>,
        outgoing: &mut Vec<Vec<u8>>,
    ) -> bool {
        let data = &message.data;
        let mut offset = message.offset;
        while offset + GFX_HEADER_SIZE <= data.len() {
            let cmd_id = u16::from_le_bytes([data[offset], data[offset + 1]]);
            let _flags = u16::from_le_bytes([data[offset + 2], data[offset + 3]]);
            let pdu_len = u32::from_le_bytes([
                data[offset + 4],
                data[offset + 5],
                data[offset + 6],
                data[offset + 7],
            ]) as usize;
            // Compared by subtraction: the loop guard keeps `data.len() - offset`
            // from underflowing, while `offset + pdu_len` overflows a 32-bit
            // usize (wasm32) for pduLength = 0xFFFFFFFF and would pass the check.
            if pdu_len < GFX_HEADER_SIZE || pdu_len > data.len() - offset {
                log::warn!("[rdpgfx] bad pduLength {} at offset {}", pdu_len, offset);
                break;
            }
            let body = &data[offset + GFX_HEADER_SIZE..offset + pdu_len];
            // A command that takes pixels a kept picture holds waits for
            // them, and runs once they are core's.
            if let Some((surface, ticket)) = self.read_before(cmd_id, body) {
                self.ask_read(surface, ticket);
                if self.waiting.is_some() {
                    message.offset = offset;
                    return false;
                }
            }
            // What a command paints in an open frame waits for the frame's
            // end (3.3.5.12); the two that bound a frame hand on what it
            // held themselves.
            let bounds_a_frame = cmd_id == CMDID_START_FRAME || cmd_id == CMDID_END_FRAME;
            if self.frame_open && !bounds_a_frame {
                let mut painted = Vec::new();
                self.dispatch_one(cmd_id, body, &mut painted, h264_nals, outgoing);
                self.frame_painted |= !painted.is_empty();
                self.hold_for_the_frame(painted, bitmaps);
                self.place_command_steps(None);
            } else {
                let sent = bitmaps.len();
                self.dispatch_one(cmd_id, body, bitmaps, h264_nals, outgoing);
                // What a frame's bounds hand on was counted with its frame.
                self.frame_painted |= !bounds_a_frame && bitmaps.len() > sent;
                self.place_command_steps(Some(bitmaps.len()));
            }
            offset += pdu_len;
            if self.waiting.is_some() {
                message.offset = offset;
                return false;
            }
        }
        true
    }

    /// Keep what a command of the open frame painted for the frame's end,
    /// unless that takes what is held past its budget: then all of it goes
    /// out now, into `bitmaps`, in the order painted.
    fn hold_for_the_frame(&mut self, painted: Vec<Bitmap>, bitmaps: &mut Vec<Bitmap>) {
        let bytes = painted
            .iter()
            .map(|b| b.data.len())
            .fold(0usize, usize::saturating_add);
        self.frame_held_bytes = self.frame_held_bytes.saturating_add(bytes);
        self.frame_bitmaps.extend(painted);
        if self.frame_held_bytes > self.frame_held_budget {
            if !std::mem::replace(&mut self.frame_held_said, true) {
                log::warn!(
                    "[rdpgfx] frame {} painted more than {} bytes before its END_FRAME, \
                     handing them on before the frame ends (said once a channel)",
                    self.current_frame,
                    self.frame_held_budget
                );
            }
            self.let_go_of_the_frame(bitmaps);
        }
    }

    /// Hand on everything the open frame painted, into `bitmaps`, the
    /// call's, and its steps among them.
    fn let_go_of_the_frame(&mut self, bitmaps: &mut Vec<Bitmap>) {
        let at = bitmaps.len();
        self.steps
            .extend(self.frame_steps.drain(..).map(|(i, step)| (at + i, step)));
        bitmaps.append(&mut self.frame_bitmaps);
        self.frame_held_bytes = 0;
    }

    /// The steps of the command just dispatched, after what it painted:
    /// with `None`, into the open frame's at the end of its bitmaps; with
    /// `Some(at)`, into the call's at `at`, the number of its bitmaps
    /// before them. A picture a paint, a loss or a read left nothing of is
    /// let go here (`Surface::released`).
    fn place_command_steps(&mut self, at: Option<usize>) {
        if self.any_kept {
            for s in self.surfaces.values_mut() {
                self.command_steps
                    .extend(s.released.drain(..).map(PictureStep::Release));
            }
        }
        if self.command_steps.is_empty() {
            return;
        }
        let steps = std::mem::take(&mut self.command_steps);
        match at {
            None => {
                let at = self.frame_bitmaps.len();
                self.frame_steps
                    .extend(steps.into_iter().map(|step| (at, step)));
            }
            Some(at) => self.steps.extend(steps.into_iter().map(|step| (at, step))),
        }
    }

    /// The surface and kept picture a command is about to take pixels
    /// from, if it is: SurfaceToSurface's source (MS-RDPEGFX 2.2.2.5),
    /// SurfaceToCache's source (2.2.2.6), and a ClearCodec stream's
    /// rectangle (2.2.4.1), whose layers paint over what the surface
    /// holds there. The rectangle is clipped as the command clips it.
    fn read_before(&self, cmd_id: u16, body: &[u8]) -> Option<(u16, u32)> {
        if !self.any_kept {
            return None;
        }
        let u16_at = |at: usize| -> Option<u16> {
            Some(u16::from_le_bytes(*body.get(at..)?.first_chunk()?))
        };
        // Where each command carries its surface and its rectangle's
        // corners: left, top, right, bottom.
        let (surface, rect_at) = match cmd_id {
            CMDID_SURFACE_TO_SURFACE => (u16_at(0)?, 4),
            CMDID_SURFACE_TO_CACHE => (u16_at(0)?, 12),
            CMDID_WIRE_TO_SURFACE_1 if u16_at(2)? == CODEC_CLEARCODEC => (u16_at(0)?, 5),
            _ => return None,
        };
        let s = self.surfaces.get(&surface)?;
        let (x, y, w, h) = clip_rect_to_surface(
            s,
            u16_at(rect_at)?,
            u16_at(rect_at + 2)?,
            u16_at(rect_at + 4)?,
            u16_at(rect_at + 6)?,
        );
        s.kept_in(surface_rect(x, y, w, h))
            .map(|ticket| (surface, ticket))
    }

    /// Ask for the pixels of what is kept of the picture `ticket` on
    /// `surf_id`, the bound of it with its corner on the chroma grid
    /// (2026-11-17's measurement: a 4:2:0 picture is copied from its
    /// chroma grid alone, WebCodecs' Verify Rect Offset Alignment, and
    /// Chrome 158 asked for an odd corner copies from the even one before
    /// it without a word), and wait for them.
    fn ask_read(&mut self, surf_id: u16, ticket: u32) {
        let Some((left, top, right, bottom)) = self
            .surfaces
            .get(&surf_id)
            .and_then(|s| s.kept.iter().find(|k| k.ticket == ticket))
            .and_then(|k| k.region.bounds())
        else {
            return;
        };
        let (left, top) = (left - left % 2, top - top % 2);
        // Within a surface, whose sides are u16.
        let side = |v: i32| u16::try_from(v).unwrap_or(0);
        let read = Readback {
            ticket,
            left: side(left),
            top: side(top),
            width: side(right - left),
            height: side(bottom - top),
        };
        self.waiting = Some(Waiting {
            ticket,
            surface: surf_id,
            left: usize::from(read.left),
            top: usize::from(read.top),
            width: usize::from(read.width),
            height: usize::from(read.height),
        });
        self.read = Some(read);
    }

    /// Whether an event of `surface` (the surface `surf_id`) made now waits
    /// in [`held`](Self::held): in an open frame (MS-RDPEGFX 2.2.2.11 to
    /// 2.2.2.12), for the copy that places a surface with no Surface to
    /// Output Mapping (3.3.1.8, set by 2.2.2.15 or 2.2.2.22), which is a
    /// SurfaceToSurface out of it into one that has one (2.2.2.5); and
    /// behind an event of its surface already held, since a surface's
    /// events are one stream, to be decoded in the order sent.
    fn holds_back(&self, surface: &Surface, surf_id: u16) -> bool {
        (self.frame_open && !surface.mapped && surface.shown_at.is_none())
            || self.held.holds(surf_id)
    }

    /// The hold let its oldest event out before its copy to stay within
    /// `MAX_HELD_EVENTS`: something grd, which holds one a monitor, does not
    /// cause. Said once for the channel (a handler is made per graphics
    /// channel), since a server that goes past the bound in one frame goes
    /// past it in every one, and past it every further event lets one out.
    fn say_past_bound(&mut self) {
        if !std::mem::replace(&mut self.held.past_bound_said, true) {
            log::warn!(
                "[rdpgfx] more than {MAX_HELD_EVENTS} H.264 frames of unplaced surfaces held \
                 in frame {}, handing on the oldest without waiting for its copy \
                 (said once a channel)",
                self.current_frame
            );
        }
    }

    /// Whether the frontend draws H.264 pictures over `surf_id`
    /// (`Unhonoured`): the surface's own, or those of a surface whose latest
    /// copy put them on it (`Surface::shown_on`), as grd's render surface's
    /// are on its monitor. The next of them covers whatever a command drew
    /// there. It walks every surface, which `MAX_SURFACES` bounds.
    fn pictures_cover(&self, surf_id: u16) -> bool {
        self.surfaces.iter().any(|(&id, s)| {
            // A surface's own pictures cover it when they named the
            // whole of it; one whose pictures name a part, as a Windows
            // server's video does, takes every other command as drawn.
            s.frontend_pictures
                && ((id == surf_id && !s.pixels_held) || s.shown_on == Some(surf_id))
        })
    }

    /// Move each H.264 event of an unmapped surface to where the surface is
    /// shown, once this dispatch's SurfaceToSurface copies have said. With
    /// one monitor that is the origin either way; with several, the unmapped
    /// origin is on the first monitor while the picture belongs on another.
    /// A surface no copy has placed keeps the position it was given.
    fn place_unmapped_frames(&mut self, nals: &mut [H264NalEvent]) {
        self.place_unmapped_of(|_| true, nals);
    }

    /// [`place_unmapped_frames`](Self::place_unmapped_frames) for the
    /// surfaces `of` names alone: those about to be deleted or reset away
    /// in this message, whose copies say where they were shown only while
    /// they are there (CH-30).
    fn place_unmapped_of(&mut self, of: impl Fn(u16) -> bool, nals: &mut [H264NalEvent]) {
        let surfaces = &self.surfaces;
        self.unplaced_nals.retain(|&(index, surf_id)| {
            if !of(surf_id) {
                return true;
            }
            if let (Some(at), Some(nal)) = (placed_at(surfaces, surf_id), nals.get_mut(index)) {
                (nal.dest_left, nal.dest_top) = at;
            }
            false
        });
    }

    /// Hand on one access unit of `surf_id`'s stream, at the surface's origin
    /// and as large as the surface, or, for an unmapped surface, note it for
    /// [`place_unmapped_frames`](Self::place_unmapped_frames), or hold it
    /// back ([`holds_back`](Self::holds_back)). The wire-to-surface handlers have
    /// looked the surface up before parsing the payload, so it is there.
    fn push_nal(
        &mut self,
        nals: &mut Vec<H264NalEvent>,
        surf_id: u16,
        data: Vec<u8>,
        regions: &[AvcRect],
    ) {
        let Some(s) = self.surfaces.get(&surf_id) else {
            return;
        };
        // An avc420EncodedBitstream (MS-RDPEGFX 2.2.4.4) in which the one
        // walker of the stream finds no NAL unit (ITU-T H.264 B.2: no bytes,
        // start codes alone, or bytes before any start code) is no access
        // unit: handed on, the frontend's decoder gets an empty chunk, which
        // it may fail on and close. Not counted either, so a frame of
        // nothing else is acknowledged at its END_FRAME.
        if annexb::nal_units(&data).next().is_none() {
            if !std::mem::replace(&mut self.empty_picture_said, true) {
                log::warn!(
                    "[rdpgfx] a picture of surface {surf_id} holds no H.264 NAL unit, not handed \
                     on (said once a channel)"
                );
            }
            return;
        }
        // The stream says what colour its pictures are in, as the graphics
        // channel's all are (`avc::sps`): a key frame's parameter set alone
        // changes, and nothing is copied for any other picture.
        let data = crate::avc::sps::stream_with_rdp_colour(&data).unwrap_or(data);
        let mut nal = H264NalEvent::new(data);
        nal.surface_id = surf_id;
        (nal.dest_left, nal.dest_top) = (s.output_x, s.output_y);
        (nal.visible_width, nal.visible_height) = (u32::from(s.width), u32::from(s.height));
        nal.frame_id = self.current_frame;
        nal.regions = Some(picture_regions(regions));
        if self.holds_back(s, surf_id) {
            log::trace!(
                "[rdpgfx] frame {} of surface {surf_id} held for the copy that places it",
                self.current_frame
            );
            // Counted now, as every event is where it is made: the frame's
            // acknowledgement waits for it whenever it is handed on.
            self.frame_nals = self.frame_nals.saturating_add(1);
            let event = Held {
                surface: surf_id,
                event: nal,
            };
            if hold(&mut self.held.nals, &self.surfaces, event, nals) {
                self.say_past_bound();
            }
            return;
        }
        if !s.mapped {
            self.unplaced_nals.push((nals.len(), surf_id));
        }
        self.frame_nals = self.frame_nals.saturating_add(1);
        nals.push(nal);
    }

    fn dispatch_one(
        &mut self,
        cmd_id: u16,
        data: &[u8],
        bitmaps: &mut Vec<Bitmap>,
        h264_nals: &mut Vec<H264NalEvent>,
        outgoing: &mut Vec<Vec<u8>>,
    ) {
        log::trace!("[rdpgfx] cmd 0x{:04X} len={}", cmd_id, data.len());
        match cmd_id {
            CMDID_CAPS_CONFIRM => {
                self.on_caps_confirm(data);
            }
            CMDID_CAPS_ADVERTISE => {
                // Server→Client direction is non-standard but handle gracefully
                log_per_message!(
                    self.lines,
                    Debug,
                    "CAPS_ADVERTISE",
                    "[rdpgfx] received CAPS_ADVERTISE from server (unexpected)"
                );
            }
            CMDID_CREATE_SURFACE => {
                self.on_create_surface(data, h264_nals);
            }
            CMDID_DELETE_SURFACE => {
                self.on_delete_surface(data, h264_nals);
            }
            CMDID_MAP_SURFACE_TO_OUTPUT => {
                self.on_map_surface_to_output(data);
            }
            CMDID_MAP_SURFACE_TO_SCALED_OUTPUT => {
                self.on_map_surface_to_scaled_output(data);
            }
            CMDID_MAP_SURFACE_TO_WINDOW => {
                self.on_map_surface_to_window(data);
            }
            CMDID_MAP_SURFACE_TO_SCALED_WINDOW => {
                self.on_map_surface_to_scaled_window(data);
            }
            CMDID_QOE_FRAME_ACKNOWLEDGE => {
                // 2.2.2.21 travels client to server only.
                log_per_message!(
                    self.lines,
                    Debug,
                    "QOE_FRAME_ACKNOWLEDGE",
                    "[rdpgfx] received QOE_FRAME_ACKNOWLEDGE from server (unexpected)"
                );
            }
            CMDID_START_FRAME => {
                // A frame whose END_FRAME never came is taken as over now,
                // so what it held goes out, still in its own frame, before
                // this one's. That is this client's choice: frames "SHOULD
                // NOT be nested" (3.2.5.11), and the spec says nothing of what
                // a client does with one that was left open.
                self.held.let_go(&self.surfaces, |_| true, h264_nals);
                self.let_go_of_the_frame(bitmaps);
                // Its bitmaps, or those sent outside any frame, are a
                // picture ended here.
                self.end_picture();
                // 2.2.2.11: timestamp, then frameId.
                if let Some(id) = data.get(4..8) {
                    self.current_frame = u32::from_le_bytes([id[0], id[1], id[2], id[3]]);
                }
                self.frame_nals = 0;
                self.frame_reported = 0;
                self.frame_open = true;
                #[cfg(any(test, feature = "testing"))]
                self.tap(WireEvent::Frame {
                    id: self.current_frame,
                });
                log::trace!("[rdpgfx] START_FRAME {}", self.current_frame);
            }
            CMDID_END_FRAME => {
                // The frame is shown now (3.3.5.12), so an event no copy
                // placed goes where it was: its surface's own origin.
                self.frame_open = false;
                self.held.let_go(&self.surfaces, |_| true, h264_nals);
                // Every updated surface is copied to the output now
                // (3.3.5.12): what the frame painted goes out together.
                self.let_go_of_the_frame(bitmaps);
                self.end_picture();
                if let Some(ack) = self.on_end_frame(data) {
                    log::trace!("[rdpgfx] END_FRAME → ack sent");
                    outgoing.push(ack);
                }
            }
            CMDID_WIRE_TO_SURFACE_1 => {
                self.on_wire_to_surface_1(data, bitmaps, h264_nals);
            }
            CMDID_WIRE_TO_SURFACE_2 => {
                self.on_wire_to_surface_2(data, bitmaps);
            }
            CMDID_DELETE_ENCODING_CONTEXT => self.on_delete_encoding_context(data),
            CMDID_SOLID_FILL => {
                self.on_solid_fill(data, bitmaps);
            }
            CMDID_SURFACE_TO_SURFACE => {
                self.on_surface_to_surface(data, bitmaps);
            }
            CMDID_SURFACE_TO_CACHE => {
                self.on_surface_to_cache(data);
            }
            CMDID_CACHE_TO_SURFACE => {
                self.on_cache_to_surface(data, bitmaps);
            }
            CMDID_EVICT_CACHE_ENTRY => {
                self.on_evict_cache_entry(data);
            }
            CMDID_RESET_GRAPHICS => {
                self.on_reset_graphics(data, h264_nals);
            }
            CMDID_CACHE_IMPORT_OFFER => {
                // 2.2.2.16 travels client to server only (3.3.5.16 sends it,
                // 3.2.5.16 processes it), and this client keeps no
                // persistent cache to offer.
                log_per_message!(
                    self.lines,
                    Warn,
                    "CACHE_IMPORT_OFFER",
                    "[rdpgfx] CACHE_IMPORT_OFFER from the server ignored: \
                     MS-RDPEGFX 2.2.2.16 sends it client to server only"
                );
            }
            _ => {
                log_per_message!(
                    self.lines,
                    Debug,
                    "unhandled command",
                    "[rdpgfx] unhandled cmd 0x{:04X}",
                    cmd_id
                );
            }
        }
    }

    // ── Command handlers ───────────────────────────────────────────────────────

    /// RDPGFX_CAPS_CONFIRM_PDU (MS-RDPEGFX 2.2.2.19): one capability set
    /// in the 2.2.1.6 layout, version (4), capsDataLength (4), capsData,
    /// whose first four bytes are the flags of every set that has them. The
    /// set fixes the bitmap cache's bound (3.3.1.4).
    fn on_caps_confirm(&mut self, data: &[u8]) {
        if data.len() < 8 {
            return;
        }
        let version = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        let data_len = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        let flags = match data.get(8..12) {
            Some(f) if data_len >= 4 => Some(u32::from_le_bytes([f[0], f[1], f[2], f[3]])),
            _ => None,
        };
        log_per_message!(
            self.lines,
            Debug,
            "CAPS_CONFIRM",
            "[rdpgfx] CAPS_CONFIRM: {}",
            confirmed_caps(version, flags)
        );
        // 3.3.5.19: a set 2.2.3 does not specify is ignored.
        let Some(bound) = bound_for(version, flags) else {
            return;
        };
        if self.cache.set_bound(bound) {
            log_per_message!(
                self.lines,
                Warn,
                "CAPS_CONFIRM cache emptied",
                "[rdpgfx] CAPS_CONFIRM version=0x{version:08X} gives the bitmap cache slots \
                 1 to {} and {} bytes, under what it held, so it was emptied",
                bound.slots,
                bound.bytes
            );
        }
    }

    fn on_create_surface(&mut self, data: &[u8], h264_nals: &mut Vec<H264NalEvent>) {
        // MS-RDPEGFX 2.2.2.9 RDPGFX_CREATE_SURFACE_PDU: surfaceId(2)+width(2)+height(2)+pixelFormat(1) = 7 bytes
        if data.len() < 7 {
            return;
        }
        let id = u16::from_le_bytes([data[0], data[1]]);
        let width = u16::from_le_bytes([data[2], data[3]]);
        let height = u16::from_le_bytes([data[4], data[5]]);
        log_per_message!(
            self.lines,
            Debug,
            "CREATE_SURFACE",
            "[rdpgfx] CREATE_SURFACE id={} w={} h={}",
            id,
            width,
            height
        );
        // The spec bounds width and height only by their u16 type, so the
        // server can ask for up to 65535x65535x4 = 16 GiB per surface; the
        // budget is ours, not the protocol's.
        let Some(size) = pixel_buffer_size(usize::from(width), usize::from(height), 4) else {
            log_per_message!(self.lines, Warn, "CREATE_SURFACE refused", 
                "[rdpgfx] CREATE_SURFACE id={} {}x{} rejected, exceeds the pixel buffer budget of {} bytes",
                id,
                width,
                height,
                MAX_PIXEL_BUFFER_BYTES
            );
            return;
        };
        // A replaced id is the same surface again, so only a new one counts
        // against the bound.
        if !self.surfaces.contains_key(&id) && self.surfaces.len() >= MAX_SURFACES {
            log_per_message!(
                self.lines,
                Warn,
                "CREATE_SURFACE refused",
                "[rdpgfx] CREATE_SURFACE id={id} {width}x{height} rejected, {MAX_SURFACES} \
                 surfaces are held already"
            );
            return;
        }
        // A replaced id gives its buffer back, so it is counted net.
        let replaced = self.surfaces.get(&id).map_or(0, Surface::bytes);
        let others = self.surface_bytes.saturating_sub(replaced);
        if size > MAX_SURFACE_BYTES - others.min(MAX_SURFACE_BYTES) {
            log_per_message!(
                self.lines,
                Warn,
                "CREATE_SURFACE refused",
                "[rdpgfx] CREATE_SURFACE id={id} {width}x{height} rejected, the surfaces \
                 would hold more than {MAX_SURFACE_BYTES} bytes together"
            );
            return;
        }
        self.surface_bytes = others + size;
        // A replaced id is a delete then a create: its pictures still held
        // go now, placed by the surface they belong to, as DELETE_SURFACE
        // hands them on, rather than open the new surface's stream (audit
        // 2026-10-22).
        if self.surfaces.contains_key(&id) {
            self.held.let_go(&self.surfaces, |s| s == id, h264_nals);
            self.place_unmapped_of(|s| s == id, h264_nals);
            self.release_kept_of(id);
        }
        #[cfg(any(test, feature = "testing"))]
        self.tap(WireEvent::Surface { id, width, height });
        // A surface made again begins with no tile of the one it replaces.
        self.progressive.remove(&id);
        self.surfaces.insert(
            id,
            Surface {
                width,
                height,
                data: Vec::new(),
                output_x: 0,
                output_y: 0,
                mapped: false,
                pixels_held: true,
                shown_at: None,
                shown_on: None,
                frontend_pictures: false,
                frontend: regions::Regions::default(),
                kept: Vec::new(),
                released: Vec::new(),
            },
        );
    }

    /// Let go of every picture kept on `surf_id`, which is going: the
    /// command's steps say so (`PictureStep::Release`).
    fn release_kept_of(&mut self, surf_id: u16) {
        if let Some(s) = self.surfaces.get_mut(&surf_id) {
            let kept = std::mem::take(&mut s.kept);
            s.released.extend(kept.into_iter().map(|k| k.ticket));
            self.command_steps
                .extend(s.released.drain(..).map(PictureStep::Release));
        }
    }

    fn on_delete_surface(&mut self, data: &[u8], h264_nals: &mut Vec<H264NalEvent>) {
        if data.len() < 2 {
            return;
        }
        let id = u16::from_le_bytes([data[0], data[1]]);
        #[cfg(any(test, feature = "testing"))]
        self.tap(WireEvent::DeleteSurface { id });
        log_per_message!(
            self.lines,
            Debug,
            "DELETE_SURFACE",
            "[rdpgfx] DELETE_SURFACE id={}",
            id
        );
        // Nothing can place the surface's held frames once it has gone, so
        // they go now, while a copy that has placed it still says where.
        self.held.let_go(&self.surfaces, |s| s == id, h264_nals);
        self.place_unmapped_of(|s| s == id, h264_nals);
        self.progressive.remove(&id);
        self.release_kept_of(id);
        if let Some(gone) = self.surfaces.remove(&id) {
            self.surface_bytes = self.surface_bytes.saturating_sub(gone.bytes());
        }
    }

    fn on_map_surface_to_output(&mut self, data: &[u8]) {
        if data.len() < 12 {
            return;
        }
        let id = u16::from_le_bytes([data[0], data[1]]);
        // data[2..4] = reserved
        let ox = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        let oy = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
        log_per_message!(
            self.lines,
            Debug,
            "MAP_SURFACE",
            "[rdpgfx] MAP_SURFACE id={} ox={} oy={}",
            id,
            ox,
            oy
        );
        let Some((ox, oy)) = output_origin(ox, oy) else {
            log_per_message!(self.lines, Warn, "MAP_SURFACE refused", 
                "[rdpgfx] MAP_SURFACE id={} origin ({},{}) is past the coordinate space, not mapped",
                id,
                ox,
                oy
            );
            return;
        };
        if let Some(s) = self.surfaces.get_mut(&id) {
            s.output_x = ox;
            s.output_y = oy;
            s.mapped = true;
        }
    }

    /// MS-RDPEGFX 2.2.2.22 RDPGFX_MAP_SURFACE_TO_SCALED_OUTPUT_PDU:
    /// surfaceId (2), reserved (2), outputOriginX (4), outputOriginY (4),
    /// targetWidth (4), targetHeight (4) — a 20-byte body. Per 3.3.5.22 it
    /// updates the same Surface to Output Mapping (3.3.1.8) ADM element as
    /// 2.2.2.15; the scaling is left to the frontend, which sizes its own
    /// window, so only the origin is kept. The 10.7 capability set says so
    /// with RDPGFX_CAPS_FLAG_SCALEDMAP_DISABLE (2.2.3.10, COR-010); the sets
    /// before it have no such flag, so a server on one of them may still
    /// send this PDU, and lands here.
    fn on_map_surface_to_scaled_output(&mut self, data: &[u8]) {
        if data.len() < 20 {
            return;
        }
        let id = u16::from_le_bytes([data[0], data[1]]);
        let ox = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        let oy = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
        log_per_message!(
            self.lines,
            Debug,
            "MAP_SURFACE_SCALED",
            "[rdpgfx] MAP_SURFACE_SCALED id={} ox={} oy={} target={}x{}",
            id,
            ox,
            oy,
            u32::from_le_bytes([data[12], data[13], data[14], data[15]]),
            u32::from_le_bytes([data[16], data[17], data[18], data[19]])
        );
        let Some((ox, oy)) = output_origin(ox, oy) else {
            log_per_message!(self.lines, Warn, "MAP_SURFACE_SCALED refused", 
                "[rdpgfx] MAP_SURFACE_SCALED id={} origin ({},{}) is past the coordinate space, not mapped",
                id,
                ox,
                oy
            );
            return;
        };
        if let Some(s) = self.surfaces.get_mut(&id) {
            s.output_x = ox;
            s.output_y = oy;
            s.mapped = true;
        }
    }

    /// MS-RDPEGFX 2.2.2.20 RDPGFX_MAP_SURFACE_TO_WINDOW_PDU: surfaceId (2),
    /// windowId (8), mappedWidth (4), mappedHeight (4) — an 18-byte body.
    ///
    /// Per 3.3.5.20 this updates the Surface to Window Mapping (3.3.1.15) ADM
    /// element, the list of surfaces drawn into RAIL windows. This client has
    /// no RAIL windows, so the mapping is logged and dropped; it must never
    /// reach the Surface to Output Mapping (3.3.1.8) element.
    fn on_map_surface_to_window(&mut self, data: &[u8]) {
        let Some((id, window_id, w, h)) = parse_window_mapping(data) else {
            return;
        };
        log_per_message!(
            self.lines,
            Debug,
            "MAP_SURFACE_TO_WINDOW",
            "[rdpgfx] MAP_SURFACE_TO_WINDOW id={id} windowId={window_id} mapped={w}x{h} ignored"
        );
    }

    /// MS-RDPEGFX 2.2.2.23 RDPGFX_MAP_SURFACE_TO_SCALED_WINDOW_PDU: the
    /// 2.2.2.20 body followed by targetWidth (4) and targetHeight (4) — a
    /// 26-byte body. Per 3.3.5.23 it feeds the same ADM element as 2.2.2.20,
    /// so it is dropped for the same reason.
    fn on_map_surface_to_scaled_window(&mut self, data: &[u8]) {
        let Some((id, window_id, w, h)) = parse_window_mapping(data) else {
            return;
        };
        if data.len() < WINDOW_MAPPING_LEN + 8 {
            return;
        }
        let tw = u32::from_le_bytes([data[18], data[19], data[20], data[21]]);
        let th = u32::from_le_bytes([data[22], data[23], data[24], data[25]]);
        log_per_message!(self.lines, Debug, "MAP_SURFACE_TO_SCALED_WINDOW", 
            "[rdpgfx] MAP_SURFACE_TO_SCALED_WINDOW id={id} windowId={window_id} mapped={w}x{h} target={tw}x{th} ignored"
        );
    }

    fn on_end_frame(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        if data.len() < 4 {
            return None;
        }
        let frame_id = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        let nals = std::mem::take(&mut self.frame_nals);
        let unreported = nals.saturating_sub(std::mem::take(&mut self.frame_reported));
        if self.ack_when_decoded && unreported > 0 {
            // The frontend decodes this one; its acknowledgement waits for
            // `frame_decoded` (docs/design/2026-09-23-frame-acks.md).
            // The events carry START_FRAME's id, so the reports name it
            // (CH-31).
            if frame_id != self.current_frame {
                log_per_message!(
                    self.lines,
                    Warn,
                    "END_FRAME of another frame",
                    "[rdpgfx] END_FRAME {frame_id} closes frame {}, acknowledging it as {frame_id}",
                    self.current_frame
                );
            }
            self.awaiting_decode
                .push_back((self.current_frame, frame_id, unreported));
            if self.awaiting_decode.len() > MAX_FRAMES_AWAITING_DECODE {
                if let Some((_, oldest, _)) = self.awaiting_decode.pop_front() {
                    // Later ones at trace: the card's Details takes debug.
                    if std::mem::replace(&mut self.never_reported_said, true) {
                        log::trace!(
                            "[rdpgfx] frame {oldest} was never reported decoded, acknowledging it anyway"
                        );
                    } else {
                        log::warn!(
                            "[rdpgfx] frame {oldest} was never reported decoded, acknowledging it \
                             anyway (said once a channel; later ones at trace)"
                        );
                    }
                    self.frames_decoded = self.frames_decoded.wrapping_add(1);
                    self.ready_acks
                        .push(build_frame_ack(oldest, 0, self.frames_decoded));
                }
            }
            return None;
        }
        self.frames_decoded = self.frames_decoded.wrapping_add(1);
        // queueDepth 0 is QUEUE_DEPTH_UNAVAILABLE (MS-RDPEGFX 2.2.2.13): "no
        // information is available regarding the size, in bytes, of the
        // graphics messages that have been buffered at the client and not yet
        // processed". It is a count of BYTES, not of frames, and 0 declines to
        // answer rather than claiming an empty queue -- which is what the
        // comment here used to say.
        //
        // Reporting a real figure was measured against gnome-remote-desktop on
        // 2026-09-22 and changed nothing: the maximum legal depth (0xFFFFFFFE)
        // moved the server's output by 0.14%, against 0.045% between two
        // identical baseline runs. That server ignores the field, so there is
        // no pacing to be had from filling it in here.
        //
        // Here, with no decode-acknowledging frontend, the ack goes at
        // END_FRAME: core has handed the frame's pictures on by then. A
        // frontend that reports its decodes calls `set_ack_frames_when_decoded`
        // and the branch above waits for its reports instead (2.2.2.13:
        // "successfully decoded").
        Some(build_frame_ack(frame_id, 0, self.frames_decoded))
    }

    fn on_reset_graphics(&mut self, data: &[u8], h264_nals: &mut Vec<H264NalEvent>) {
        if data.len() < 8 {
            return;
        }
        let w = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        let h = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        #[cfg(any(test, feature = "testing"))]
        self.tap(WireEvent::Reset);
        if let Some(clear) = self.clear.as_mut() {
            clear.graphics_reset();
        }
        log_per_message!(
            self.lines,
            Debug,
            "RESET_GRAPHICS",
            "[rdpgfx] RESET_GRAPHICS {}x{}",
            w,
            h
        );
        // MS-RDPEGFX 2.2.2.14 allows at most 32766 either way. A size past it
        // is a malformed PDU, ignored whole as one too short to hold its size
        // is: clearing the surfaces for a reset that reports no size would
        // leave the frontend drawing at a size the server has dropped.
        let (Some(width), Some(height)) = (reset_side(w), reset_side(h)) else {
            log_per_message!(
                self.lines,
                Warn,
                "RESET_GRAPHICS refused",
                "[rdpgfx] RESET_GRAPHICS ignored: {w}x{h} is past the 32766 limit"
            );
            return;
        };
        // A monitor list the spec does not allow costs the list, not the
        // reset: the size is still the server's, and a frontend with one
        // window draws it as it always did.
        let monitors = reset::monitor_defs(data.get(8..).unwrap_or_default()).unwrap_or_else(|e| {
            log_per_message!(
                self.lines,
                Warn,
                "RESET_GRAPHICS monitor list refused",
                "[rdpgfx] RESET_GRAPHICS monitor list ignored: {e}"
            );
            Vec::new()
        });
        self.last_reset = Some(GraphicsReset {
            width,
            height,
            monitors,
        });
        // Core forgets every surface here, as for DELETE_SURFACE, though
        // 3.3.5.14 asks only for the output to be resized, so nothing places
        // a held frame after.
        self.held.let_go(&self.surfaces, |_| true, h264_nals);
        self.place_unmapped_of(|_| true, h264_nals);
        self.surfaces.clear();
        self.progressive.clear();
        self.surface_bytes = 0;
        // What an open frame painted was of surfaces gone now, and of the
        // desktop before this one: none of it is copied to the new output.
        // The pictures kept on them go with the desktop: the frontend
        // forgets every decoder and what it kept at the reset's new size.
        if !self.frame_bitmaps.is_empty() {
            log::trace!(
                "[rdpgfx] RESET_GRAPHICS in frame {} drops the {} bitmaps it painted",
                self.current_frame,
                self.frame_bitmaps.len()
            );
        }
        self.frame_bitmaps.clear();
        self.frame_steps.clear();
        self.frame_held_bytes = 0;
        // frames_decoded is kept: totalFramesDecoded counts the frames
        // decoded "since the connection was initiated" (2.2.2.13), and a
        // reset does not start a connection.
    }

    fn on_wire_to_surface_1(
        &mut self,
        data: &[u8],
        bitmaps: &mut Vec<Bitmap>,
        h264_nals: &mut Vec<H264NalEvent>,
    ) {
        // MS-RDPEGFX §2.2.2.1: surfaceId(2)+codecId(2)+pixelFormat(1)+destRect(8)+bitmapDataLength(4) = 17 bytes
        if data.len() < 17 {
            return;
        }
        let surf_id = u16::from_le_bytes([data[0], data[1]]);
        let codec_id = u16::from_le_bytes([data[2], data[3]]);
        let _pix_fmt = data[4];
        let dest_left = u16::from_le_bytes([data[5], data[6]]);
        let dest_top = u16::from_le_bytes([data[7], data[8]]);
        let dest_right = u16::from_le_bytes([data[9], data[10]]);
        let dest_bottom = u16::from_le_bytes([data[11], data[12]]);
        let bmp_len = u32::from_le_bytes([data[13], data[14], data[15], data[16]]) as usize;
        // Subtraction, not `17 + bmp_len`: that sum overflows a 32-bit usize.
        if bmp_len > data.len() - 17 {
            return;
        }
        let bmp_data = &data[17..17 + bmp_len];
        #[cfg(any(test, feature = "testing"))]
        self.tap(WireEvent::Stream {
            surface: surf_id,
            codec: codec_id,
            context: 0,
            left: dest_left,
            top: dest_top,
            width: dest_right.saturating_sub(dest_left),
            height: dest_bottom.saturating_sub(dest_top),
            stream: bmp_data,
        });

        // MS-RDPEGFX 2.2.2.1 destRect is exclusive on the right and bottom,
        // and its corners are u16, so the extent is a pixel count that cannot
        // be negative and cannot outgrow a surface.
        let (w, h) = (
            usize::from(dest_right.saturating_sub(dest_left)),
            usize::from(dest_bottom.saturating_sub(dest_top)),
        );

        log::trace!(
            "[rdpgfx] WTS1: surf={} codec=0x{:04X} {}x{} at ({},{}) data_len={}",
            surf_id,
            codec_id,
            w,
            h,
            dest_left,
            dest_top,
            bmp_len
        );

        let (mapped, output_x, output_y) = match self.surfaces.get(&surf_id) {
            Some(s) => (s.mapped, s.output_x, s.output_y),
            None => {
                log_per_message!(
                    self.lines,
                    Debug,
                    "WTS1 for no surface",
                    "[rdpgfx] WTS1: surface {} not found",
                    surf_id
                );
                return;
            }
        };
        // destLeft/destTop are UINT16 (MS-RDPEGFX 2.2.2.1) and the origin is
        // any i32 the UINT32 check lets through, so the sum can leave the
        // coordinate space. It saturates, as the blits do: a rect that far out
        // is off any desktop either way, and wrapping or panicking is worse.
        let abs_x = output_x.saturating_add(i32::from(dest_left));
        let abs_y = output_y.saturating_add(i32::from(dest_top));
        log::trace!(
            "[rdpgfx] WTS1: surf={} mapped={} codec=0x{:04X} abs=({},{}) eff={}x{}",
            surf_id,
            mapped,
            codec_id,
            abs_x,
            abs_y,
            w,
            h
        );

        match codec_id {
            CODEC_UNCOMPRESSED => {
                if self.pictures_cover(surf_id) {
                    self.unhonoured.say(Unhonoured::Uncompressed, surf_id);
                }
                // An empty rectangle holds no pixel. The H.264 arms below do
                // not read it: an access unit decodes to the surface whatever
                // destRect says, and one dropped for it desynced the stream
                // until its next keyframe (COR-008).
                if w == 0 || h == 0 {
                    return;
                }
                // w and h are u16 extents, so the product is only checked
                // because usize is 32 bits on wasm32.
                let Some(expected) = pixel_buffer_size(w, h, 4) else {
                    return;
                };
                if bmp_data.len() < expected {
                    return;
                }
                let pixels = bmp_data[..expected].to_vec();
                self.frame_codecs.insert(BitmapCodecs::UNCOMPRESSED);
                self.paint_decoded(surf_id, dest_left, dest_top, w, h, pixels, bitmaps);
            }
            CODEC_CLEARCODEC => {
                // The layers paint over what the surface holds, so the
                // rectangle is taken from it first; a pixel no layer covers
                // goes back as it was.
                let canvas = self.surfaces.get(&surf_id).and_then(|s| {
                    extract_region(
                        &s.data,
                        usize::from(s.width),
                        usize::from(dest_left),
                        usize::from(dest_top),
                        w,
                        h,
                    )
                });
                let Some(mut canvas) = canvas else {
                    return;
                };
                let codec = self
                    .clear
                    .get_or_insert_with(|| Box::new(clear::ClearCodec::new()));
                match codec.decode(bmp_data, w, h, &mut canvas) {
                    Ok(()) => {
                        if self.pictures_cover(surf_id) {
                            self.unhonoured.say(Unhonoured::Uncompressed, surf_id);
                        }
                        if w > 0 && h > 0 {
                            self.frame_codecs.insert(BitmapCodecs::CLEARCODEC);
                            self.paint_decoded(surf_id, dest_left, dest_top, w, h, canvas, bitmaps);
                        }
                    }
                    Err(why) => log_per_message!(
                        self.lines,
                        Warn,
                        "ClearCodec stream refused",
                        "[rdpgfx] a ClearCodec stream of {} bytes for {w}x{h} on surface {surf_id} \
                         is refused, its area stays as it was: {why}",
                        bmp_data.len()
                    ),
                }
            }
            CODEC_PLANAR => {
                if w == 0 || h == 0 {
                    return;
                }
                match planar_pixels(bmp_data, w, h) {
                    Some(pixels) => {
                        if self.pictures_cover(surf_id) {
                            self.unhonoured.say(Unhonoured::Uncompressed, surf_id);
                        }
                        self.frame_codecs.insert(BitmapCodecs::PLANAR);
                        self.paint_decoded(surf_id, dest_left, dest_top, w, h, pixels, bitmaps);
                    }
                    None => self.say_refused(codec_id, bmp_data.len(), w, h),
                }
            }
            CODEC_AVC420 => match parse_avc420(bmp_data) {
                Ok(stream) => {
                    self.take_picture(h264_nals, surf_id, stream.h264_data, &stream.regions);
                }
                Err(why) => {
                    // What the server drew there is unknown to both sides.
                    self.lose_pixels(surf_id);
                    log_per_message!(
                        self.lines,
                        Warn,
                        "malformed AVC420 picture",
                        "[rdpgfx] WTS1 on surface {surf_id}: {why}, skipped"
                    );
                }
            },
            CODEC_AVC444 | CODEC_AVC444V2 => {
                // The main view (stream1, MS-RDPEGFX 2.2.4.5) is a plain
                // YUV420 picture, which is what the frontend decodes. The
                // auxiliary view's chroma (LC=0's stream2, and LC=2 alone)
                // completes it to 4:4:4 (3.3.8.3.2, 3.3.8.3.3) only for a
                // decoder that combines the two, which no frontend has, so
                // it is not handed on.
                match parse_avc444(bmp_data) {
                    Ok(parsed) => {
                        log::trace!(
                            "[rdpgfx] WTS1: AVC444 lc={} on surf={surf_id}, auxiliary view of {} \
                             bytes not handed on",
                            parsed.lc,
                            parsed.aux_len
                        );
                        match parsed.stream1 {
                            Some(stream) => {
                                self.take_picture(
                                    h264_nals,
                                    surf_id,
                                    stream.h264_data,
                                    &stream.regions,
                                );
                            }
                            // The auxiliary view alone: what it changes on
                            // the surface is nothing core or a frontend has.
                            None => self.lose_pixels(surf_id),
                        }
                    }
                    Err(why) => {
                        self.lose_pixels(surf_id);
                        log_per_message!(
                            self.lines,
                            Warn,
                            "malformed AVC444 picture",
                            "[rdpgfx] WTS1 on surface {surf_id}: {why}, skipped"
                        );
                    }
                }
            }
            _ => {
                log_per_message!(
                    self.lines,
                    Debug,
                    "WTS1 of a codec not decoded",
                    "[rdpgfx] WTS1: unsupported codec 0x{:04X} surf={} {}x{}",
                    codec_id,
                    surf_id,
                    w,
                    h
                );
                self.say_unsupported(codec_id);
            }
        }
    }

    /// What a bitmap codec decoded for a WireToSurface's rectangle: into the
    /// surface, and on to the frontend as the part of it that shows, as an
    /// uncompressed rectangle goes. `pixels` is `w` x `h` BGRA, top row first.
    #[allow(clippy::too_many_arguments)] // a rectangle, its surface and its pixels
    fn paint_decoded(
        &mut self,
        surf_id: u16,
        dest_left: u16,
        dest_top: u16,
        w: usize,
        h: usize,
        pixels: Vec<u8>,
        bitmaps: &mut Vec<Bitmap>,
    ) {
        self.blit_to_surface(
            surf_id,
            i32::from(dest_left),
            i32::from(dest_top),
            w,
            h,
            &pixels,
        );
        if !self.surfaces.get(&surf_id).is_some_and(|s| s.mapped) {
            return;
        }
        log::trace!("[rdpgfx] emit WTS1 surf={surf_id} rect=({dest_left},{dest_top} {w}x{h})");
        if let Some(bitmap) = self.painted_part(surf_id, dest_left, dest_top, w, h, pixels) {
            bitmaps.push(bitmap);
        }
    }

    /// Say, once a channel for each codec, that a bitmap stream of a codec
    /// core decodes was not one it could decode: its area stays as it was.
    /// Sizes alone, never the stream's bytes.
    fn say_refused(&mut self, codec: u16, len: usize, w: usize, h: usize) {
        if !self.refused_said.insert(codec) {
            return;
        }
        let name = codec_name(codec);
        log_per_message!(
            self.lines,
            Warn,
            "bitmap stream not decoded",
            "[rdpgfx] a {name} stream of {len} bytes for {w}x{h} is not one this client \
             decodes, its area stays as it was (said once a channel)"
        );
    }

    /// Say, once a channel for each, that a codec is not decoded: none of
    /// these needs a capability flag (MS-RDPEGFX 2.2.3), so a server may
    /// send one whatever was advertised, and its area then stays stale
    /// though the frame is acknowledged (CH-14).
    fn say_unsupported(&mut self, codec: u16) {
        if !self.unsupported_said.insert(codec) {
            return;
        }
        let name = codec_name(codec);
        log_per_message!(
            self.lines,
            Warn,
            "codec not decoded",
            "[rdpgfx] codec 0x{codec:04X} ({name}) is not decoded, its area stays as it \
             was (said once a channel)"
        );
    }

    /// RDPGFX_WIRE_TO_SURFACE_PDU_2 (MS-RDPEGFX 2.2.2.2): a Progressive
    /// bitmap stream for a surface, which names inside itself the
    /// rectangles and the tiles it paints. Its codecId MUST be
    /// RDPGFX_CODECID_CAPROGRESSIVE (0x0009); any other codec is a server
    /// error and is not handed on (CH-26).
    fn on_wire_to_surface_2(&mut self, data: &[u8], bitmaps: &mut Vec<Bitmap>) {
        // surfaceId(2)+codecId(2)+codecContextId(4)+pixelFormat(1)+bitmapDataLength(4)
        if data.len() < 13 {
            return;
        }
        let surf_id = u16::from_le_bytes([data[0], data[1]]);
        let codec_id = u16::from_le_bytes([data[2], data[3]]);
        let context = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        let len = u32::from_le_bytes([data[9], data[10], data[11], data[12]]) as usize;
        let Some(stream) = data[13..].get(..len) else {
            return;
        };
        #[cfg(any(test, feature = "testing"))]
        self.tap(WireEvent::Stream {
            surface: surf_id,
            codec: codec_id,
            context,
            left: 0,
            top: 0,
            width: 0,
            height: 0,
            stream,
        });
        if codec_id != CODEC_CAPROGRESSIVE {
            log_per_message!(
                self.lines,
                Debug,
                "WTS2",
                "[rdpgfx] WTS2 with codec 0x{codec_id:04X} ignored: MS-RDPEGFX 2.2.2.2 \
                 allows only CAPROGRESSIVE, surf={surf_id}"
            );
            return;
        }
        let Some((width, height)) = self
            .surfaces
            .get(&surf_id)
            .map(|s| (usize::from(s.width), usize::from(s.height)))
        else {
            log_per_message!(
                self.lines,
                Debug,
                "WTS2 for no surface",
                "[rdpgfx] WTS2: surface {surf_id} not found"
            );
            return;
        };
        log::trace!(
            "[rdpgfx] WTS2: surf={surf_id} context={context} progressive stream of {len} bytes"
        );
        // A tile's coefficients are its surface's, kept for as long as the
        // surface is (3.3.1.3), whatever codec context a stream names.
        let decoder = self.progressive.entry(surf_id).or_default();
        // The regions of one frame share their tiles (2.2.4.2.1.5), and a
        // frame's regions can come in several streams.
        let decoded = if self.frame_open {
            decoder.decode_in_frame(stream, width, height, self.current_frame)
        } else {
            decoder.decode(stream, width, height)
        };
        match decoded {
            Ok(painted) => {
                if self.pictures_cover(surf_id) {
                    self.unhonoured.say(Unhonoured::Uncompressed, surf_id);
                }
                // Each tile's part into the surface, and then the stream's
                // tiles together on to the frontend, as the rectangles they
                // make and not a bitmap a tile: a whole screen in tiles 30
                // times a second, which is what a server with no H.264 sends
                // while a page scrolls, was 7,800 bitmaps a second, each
                // with a copy and a message of its own on the way to the
                // canvas (SC-22 of
                // docs/audit/2026-11-16-server-compatibility.md).
                let mut rects: Vec<regions::Rect> = Vec::with_capacity(painted.len());
                for p in &painted {
                    // A rectangle inside a surface, whose sides are u16.
                    let (Ok(x), Ok(y), Ok(w), Ok(h)) = (
                        i32::try_from(p.x),
                        i32::try_from(p.y),
                        i32::try_from(p.width),
                        i32::try_from(p.height),
                    ) else {
                        continue;
                    };
                    self.frame_codecs.insert(BitmapCodecs::PROGRESSIVE);
                    self.blit_to_surface(surf_id, x, y, p.width, p.height, &p.pixels);
                    rects.push((x, y, x.saturating_add(w), y.saturating_add(h)));
                }
                let rects: Vec<SurfaceRect> = regions::merged(rects)
                    .into_iter()
                    .filter_map(|(left, top, right, bottom)| {
                        let w = usize::try_from(right.checked_sub(left)?).ok()?;
                        let h = usize::try_from(bottom.checked_sub(top)?).ok()?;
                        Some((left, top, w, h))
                    })
                    .collect();
                self.emit_painted(surf_id, &rects, None, bitmaps);
            }
            Err(why) => log_per_message!(
                self.lines,
                Warn,
                "Progressive stream refused",
                "[rdpgfx] a Progressive stream of {len} bytes on surface {surf_id} is refused, \
                 its area stays as it was: {why}"
            ),
        }
    }

    /// RDPGFX_DELETE_ENCODING_CONTEXT_PDU (MS-RDPEGFX 2.2.2.3): the server
    /// is done with a codec context. Nothing core keeps is the context's:
    /// a tile's coefficients outlive it (3.3.1.3).
    fn on_delete_encoding_context(&mut self, data: &[u8]) {
        // surfaceId(2)+codecContextId(4)
        if data.len() < 6 {
            return;
        }
        let surface = u16::from_le_bytes([data[0], data[1]]);
        let context = u32::from_le_bytes([data[2], data[3], data[4], data[5]]);
        #[cfg(any(test, feature = "testing"))]
        self.tap(WireEvent::DeleteContext { surface, context });
        log::trace!("[rdpgfx] DELETE_ENCODING_CONTEXT surf={surface} context={context}");
    }

    /// RDPGFX_SOLIDFILL_PDU (MS-RDPEGFX 2.2.2.4): paint `fillPixel` over each
    /// of `fillRects` on `surfaceId`. Every rect is clipped to the surface
    /// before its scratch buffer is sized (CP-05).
    fn on_solid_fill(&mut self, data: &[u8], bitmaps: &mut Vec<Bitmap>) {
        if data.len() < 8 {
            return;
        }
        let surf_id = u16::from_le_bytes([data[0], data[1]]);
        let b = data[2];
        let g = data[3];
        let r = data[4]; // _xa = data[5]
        let fill_count = u16::from_le_bytes([data[6], data[7]]) as usize;

        let pixel = [b, g, r, 0xFF];
        if self.pictures_cover(surf_id) {
            self.unhonoured.say(Unhonoured::SolidFill, surf_id);
        }
        let Some(s) = self.surfaces.get_mut(&surf_id) else {
            return;
        };
        let mut painted = Vec::new();
        let mut off = 8;
        for _ in 0..fill_count {
            if off + 8 > data.len() {
                break;
            }
            let left = u16::from_le_bytes([data[off], data[off + 1]]);
            let top = u16::from_le_bytes([data[off + 2], data[off + 3]]);
            let right = u16::from_le_bytes([data[off + 4], data[off + 5]]);
            let bottom = u16::from_le_bytes([data[off + 6], data[off + 7]]);
            off += 8;
            let (x, y, w, h) = clip_rect_to_surface(s, left, top, right, bottom);
            if w == 0 || h == 0 {
                continue;
            }
            // The rect is clipped to a u16-sized surface, so its origin is a
            // coordinate i32 holds; the extents stay pixel counts.
            let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
                continue;
            };
            if !self.paint.take(w.saturating_mul(h).saturating_mul(4)) {
                s.lose_whole();
                break;
            }
            fill_surface(s, x, y, w, h, pixel);
            painted.push((x, y, w, h));
        }
        log::trace!(
            "[rdpgfx] SOLID_FILL surf={surf_id} rects={} rgb=({r},{g},{b})",
            painted.len()
        );
        self.emit_painted(surf_id, &painted, None, bitmaps);
    }

    /// The bitmap of a `w` x `h` block of `pixels` just blitted at
    /// (`left`, `top`) of a mapped surface, cut to the part on the surface
    /// (CH-27); the block itself when it lies wholly on it.
    fn painted_part(
        &self,
        surf_id: u16,
        left: u16,
        top: u16,
        w: usize,
        h: usize,
        pixels: Vec<u8>,
    ) -> Option<Bitmap> {
        let s = self.surfaces.get(&surf_id)?;
        let (x, y) = (i32::from(left), i32::from(top));
        let (cx, cy, cw, ch) = clip_to(s, (x, y, w, h))?;
        let pixels = if (cw, ch) == (w, h) {
            pixels
        } else {
            extract_region(
                &pixels,
                w,
                cx - usize::from(left),
                cy - usize::from(top),
                cw,
                ch,
            )?
        };
        let (cx, cy) = (i32::try_from(cx).ok()?, i32::try_from(cy).ok()?);
        Some(make_bitmap(
            s.output_x.saturating_add(cx),
            s.output_y.saturating_add(cy),
            cw,
            ch,
            pixels,
        ))
    }

    /// Hand on, as bitmaps, what `rects` of surface `dst_id` show now that a
    /// copy command has painted them, read back from the surface. Each rect
    /// goes clipped to the surface, since nothing outside it was painted
    /// (CH-27). Rects whose sum outweighs their bounding box go as that box
    /// instead when the surface holds what lies between them, so 65,535
    /// destination points cost one surface at most; and the message's
    /// bitmaps are held to `copy_budget` (CH-5). `owned` is the pixels of a
    /// single rect, handed on as they are when it lies wholly on the surface
    /// (CP-10).
    fn emit_painted(
        &mut self,
        dst_id: u16,
        rects: &[SurfaceRect],
        owned: Option<Vec<u8>>,
        bitmaps: &mut Vec<Bitmap>,
    ) {
        let Some(s) = self.surfaces.get(&dst_id) else {
            return;
        };
        if !s.mapped {
            return;
        }
        let mut clipped: Vec<(usize, usize, usize, usize)> =
            rects.iter().filter_map(|&rect| clip_to(s, rect)).collect();
        let whole = rects.len() == 1
            && clipped.len() == 1
            && i32::try_from(clipped[0].0).ok() == Some(rects[0].0)
            && i32::try_from(clipped[0].1).ok() == Some(rects[0].1)
            && (clipped[0].2, clipped[0].3) == (rects[0].2, rects[0].3);
        let mut owned = owned.filter(|_| whole);
        if s.pixels_held && clipped.len() > 1 {
            let sum = clipped
                .iter()
                .map(|&(_, _, w, h)| w.saturating_mul(h))
                .fold(0usize, usize::saturating_add);
            let left = clipped.iter().map(|r| r.0).min().unwrap_or(0);
            let top = clipped.iter().map(|r| r.1).min().unwrap_or(0);
            let right = clipped.iter().map(|r| r.0 + r.2).max().unwrap_or(0);
            let bottom = clipped.iter().map(|r| r.1 + r.3).max().unwrap_or(0);
            let (w, h) = (right - left, bottom - top);
            // Only where the buffer holds what lies between them too: part
            // of the box may be the frontend's (`Surface::frontend`).
            if w.saturating_mul(h) < sum && s.holds(left, top, w, h) {
                clipped = vec![(left, top, w, h)];
            }
        }
        for (x, y, w, h) in clipped {
            let bytes = w.saturating_mul(h).saturating_mul(4);
            if bytes > self.copy_budget.saturating_sub(self.copy_bytes) {
                if !self.copy_budget_said {
                    self.copy_budget_said = true;
                    log::warn!(
                        "[rdpgfx] the copies of one message would emit more than {} \
                         bytes, painting the rest of its copies onto their surfaces only",
                        self.copy_budget
                    );
                }
                continue;
            }
            let pixels = match owned.take() {
                Some(pixels) => pixels,
                None => {
                    let Some(pixels) = extract_region(&s.data, usize::from(s.width), x, y, w, h)
                    else {
                        continue;
                    };
                    pixels
                }
            };
            // Inside a u16-sized surface, so both fit an i32.
            let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
                continue;
            };
            self.copy_bytes += bytes;
            let ax = s.output_x.saturating_add(x);
            let ay = s.output_y.saturating_add(y);
            bitmaps.push(make_bitmap(ax, ay, w, h, pixels));
        }
    }

    /// RDPGFX_SURFACE_TO_CACHE_PDU (MS-RDPEGFX 2.2.2.6): copy `rectSrc` of
    /// `surfaceId` into `cacheSlot`. The rect is clipped to the surface, so a
    /// cache entry is never larger than the surface it was taken from (CP-05).
    fn on_surface_to_cache(&mut self, data: &[u8]) {
        if data.len() < 20 {
            return;
        }
        let surf_id = u16::from_le_bytes([data[0], data[1]]);
        // data[2..10] = cacheKey (unused)
        let cache_slot = u16::from_le_bytes([data[10], data[11]]);
        let left = u16::from_le_bytes([data[12], data[13]]);
        let top = u16::from_le_bytes([data[14], data[15]]);
        let right = u16::from_le_bytes([data[16], data[17]]);
        let bottom = u16::from_le_bytes([data[18], data[19]]);
        let Some(s) = self.surfaces.get(&surf_id) else {
            return;
        };
        let (x, y, w, h) = clip_rect_to_surface(s, left, top, right, bottom);
        let held = s.holds(x, y, w, h);
        if !held {
            self.unhonoured.say(Unhonoured::CacheFrom, surf_id);
        }
        if w == 0 || h == 0 {
            return;
        }
        // The pixels are copied only once the entry fits, and only from a
        // surface that holds them; extract_region refuses nothing that fits,
        // since every cache bound is under the pixel buffer budget.
        let stored = self.cache.store(cache_slot, w, h, || {
            held.then(|| extract_region(&s.data, usize::from(s.width), x, y, w, h))
                .flatten()
        });
        // Types and lengths only: the pixels are the remote desktop's.
        match stored {
            Ok(()) => {}
            Err(Refused::Slot { last }) => log_per_message!(
                self.lines,
                Warn,
                "SURFACE_TO_CACHE refused",
                "[rdpgfx] SURFACE_TO_CACHE of {w}x{h} to slot {cache_slot} refused: \
                 MS-RDPEGFX 3.3.1.4 gives this connection slots 1 to {last}"
            ),
            Err(Refused::Bytes { would_hold, budget }) => log_per_message!(
                self.lines,
                Warn,
                "SURFACE_TO_CACHE refused",
                "[rdpgfx] SURFACE_TO_CACHE of {w}x{h} ({} bytes) to slot {cache_slot} \
                 refused: the cache would hold {would_hold} bytes, past the {budget} \
                 MS-RDPEGFX 3.3.1.4 gives this connection",
                w.saturating_mul(h).saturating_mul(4)
            ),
        }
    }

    /// RDPGFX_SURFACE_TO_SURFACE_PDU (MS-RDPEGFX 2.2.2.5): copy rectSrc of
    /// surfaceIdSrc to every destPt of surfaceIdDest.
    fn on_surface_to_surface(&mut self, data: &[u8], bitmaps: &mut Vec<Bitmap>) {
        if data.len() < 14 {
            return;
        }
        let src_id = u16::from_le_bytes([data[0], data[1]]);
        let dst_id = u16::from_le_bytes([data[2], data[3]]);
        let left = u16::from_le_bytes([data[4], data[5]]);
        let top = u16::from_le_bytes([data[6], data[7]]);
        let right = u16::from_le_bytes([data[8], data[9]]);
        let bottom = u16::from_le_bytes([data[10], data[11]]);
        let dest_count = u16::from_le_bytes([data[12], data[13]]) as usize;
        if data.len() < 14 + dest_count * 4 {
            return;
        }
        // Every other command in this dispatcher says what it was; this one
        // was the exception, which made "does this server compose surfaces,
        // and where?" unanswerable from a log. The first destination point is
        // named here rather than in the loop below, because that loop is
        // unreachable when the source surface holds no pixels -- which is
        // every session on the raw-H.264 path, the one where the question
        // matters.
        let first_dest = (dest_count > 0).then(|| {
            (
                u16::from_le_bytes([data[14], data[15]]),
                u16::from_le_bytes([data[16], data[17]]),
            )
        });
        log::trace!(
            "[rdpgfx] SURFACE_TO_SURFACE src={src_id} dst={dst_id} \
             rect=({left},{top})-({right},{bottom}) dest_count={dest_count} \
             dest[0]={first_dest:?}"
        );

        let (region, w, h, src_mapped, (left, top), whole) = match self.surfaces.get(&src_id) {
            Some(src) => {
                // rectSrc (2.2.2.5) is clipped by the rule SOLID_FILL's and
                // SURFACE_TO_CACHE's rects are, one copy (audit 2026-10-22,
                // REF-003). Its corner lies on a surface at most u16 wide,
                // so it is a u16 again for the placement below.
                let (x, y, w, h) = clip_rect_to_surface(src, left, top, right, bottom);
                if w == 0 || h == 0 {
                    return;
                }
                let (Ok(left), Ok(top)) = (u16::try_from(x), u16::try_from(y)) else {
                    return;
                };
                // Nothing is staged from a surface whose pixels core does not
                // hold: what its buffer has there is black, not the picture.
                let region = if src.holds(x, y, w, h) {
                    let Some(region) =
                        extract_region(&src.data, usize::from(src.width), x, y, w, h)
                    else {
                        return;
                    };
                    Some(region)
                } else {
                    None
                };
                let whole = (x, y, w, h) == (0, 0, usize::from(src.width), usize::from(src.height));
                (region, w, h, src.mapped, (left, top), whole)
            }
            None => return,
        };
        if let (false, Some((dx, dy))) = (src_mapped, first_dest) {
            let shown_at = self
                .surfaces
                .get(&dst_id)
                .filter(|dst| dst.mapped)
                .map(|dst| {
                    (
                        dst.output_x
                            .saturating_add(i32::from(dx))
                            .saturating_sub(i32::from(left)),
                        dst.output_y
                            .saturating_add(i32::from(dy))
                            .saturating_sub(i32::from(top)),
                    )
                });
            if let (Some(at), Some(src)) = (shown_at, self.surfaces.get_mut(&src_id)) {
                src.shown_at = Some(at);
                src.shown_on = Some(dst_id);
            }
        }

        // gnome-remote-desktop renders H.264 into an unmapped surface and
        // copies it to the mapped one. The frontend has already drawn that picture where the copy shows it, and a bitmap
        // from the source's buffer would flash black over it (worst on
        // frequent updates like typing). The destination's buffer no longer
        // says what is there either, so it loses its pixels too.
        // A picture drawn whole goes only whole, to one place, and only
        // where `shown_at` follows a copy, and covers whatever was copied
        // onto its surface (`Unhonoured`). grd's copies, each damage rect in
        // place out of its unmapped render surface onto its monitor, are
        // none of these. A copy to no surface draws nothing for anyone.
        let src_frontend = self
            .surfaces
            .get(&src_id)
            .is_some_and(|src| src.frontend_pictures);
        match (&region, self.surfaces.get(&dst_id).map(|dst| dst.mapped)) {
            (_, None) => {}
            (None, Some(dst_mapped)) => {
                if dest_count > 1 {
                    self.unhonoured.say(Unhonoured::ManyPoints, src_id);
                } else if let Some(at) = first_dest {
                    let in_place = at == (left, top);
                    let followed = (src_id == dst_id && in_place)
                        || (src_frontend && !src_mapped && dst_mapped && (in_place || whole));
                    if !followed {
                        self.unhonoured.say(Unhonoured::Unfollowed, src_id);
                    }
                }
            }
            (Some(_), Some(_)) => {
                if self.pictures_cover(dst_id) {
                    self.unhonoured.say(Unhonoured::CopyOnto, dst_id);
                }
            }
        }
        let Some(mut region) = region else {
            // Nothing is drawn, and what lies where the copy lands is then
            // nothing core saw: those rectangles of the destination, not
            // the whole of it.
            let points: Vec<SurfaceRect> = (0..dest_count)
                .filter_map(|i| {
                    let at = data.get(14 + i * 4..18 + i * 4)?;
                    Some((
                        i32::from(u16::from_le_bytes([at[0], at[1]])),
                        i32::from(u16::from_le_bytes([at[2], at[3]])),
                        w,
                        h,
                    ))
                })
                .collect();
            self.lose_rects(dst_id, &points);
            return;
        };

        let mut painted = Vec::with_capacity(dest_count);
        let mut off = 14;
        for _ in 0..dest_count {
            let dx = i32::from(u16::from_le_bytes([data[off], data[off + 1]]));
            let dy = i32::from(u16::from_le_bytes([data[off + 2], data[off + 3]]));
            off += 4;
            // Charged by the part that lands on the surface, which is all
            // the blit writes.
            let charge = self
                .surfaces
                .get(&dst_id)
                .and_then(|dst| clip_to(dst, (dx, dy, w, h)))
                .map_or(0, |(_, _, cw, ch)| cw.saturating_mul(ch).saturating_mul(4));
            if !self.paint.take(charge) {
                self.lose_pixels(dst_id);
                break;
            }
            self.blit_to_surface(dst_id, dx, dy, w, h, &region);
            painted.push((dx, dy, w, h));
        }
        // One point, the common case, hands the staged region on itself, a
        // single frame-sized copy instead of two (CP-10).
        let owned = (dest_count == 1).then(|| std::mem::take(&mut region));
        self.emit_painted(dst_id, &painted, owned, bitmaps);
    }

    /// RDPGFX_CACHE_TO_SURFACE_PDU (MS-RDPEGFX 2.2.2.7): copy the entry in
    /// cacheSlot to every destPt of surfaceId.
    fn on_cache_to_surface(&mut self, data: &[u8], bitmaps: &mut Vec<Bitmap>) {
        if data.len() < 6 {
            return;
        }
        let cache_slot = u16::from_le_bytes([data[0], data[1]]);
        let surf_id = u16::from_le_bytes([data[2], data[3]]);
        let dest_count = u16::from_le_bytes([data[4], data[5]]) as usize;

        let Some(ce) = self.cache.get(cache_slot) else {
            return;
        };
        if ce.data.is_none() || self.pictures_cover(surf_id) {
            self.unhonoured.say(Unhonoured::CacheOnto, surf_id);
        }
        // An entry without pixels draws nothing, and what lies where it
        // lands is then nothing core saw (`Surface::frontend`).
        let Some(pixels) = &ce.data else {
            let (w, h) = (ce.width, ce.height);
            let points: Vec<SurfaceRect> = (0..dest_count)
                .filter_map(|i| {
                    let at = data.get(6 + i * 4..10 + i * 4)?;
                    Some((
                        i32::from(u16::from_le_bytes([at[0], at[1]])),
                        i32::from(u16::from_le_bytes([at[2], at[3]])),
                        w,
                        h,
                    ))
                })
                .collect();
            self.lose_rects(surf_id, &points);
            return;
        };

        let mut painted = Vec::new();
        let mut off = 6;
        for _ in 0..dest_count {
            if off + 4 > data.len() {
                break;
            }
            let dx = i32::from(u16::from_le_bytes([data[off], data[off + 1]]));
            let dy = i32::from(u16::from_le_bytes([data[off + 2], data[off + 3]]));
            off += 4;

            // The entry stays in the cache, so it is blitted in place rather
            // than through blit_to_surface, which would borrow all of self and
            // force a copy of the entry up front; only a mapped destination
            // pays for a copy, the bitmap's own, read back from the surface
            // (CP-10).
            if let Some(s) = self.surfaces.get_mut(&surf_id) {
                let charge = clip_to(s, (dx, dy, ce.width, ce.height))
                    .map_or(0, |(_, _, cw, ch)| cw.saturating_mul(ch).saturating_mul(4));
                if !self.paint.take(charge) {
                    s.lose_whole();
                    break;
                }
                blit_into_surface(s, dx, dy, ce.width, ce.height, pixels);
                painted.push((dx, dy, ce.width, ce.height));
            }
        }
        self.emit_painted(surf_id, &painted, None, bitmaps);
    }

    fn on_evict_cache_entry(&mut self, data: &[u8]) {
        if data.len() < 2 {
            return;
        }
        let slot = u16::from_le_bytes([data[0], data[1]]);
        self.cache.evict(slot);
    }

    /// One H.264 picture of `surf_id`, to the frontend that decodes it: to
    /// be drawn there as it decodes, or, on a surface core composes, kept
    /// there for core ([`keeps`](Self::keeps)).
    fn take_picture(
        &mut self,
        nals: &mut Vec<H264NalEvent>,
        surf_id: u16,
        data: Vec<u8>,
        regions: &[AvcRect],
    ) {
        if self.keeps(surf_id) {
            self.keep_picture(nals, surf_id, data, regions);
            return;
        }
        if let Some(s) = self.surfaces.get_mut(&surf_id) {
            s.frontend_pictures = true;
        }
        self.frontend_took(surf_id, regions);
        self.push_nal(nals, surf_id, data, regions);
    }

    /// Whether a picture on `surf_id` is kept by the frontend for core
    /// rather than drawn by it as it decodes
    /// (`docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`):
    /// the frontend decodes, and the surface holds something core painted.
    /// A surface that has had nothing but H.264 is the frontend's to draw,
    /// whatever its pictures name: gnome-remote-desktop's are such, and
    /// name the monitor's part of a surface padded past it.
    fn keeps(&self, surf_id: u16) -> bool {
        self.ack_when_decoded
            && self
                .surfaces
                .get(&surf_id)
                .is_some_and(|s| !s.data.is_empty())
    }

    /// Hand `data` on to be decoded and kept under a ticket
    /// ([`H264NalEvent::kept`]): what of the surface its `regions` name is
    /// that ticket's from now (`Surface::kept`), and no older picture's,
    /// one left with nothing let go; on a mapped surface it is shown here,
    /// in its place among what the command's frame paints
    /// (`PictureStep::Show`). Nothing waits for it, unless the surface
    /// keeps one picture too many, whose oldest is then read. A picture
    /// with no region on its surface is decoded and nothing more: a
    /// decoder needs every access unit of its stream.
    fn keep_picture(
        &mut self,
        nals: &mut Vec<H264NalEvent>,
        surf_id: u16,
        data: Vec<u8>,
        regions: &[AvcRect],
    ) {
        if annexb::nal_units(&data).next().is_none() {
            if !std::mem::replace(&mut self.empty_picture_said, true) {
                log::warn!(
                    "[rdpgfx] a picture of surface {surf_id} holds no H.264 NAL unit, not handed \
                     on (said once a channel)"
                );
            }
            return;
        }
        // A surface's events are one stream, decoded in the order sent: one
        // of it still held for its copy goes first.
        let surfaces = &self.surfaces;
        self.held
            .let_go(surfaces, |surface| surface == surf_id, nals);
        let ticket = self.next_ticket.get();
        let Some(s) = self.surfaces.get_mut(&surf_id) else {
            return;
        };
        // A surface that was the frontend's whole becomes core's piece by
        // piece: held is what core has painted since it lost the whole
        // (`Surface::lose_whole`), and each bitmap and each kept picture
        // gives a part more.
        s.pixels_held = true;
        s.frontend_pictures = false;
        let (width, height) = (i32::from(s.width), i32::from(s.height));
        // The rectangles the event hands on, at most MAX_PICTURE_REGIONS of
        // them: what the frontend draws is what the picture keeps.
        let named = picture_regions(regions);
        let mut region = regions::Regions::exact();
        for r in &named {
            region.add((
                i32::from(r.left),
                i32::from(r.top),
                i32::from(r.right).min(width),
                i32::from(r.bottom).min(height),
            ));
        }
        // What the picture names is known again, and no older picture's.
        for &rect in region.rects() {
            s.frontend.subtract(rect);
            s.take_from_kept(rect);
        }
        let keeps = !region.is_empty();
        if keeps {
            s.kept.push(Kept { ticket, region });
            self.next_ticket.set(ticket.wrapping_add(1));
            self.any_kept = true;
        }
        let shown = keeps && s.mapped;
        let oldest = (s.kept.len() > MAX_KEPT_PICTURES)
            .then(|| s.kept.first().map(|k| k.ticket))
            .flatten();
        let data = crate::avc::sps::stream_with_rdp_colour(&data).unwrap_or(data);
        let mut nal = H264NalEvent::new(data);
        nal.surface_id = surf_id;
        (nal.dest_left, nal.dest_top) = (s.output_x, s.output_y);
        (nal.visible_width, nal.visible_height) = (u32::from(s.width), u32::from(s.height));
        nal.frame_id = self.current_frame;
        nal.regions = Some(if keeps { named } else { Vec::new() });
        nal.kept = keeps.then_some(ticket);
        self.frame_nals = self.frame_nals.saturating_add(1);
        if shown {
            self.command_steps.push(PictureStep::Show(ticket));
            // A frame that shows a kept picture is a picture core counts;
            // the frontend does not count it (`Painted`).
            self.frame_painted = true;
        }
        nals.push(nal);
        if let Some(oldest) = oldest {
            self.ask_read(surf_id, oldest);
        }
    }

    /// The frontend paints `regions` of `surf_id` from an H.264 picture
    /// (MS-RDPEGFX 2.2.4.4): those pixels are its from now, not the
    /// buffer's (`Surface::frontend`), and a picture that names the whole
    /// surface loses the whole (`Surface::pixels_held`).
    fn frontend_took(&mut self, surf_id: u16, regions: &[AvcRect]) {
        let Some(s) = self.surfaces.get_mut(&surf_id) else {
            return;
        };
        let (width, height) = (i32::from(s.width), i32::from(s.height));
        for r in regions {
            s.frontend.add((
                i32::from(r.left),
                i32::from(r.top),
                i32::from(r.right).min(width),
                i32::from(r.bottom).min(height),
            ));
        }
        if s.frontend.holds_whole((0, 0, width, height)) {
            s.pixels_held = false;
        }
    }

    /// `rects` of `surf_id` are no longer what its buffer says: a copy or a
    /// cache entry without pixels landed there, drawing nothing
    /// (`Surface::frontend`, which a rectangle core never saw joins as one
    /// the frontend painted does), and no kept picture's either
    /// (`Surface::lose`). Rectangles that take the whole surface lose the
    /// whole (`Surface::pixels_held`).
    fn lose_rects(&mut self, surf_id: u16, rects: &[SurfaceRect]) {
        let Some(s) = self.surfaces.get_mut(&surf_id) else {
            return;
        };
        let (width, height) = (i32::from(s.width), i32::from(s.height));
        for &(x, y, w, h) in rects {
            let side = |at: i32, len: usize, most: i32| {
                at.saturating_add(i32::try_from(len).unwrap_or(i32::MAX))
                    .min(most)
            };
            s.lose((x.max(0), y.max(0), side(x, w, width), side(y, h, height)));
        }
        if s.frontend.holds_whole((0, 0, width, height)) {
            s.pixels_held = false;
        }
    }

    /// `surf_id`'s buffer no longer says what the surface holds
    /// (`Surface::pixels_held`).
    fn lose_pixels(&mut self, surf_id: u16) {
        if let Some(s) = self.surfaces.get_mut(&surf_id) {
            s.lose_whole();
        }
    }

    // ── Surface blit helper ────────────────────────────────────────────────────

    fn blit_to_surface(&mut self, surf_id: u16, x: i32, y: i32, w: usize, h: usize, src: &[u8]) {
        if let Some(s) = self.surfaces.get_mut(&surf_id) {
            blit_into_surface(s, x, y, w, h, src);
        }
    }
}

// `pub(crate)` so the drdynvc tests build their RDPGFX PDUs with these
// helpers rather than copies of them (CH-68).
#[cfg(test)]
pub(crate) mod tests {
    use super::codec::tests::{encode_avc420, encode_avc444};
    use super::pdu::{
        CAP_FLAG_SMALL_CACHE, CAP_FLAG_THIN_CLIENT, CAP_VERSION_10, CAP_VERSION_101,
        CAP_VERSION_103, CAP_VERSION_106_ERR, CAP_VERSION_107, CAP_VERSION_8, CAP_VERSION_81,
        CMDID_CACHE_IMPORT_REPLY, CMDID_FRAME_ACKNOWLEDGE,
    };
    use super::*;

    pub(crate) fn pdu(cmd_id: u16, body: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(GFX_HEADER_SIZE + body.len());
        v.extend_from_slice(&cmd_id.to_le_bytes());
        v.extend_from_slice(&0u16.to_le_bytes());
        v.extend_from_slice(&((GFX_HEADER_SIZE + body.len()) as u32).to_le_bytes());
        v.extend_from_slice(body);
        v
    }

    pub(crate) fn create_surface(id: u16, w: u16, h: u16) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&id.to_le_bytes());
        b.extend_from_slice(&w.to_le_bytes());
        b.extend_from_slice(&h.to_le_bytes());
        b.push(0x20); // PIXEL_FORMAT_XRGB_8888
        pdu(CMDID_CREATE_SURFACE, &b)
    }

    /// How many surfaces `gfx` holds and the bytes their pixels count
    /// against `MAX_SURFACE_BYTES`, for the drdynvc tests, which hold a
    /// session's graphics handlers to those bounds together (Q1-03).
    pub(crate) fn surfaces_held(gfx: &RdpgfxHandler) -> (usize, usize) {
        (gfx.surfaces.len(), gfx.surface_bytes)
    }

    pub(crate) fn map_surface(id: u16, ox: u32, oy: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&id.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&ox.to_le_bytes());
        b.extend_from_slice(&oy.to_le_bytes());
        pdu(CMDID_MAP_SURFACE_TO_OUTPUT, &b)
    }

    /// An IDR slice NAL in Annex B framing: enough for `is_h264_keyframe`.
    pub(crate) const IDR: [u8; 8] = [0, 0, 0, 1, 0x65, 0x88, 0x84, 0x00];

    /// An AVC420 WIRE_TO_SURFACE_1 of one IDR whose one region is `rect`.
    fn avc420_wts1(surface: u16, rect: (u16, u16, u16, u16)) -> Vec<u8> {
        avc420_wts1_with(surface, rect, &[rect], &IDR)
    }

    /// A Windows server's desktop with a painted surface: one 64 x 64
    /// surface mapped at the origin, painted whole with 0x33.
    fn painted_surface() -> Vec<u8> {
        let mut stream = create_surface(0, 64, 64);
        stream.extend(map_surface(0, 0, 0));
        stream.extend(wts1_uncompressed(0, (0, 0, 64, 64), 0x33));
        stream
    }

    /// The browser's handler, which decodes H.264 and keeps pictures.
    fn keeping() -> RdpgfxHandler {
        let mut gfx = RdpgfxHandler::new();
        gfx.set_ack_frames_when_decoded(true);
        gfx
    }

    /// A page scrolled while Windows codes its video as H.264
    /// (`docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`): the
    /// picture is on a surface core paints, so for a frontend that decodes it
    /// is handed on at once with a ticket, kept there and shown in its frame;
    /// only the copy that takes from the video's rectangle waits, for the
    /// picture's pixels, and what came after it with it.
    #[test]
    fn a_picture_on_a_painted_surface_is_kept_shown_in_its_frame_and_read_where_a_copy_takes_from_it(
    ) {
        let mut gfx = keeping();
        let mut stream = painted_surface();
        stream.extend(start_frame(7));
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 64, 64),
            &[(16, 16, 48, 48)],
            &IDR,
        ));
        // A scroll: the video's corner, copied up.
        stream.extend(surface_to_surface(0, 0, (16, 16, 24, 24), (0, 0)));
        stream.extend(end_frame(7));
        let (bitmaps, nals, outgoing) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 1, "what came before the frame is drawn");
        assert!(
            gfx.take_picture_steps().is_empty(),
            "the picture is shown with its frame"
        );
        assert_eq!(nals.len(), 1);
        let ticket = nals[0].kept.expect("the picture is kept");
        assert_eq!(
            nals[0].regions,
            Some(vec![PictureRegion {
                left: 16,
                top: 16,
                right: 48,
                bottom: 48
            }]),
            "and drawn where its stream says"
        );
        let read = gfx.take_picture_read().expect("the copy takes from it");
        assert_eq!(
            (read.ticket, read.left, read.top, read.width, read.height),
            (ticket, 16, 16, 32, 32)
        );
        assert!(gfx.awaits_picture() && gfx.frame_open());
        assert!(outgoing.is_empty());

        // What comes meanwhile waits behind the copy.
        let (bitmaps, nals, outgoing) =
            gfx.dispatch_pdus(&solid_fill(0, (9, 9, 9), &[(60, 60, 64, 64)]));
        assert!(bitmaps.is_empty() && nals.is_empty() && outgoing.is_empty());
        assert!(gfx.take_picture_read().is_none(), "asked once");

        // The page decoded the picture; its frame is acknowledged at its end.
        gfx.frame_decoded(7);
        // The decoder's pixels, red first as a browser gives them.
        let pixels = [10u8, 20, 30, 255].repeat(32 * 32);
        let (bitmaps, nals, outgoing, _) = gfx.picture_pixels(ticket, Some(&pixels));
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(0, 0, 7, 7, 8, 8), (60, 60, 63, 63, 4, 4)],
            "the copy out of the video, then the message that waited; nothing \
             of the picture, which the frontend shows"
        );
        assert_eq!(
            bitmaps[0].data,
            [30u8, 20, 10, 255].repeat(8 * 8),
            "the copy carries the video's pixels, blue first"
        );
        assert_eq!(
            gfx.take_picture_steps(),
            [
                (0, PictureStep::Show(ticket)),
                (0, PictureStep::Release(ticket))
            ],
            "shown before the copy lands, let go once its pixels are core's"
        );
        assert!(nals.is_empty());
        assert_eq!(
            outgoing.iter().map(|a| ack_of(a)).collect::<Vec<_>>(),
            [(7, 1)],
            "the frame"
        );
        assert!(!gfx.awaits_picture() && !gfx.frame_open());
        let s = surface(&gfx, 0);
        assert!(s.pixels_held && s.kept.is_empty() && !s.frontend_pictures);
        assert_eq!(
            px(s, 20, 20),
            [30, 20, 10, 255],
            "the picture's pixels are core's"
        );

        // A ticket nobody waits for changes nothing.
        let (bitmaps, nals, outgoing, _) = gfx.picture_pixels(ticket, Some(&pixels));
        assert!(bitmaps.is_empty() && nals.is_empty() && outgoing.is_empty());
    }

    /// A video nothing takes from, as one filling the screen: each picture
    /// is kept and shown with its frame, lets the one before it go as it
    /// covers it, and nothing ever waits. Each frame is acknowledged once
    /// decoded and counted as a picture.
    #[test]
    fn a_video_nothing_takes_from_is_never_read_and_each_picture_lets_the_one_before_go() {
        let mut gfx = keeping();
        gfx.dispatch_pdus(&painted_surface());
        gfx.take_painted();
        let mut before = None;
        for frame in 1..=3u32 {
            let mut stream = start_frame(frame);
            stream.extend(avc420_wts1_with(0, (0, 0, 64, 64), &[(0, 0, 64, 64)], &IDR));
            stream.extend(end_frame(frame));
            let (bitmaps, nals, outgoing) = gfx.dispatch_pdus(&stream);
            assert!(bitmaps.is_empty() && !gfx.awaits_picture());
            assert!(gfx.take_picture_read().is_none(), "frame {frame}");
            let ticket = nals[0].kept.expect("kept");
            let mut want = vec![(0, PictureStep::Show(ticket))];
            if let Some(before) = before {
                want.push((0, PictureStep::Release(before)));
            }
            assert_eq!(gfx.take_picture_steps(), want, "frame {frame}");
            assert!(outgoing.is_empty(), "acknowledged once decoded");
            gfx.frame_decoded(frame);
            assert_eq!(
                gfx.take_ready_acks()
                    .iter()
                    .map(|a| ack_of(a))
                    .collect::<Vec<_>>(),
                [(frame, frame)]
            );
            assert_eq!(gfx.take_painted().pictures, 1, "a frame shown is a picture");
            before = Some(ticket);
        }
        assert_eq!(surface(&gfx, 0).kept.len(), 1, "the last picture alone");
    }

    /// The rectangle read starts on even coordinates whatever the stream's
    /// regions do: a 4:2:0 picture is copied from its chroma grid alone, and
    /// a browser asked for an odd corner copies from the one before it. Each
    /// pixel that comes back lands where it belongs, none a pixel off.
    #[test]
    fn the_rectangle_read_starts_on_the_pictures_chroma_grid() {
        let mut gfx = keeping();
        let mut stream = painted_surface();
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 64, 64),
            &[(17, 19, 21, 23)],
            &IDR,
        ));
        stream.extend(surface_to_surface(0, 0, (17, 19, 21, 23), (40, 40)));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        let read = gfx.take_picture_read().expect("read");
        assert_eq!(Some(read.ticket), nals[0].kept);
        assert_eq!(
            (read.left, read.top, read.width, read.height),
            (16, 18, 5, 5)
        );
        // Each pixel says where in the rectangle read it is.
        let mut pixels = Vec::new();
        for row in 0..5u8 {
            for col in 0..5u8 {
                pixels.extend_from_slice(&[col * 10, row * 10, 7, 255]);
            }
        }
        let (bitmaps, _, _, _) = gfx.picture_pixels(read.ticket, Some(&pixels));
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(40, 40, 43, 43, 4, 4)]
        );
        // The region's corner is the rectangle read's (1, 1); blue first.
        assert_eq!(bitmaps[0].data[..8], [7, 10, 10, 255, 7, 10, 20, 255]);
        assert_eq!(bitmaps[0].data[16..20], [7, 20, 10, 255], "the next row");
    }

    /// A picture the decoder gave nothing for (dropped, refused, lost) is
    /// answered without pixels: what was kept of it is then nothing core
    /// holds, a copy out of it draws nothing, the picture is let go, and the
    /// channel goes on. Pixels of another size than asked are no pixels.
    #[test]
    fn a_picture_that_never_decoded_leaves_its_rectangle_unheld_and_the_rest_goes_on() {
        for wrong_size in [false, true] {
            let mut gfx = keeping();
            let mut stream = painted_surface();
            stream.extend(avc420_wts1_with(
                0,
                (0, 0, 64, 64),
                &[(16, 16, 48, 48)],
                &IDR,
            ));
            stream.extend(surface_to_surface(0, 0, (16, 16, 24, 24), (0, 0)));
            stream.extend(surface_to_surface(0, 0, (0, 56, 8, 64), (56, 56)));
            gfx.dispatch_pdus(&stream);
            let read = gfx.take_picture_read().expect("read");
            let short = [1u8; 12];
            let (bitmaps, _, _, _) =
                gfx.picture_pixels(read.ticket, wrong_size.then_some(&short[..]));
            assert_eq!(
                bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
                [(56, 56, 63, 63, 8, 8)],
                "the copy from beside the video alone, wrong_size={wrong_size}"
            );
            assert!(!gfx.awaits_picture());
            assert!(
                gfx.take_picture_steps()
                    .contains(&(0, PictureStep::Release(read.ticket))),
                "let go, wrong_size={wrong_size}"
            );
            assert!(surface(&gfx, 0).kept.is_empty());
        }
    }

    /// Who keeps nothing: a frontend that decodes nothing, which would
    /// never answer a read; and a surface that has had nothing but H.264,
    /// which is the frontend's to draw, as gnome-remote-desktop's are,
    /// whatever part of it a picture names.
    #[test]
    fn a_frontend_that_decodes_nothing_and_a_surface_of_h264_alone_keep_nothing() {
        let painted_then_video = || {
            let mut stream = painted_surface();
            stream.extend(avc420_wts1_with(
                0,
                (0, 0, 64, 64),
                &[(16, 16, 48, 48)],
                &IDR,
            ));
            stream.extend(surface_to_surface(0, 0, (16, 16, 24, 24), (0, 0)));
            stream
        };
        let mut gfx = RdpgfxHandler::new();
        let (_, nals, _) = gfx.dispatch_pdus(&painted_then_video());
        assert_eq!(nals[0].kept, None, "the live harness decodes nothing");
        assert!(!gfx.awaits_picture() && gfx.take_picture_read().is_none());

        let mut gfx = keeping();
        let mut stream = create_surface(0, 64, 128);
        stream.extend(map_surface(0, 0, 0));
        // The monitor's 64 x 100 of a surface padded to 128 rows.
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 64, 100),
            &[(0, 0, 64, 100)],
            &IDR,
        ));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals[0].kept, None);
        assert_eq!(nals[0].regions.as_ref().map(Vec::len), Some(1));
        assert!(!gfx.awaits_picture() && surface(&gfx, 0).frontend_pictures);

        // Once core paints such a surface, its next picture is kept. What
        // nobody painted, the padding under the monitor, is the black a
        // surface begins as, and a copy of it is drawn.
        let mut stream = wts1_uncompressed(0, (0, 0, 8, 8), 0x55);
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 64, 100),
            &[(0, 0, 64, 100)],
            &IDR,
        ));
        stream.extend(surface_to_surface(0, 0, (0, 0, 8, 8), (40, 110)));
        stream.extend(surface_to_surface(0, 0, (0, 104, 8, 112), (40, 120)));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        let ticket = nals[0].kept.expect("kept now");
        let read = gfx.take_picture_read().expect("the copy takes from it");
        assert_eq!((read.ticket, read.width, read.height), (ticket, 64, 100));
        let pixels = [1u8, 2, 3, 255].repeat(64 * 100);
        let (bitmaps, _, _, _) = gfx.picture_pixels(read.ticket, Some(&pixels));
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(40, 110, 47, 117, 8, 8), (40, 120, 47, 127, 8, 8)],
        );
        assert_eq!(
            bitmaps[0].data,
            [3u8, 2, 1, 255].repeat(8 * 8),
            "the picture's"
        );
        assert_eq!(bitmaps[1].data, vec![0u8; 8 * 8 * 4], "the padding's black");
    }

    /// A surface whose every picture named the whole of it was the
    /// frontend's whole, as gnome-remote-desktop's are. Should a server
    /// then paint it in another codec, its next picture is kept and the
    /// surface comes back to core piece by piece: core holds what it has
    /// painted since and what is read, a copy out of a kept picture reads
    /// it, and a copy out of the rest still draws nothing.
    #[test]
    fn a_surface_that_was_the_frontends_whole_comes_back_piece_by_piece() {
        let mut gfx = keeping();
        let mut stream = create_surface(0, 64, 64);
        stream.extend(map_surface(0, 0, 0));
        stream.extend(avc420_wts1_with(0, (0, 0, 64, 64), &[(0, 0, 64, 64)], &IDR));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals[0].kept, None);
        assert!(!surface(&gfx, 0).pixels_held);

        let mut stream = wts1_uncompressed(0, (0, 0, 8, 8), 0x55);
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 64, 64),
            &[(16, 16, 48, 48)],
            &IDR,
        ));
        stream.extend(surface_to_surface(0, 0, (0, 0, 8, 8), (40, 0)));
        stream.extend(surface_to_surface(0, 0, (16, 16, 24, 24), (0, 8)));
        stream.extend(surface_to_surface(0, 0, (56, 56, 64, 64), (0, 56)));
        let (bitmaps, nals, _) = gfx.dispatch_pdus(&stream);
        assert!(nals[0].kept.is_some(), "kept once core has painted it");
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(0, 0, 7, 7, 8, 8), (40, 0, 47, 7, 8, 8)],
            "what core painted, and a copy of it, before the copy that reads"
        );
        let read = gfx.take_picture_read().expect("read");
        let pixels = [1u8, 2, 3, 255].repeat(32 * 32);
        let (bitmaps, _, _, _) = gfx.picture_pixels(read.ticket, Some(&pixels));
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(0, 8, 7, 15, 8, 8)],
            "a copy out of the picture; nothing for the corner that is still \
             the frontend's"
        );
        assert!(surface(&gfx, 0).pixels_held && !surface(&gfx, 0).frontend_pictures);
    }

    /// A frontend that never answers must not hold the session's graphics
    /// for ever: past `MAX_QUEUED_BYTES` of waiting channel the read is
    /// given up as lost, said once, and what waited is dispatched.
    #[test]
    fn a_read_never_answered_is_given_up_once_too_much_waits_behind_it() {
        crate::test_log::install();
        let mut gfx = keeping();
        let mut stream = painted_surface();
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 64, 64),
            &[(16, 16, 48, 48)],
            &IDR,
        ));
        stream.extend(surface_to_surface(0, 0, (16, 16, 24, 24), (0, 0)));
        gfx.dispatch_pdus(&stream);
        assert!(gfx.awaits_picture());
        let fill = solid_fill(0, (9, 9, 9), &[(60, 60, 64, 64)]);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&fill);
        assert!(bitmaps.is_empty());
        // One message that takes the queue past its bound.
        // Its tail is no PDU, which the dispatcher says and stops at.
        let mut large = solid_fill(0, (8, 8, 8), &[(0, 0, 4, 4)]);
        large.resize(MAX_QUEUED_BYTES, 0);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&large);
        assert!(!gfx.awaits_picture());
        assert!(
            bitmaps.len() >= 2,
            "the fills that waited are drawn: {}",
            bitmaps.len()
        );
        assert!(surface(&gfx, 0).kept.is_empty(), "the picture let go");
        let said: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(_, line)| line.contains("no pixels came back for a picture"))
            .map(|(_, line)| line)
            .collect();
        assert_eq!(said.len(), 1, "{said:#?}");
    }

    /// A ClearCodec stream's layers paint over what the surface holds, and
    /// a pixel no layer covers goes back as it was: over a kept picture, the
    /// picture's pixel, so the stream waits for a read as a copy does.
    #[test]
    fn a_clearcodec_stream_over_a_kept_picture_reads_it_first() {
        let mut gfx = keeping();
        let mut stream = painted_surface();
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 64, 64),
            &[(16, 16, 48, 48)],
            &IDR,
        ));
        // Three of a 2 x 2 rectangle's four pixels.
        stream.extend(wts1(
            0,
            CODEC_CLEARCODEC,
            (20, 20, 22, 22),
            &clear_run(0, [1, 2, 3], 3),
        ));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 1, "the painted surface alone");
        let read = gfx.take_picture_read().expect("the stream reads first");
        let pixels = [10u8, 20, 30, 255].repeat(32 * 32);
        let (bitmaps, _, _, _) = gfx.picture_pixels(read.ticket, Some(&pixels));
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(20, 20, 21, 21, 2, 2)]
        );
        let painted = [1, 2, 3, 0xFF];
        assert_eq!(
            bitmaps[0].data,
            [painted, painted, painted, [30, 20, 10, 0xFF]].concat(),
            "the fourth pixel is the picture's"
        );
    }

    /// A cache entry taken from a kept picture holds its pixels: the
    /// SurfaceToCache waits for a read, and the entry draws them.
    #[test]
    fn a_cache_entry_taken_from_a_kept_picture_reads_it_first() {
        let mut gfx = keeping();
        let mut stream = painted_surface();
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 64, 64),
            &[(16, 16, 48, 48)],
            &IDR,
        ));
        stream.extend(surface_to_cache(0, 1, (24, 24, 32, 32)));
        stream.extend(cache_to_surface(1, 0, &[(0, 0)]));
        gfx.dispatch_pdus(&stream);
        let read = gfx.take_picture_read().expect("the entry reads first");
        let pixels = [10u8, 20, 30, 255].repeat(32 * 32);
        let (bitmaps, _, _, _) = gfx.picture_pixels(read.ticket, Some(&pixels));
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(0, 0, 7, 7, 8, 8)]
        );
        assert_eq!(bitmaps[0].data, [30u8, 20, 10, 255].repeat(8 * 8));
    }

    /// A surface keeps at most `MAX_KEPT_PICTURES`: one picture more and
    /// its oldest is read and let go, so a frontend never holds more
    /// decoded frames than that a surface.
    #[test]
    fn past_the_kept_pictures_bound_the_oldest_is_read_and_let_go() {
        let mut gfx = keeping();
        gfx.dispatch_pdus(&painted_surface());
        let mut tickets = Vec::new();
        for i in 0..=MAX_KEPT_PICTURES as u16 {
            let at = i * 8;
            let (_, nals, _) = gfx.dispatch_pdus(&avc420_wts1_with(
                0,
                (0, 0, 64, 64),
                &[(at, 0, at + 8, 8)],
                &IDR,
            ));
            tickets.push(nals[0].kept.expect("kept"));
            let read = gfx.take_picture_read();
            if usize::from(i) < MAX_KEPT_PICTURES {
                assert!(read.is_none(), "picture {i}");
            } else {
                let read = read.expect("one too many");
                assert_eq!((read.ticket, read.left, read.width), (tickets[0], 0, 8));
                assert!(gfx.awaits_picture());
                let pixels = [1u8, 2, 3, 255].repeat(8 * 8);
                gfx.picture_pixels(read.ticket, Some(&pixels));
                assert_eq!(
                    gfx.take_picture_steps(),
                    [(0, PictureStep::Release(tickets[0]))]
                );
                assert_eq!(px(surface(&gfx, 0), 3, 3), [3, 2, 1, 255]);
            }
        }
        assert_eq!(surface(&gfx, 0).kept.len(), MAX_KEPT_PICTURES);
    }

    /// A surface that goes lets go of what it kept; a ResetGraphics forgets
    /// the open frame's steps with its bitmaps, the frontend forgetting
    /// every decoder at the new size.
    #[test]
    fn a_deleted_surface_lets_its_pictures_go_and_a_reset_forgets_the_frames_steps() {
        let mut gfx = keeping();
        let mut stream = painted_surface();
        stream.extend(avc420_wts1_with(0, (0, 0, 64, 64), &[(0, 0, 8, 8)], &IDR));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        let ticket = nals[0].kept.expect("kept");
        assert_eq!(gfx.take_picture_steps(), [(1, PictureStep::Show(ticket))]);
        gfx.dispatch_pdus(&pdu(CMDID_DELETE_SURFACE, &0u16.to_le_bytes()));
        assert_eq!(
            gfx.take_picture_steps(),
            [(0, PictureStep::Release(ticket))]
        );

        let mut gfx = keeping();
        gfx.dispatch_pdus(&painted_surface());
        let mut stream = start_frame(3);
        stream.extend(avc420_wts1_with(0, (0, 0, 64, 64), &[(0, 0, 8, 8)], &IDR));
        stream.extend(reset_graphics_with(64, 64, &[]));
        stream.extend(end_frame(3));
        gfx.dispatch_pdus(&stream);
        assert!(gfx.take_picture_steps().is_empty());
    }

    /// A kept picture's region is kept exactly: a read puts its pixels
    /// where it says, so a region made coarser would put the picture over
    /// what core painted since. Cut into more than `MAX_KEPT_RECTS` pieces,
    /// the picture is let go and what was left of it is nothing core holds,
    /// as a lost picture's rectangles are; core's own paints keep their
    /// pixels, and the work a message's many small paints make is bounded.
    #[test]
    fn a_kept_picture_cut_into_too_many_pieces_is_let_go_and_never_put_over_what_core_painted() {
        let mut gfx = keeping();
        let mut stream = painted_surface();
        stream.extend(avc420_wts1_with(0, (0, 0, 64, 64), &[(0, 0, 64, 64)], &IDR));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        let ticket = nals[0].kept.expect("kept");
        // Fills of one pixel in every other column of every other row: the
        // picture is cut into ever more pieces, past the bound.
        let holes: Vec<(u16, u16, u16, u16)> = (0..32u16)
            .flat_map(|y| (0..32u16).map(move |x| (x * 2, y * 2, x * 2 + 1, y * 2 + 1)))
            .collect();
        let (bitmaps, _, _) = gfx.dispatch_pdus(&solid_fill(0, (9, 8, 7), &holes));
        assert_eq!(bitmaps.len(), holes.len(), "each fill drawn");
        assert!(
            gfx.take_picture_steps()
                .contains(&(holes.len(), PictureStep::Release(ticket))),
            "let go after the fill"
        );
        let s = surface(&gfx, 0);
        assert!(s.kept.is_empty() && !gfx.awaits_picture());
        assert_eq!(px(s, 0, 0), [7, 8, 9, 0xFF], "core's fill is core's");
        // A copy out of what was left of the picture reads nothing and draws
        // nothing: core does not hold it. Nor does a copy of a fill among
        // it: what core does not hold is itself kept as at most
        // `regions::MAX_RECTS` rectangles, past which it says core holds
        // less than it does, so it draws nothing rather than anything of
        // the picture.
        for rect in [(1, 1, 2, 2), (0, 0, 1, 1)] {
            let (bitmaps, _, _) = gfx.dispatch_pdus(&surface_to_surface(0, 0, rect, (40, 40)));
            assert!(
                gfx.take_picture_read().is_none() && bitmaps.is_empty(),
                "{rect:?}"
            );
        }
    }

    /// An unmapped surface is shown nowhere: a picture kept on it is shown
    /// by no step, and is read when a copy takes it to where it shows.
    #[test]
    fn a_picture_kept_on_an_unmapped_surface_is_shown_by_no_step_and_read_when_copied() {
        let mut gfx = keeping();
        let mut stream = create_surface(0, 64, 64);
        stream.extend(map_surface(0, 0, 0));
        stream.extend(create_surface(1, 64, 64));
        stream.extend(wts1_uncompressed(1, (0, 0, 64, 64), 0x33));
        stream.extend(avc420_wts1_with(1, (0, 0, 64, 64), &[(0, 0, 16, 16)], &IDR));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        let ticket = nals[0].kept.expect("kept");
        assert!(gfx.take_picture_steps().is_empty(), "shown nowhere");
        let (_, _, _) = gfx.dispatch_pdus(&surface_to_surface(1, 0, (0, 0, 8, 8), (8, 8)));
        let read = gfx.take_picture_read().expect("copied where it shows");
        assert_eq!(read.ticket, ticket);
        let pixels = [10u8, 20, 30, 255].repeat(16 * 16);
        let (bitmaps, _, _, _) = gfx.picture_pixels(ticket, Some(&pixels));
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(8, 8, 15, 15, 8, 8)]
        );
        assert_eq!(bitmaps[0].data, [30u8, 20, 10, 255].repeat(8 * 8));
    }

    /// A Windows server's surface is both: a video's rectangle in H.264,
    /// which the frontend paints, and the desktop around it in codecs core
    /// decodes, with fills, copies and cache entries of that same surface
    /// between them (SC-19). Only the video's rectangle is not core's: what
    /// lies outside it is taken from the buffer as before, and what core
    /// paints over the video is its own again. Until 2026-11-17 the first
    /// H.264 picture lost the whole surface, and File Explorer opened
    /// after a video was black holes where its cached tiles and fills went.
    #[test]
    fn a_videos_rectangle_is_the_frontends_and_the_rest_of_its_surface_stays_cores() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(0, 64, 64);
        stream.extend(map_surface(0, 0, 0));
        stream.extend(wts1_uncompressed(0, (0, 0, 64, 64), 0x33));
        // The video: the destRect is the surface, the region what is coded.
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 64, 64),
            &[(16, 16, 48, 48)],
            &IDR,
        ));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals.len(), 1);
        assert!(surface(&gfx, 0).pixels_held, "the surface is still core's");

        // A tile beside the video goes into the cache and comes out again.
        let mut stream = surface_to_cache(0, 1, (0, 0, 8, 8));
        stream.extend(cache_to_surface(1, 0, &[(56, 56)]));
        // A fill beside it, and a copy of what lies beside it.
        stream.extend(solid_fill(0, (1, 2, 3), &[(0, 56, 8, 64)]));
        stream.extend(surface_to_surface(0, 0, (0, 0, 8, 8), (56, 0)));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [
                (56, 56, 63, 63, 8, 8),
                (0, 56, 7, 63, 8, 8),
                (56, 0, 63, 7, 8, 8)
            ],
            "each drawn"
        );
        assert_eq!(bitmaps[0].data, [0x33; 8 * 8 * 4], "the tile's own pixels");

        // Out of the video's rectangle core has nothing to take: a cache
        // entry of it has no pixels and a copy of it draws nothing, each
        // said once. One pixel of it in the rectangle is enough.
        let mut stream = surface_to_cache(0, 2, (10, 10, 20, 20));
        stream.extend(cache_to_surface(2, 0, &[(0, 0)]));
        stream.extend(surface_to_surface(0, 0, (40, 40, 56, 56), (0, 8)));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert!(
            bitmaps.is_empty(),
            "nothing of the video's is core's to draw"
        );

        // Painted over by core, the rectangle is core's again.
        let mut stream = wts1_uncompressed(0, (16, 16, 48, 48), 0x77);
        stream.extend(surface_to_cache(0, 3, (20, 20, 28, 28)));
        stream.extend(cache_to_surface(3, 0, &[(0, 0)]));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 2);
        assert_eq!(bitmaps[1].data, [0x77; 8 * 8 * 4]);

        // Nothing drawn onto such a surface is said to be lost: only the
        // two that took from the video's rectangle are.
        let said: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(_, line)| line.contains("is not honoured"))
            .map(|(_, line)| line)
            .collect();
        assert_eq!(said.len(), 3, "{said:#?}");
        assert!(said.iter().any(|l| l.contains("SURFACE_TO_CACHE out of")));
        assert!(said.iter().any(|l| l.contains("CACHE_TO_SURFACE")));
        assert!(said.iter().any(|l| l.contains("SURFACE_TO_SURFACE out of")));
    }

    /// A picture that names the whole surface, as gnome-remote-desktop's
    /// first does, is the whole surface lost, as before.
    #[test]
    fn a_picture_that_names_its_whole_surface_loses_the_whole() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(0, 64, 64);
        stream.extend(map_surface(0, 0, 0));
        stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
        gfx.dispatch_pdus(&stream);
        assert!(!surface(&gfx, 0).pixels_held);
        // A malformed picture's place is unknown to both: the whole too.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(0, 64, 64);
        stream.extend(wts1(0, CODEC_AVC420, (0, 0, 64, 64), &[1, 0, 0]));
        gfx.dispatch_pdus(&stream);
        assert!(!surface(&gfx, 0).pixels_held);
    }

    /// A Windows server codes a video's rectangle and nothing else of the
    /// A key frame goes on with its sequence parameter set saying what
    /// colour the graphics channel's pictures are in, full-range BT.709
    /// (MS-RDPEGFX 3.3.8.3.1), which a Windows server's leaves unsaid and a
    /// browser then guesses wrong (`avc::sps`). The rest of the access
    /// unit, and a picture with no parameter set, go on as they came.
    #[test]
    fn a_key_frames_parameter_set_goes_on_saying_the_channels_colour() {
        // Windows Server 2025's parameter set, and the same saying BT.709
        // (`avc::sps`'s fixtures), in front of an IDR slice.
        let sent: Vec<u8> = [
            &[0, 0, 0, 1][..],
            &[
                0x67, 0x4D, 0x40, 0x20, 0x95, 0xA0, 0x14, 0x01, 0x96, 0x9B, 0x20, 0x00, 0x00, 0x03,
                0x00, 0x20, 0x00, 0x00, 0x07, 0x81, 0xB4, 0x11, 0x08, 0xD4,
            ],
            &IDR,
        ]
        .concat();
        let handed_on: Vec<u8> = [
            &[0, 0, 0, 1][..],
            &[
                0x67, 0x4D, 0x40, 0x20, 0x95, 0xA0, 0x14, 0x01, 0x96, 0x9B, 0x80, 0x86, 0x80, 0xA0,
                0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x07, 0x81, 0xB4, 0x11, 0x08, 0xD4,
            ],
            &IDR,
        ]
        .concat();
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(0, 64, 64);
        stream.extend(map_surface(0, 0, 0));
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 64, 64),
            &[(0, 0, 64, 64)],
            &sent,
        ));
        stream.extend(avc420_wts1_with(0, (0, 0, 64, 64), &[(0, 0, 64, 64)], &IDR));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals.len(), 2);
        assert_eq!(nals[0].data, handed_on);
        assert!(nals[0].is_key);
        assert_eq!(nals[1].data, IDR);
    }

    /// picture, which the decoder leaves green, and names the rectangle in
    /// the stream's regionRects (MS-RDPEGFX 2.2.4.4): they go on with the
    /// access unit, for a frontend to paint those alone (SC-19).
    #[test]
    fn an_avc420_pictures_region_rects_go_on_with_it() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(0, 1280, 800);
        stream.extend(map_surface(0, 0, 0));
        // The destRect is the surface; the regions are what was coded: a
        // video's rectangle and a strip, and one that holds no pixel.
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 1280, 800),
            &[(96, 160, 1056, 736), (0, 0, 64, 16), (5, 5, 5, 9)],
            &IDR,
        ));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals.len(), 1);
        let region = |left, top, right, bottom| PictureRegion {
            left,
            top,
            right,
            bottom,
        };
        assert_eq!(
            nals[0].regions,
            Some(vec![region(96, 160, 1056, 736), region(0, 0, 64, 16)])
        );
        // A stream that names none paints nothing, which is not the whole
        // picture; an event made by hand names the whole.
        let mut stream = avc420_wts1_with(0, (0, 0, 1280, 800), &[], &IDR);
        stream.extend(avc420_wts1_with(
            0,
            (0, 0, 1280, 800),
            &(0..300u16)
                .map(|i| (i, i, i + 2, i + 3))
                .collect::<Vec<_>>(),
            &IDR,
        ));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals[0].regions, Some(Vec::new()));
        assert_eq!(
            nals[1].regions,
            Some(vec![region(0, 0, 301, 302)]),
            "past 256 of them, the one that bounds them"
        );
        assert_eq!(H264NalEvent::new(IDR.to_vec()).regions, None);
    }

    #[test]
    fn avc420_on_an_unmapped_surface_is_forwarded_as_a_raw_nal() {
        // gnome-remote-desktop renders into an unmapped, 16-aligned surface and
        // copies to the mapped output surface afterwards; the raw-NAL path used by
        // the browser must still receive the frame or the screen stays black.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 64, 64);
        stream.extend(avc420_wts1(1, (0, 0, 64, 64)));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals.len(), 1);
        assert!(nals[0].is_key);
        assert_eq!((nals[0].dest_left, nals[0].dest_top), (0, 0));
        assert_eq!(nals[0].data, IDR);
    }

    #[test]
    fn an_avc420_picture_with_an_empty_dest_rect_is_still_handed_on() {
        // COR-008 (docs/audit/2026-10-30-full-review/): destRect is the
        // bitmap codecs' extent. An access unit decodes to the surface
        // whatever it says (the visible size is the surface's, CLAUDE.md),
        // and a P-frame dropped for an empty one desynced the stream until
        // its next keyframe.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 64, 64);
        stream.extend(avc420_wts1(1, (0, 0, 0, 0)));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals.len(), 1, "the picture is handed on");
        assert_eq!(nals[0].data, IDR);
    }

    /// A frame of an unmapped surface is drawn where SurfaceToSurface
    /// shows that surface, not at the unmapped origin. With grd's padded
    /// second monitor that is (1600, 0), not over the first monitor.
    #[test]
    fn a_raw_nal_of_an_unmapped_surface_goes_where_surface_to_surface_shows_it() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(2, 1280, 720);
        setup.extend(create_surface(3, 1280, 768));
        setup.extend(map_surface(2, 1600, 0));
        gfx.dispatch_pdus(&setup);

        let mut stream = avc420_wts1(3, (0, 0, 1280, 768));
        stream.extend(surface_to_surface(3, 2, (0, 0, 1280, 720), (0, 0)));
        let (bitmaps, nals, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty(), "still no black copy");
        assert_eq!((nals[0].dest_left, nals[0].dest_top), (1600, 0));

        // A later frame, with no copy in its batch, goes to the same place.
        let (_, nals, _) = gfx.dispatch_pdus(&avc420_wts1(3, (0, 0, 64, 64)));
        assert_eq!((nals[0].dest_left, nals[0].dest_top), (1600, 0));
    }

    /// A frame of an unmapped surface that a later PDU of its own message
    /// deletes, or resets away, is still drawn where the copy showed the
    /// surface: the placement is read before the surface goes (CH-30).
    #[test]
    fn a_frame_of_an_unmapped_surface_keeps_its_place_when_the_surface_goes_in_its_message() {
        for gone in [delete_surface(3), reset_graphics(2880, 720)] {
            let mut gfx = RdpgfxHandler::new();
            let mut setup = create_surface(2, 1280, 720);
            setup.extend(create_surface(3, 1280, 768));
            setup.extend(map_surface(2, 1600, 0));
            setup.extend(surface_to_surface(3, 2, (0, 0, 1280, 720), (0, 0)));
            gfx.dispatch_pdus(&setup);

            let mut stream = avc420_wts1(3, (0, 0, 1280, 768));
            stream.extend(gone);
            let (_, nals, _) = gfx.dispatch_pdus(&stream);
            assert_eq!(nals.len(), 1);
            assert_eq!((nals[0].dest_left, nals[0].dest_top), (1600, 0));
        }
    }

    /// The surfaces grd made on 2026-09-29 for item 7's answered layout:
    /// the tab's monitor, 2800x1738 at (0, 424), drawn through surface 9,
    /// unmapped and padded to 1792 rows, and copied into surface 8; the
    /// EXT's, 3840x1600 at (2800, 0), mapped itself.
    fn item7_surfaces() -> Vec<u8> {
        let mut setup = create_surface(8, 2800, 1738);
        setup.extend(create_surface(9, 2800, 1792));
        setup.extend(map_surface(8, 0, 424));
        setup.extend(create_surface(10, 3840, 1600));
        setup.extend(map_surface(10, 2800, 0));
        setup
    }

    /// Where each raw H.264 event came out, over every message dispatched
    /// one at a time, as drdynvc hands the handler one DVC message a call.
    fn nals_over(gfx: &mut RdpgfxHandler, messages: &[Vec<u8>]) -> Vec<(u16, i32, i32)> {
        let mut seen = Vec::new();
        for message in messages {
            let (_, nals, _) = gfx.dispatch_pdus(message);
            seen.extend(nals.iter().map(|n| (n.surface_id, n.dest_left, n.dest_top)));
        }
        seen
    }

    /// grd sends StartFrame, the surface command, one SurfaceToSurface per
    /// region and EndFrame each as a DVC message of its own
    /// (`grd-rdp-dvc-graphics-pipeline.c`), so the copy that places an
    /// unmapped surface comes a message after its frame. After every
    /// ResetGraphics no earlier copy has placed it, and the first frame went
    /// out at (0, 0), which with item 7's layout lies on no monitor: the
    /// page dropped it, and on a still desktop no second frame followed.
    #[test]
    fn a_raw_nal_of_an_unmapped_surface_waits_for_the_copy_in_the_next_message() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&item7_surfaces());
        let seen = nals_over(
            &mut gfx,
            &[
                start_frame(1),
                avc420_wts1(9, (0, 0, 2800, 1738)),
                surface_to_surface(9, 8, (0, 0, 2800, 1738), (0, 0)),
                end_frame(1),
            ],
        );
        assert_eq!(seen, [(9, 0, 424)]);
    }

    /// BUG-004: a surface mapped after its picture was held places the
    /// picture as a copy would, at the mapping (MS-RDPEGFX 3.3.1.8: the
    /// Surface to Output Mapping in force when the frame shows), and lets
    /// it go in the message that maps it; a later picture of the surface,
    /// mapped now, is never held.
    #[test]
    fn a_held_picture_goes_where_its_surface_is_mapped_later() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&item7_surfaces());
        let seen = nals_per_message(
            &mut gfx,
            &[
                start_frame(1),
                avc420_wts1(9, (0, 0, 2800, 1738)),
                map_surface(9, 1600, 0),
                avc420_wts1(9, (0, 0, 2800, 1738)),
                end_frame(1),
            ],
        );
        assert_eq!(
            seen,
            [
                vec![],
                vec![],
                vec![(9, 1600, 0)],
                vec![(9, 1600, 0)],
                vec![]
            ]
        );
    }

    /// The same outside a frame, where a picture of an unmapped surface is
    /// handed on in its own message and placed at that message's end: a
    /// mapping in the message places it too.
    #[test]
    fn an_unplaced_picture_goes_where_its_surface_is_mapped_in_the_message() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&item7_surfaces());
        let mut message = avc420_wts1(9, (0, 0, 2800, 1738));
        message.extend(map_surface(9, 1600, 0));
        assert_eq!(nals_over(&mut gfx, &[message]), [(9, 1600, 0)]);
    }

    /// A CREATE_SURFACE that replaces an id is a delete then a create: the
    /// old surface's held picture goes out as DELETE_SURFACE hands one on,
    /// rather than wait to be placed by the new surface's copy and so open
    /// the new surface's stream with a foreign picture (audit 2026-10-22).
    #[test]
    fn a_surface_replaced_by_create_hands_on_its_held_picture_first() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&item7_surfaces());
        let seen = nals_per_message(
            &mut gfx,
            &[
                start_frame(1),
                avc420_wts1(9, (0, 0, 2800, 1738)),
                create_surface(9, 1280, 768),
            ],
        );
        assert_eq!(seen, [vec![], vec![], vec![(9, 0, 0)]]);
    }

    /// The raw H.264 events each message handed on, one list per message.
    fn nals_per_message(
        gfx: &mut RdpgfxHandler,
        messages: &[Vec<u8>],
    ) -> Vec<Vec<(u16, i32, i32)>> {
        messages
            .iter()
            .map(|message| nals_over(gfx, std::slice::from_ref(message)))
            .collect()
    }

    /// The copy is what the frame waited for, so it goes out in the message
    /// that reads the copy, not a message later at END_FRAME: that the
    /// frame lands on its monitor over all four messages would hold either
    /// way.
    #[test]
    fn a_raw_nal_goes_out_in_the_message_of_the_copy_that_places_it() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&item7_surfaces());
        let seen = nals_per_message(
            &mut gfx,
            &[
                start_frame(1),
                avc420_wts1(9, (0, 0, 2800, 1738)),
                surface_to_surface(9, 8, (0, 0, 2800, 1738), (0, 0)),
                end_frame(1),
            ],
        );
        assert_eq!(seen, [vec![], vec![], vec![(9, 0, 424)], vec![]]);
    }

    /// A frame is shown at its END_FRAME (MS-RDPEGFX 3.3.5.12), so a frame
    /// of an unmapped surface no copy placed by then goes out there, at the
    /// surface's own origin, as it always did: held, it is late, never lost.
    #[test]
    fn a_frame_no_copy_places_is_handed_on_at_its_end_frame_where_it_was() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&item7_surfaces());
        let seen = nals_per_message(
            &mut gfx,
            &[
                start_frame(1),
                avc420_wts1(9, (0, 0, 2800, 1738)),
                end_frame(1),
            ],
        );
        assert_eq!(seen, [vec![], vec![], vec![(9, 0, 0)]]);
    }

    /// END_FRAME closes the frame (MS-RDPEGFX 2.2.2.12), and only in a frame
    /// is a copy yet to come, so after one, as before any, an event of an
    /// unmapped surface no copy has placed goes out in its own message at
    /// the surface's origin, as it always did. A server that follows 3.2.5.1
    /// sends none there; one that does must not have it held for a copy that
    /// no frame is left to bring.
    #[test]
    fn after_end_frame_a_frame_of_an_unplaced_surface_is_not_held() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&item7_surfaces());
        let seen = nals_per_message(
            &mut gfx,
            &[
                start_frame(1),
                end_frame(1),
                avc420_wts1(9, (0, 0, 2800, 1738)),
            ],
        );
        assert_eq!(seen, [vec![], vec![], vec![(9, 0, 0)]]);
    }

    /// A surface's events are one H.264 stream, to be decoded in the order
    /// they were sent, so one that comes while an earlier one of its
    /// surface is held waits behind it, even when the copy that places them
    /// both came just before it in its message.
    #[test]
    fn a_later_frame_of_a_surface_with_one_held_waits_behind_it() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&item7_surfaces());
        let wts = |h264: &[u8]| avc420_wts1_with(9, (0, 0, 2800, 1738), &[(0, 0, 64, 64)], h264);
        let mut handed = Vec::new();
        for message in [
            start_frame(1),
            wts(&IDR),
            [
                surface_to_surface(9, 8, (0, 0, 2800, 1738), (0, 0)),
                wts(&P_SLICE),
            ]
            .concat(),
            end_frame(1),
        ] {
            let (_, nals, _) = gfx.dispatch_pdus(&message);
            handed.extend(nals.into_iter().map(|n| (n.data, n.dest_left, n.dest_top)));
        }
        assert_eq!(handed, [(IDR.to_vec(), 0, 424), (P_SLICE.to_vec(), 0, 424)]);
    }

    /// A frame whose END_FRAME never came is taken as over once the next one
    /// starts, so what it held goes out then, where it was and still in its
    /// own frame, before anything of the new one. This is the client's
    /// choice, not the spec's rule: MS-RDPEGFX delimits a frame by 2.2.2.11
    /// and 2.2.2.12 and says frames SHOULD NOT be nested (3.2.5.11), but not
    /// what a client does with one left open.
    #[test]
    fn the_next_start_frame_hands_on_what_a_frame_without_its_end_held() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&item7_surfaces());
        let seen = nals_per_message(
            &mut gfx,
            &[start_frame(1), avc420_wts1(9, (0, 0, 2800, 1738))],
        );
        assert_eq!(seen, [vec![], vec![]], "held");
        let (_, nals, _) = gfx.dispatch_pdus(&start_frame(2));
        let handed: Vec<_> = nals
            .iter()
            .map(|n| (n.surface_id, n.dest_left, n.dest_top, n.frame_id))
            .collect();
        assert_eq!(handed, [(9, 0, 0, 1)]);
    }

    /// Nothing places a frame whose surface has gone (MS-RDPEGFX 3.3.5.10),
    /// and every surface goes at a ResetGraphics, so what was held for it
    /// goes out then, placed by a copy read before the surface went. Only
    /// the surface that goes lets go of its own.
    #[test]
    fn a_surface_that_goes_hands_on_what_was_held_for_it() {
        let frame = || vec![start_frame(1), avc420_wts1(9, (0, 0, 2800, 1738))];
        let cases = [
            (vec![delete_surface(10), delete_surface(9)], (9, 0, 0)),
            (vec![reset_graphics(6640, 2162)], (9, 0, 0)),
            (
                vec![[
                    surface_to_surface(9, 8, (0, 0, 2800, 1738), (0, 0)),
                    delete_surface(9),
                ]
                .concat()],
                (9, 0, 424),
            ),
            (
                vec![[
                    surface_to_surface(9, 8, (0, 0, 2800, 1738), (0, 0)),
                    reset_graphics(6640, 2162),
                ]
                .concat()],
                (9, 0, 424),
            ),
        ];
        for (then, handed) in cases {
            let mut gfx = RdpgfxHandler::new();
            gfx.dispatch_pdus(&item7_surfaces());
            let seen = nals_per_message(&mut gfx, &frame());
            assert_eq!(seen, [vec![], vec![]], "held");
            let mut seen = nals_per_message(&mut gfx, &then);
            let last = seen.pop();
            assert!(
                seen.iter().all(Vec::is_empty),
                "{seen:?}: another surface went"
            );
            assert_eq!(last, Some(vec![handed]));
        }
    }

    /// A held event is counted against its frame when it is made, so the
    /// frame's acknowledgement waits for its report whenever it is handed
    /// on (docs/design/2026-09-23-frame-acks.md), and a frontend cannot
    /// report an event it has not been handed.
    #[test]
    fn a_held_frame_is_acknowledged_once_its_event_is_reported_and_not_before() {
        for copy in [true, false] {
            let mut gfx = RdpgfxHandler::new();
            gfx.set_ack_frames_when_decoded(true);
            gfx.dispatch_pdus(&item7_surfaces());
            let mut messages = vec![start_frame(7), avc420_wts1(9, (0, 0, 2800, 1738))];
            if copy {
                messages.push(surface_to_surface(9, 8, (0, 0, 2800, 1738), (0, 0)));
            }
            let mut handed = Vec::new();
            for message in &messages {
                let (_, nals, out) = gfx.dispatch_pdus(message);
                assert!(out.is_empty());
                handed.extend(nals.iter().map(|n| n.frame_id));
            }
            let (_, nals, out) = gfx.dispatch_pdus(&end_frame(7));
            handed.extend(nals.iter().map(|n| n.frame_id));
            assert_eq!(handed, [7], "copy={copy}");
            assert!(
                out.is_empty(),
                "not reported, so not acknowledged, copy={copy}"
            );
            assert!(gfx.take_ready_acks().is_empty(), "copy={copy}");

            gfx.frame_decoded(7);
            let acks = gfx.take_ready_acks();
            assert_eq!(
                acks.iter().map(|a| ack_of(a)).collect::<Vec<_>>(),
                [(7, 1)],
                "copy={copy}"
            );
        }
    }

    /// Without the option the acknowledgement at END_FRAME, which the live
    /// harness relies on, is as it was: a held event changes when an event goes out, not when
    /// its frame is acknowledged.
    #[test]
    fn without_the_option_a_frame_with_a_held_event_is_acknowledged_at_its_end() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&item7_surfaces());
        let mut acks = Vec::new();
        for message in [
            start_frame(7),
            avc420_wts1(9, (0, 0, 2800, 1738)),
            end_frame(7),
        ] {
            let (_, _, out) = gfx.dispatch_pdus(&message);
            acks.extend(out.iter().map(|a| ack_of(a)));
        }
        assert_eq!(acks, [(7, 1)]);
    }

    /// The browser runs one decoder per surface, so each event names its
    /// surface: the origin is no key, because an unmapped surface sits at
    /// (0, 0) until a SurfaceToSurface places it, and that is the primary's
    /// origin. The visible size is the surface's, and not the WTS1 destRect, which grd sends as the bounding box of what
    /// changed. For the padded, unmapped surface that is 1280x768, its
    /// padding rows included: the monitor behind it is 1280x720.
    #[test]
    fn a_raw_nal_names_its_surface_and_the_surfaces_size() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 1600, 900);
        setup.extend(map_surface(1, 0, 0));
        setup.extend(create_surface(2, 1280, 720));
        setup.extend(create_surface(3, 1280, 768)); // unmapped, padded to 64 rows
        setup.extend(map_surface(2, 1600, 0));
        gfx.dispatch_pdus(&setup);

        // The second monitor's first frame, before any copy has placed it.
        let mut stream = avc420_wts1(1, (0, 0, 1088, 640));
        stream.extend(avc420_wts1(3, (0, 0, 64, 64)));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        let seen: Vec<_> = nals
            .iter()
            .map(|n| {
                (
                    n.surface_id,
                    (n.dest_left, n.dest_top),
                    (n.visible_width, n.visible_height),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [(1, (0, 0), (1600, 900)), (3, (0, 0), (1280, 768))],
            "one origin, two surfaces"
        );
    }

    #[test]
    fn raw_nal_is_anchored_at_the_surface_origin_not_the_dirty_rect() {
        // A decoded H.264 picture always covers the whole surface, so the
        // frontend must draw it where the surface is mapped, whatever rect changed.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(0, 64, 64);
        stream.extend(map_surface(0, 100, 50));
        stream.extend(avc420_wts1(0, (16, 16, 48, 48)));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals.len(), 1);
        assert_eq!((nals[0].dest_left, nals[0].dest_top), (100, 50));
    }

    fn surface_to_surface(
        src: u16,
        dst: u16,
        rect: (u16, u16, u16, u16),
        dest: (u16, u16),
    ) -> Vec<u8> {
        surface_to_surface_points(src, dst, rect, &[dest])
    }

    #[test]
    fn surface_to_surface_from_an_h264_surface_emits_no_black_bitmap() {
        // The browser flicker: grd renders H.264 into an unmapped surface and
        // copies it to the mapped one. Core never fills that source, so it is
        // empty (black), and the H.264 is already on the canvas, so the copy must emit
        // no bitmap — otherwise black flashes over the picture on every update.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 64, 64); // render surface, unmapped
        stream.extend(create_surface(0, 64, 64)); // output surface
        stream.extend(map_surface(0, 0, 0));
        stream.extend(avc420_wts1(1, (0, 0, 64, 64))); // surface 1 loses its pixels
        stream.extend(surface_to_surface(1, 0, (0, 0, 64, 64), (0, 0)));
        let (bitmaps, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals.len(), 1, "the H.264 frame is still forwarded");
        assert!(
            bitmaps.is_empty(),
            "no black bitmap from the h264 surface copy"
        );
    }

    #[test]
    fn surface_to_surface_from_a_normal_surface_still_emits_its_bitmap() {
        // The suppression is only for sources without pixels; an ordinary copy to a
        // mapped surface must still produce a bitmap.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(2, 64, 64); // ordinary source (never H.264)
        stream.extend(create_surface(0, 64, 64));
        stream.extend(map_surface(0, 0, 0));
        stream.extend(surface_to_surface(2, 0, (0, 0, 64, 64), (0, 0)));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 1, "a normal surface copy still draws");
    }

    pub(crate) fn start_frame(frame_id: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&0u32.to_le_bytes()); // timestamp
        b.extend_from_slice(&frame_id.to_le_bytes());
        pdu(CMDID_START_FRAME, &b)
    }

    pub(crate) fn end_frame(frame_id: u32) -> Vec<u8> {
        pdu(CMDID_END_FRAME, &frame_id.to_le_bytes())
    }

    #[test]
    fn an_avc420_picture_is_handed_on_once_and_draws_no_bitmap() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 64, 64);
        stream.extend(map_surface(1, 0, 0));
        stream.extend(avc420_wts1(1, (0, 0, 64, 64)));
        let (bitmaps, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals.len(), 1);
        assert!(bitmaps.is_empty());
    }

    #[test]
    fn a_frame_logs_nothing_above_trace() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 64, 64);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);

        crate::test_log::install();
        let mut frame = start_frame(7);
        frame.extend(avc420_wts1(1, (0, 0, 64, 64)));
        frame.extend(end_frame(7));
        let (_, nals, outgoing) = gfx.dispatch_pdus(&frame);
        assert_eq!(nals.len(), 1);
        assert_eq!(outgoing.len(), 1, "one frame ack");
        assert_eq!(crate::test_log::records_above_trace(), []);
    }

    // ── characterization: the handler, the dispatcher and process() ──────────
    //
    // These lock in the behaviour of the code as found by the 2026-09-20 audit,
    // each fix since changing the test that pinned the defect.

    // `le16` and `IDR` are also used by the parser tests in `codec.rs`; this
    // `mod tests` is private to `rdpgfx`, so `pub(crate)` reaches no further.
    pub(crate) fn le16(v: &[u16]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    pub(crate) fn reset_graphics(w: u32, h: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&w.to_le_bytes());
        b.extend_from_slice(&h.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes()); // monitorCount
        b.extend_from_slice(&[0u8; 20]); // one TS_MONITOR_DEF
        pdu(CMDID_RESET_GRAPHICS, &b)
    }

    /// A ZGFX single segment without PACKET_COMPRESSED, its header
    /// PACKET_COMPR_TYPE_RDP8, the form `process` sees for every payload in
    /// these tests (MS-RDPEGFX 2.2.5.1 and 2.2.5.3).
    pub(crate) fn zgfx_raw(payload: &[u8]) -> Vec<u8> {
        let mut v = vec![0xE0, 0x04];
        v.extend_from_slice(payload);
        v
    }

    // MS-RDPEGFX 2.2.2.18 RDPGFX_CAPS_ADVERTISE_PDU

    #[test]
    fn channel_creation_sends_exactly_one_caps_advertise() {
        let mut gfx = RdpgfxHandler::new();
        assert_eq!(gfx.on_channel_created(), vec![build_caps_advertise()]);
    }

    // MS-RDPEGFX 2.2.2.16 RDPGFX_CACHE_IMPORT_OFFER_PDU

    /// The client sends the offer (2.2.2.16, 3.3.5.16) and the server
    /// processes it (3.2.5.16), so one from the server is not a PDU this
    /// client answers: it is ignored with a warning, as a malformed PDU is,
    /// and the stream goes on after it.
    #[test]
    fn a_server_sent_cache_import_offer_is_ignored_with_a_warning() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let mut stream = pdu(CMDID_CACHE_IMPORT_OFFER, &[0, 0]);
        stream.extend(end_frame(1));
        let (_, _, out) = gfx.dispatch_pdus(&stream);
        assert_eq!(out, vec![build_frame_ack(1, 0, 1)], "no reply, and the ack");
        assert_eq!(
            warnings(),
            ["[rdpgfx] CACHE_IMPORT_OFFER from the server ignored: \
              MS-RDPEGFX 2.2.2.16 sends it client to server only"]
        );
    }

    // MS-RDPEGFX 2.2.2.11/2.2.2.12 START_FRAME / END_FRAME

    #[test]
    fn end_frame_acks_with_a_running_total_and_zero_queue_depth() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = start_frame(5);
        stream.extend(end_frame(5));
        stream.extend(end_frame(6));
        let (bitmaps, nals, out) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty() && nals.is_empty());
        assert_eq!(
            out,
            vec![build_frame_ack(5, 0, 1), build_frame_ack(6, 0, 2)]
        );
        assert_eq!(gfx.frames_decoded, 2);
    }

    /// totalFramesDecoded is a u32 (2.2.2.13) that wraps, as the other two
    /// counts of it do, rather than panicking a debug build (CH-58).
    #[test]
    fn the_decoded_total_wraps_at_end_frame() {
        let mut gfx = RdpgfxHandler::new();
        gfx.frames_decoded = u32::MAX;
        let (_, _, out) = gfx.dispatch_pdus(&end_frame(1));
        assert_eq!(out, vec![build_frame_ack(1, 0, 0)]);
    }

    // ---- acknowledging a frame when it has been decoded -------------------
    // docs/design/2026-09-23-frame-acks.md

    /// A frame acknowledgement's frameId and totalFramesDecoded
    /// (MS-RDPEGFX 2.2.2.13).
    fn ack_of(pdu: &[u8]) -> (u32, u32) {
        assert_eq!(pdu[0..2], CMDID_FRAME_ACKNOWLEDGE.to_le_bytes());
        let le = |at: usize| u32::from_le_bytes([pdu[at], pdu[at + 1], pdu[at + 2], pdu[at + 3]]);
        (le(12), le(16))
    }

    /// The browser's handler: acknowledgements held for the page.
    fn deferring() -> RdpgfxHandler {
        let mut gfx = RdpgfxHandler::new();
        gfx.set_ack_frames_when_decoded(true);
        let mut setup = create_surface(0, 64, 64);
        setup.extend(map_surface(0, 0, 0));
        gfx.dispatch_pdus(&setup);
        gfx
    }

    #[test]
    fn a_frame_of_h264_is_acknowledged_once_the_frontend_has_decoded_it() {
        let mut gfx = deferring();
        let mut stream = start_frame(7);
        stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
        stream.extend(end_frame(7));
        let (_, nals, out) = gfx.dispatch_pdus(&stream);
        assert!(out.is_empty(), "not decoded yet, so not acknowledged");
        assert_eq!(nals[0].frame_id, 7);
        assert!(gfx.take_ready_acks().is_empty());

        gfx.frame_decoded(7);
        let acks = gfx.take_ready_acks();
        assert_eq!(acks.iter().map(|a| ack_of(a)).collect::<Vec<_>>(), [(7, 1)]);
        gfx.frame_decoded(7);
        assert!(gfx.take_ready_acks().is_empty(), "once, not per report");
    }

    /// A picture with no H.264 bytes, AVC420's or AVC444's main view, is
    /// nothing to decode: handed on, the page gave its decoder an empty
    /// chunk, which a decoder may fail on and close. It is not handed on,
    /// so its frame is acknowledged by core at END_FRAME as one with no
    /// picture is, with one warning a channel (audit 2026-10-22, BUG-028).
    #[test]
    fn a_picture_with_no_h264_bytes_is_not_handed_on() {
        crate::test_log::install();
        let mut gfx = deferring();
        let rect = (0, 0, 64, 64);
        for (frame, codec, bmp) in [
            (7, CODEC_AVC420, codec::tests::encode_avc420(&[rect], &[])),
            (8, CODEC_AVC444, lc1_packet(&[rect], &[])),
            (9, CODEC_AVC444V2, lc0_packet(&[rect], &[], &P_SLICE)),
        ] {
            let mut stream = start_frame(frame);
            stream.extend(wts1(0, codec, rect, &bmp));
            stream.extend(end_frame(frame));
            let (_, nals, out) = gfx.dispatch_pdus(&stream);
            assert!(nals.is_empty(), "frame {frame}: nothing handed on");
            assert_eq!(
                out.iter().map(|a| ack_of(a)).collect::<Vec<_>>(),
                [(frame, frame - 6)],
                "frame {frame}: acknowledged at its END_FRAME"
            );
        }
        let lines = crate::test_log::records()
            .into_iter()
            .filter(|(l, m)| *l == log::Level::Warn && m.contains("no H.264 NAL unit"))
            .count();
        assert_eq!(lines, 1, "said once a channel");
    }

    /// Bytes that hold no NAL unit are no access unit either: a start code
    /// alone, two in a row, or bytes before any start code, in which the
    /// one walker of the stream (`avc::annexb`, ITU-T H.264 B.2) finds
    /// nothing. Handed on, the wasm's rewrite into AVCC made a chunk of no
    /// bytes of them, the chunk an empty payload is kept from making
    /// (release review 2026-11-06, R1-57). Not handed on, the frame is
    /// acknowledged at its END_FRAME, under the one warning a channel an
    /// empty picture says. A picture with one unit among such bytes is a
    /// picture, and goes on whole.
    #[test]
    fn a_picture_whose_bytes_hold_no_nal_unit_is_not_handed_on() {
        crate::test_log::install();
        let mut gfx = deferring();
        let rect = (0, 0, 64, 64);
        let start_code_alone = [0, 0, 0, 1];
        let two_in_a_row = [0, 0, 1, 0, 0, 1];
        let no_start_code = [0xFF; 4];
        for (frame, codec, bmp) in [
            (
                7,
                CODEC_AVC420,
                codec::tests::encode_avc420(&[rect], &start_code_alone),
            ),
            (
                8,
                CODEC_AVC420,
                codec::tests::encode_avc420(&[rect], &two_in_a_row),
            ),
            (9, CODEC_AVC444, lc1_packet(&[rect], &no_start_code)),
            (
                10,
                CODEC_AVC444V2,
                lc0_packet(&[rect], &start_code_alone, &P_SLICE),
            ),
        ] {
            let mut stream = start_frame(frame);
            stream.extend(wts1(0, codec, rect, &bmp));
            stream.extend(end_frame(frame));
            let (_, nals, out) = gfx.dispatch_pdus(&stream);
            assert!(nals.is_empty(), "frame {frame}: nothing handed on");
            assert_eq!(
                out.iter().map(|a| ack_of(a)).collect::<Vec<_>>(),
                [(frame, frame - 6)],
                "frame {frame}: acknowledged at its END_FRAME"
            );
        }
        let lines = crate::test_log::records()
            .into_iter()
            .filter(|(l, m)| *l == log::Level::Warn && m.contains("no H.264 NAL unit"))
            .count();
        assert_eq!(lines, 1, "said once a channel");

        let one_unit = [&start_code_alone[..], &P_SLICE].concat();
        let picture = codec::tests::encode_avc420(&[rect], &one_unit);
        let (_, nals, _) = gfx.dispatch_pdus(&wts1(0, CODEC_AVC420, rect, &picture));
        assert_eq!(nals.len(), 1, "one unit is a picture");
        assert_eq!(nals[0].data, one_unit, "handed on whole");
    }

    /// The events carry START_FRAME's frameId, so the frame waits under it
    /// even when END_FRAME names another; the acknowledgement names
    /// END_FRAME's, the PDU it answers (2.2.2.13). Keyed by END_FRAME's,
    /// the report for 5 matched nothing and the frame waited until 256
    /// later ones had pushed it out (CH-31).
    #[test]
    fn a_frame_whose_end_names_another_id_is_acknowledged_by_its_events_reports() {
        let mut gfx = deferring();
        let mut stream = start_frame(5);
        stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
        stream.extend(end_frame(6));
        let (_, nals, out) = gfx.dispatch_pdus(&stream);
        assert!(out.is_empty());
        assert_eq!(nals[0].frame_id, 5);
        gfx.frame_decoded(5);
        let acks = gfx.take_ready_acks();
        assert_eq!(acks.iter().map(|a| ack_of(a)).collect::<Vec<_>>(), [(6, 1)]);
    }

    #[test]
    fn a_frame_waits_for_every_one_of_its_h264_events() {
        let mut gfx = deferring();
        let mut stream = create_surface(1, 64, 64);
        stream.extend(map_surface(1, 64, 0));
        stream.extend(start_frame(3));
        stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
        stream.extend(avc420_wts1(1, (0, 0, 64, 64)));
        stream.extend(end_frame(3));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals.iter().map(|n| n.frame_id).collect::<Vec<_>>(), [3, 3]);
        gfx.frame_decoded(3);
        assert!(gfx.take_ready_acks().is_empty(), "one of two");
        gfx.frame_decoded(3);
        assert_eq!(gfx.take_ready_acks().len(), 1);
    }

    #[test]
    fn a_report_before_its_frames_end_counts() {
        // Nothing keeps a frame's PDUs in one message. When END_FRAME comes in
        // a later one than the frame's H.264, recv_event has already handed
        // the event out, and a page that drops it on the spot reports it
        // before core has seen the frame end.
        let mut gfx = deferring();
        let mut stream = start_frame(8);
        stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
        let (_, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals[0].frame_id, 8);
        gfx.frame_decoded(8);
        let (_, _, out) = gfx.dispatch_pdus(&end_frame(8));
        assert_eq!(
            out.iter().map(|a| ack_of(a)).collect::<Vec<_>>(),
            [(8, 1)],
            "every event reported, so acknowledged at its end"
        );
    }

    #[test]
    fn a_frame_reported_in_part_before_its_end_waits_for_the_rest() {
        let mut gfx = deferring();
        let mut stream = create_surface(1, 64, 64);
        stream.extend(map_surface(1, 64, 0));
        stream.extend(start_frame(3));
        stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
        stream.extend(avc420_wts1(1, (0, 0, 64, 64)));
        gfx.dispatch_pdus(&stream);
        gfx.frame_decoded(3);
        let (_, _, out) = gfx.dispatch_pdus(&end_frame(3));
        assert!(out.is_empty(), "one of two");
        gfx.frame_decoded(3);
        assert_eq!(
            gfx.take_ready_acks()
                .iter()
                .map(|a| ack_of(a))
                .collect::<Vec<_>>(),
            [(3, 1)]
        );
    }

    #[test]
    fn early_reports_count_only_up_to_the_frames_events_and_only_for_it() {
        let mut gfx = deferring();
        let mut stream = start_frame(5);
        stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
        gfx.dispatch_pdus(&stream);
        gfx.frame_decoded(5);
        gfx.frame_decoded(5);
        gfx.frame_decoded(4);
        let (_, _, out) = gfx.dispatch_pdus(&end_frame(5));
        assert_eq!(out.len(), 1);
        // The next frame starts with nothing reported.
        let mut stream = start_frame(6);
        stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
        stream.extend(end_frame(6));
        let (_, _, out) = gfx.dispatch_pdus(&stream);
        assert!(out.is_empty(), "waits for its own report");
    }

    #[test]
    fn a_frame_without_h264_is_acknowledged_at_its_end_either_way() {
        // Nothing of it is left for the frontend to decode.
        let mut gfx = deferring();
        let mut stream = start_frame(4);
        stream.extend(solid_fill(0, (1, 2, 3), &[(0, 0, 8, 8)]));
        stream.extend(end_frame(4));
        let (_, _, out) = gfx.dispatch_pdus(&stream);
        assert_eq!(out.iter().map(|a| ack_of(a)).collect::<Vec<_>>(), [(4, 1)]);
    }

    #[test]
    fn without_the_option_a_frame_is_acknowledged_at_its_end_as_before() {
        // A frontend that reports no decodes, such as the live harness.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(0, 64, 64);
        stream.extend(map_surface(0, 0, 0));
        stream.extend(start_frame(9));
        stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
        stream.extend(end_frame(9));
        let (_, nals, out) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals[0].frame_id, 9);
        assert_eq!(out.iter().map(|a| ack_of(a)).collect::<Vec<_>>(), [(9, 1)]);
        gfx.frame_decoded(9);
        assert!(gfx.take_ready_acks().is_empty(), "nothing was held");
    }

    #[test]
    fn a_frame_nobody_reports_is_acknowledged_once_too_many_wait() {
        // A frontend that loses reports costs back-pressure, not memory.
        crate::test_log::install();
        let mut gfx = deferring();
        for id in 0..=MAX_FRAMES_AWAITING_DECODE as u32 {
            let mut stream = start_frame(id);
            stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
            stream.extend(end_frame(id));
            gfx.dispatch_pdus(&stream);
        }
        let acks = gfx.take_ready_acks();
        assert_eq!(acks.iter().map(|a| ack_of(a).0).collect::<Vec<_>>(), [0]);
        // Every frame after it goes the same way, and is said once a channel:
        // one line a frame, at the server's rate, filled the card's Details
        // (audit 2026-10-22).
        for id in MAX_FRAMES_AWAITING_DECODE as u32 + 1..MAX_FRAMES_AWAITING_DECODE as u32 + 4 {
            let mut stream = start_frame(id);
            stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
            stream.extend(end_frame(id));
            gfx.dispatch_pdus(&stream);
        }
        assert_eq!(gfx.take_ready_acks().len(), 3);
        let warned = crate::test_log::records()
            .into_iter()
            .filter(|(l, m)| *l == log::Level::Warn && m.contains("never reported"))
            .count();
        assert_eq!(warned, 1);
    }

    #[test]
    fn end_frame_shorter_than_its_frame_id_is_ignored() {
        let mut gfx = RdpgfxHandler::new();
        let (_, _, out) = gfx.dispatch_pdus(&pdu(CMDID_END_FRAME, &[1, 2, 3]));
        assert!(out.is_empty());
        assert_eq!(gfx.frames_decoded, 0);
    }

    /// What the test suite's replay stops a session by: a frame is open
    /// from its START_FRAME to its END_FRAME, and a picture is whole only
    /// outside one.
    #[test]
    fn a_frame_is_open_from_its_start_to_its_end() {
        let mut gfx = RdpgfxHandler::new();
        assert!(!gfx.frame_open());
        gfx.dispatch_pdus(&start_frame(7));
        assert!(gfx.frame_open());
        gfx.dispatch_pdus(&end_frame(7));
        assert!(!gfx.frame_open());
        // Two frames in one message, the second left open.
        let mut stream = start_frame(8);
        stream.extend(end_frame(8));
        stream.extend(start_frame(9));
        gfx.dispatch_pdus(&stream);
        assert!(gfx.frame_open());
    }

    #[test]
    fn start_frame_alone_produces_nothing() {
        let mut gfx = RdpgfxHandler::new();
        let (b, h, o) = gfx.dispatch_pdus(&start_frame(1));
        assert!(b.is_empty() && h.is_empty() && o.is_empty());
    }

    /// A bitmap's place as `rect_of` gives it.
    type Placed = (i32, i32, i32, i32, i32, i32);

    /// The rectangles each message hands the frontend, after a 64 x 64
    /// surface 0 mapped at the origin.
    fn painted_per_message(gfx: &mut RdpgfxHandler, messages: &[Vec<u8>]) -> Vec<Vec<Placed>> {
        let mut setup = create_surface(0, 64, 64);
        setup.extend(map_surface(0, 0, 0));
        gfx.dispatch_pdus(&setup);
        messages
            .iter()
            .map(|m| gfx.dispatch_pdus(m).0.iter().map(rect_of).collect())
            .collect()
    }

    /// SC-25: a frame is copied to "the end-user visible output bitmap" once
    /// its END_FRAME is decoded (MS-RDPEGFX 3.3.5.12, 3.3.1.7), so what it
    /// paints waits for that, however many messages the server spread it
    /// over: handed on as each message came, a frame of Windows Server
    /// 2016's scrolled page was shown in part for up to 42 ms.
    #[test]
    fn a_frames_bitmaps_reach_the_frontend_with_its_end_frame() {
        let mut gfx = RdpgfxHandler::new();
        let seen = painted_per_message(
            &mut gfx,
            &[
                start_frame(1),
                wts1_uncompressed(0, (0, 0, 32, 64), 0x11),
                solid_fill(0, (9, 9, 9), &[(32, 0, 64, 64)]),
                end_frame(1),
                // Outside a frame, a message's paint is its own picture.
                solid_fill(0, (7, 7, 7), &[(0, 0, 8, 8)]),
            ],
        );
        assert_eq!(
            seen,
            [
                vec![],
                vec![],
                vec![],
                vec![(0, 0, 31, 63, 32, 64), (32, 0, 63, 63, 32, 64)],
                vec![(0, 0, 7, 7, 8, 8)],
            ]
        );
        assert_eq!(gfx.take_painted().pictures, 2);
    }

    /// A frame whose END_FRAME never came is over at the next START_FRAME,
    /// as its held H.264 is: what it painted goes out then, before the next
    /// frame's.
    #[test]
    fn a_frame_left_open_is_handed_on_at_the_next_start_frame() {
        let mut gfx = RdpgfxHandler::new();
        let seen = painted_per_message(
            &mut gfx,
            &[
                start_frame(1),
                solid_fill(0, (1, 1, 1), &[(0, 0, 8, 8)]),
                start_frame(2),
                solid_fill(0, (2, 2, 2), &[(8, 8, 16, 16)]),
                end_frame(2),
            ],
        );
        assert_eq!(
            seen,
            [
                vec![],
                vec![],
                vec![(0, 0, 7, 7, 8, 8)],
                vec![],
                vec![(8, 8, 15, 15, 8, 8)],
            ]
        );
    }

    /// A ResetGraphics takes every surface away (3.3.5.14), and with them
    /// what the open frame painted on them: nothing of the old desktop is
    /// handed on over the new.
    #[test]
    fn a_reset_in_an_open_frame_drops_what_the_frame_painted() {
        let mut gfx = RdpgfxHandler::new();
        let seen = painted_per_message(
            &mut gfx,
            &[
                start_frame(1),
                solid_fill(0, (1, 1, 1), &[(0, 0, 8, 8)]),
                reset_graphics(1024, 768),
                end_frame(1),
            ],
        );
        assert_eq!(seen, [vec![], vec![], vec![], vec![]]);
    }

    /// A server that never ends its frames cannot make core hold what they
    /// paint without bound: past the budget what is held goes out at once,
    /// in the order painted.
    #[test]
    fn past_its_budget_what_a_frame_painted_goes_out_at_once() {
        let mut gfx = RdpgfxHandler::new();
        // One 64 x 32 fill is 8,192 bytes; the second goes past.
        gfx.frame_held_budget = 10_000;
        let seen = painted_per_message(
            &mut gfx,
            &[
                start_frame(1),
                solid_fill(0, (1, 1, 1), &[(0, 0, 64, 32)]),
                solid_fill(0, (2, 2, 2), &[(0, 32, 64, 64)]),
                solid_fill(0, (3, 3, 3), &[(0, 0, 8, 8)]),
                end_frame(1),
            ],
        );
        assert_eq!(
            seen,
            [
                vec![],
                vec![],
                vec![(0, 0, 63, 31, 64, 32), (0, 32, 63, 63, 64, 32)],
                vec![],
                vec![(0, 0, 7, 7, 8, 8)],
            ]
        );
    }

    // MS-RDPEGFX 2.2.2.19 RDPGFX_CAPS_CONFIRM_PDU: no output, whatever its
    // length (the cache bound it sets has its own tests)

    #[test]
    fn caps_confirm_of_any_length_is_accepted_silently() {
        let mut gfx = RdpgfxHandler::new();
        for len in [0usize, 7, 8, 11, 12, 20] {
            let body = vec![0xAB; len];
            let (b, h, o) = gfx.dispatch_pdus(&pdu(CMDID_CAPS_CONFIRM, &body));
            assert!(b.is_empty() && h.is_empty() && o.is_empty());
        }
    }

    #[test]
    fn server_sent_caps_advertise_and_unknown_commands_are_ignored() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = pdu(CMDID_CAPS_ADVERTISE, &[0; 4]);
        stream.extend(pdu(0x0003, &[0; 4])); // DELETEENCODINGCONTEXT, not handled
        stream.extend(pdu(0x0014, &[0; 4])); // unassigned
        stream.extend(pdu(0xFFFF, &[0; 4]));
        stream.extend(end_frame(1)); // the stream keeps going after them
        let (_, _, out) = gfx.dispatch_pdus(&stream);
        assert_eq!(out.len(), 1);
    }

    // MS-RDPEGFX 2.2.1.5 RDPGFX_HEADER framing in `dispatch_pdus`

    #[test]
    fn a_pdu_length_below_the_header_size_stops_the_stream() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = end_frame(1);
        let mut bad = end_frame(2);
        bad[4..8].copy_from_slice(&7u32.to_le_bytes());
        stream.extend(bad);
        stream.extend(end_frame(3));
        let (_, _, out) = gfx.dispatch_pdus(&stream);
        assert_eq!(out, vec![build_frame_ack(1, 0, 1)]);
    }

    #[test]
    fn a_pdu_length_past_the_end_of_the_payload_stops_the_stream() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = end_frame(1);
        let mut bad = end_frame(2);
        bad[4..8].copy_from_slice(&13u32.to_le_bytes()); // one byte too long
        stream.extend(bad);
        let (_, _, out) = gfx.dispatch_pdus(&stream);
        assert_eq!(out, vec![build_frame_ack(1, 0, 1)]);
    }

    #[test]
    fn a_pdu_length_equal_to_the_header_dispatches_an_empty_body() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = pdu(CMDID_START_FRAME, &[]);
        stream.extend(pdu(CMDID_END_FRAME, &[])); // body too short: no ack
        stream.extend(end_frame(9));
        let (_, _, out) = gfx.dispatch_pdus(&stream);
        assert_eq!(out, vec![build_frame_ack(9, 0, 1)]);
    }

    #[test]
    fn trailing_bytes_shorter_than_a_header_are_ignored() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = end_frame(1);
        stream.extend_from_slice(&[0x0C, 0x00, 0x00, 0x00, 0x0C, 0x00, 0x00]);
        let (_, _, out) = gfx.dispatch_pdus(&stream);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn the_header_flags_field_is_ignored() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = end_frame(1);
        stream[2..4].copy_from_slice(&0xFFFFu16.to_le_bytes());
        let (_, _, out) = gfx.dispatch_pdus(&stream);
        assert_eq!(out, vec![build_frame_ack(1, 0, 1)]);
    }

    #[test]
    fn an_empty_payload_dispatches_nothing() {
        let mut gfx = RdpgfxHandler::new();
        let (b, h, o) = gfx.dispatch_pdus(&[]);
        assert!(b.is_empty() && h.is_empty() && o.is_empty());
    }

    // `process`: ZGFX in front of the dispatcher

    #[test]
    fn process_returns_nothing_for_empty_input_and_refuses_undecodable_input() {
        let mut gfx = RdpgfxHandler::new();
        let (b, h, o, size) = gfx.process(&[]).unwrap();
        assert!(b.is_empty() && h.is_empty() && o.is_empty());
        assert_eq!(size, None);
        // A payload ZGFX cannot read whole loses the stream (DEC-REQ-004).
        for input in [&[0xE0][..], &[0xE1, 0, 0, 0, 0, 0][..]] {
            let mut gfx = RdpgfxHandler::new();
            let Err(RdpError::Protocol(text)) = gfx.process(input) else {
                panic!("{input:?} was taken");
            };
            assert!(
                text.starts_with(crate::protocol::zgfx::STREAM_LOST),
                "{text}"
            );
        }
    }

    #[test]
    fn process_decompresses_a_raw_segment_and_acks_the_frame() {
        let mut gfx = RdpgfxHandler::new();
        let (_, _, out, size) = gfx.process(&zgfx_raw(&end_frame(4))).unwrap();
        assert_eq!(out, vec![build_frame_ack(4, 0, 1)]);
        assert_eq!(size, None);
    }

    #[test]
    fn process_refuses_a_bare_pdu_without_a_zgfx_descriptor() {
        // CH-37: a bare PDU (END_FRAME's cmdId low byte 0x0C as the
        // "descriptor") used to pass through ZGFX and dispatch; 2.2.5.1
        // allows only 0xE0 and 0xE1, so it is refused.
        let mut gfx = RdpgfxHandler::new();
        assert!(gfx.process(&end_frame(1)).is_err());
        // Nothing after it is dispatched either: the stream is lost.
        assert!(gfx.process(&zgfx_raw(&end_frame(1))).is_err());
        let mut gfx = RdpgfxHandler::new();
        let (_, _, out, _) = gfx.process(&zgfx_raw(&end_frame(1))).unwrap();
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn process_reports_a_reset_once() {
        let mut gfx = RdpgfxHandler::new();
        let (_, _, _, reset) = gfx.process(&zgfx_raw(&reset_graphics(800, 600))).unwrap();
        assert_eq!(reset.map(|r| (r.width, r.height)), Some((800, 600)));
        let (_, _, _, reset) = gfx.process(&zgfx_raw(&end_frame(1))).unwrap();
        assert_eq!(reset, None);
    }

    /// RDPGFX_RESET_GRAPHICS_PDU with the given TS_MONITOR_DEFs (inclusive
    /// bounds and flags), padded to the 340 bytes 2.2.2.14 fixes.
    fn reset_graphics_with(w: u32, h: u32, monitors: &[[i32; 5]]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&w.to_le_bytes());
        b.extend_from_slice(&h.to_le_bytes());
        b.extend_from_slice(&(monitors.len() as u32).to_le_bytes());
        for m in monitors {
            m.iter().for_each(|v| b.extend_from_slice(&v.to_le_bytes()));
        }
        b.resize(340 - GFX_HEADER_SIZE, 0);
        pdu(CMDID_RESET_GRAPHICS, &b)
    }

    #[test]
    fn a_two_monitor_reset_says_where_each_monitor_is() {
        // grd's answer to the spike's layout (docs/design/2026-09-23-multi-monitor.md).
        let mut gfx = RdpgfxHandler::new();
        let wire = reset_graphics_with(
            4520,
            1600,
            &[[0, 0, 2599, 1599, 1], [2600, 0, 4519, 1079, 0]],
        );
        let (_, _, _, reset) = gfx.process(&zgfx_raw(&wire)).unwrap();
        let at = |left, width, height, primary| MonitorArea {
            left,
            top: 0,
            width,
            height,
            primary,
        };
        assert_eq!(
            reset,
            Some(GraphicsReset {
                width: 4520,
                height: 1600,
                monitors: vec![at(0, 2600, 1600, true), at(2600, 1920, 1080, false)],
            })
        );
    }

    #[test]
    fn a_monitor_list_the_spec_forbids_still_resets_the_size() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 8, 8));
        let backwards = reset_graphics_with(1024, 768, &[[10, 0, 9, 9, 1]]);
        let (_, _, _, reset) = gfx.process(&zgfx_raw(&backwards)).unwrap();
        assert!(gfx.surfaces.is_empty());
        assert_eq!(
            reset,
            Some(GraphicsReset {
                width: 1024,
                height: 768,
                monitors: vec![],
            })
        );
    }

    // MS-RDPEGFX 2.2.2.14 RDPGFX_RESET_GRAPHICS_PDU

    #[test]
    fn reset_graphics_clears_surfaces_and_keeps_the_frame_counter() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(end_frame(1));
        gfx.dispatch_pdus(&stream);
        assert_eq!(gfx.surfaces.len(), 1);

        gfx.dispatch_pdus(&reset_graphics(1024, 768));
        assert!(gfx.surfaces.is_empty());
        // totalFramesDecoded counts "since the connection was initiated"
        // (MS-RDPEGFX 2.2.2.13), so a reset leaves it be; zeroed, it went
        // backwards mid-connection (audit 2026-10-22).
        assert_eq!(gfx.frames_decoded, 1);
        assert_eq!(
            gfx.last_reset.as_ref().map(|r| (r.width, r.height)),
            Some((1024, 768))
        );
    }

    #[test]
    fn reset_graphics_at_the_spec_limit_is_taken() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 8, 8));
        gfx.dispatch_pdus(&reset_graphics(32_766, 32_766));
        assert!(gfx.surfaces.is_empty());
        assert_eq!(
            gfx.last_reset.as_ref().map(|r| (r.width, r.height)),
            Some((32_766, 32_766))
        );
    }

    /// 2.2.2.14 caps both sides at 32766. A size past it is a malformed PDU,
    /// ignored whole like one too short to hold its size: the surfaces stay
    /// and no Resize is made. 32767 fits a u16, so it once got through.
    #[test]
    fn reset_graphics_past_the_spec_limit_is_ignored_whole() {
        for (w, h) in [
            (32_767, 600),
            (800, 32_767),
            (70_000, 600),
            (u32::MAX, u32::MAX),
        ] {
            let mut gfx = RdpgfxHandler::new();
            gfx.dispatch_pdus(&create_surface(1, 8, 8));
            gfx.frames_decoded = 3;
            gfx.dispatch_pdus(&reset_graphics(w, h));
            assert_eq!(gfx.surfaces.len(), 1, "{w}x{h}");
            assert_eq!(gfx.frames_decoded, 3, "{w}x{h}");
            assert_eq!(gfx.last_reset, None, "{w}x{h}");
        }
    }

    #[test]
    fn reset_graphics_shorter_than_its_size_fields_is_ignored() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 8, 8));
        gfx.dispatch_pdus(&pdu(CMDID_RESET_GRAPHICS, &[0; 7]));
        assert_eq!(gfx.surfaces.len(), 1);
    }

    #[test]
    fn reset_graphics_does_not_evict_the_bitmap_cache() {
        let mut gfx = RdpgfxHandler::new();
        assert!(gfx.cache.store(3, 1, 1, || Some(vec![0; 4])).is_ok());
        gfx.dispatch_pdus(&reset_graphics(1, 1));
        assert!(gfx.cache.contains_key(&3), "cache survives a reset");
    }

    // ── fuzz-style: the dispatcher must return for any input ─────────────────

    /// Every command the dispatcher knows, for structural mutation.
    const KNOWN_CMDS: [u16; 22] = [
        CMDID_WIRE_TO_SURFACE_1,
        CMDID_WIRE_TO_SURFACE_2,
        CMDID_SOLID_FILL,
        CMDID_SURFACE_TO_SURFACE,
        CMDID_SURFACE_TO_CACHE,
        CMDID_CACHE_TO_SURFACE,
        CMDID_EVICT_CACHE_ENTRY,
        CMDID_CREATE_SURFACE,
        CMDID_DELETE_SURFACE,
        CMDID_START_FRAME,
        CMDID_END_FRAME,
        CMDID_FRAME_ACKNOWLEDGE,
        CMDID_RESET_GRAPHICS,
        CMDID_MAP_SURFACE_TO_OUTPUT,
        CMDID_CACHE_IMPORT_OFFER,
        CMDID_CACHE_IMPORT_REPLY,
        CMDID_CAPS_ADVERTISE,
        CMDID_CAPS_CONFIRM,
        CMDID_MAP_SURFACE_TO_SCALED_OUTPUT,
        CMDID_MAP_SURFACE_TO_SCALED_WINDOW,
        CMDID_QOE_FRAME_ACKNOWLEDGE,
        CMDID_MAP_SURFACE_TO_WINDOW,
    ];

    /// A stream exercising every handled command against two small surfaces.
    fn full_valid_stream() -> Vec<u8> {
        let mut s = pdu(CMDID_CAPS_CONFIRM, &le16(&[0x0004, 0x0008, 4, 0, 0x12, 0]));
        s.extend(reset_graphics(64, 32));
        s.extend(create_surface(1, 16, 8));
        s.extend(create_surface(2, 16, 8));
        s.extend(map_surface(1, 0, 0));
        s.extend(start_frame(1));
        s.extend(wts1_uncompressed(1, (0, 0, 4, 4), 0x11));
        s.extend(wts2_uncompressed(2, 0x22));
        s.extend(solid_fill(1, (1, 2, 3), &[(2, 2, 6, 6)]));
        s.extend(surface_to_cache(1, 5, (0, 0, 4, 4)));
        s.extend(cache_to_surface(5, 2, &[(4, 4)]));
        s.extend(surface_to_surface(2, 1, (0, 0, 8, 8), (8, 0)));
        s.extend(evict_cache_entry(5));
        s.extend(avc420_wts1(1, (0, 0, 16, 8)));
        s.extend(pdu(CMDID_MAP_SURFACE_TO_SCALED_OUTPUT, &{
            let mut b = le16(&[2, 0]);
            b.extend_from_slice(&[0; 16]);
            b
        }));
        s.extend(pdu(
            CMDID_MAP_SURFACE_TO_WINDOW,
            &le16(&[1, 0, 0, 0, 0, 0, 0, 0, 0]),
        ));
        s.extend(pdu(CMDID_CACHE_IMPORT_OFFER, &[0, 0]));
        s.extend(end_frame(1));
        s.extend(pdu(CMDID_DELETE_SURFACE, &le16(&[2])));
        s
    }

    pub(crate) fn wts1_uncompressed(surface: u16, rect: (u16, u16, u16, u16), fill: u8) -> Vec<u8> {
        let (w, h) = (rect.2 - rect.0, rect.3 - rect.1);
        let pixels = vec![fill; w as usize * h as usize * 4];
        wts1(surface, CODEC_UNCOMPRESSED, rect, &pixels)
    }

    fn wts2_uncompressed(surface: u16, fill: u8) -> Vec<u8> {
        // WTS2 has no rect: the payload covers the whole surface, 16x8 here.
        let pixels = vec![fill; 16 * 8 * 4];
        let mut b = le16(&[surface, CODEC_UNCOMPRESSED]);
        b.extend_from_slice(&0u32.to_le_bytes()); // codecContextId
        b.push(0x20);
        b.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
        b.extend_from_slice(&pixels);
        pdu(CMDID_WIRE_TO_SURFACE_2, &b)
    }

    fn solid_fill(surface: u16, rgb: (u8, u8, u8), rects: &[(u16, u16, u16, u16)]) -> Vec<u8> {
        let mut b = surface.to_le_bytes().to_vec();
        b.extend_from_slice(&[rgb.2, rgb.1, rgb.0, 0xFF]); // B, G, R, XA
        b.extend_from_slice(&(rects.len() as u16).to_le_bytes());
        for r in rects {
            b.extend(le16(&[r.0, r.1, r.2, r.3]));
        }
        pdu(CMDID_SOLID_FILL, &b)
    }

    fn surface_to_cache(surface: u16, slot: u16, rect: (u16, u16, u16, u16)) -> Vec<u8> {
        let mut b = surface.to_le_bytes().to_vec();
        b.extend_from_slice(&[0; 8]); // cacheKey
        b.extend(le16(&[slot, rect.0, rect.1, rect.2, rect.3]));
        pdu(CMDID_SURFACE_TO_CACHE, &b)
    }

    fn cache_to_surface(slot: u16, surface: u16, points: &[(u16, u16)]) -> Vec<u8> {
        let mut b = le16(&[slot, surface, points.len() as u16]);
        for p in points {
            b.extend(le16(&[p.0, p.1]));
        }
        pdu(CMDID_CACHE_TO_SURFACE, &b)
    }

    fn evict_cache_entry(slot: u16) -> Vec<u8> {
        pdu(CMDID_EVICT_CACHE_ENTRY, &slot.to_le_bytes())
    }

    /// Byte offsets of every PDU header in a stream built from valid PDUs.
    fn pdu_offsets(stream: &[u8]) -> Vec<usize> {
        let mut offsets = Vec::new();
        let mut off = 0;
        while off + GFX_HEADER_SIZE <= stream.len() {
            offsets.push(off);
            let len = u32::from_le_bytes(stream[off + 4..off + 8].try_into().unwrap()) as usize;
            off += len;
        }
        offsets
    }

    #[test]
    fn the_full_valid_stream_exercises_every_handler() {
        let mut gfx = RdpgfxHandler::new();
        let (bitmaps, nals, out) = gfx.dispatch_pdus(&full_valid_stream());
        assert_eq!(nals.len(), 1);
        assert_eq!(out.len(), 1, "the frame ack");
        // WTS1, solid fill, cache-to-surface (unmapped surface 2: none),
        // surface-to-surface onto the mapped surface 1
        assert_eq!(bitmaps.len(), 3);
        assert_eq!(gfx.surfaces.len(), 1);
        assert!(gfx.cache.is_empty());
    }

    #[test]
    fn truncating_the_valid_stream_at_every_offset_never_panics() {
        let stream = full_valid_stream();
        for cut in 0..=stream.len() {
            let mut gfx = RdpgfxHandler::new();
            let (bitmaps, nals, out) = gfx.dispatch_pdus(&stream[..cut]);
            assert!(
                bitmaps.len() <= 3 && nals.len() <= 1 && out.len() <= 1,
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn every_pdu_length_off_by_one_never_panics() {
        let stream = full_valid_stream();
        for off in pdu_offsets(&stream) {
            for delta in [-1i64, 1] {
                let mut mutated = stream.clone();
                let len = u32::from_le_bytes(stream[off + 4..off + 8].try_into().unwrap());
                let new_len = (i64::from(len) + delta) as u32;
                mutated[off + 4..off + 8].copy_from_slice(&new_len.to_le_bytes());
                let mut gfx = RdpgfxHandler::new();
                gfx.dispatch_pdus(&mutated);
            }
        }
    }

    #[test]
    fn every_header_field_at_its_maximum_never_panics() {
        let stream = full_valid_stream();
        for off in pdu_offsets(&stream) {
            for (range, max) in [
                (0..2, &[0xFF; 2][..]),
                (2..4, &[0xFF; 2]),
                (4..8, &[0xFF; 4]),
            ] {
                let mut mutated = stream.clone();
                mutated[off + range.start..off + range.end].copy_from_slice(max);
                let mut gfx = RdpgfxHandler::new();
                gfx.dispatch_pdus(&mutated);
            }
        }
    }

    #[test]
    fn every_body_byte_flipped_never_panics() {
        // One flip per body byte across the whole stream.
        let stream = full_valid_stream();
        for i in 0..stream.len() {
            let mut mutated = stream.clone();
            mutated[i] ^= 0xFF;
            let mut gfx = RdpgfxHandler::new();
            gfx.dispatch_pdus(&mutated);
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(512))]

        /// Either side past 32766 (2.2.2.14) leaves everything as it was;
        /// both within it is a reset that reports the size.
        #[test]
        fn reset_graphics_is_taken_exactly_within_the_spec_limit(
            w in proptest::prop_oneof![0u32..=32_766, 32_767u32..=u32::MAX],
            h in proptest::prop_oneof![0u32..=32_766, 32_767u32..=u32::MAX],
        ) {
            let mut gfx = RdpgfxHandler::new();
            gfx.dispatch_pdus(&create_surface(1, 8, 8));
            gfx.dispatch_pdus(&reset_graphics(w, h));
            let size = gfx.last_reset.as_ref().map(|r| (u32::from(r.width), u32::from(r.height)));
            if w <= 32_766 && h <= 32_766 {
                proptest::prop_assert!(gfx.surfaces.is_empty());
                proptest::prop_assert_eq!(size, Some((w, h)));
            } else {
                proptest::prop_assert_eq!(gfx.surfaces.len(), 1);
                proptest::prop_assert_eq!(size, None);
            }
        }

        #[test]
        fn dispatch_returns_on_arbitrary_bytes(
            data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512)
        ) {
            let mut gfx = RdpgfxHandler::new();
            let (bitmaps, nals, out) = gfx.dispatch_pdus(&data);
            // at most one output per 8-byte header
            let max_pdus = data.len() / GFX_HEADER_SIZE;
            proptest::prop_assert!(out.len() <= max_pdus);
            proptest::prop_assert!(nals.len() <= max_pdus);
            proptest::prop_assert!(bitmaps.len() <= max_pdus * 2);
        }

        #[test]
        fn dispatch_returns_on_arbitrary_bodies_for_every_known_command(
            cmd_idx in 0usize..KNOWN_CMDS.len(),
            mut body in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..300),
            cached_slot in proptest::prelude::any::<bool>(),
        ) {
            let cmd = KNOWN_CMDS[cmd_idx];
            let mut gfx = RdpgfxHandler::new();
            let mut setup = create_surface(0, 16, 16);
            setup.extend(map_surface(0, 0, 0));
            setup.extend(create_surface(1, 16, 16));
            // Slot 1: the cache refuses slot 0 (3.3.1.4), and with nothing
            // cached CACHE_TO_SURFACE's blit was never reached (CH-56).
            setup.extend(surface_to_cache(0, 1, (0, 0, 4, 4)));
            gfx.dispatch_pdus(&setup);
            proptest::prop_assert!(gfx.cache.contains_key(&1));
            // Half the replays name the slot the setup filled, so the blit
            // runs with arbitrary destination points.
            if cmd == CMDID_CACHE_TO_SURFACE && cached_slot && body.len() >= 2 {
                body[..2].copy_from_slice(&1u16.to_le_bytes());
            }
            gfx.dispatch_pdus(&pdu(cmd, &body));
        }

        #[test]
        fn process_returns_on_arbitrary_bytes(
            data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..256)
        ) {
            // The descriptor byte is pinned to the raw segment form so the
            // dispatcher sees exactly these bytes, budget-sized commands and all.
            let raw = zgfx_raw(&data);
            let mut gfx = RdpgfxHandler::new();
            let (_, _, _, _) = gfx.process(&raw).unwrap();
        }
    }

    #[test]
    fn rdpgfx_create_surface_rejects_oversized_surface() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 65535, 65535));
        assert!(
            gfx.surfaces.is_empty(),
            "a 16 GiB surface must be rejected, not allocated"
        );
    }

    #[test]
    fn create_surface_with_arbitrary_bodies_never_allocates_unbounded() {
        let mut gfx = RdpgfxHandler::new();
        for (w, h) in [(65535u16, 65535u16), (65535, 1), (1, 65535), (32768, 32768)] {
            gfx.dispatch_pdus(&create_surface(1, w, h));
        }
        // 65535x1 and 1x65535 are 256 KiB each and must still be honoured; only
        // the two that blow the budget are dropped.
        let s = surface(&gfx, 1);
        assert_eq!((s.width, s.height), (1, 65535));
        assert_eq!(s.bytes(), 65535 * 4);
    }

    #[test]
    fn one_message_writes_at_most_sixteen_lines_of_a_kind() {
        // BUG-006 (audit 2026-10-22): a message of a thousand refused
        // CREATE_SURFACEs wrote a thousand warnings and a thousand debug
        // steps. Now each kind writes its first 16 and then one line
        // counting the rest, at its own level, and the next message starts
        // over.
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let message: Vec<u8> = (0..1000u16)
            .flat_map(|id| create_surface(id, 65535, 65535))
            .collect();
        for round in 0..2 {
            gfx.dispatch_pdus(&message);
            let lines = crate::test_log::records_above_trace();
            let count = |level: log::Level, says: &str| {
                lines
                    .iter()
                    .filter(|(l, text)| *l == level && text.contains(says))
                    .count()
            };
            assert_eq!(count(log::Level::Warn, "rejected"), 16, "round {round}");
            assert_eq!(
                count(log::Level::Debug, "] CREATE_SURFACE id="),
                16,
                "round {round}"
            );
            assert_eq!(
                count(log::Level::Warn, "984 more"),
                1,
                "round {round}: {lines:?}"
            );
            assert_eq!(
                count(log::Level::Debug, "984 more"),
                1,
                "round {round}: {lines:?}"
            );
            assert_eq!(lines.len(), 34, "round {round}: {lines:?}");
            crate::test_log::install();
        }
    }

    #[test]
    fn create_surface_over_budget_leaves_the_existing_surface_untouched() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 4, 4));
        gfx.dispatch_pdus(&create_surface(1, 65535, 65535));
        let s = surface(&gfx, 1);
        assert_eq!((s.width, s.height), (4, 4));
        assert_eq!(s.bytes(), 64);
    }

    #[test]
    fn surfaces_share_one_budget_that_four_8192_monitors_fit() {
        // CH-4: one surface was bounded, their number was not. Four
        // 8192x8192 monitors fill MAX_SURFACE_BYTES exactly; a fifth is
        // refused, and the ones held are left alone.
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        for id in 1..=4 {
            gfx.dispatch_pdus(&create_surface(id, 8192, 8192));
        }
        assert_eq!(gfx.surfaces.len(), 4);
        assert_eq!(gfx.surface_bytes, MAX_SURFACE_BYTES);
        assert!(crate::test_log::records_above_trace()
            .iter()
            .all(|(level, _)| *level > log::Level::Warn));
        gfx.dispatch_pdus(&create_surface(5, 1, 1));
        assert!(!gfx.surfaces.contains_key(&5));
        assert_eq!(gfx.surface_bytes, MAX_SURFACE_BYTES);
        let warned = crate::test_log::records_above_trace();
        assert!(
            warned
                .iter()
                .any(|(level, text)| *level == log::Level::Warn && text.contains("id=5")),
            "{warned:?}"
        );
    }

    #[test]
    fn the_surface_budget_counts_a_replaced_id_net_and_frees_on_delete_and_reset() {
        let mut gfx = RdpgfxHandler::new();
        for id in 1..=4 {
            gfx.dispatch_pdus(&create_surface(id, 8192, 8192));
        }
        // Replacing a full-size surface with another costs nothing more.
        gfx.dispatch_pdus(&create_surface(4, 8192, 8192));
        assert_eq!(surface(&gfx, 4).bytes(), MAX_PIXEL_BUFFER_BYTES);
        gfx.dispatch_pdus(&create_surface(4, 2, 2));
        assert_eq!(gfx.surface_bytes, 3 * MAX_PIXEL_BUFFER_BYTES + 16);
        gfx.dispatch_pdus(&pdu(CMDID_DELETE_SURFACE, &3u16.to_le_bytes()));
        assert_eq!(gfx.surface_bytes, 2 * MAX_PIXEL_BUFFER_BYTES + 16);
        gfx.dispatch_pdus(&create_surface(5, 8192, 8192));
        gfx.dispatch_pdus(&create_surface(6, 8192, 8192));
        assert!(gfx.surfaces.contains_key(&5) && !gfx.surfaces.contains_key(&6));
        gfx.dispatch_pdus(&reset_graphics(64, 64));
        assert_eq!(gfx.surface_bytes, 0);
        gfx.dispatch_pdus(&create_surface(6, 8192, 8192));
        assert!(gfx.surfaces.contains_key(&6));
    }

    /// R1-65 (release review 2026-11-06): the surfaces were held to their
    /// bytes alone, and one of 0x0 costs none, so a server could make all
    /// 65,536, and every fill or copy command walked them
    /// (`pictures_cover`). At most `MAX_SURFACES` are kept: one more is
    /// refused with a warning, a replaced id is the same surface again, and
    /// a delete makes room for one, a reset for all.
    #[test]
    fn at_most_max_surfaces_are_kept() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let past = u16::try_from(MAX_SURFACES).unwrap();
        let message: Vec<u8> = (0..=past).flat_map(|id| create_surface(id, 0, 0)).collect();
        gfx.dispatch_pdus(&message);
        assert_eq!(gfx.surfaces.len(), MAX_SURFACES);
        assert!(!gfx.surfaces.contains_key(&past), "one past the bound");
        let warned = crate::test_log::records_above_trace();
        let refusal = format!(
            "[rdpgfx] CREATE_SURFACE id={past} 0x0 rejected, {MAX_SURFACES} surfaces are \
             held already"
        );
        assert!(
            warned
                .iter()
                .any(|(level, text)| *level == log::Level::Warn && *text == refusal),
            "{warned:?}"
        );

        gfx.dispatch_pdus(&create_surface(7, 4, 4));
        assert_eq!(surface(&gfx, 7).width, 4, "a replaced id at the bound");
        gfx.dispatch_pdus(&pdu(CMDID_DELETE_SURFACE, &3u16.to_le_bytes()));
        gfx.dispatch_pdus(&create_surface(past, 0, 0));
        assert!(gfx.surfaces.contains_key(&past), "the deleted one's room");
        gfx.dispatch_pdus(&create_surface(past + 1, 0, 0));
        assert_eq!(gfx.surfaces.len(), MAX_SURFACES);
        gfx.dispatch_pdus(&reset_graphics(64, 64));
        gfx.dispatch_pdus(&create_surface(past + 1, 0, 0));
        assert_eq!(gfx.surfaces.len(), 1, "a reset makes room for all");
    }

    /// The lines at `level` written since `test_log::install` that contain
    /// `says`.
    fn lines_saying(level: log::Level, says: &str) -> Vec<String> {
        crate::test_log::records()
            .into_iter()
            .filter(|(l, text)| *l == level && text.contains(says))
            .map(|(_, text)| text)
            .collect()
    }

    /// Q1-04 (release review 2026-11-06): R1-65's count refusal and CH-4's
    /// byte refusal write under the message's line bound (BUG-006), as the
    /// pixel budget's does: 40 creates of one message past either bound
    /// write 16 refusals and one line counting the other 24, and the next
    /// message starts over. Nothing tested it: written with a bare
    /// `log::warn!`, the count refusal of a 1 MB message of 65,536 creates
    /// would write 65,280 warnings.
    #[test]
    fn the_surface_refusals_of_one_message_are_held_to_its_line_bound() {
        let counted = "[rdpgfx] 24 more CREATE_SURFACE refused lines in this message, not written";
        let past = u16::try_from(MAX_SURFACES).unwrap();

        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let message: Vec<u8> = (0..past + 40)
            .flat_map(|id| create_surface(id, 0, 0))
            .collect();
        gfx.dispatch_pdus(&message);
        assert_eq!(gfx.surfaces.len(), MAX_SURFACES);
        let refused = lines_saying(log::Level::Warn, "surfaces are held already");
        assert_eq!(refused.len(), 16, "{refused:?}");
        assert_eq!(
            lines_saying(log::Level::Warn, "lines in this message"),
            [counted]
        );
        // The next message writes its own 16 again.
        crate::test_log::install();
        let next: Vec<u8> = (past + 40..past + 60)
            .flat_map(|id| create_surface(id, 0, 0))
            .collect();
        gfx.dispatch_pdus(&next);
        assert_eq!(
            lines_saying(log::Level::Warn, "surfaces are held already").len(),
            16
        );
        assert_eq!(
            lines_saying(log::Level::Warn, "lines in this message"),
            ["[rdpgfx] 4 more CREATE_SURFACE refused lines in this message, not written"]
        );

        // Four 8192x8192 surfaces fill MAX_SURFACE_BYTES; 40 more of 1x1 in
        // the same message are refused for their bytes, under the same bound.
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let message: Vec<u8> = (1..=4)
            .flat_map(|id| create_surface(id, 8192, 8192))
            .chain((5..45).flat_map(|id| create_surface(id, 1, 1)))
            .collect();
        gfx.dispatch_pdus(&message);
        assert_eq!(gfx.surfaces.len(), 4);
        let refused = lines_saying(log::Level::Warn, "bytes together");
        assert_eq!(refused.len(), 16, "{refused:?}");
        assert_eq!(
            lines_saying(log::Level::Warn, "lines in this message"),
            [counted]
        );
    }

    #[test]
    fn pixel_buffer_size_is_checked_and_capped() {
        assert_eq!(pixel_buffer_size(1920, 1080, 4), Some(1920 * 1080 * 4));
        assert_eq!(pixel_buffer_size(7680, 4320, 4), Some(7680 * 4320 * 4));
        assert_eq!(
            pixel_buffer_size(8192, 8192, 4),
            Some(MAX_PIXEL_BUFFER_BYTES)
        );
        assert_eq!(pixel_buffer_size(8192, 8193, 4), None);
        assert_eq!(pixel_buffer_size(65535, 65535, 4), None);
        assert_eq!(pixel_buffer_size(0, 65535, 4), Some(0));
        assert_eq!(pixel_buffer_size(usize::MAX, 2, 1), None);
        assert_eq!(pixel_buffer_size(usize::MAX, 1, 2), None);
    }

    // ── characterization: surface commands ───────────────────────────────────

    fn surface(gfx: &RdpgfxHandler, id: u16) -> &Surface {
        gfx.surfaces.get(&id).expect("surface exists")
    }

    /// Pixel (x, y) of a surface as [B, G, R, A].
    fn px(s: &Surface, x: usize, y: usize) -> [u8; 4] {
        let off = (y * s.width as usize + x) * 4;
        s.data[off..off + 4].try_into().unwrap()
    }

    /// Rewrite a PDU's pduLength to its actual size after truncating it.
    fn fix_len(pdu: &mut [u8]) {
        let len = pdu.len() as u32;
        pdu[4..8].copy_from_slice(&len.to_le_bytes());
    }

    pub(crate) fn rect_of(b: &Bitmap) -> (i32, i32, i32, i32, i32, i32) {
        (
            b.dest_left,
            b.dest_top,
            b.dest_right,
            b.dest_bottom,
            b.width,
            b.height,
        )
    }

    // MS-RDPEGFX 2.2.2.9 RDPGFX_CREATE_SURFACE_PDU

    #[test]
    fn create_surface_records_its_size_and_allocates_nothing_until_written() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(7, 5, 3));
        let s = surface(&gfx, 7);
        assert_eq!((s.width, s.height), (5, 3));
        assert_eq!(s.bytes(), 5 * 3 * 4);
        assert_eq!(s.data.capacity(), 0, "nothing written, nothing allocated");
        assert!(!s.mapped && s.pixels_held);
        assert_eq!((s.output_x, s.output_y), (0, 0));
        assert_eq!(
            gfx.surface_bytes,
            5 * 3 * 4,
            "the budget counts the size all the same"
        );
        // The first write allocates the whole buffer, zero but for what it
        // wrote: the black the surface held until then.
        gfx.dispatch_pdus(&solid_fill(7, (1, 2, 3), &[(1, 1, 2, 2)]));
        let s = surface(&gfx, 7);
        assert_eq!(s.data.len(), 5 * 3 * 4);
        assert_eq!(px(s, 0, 0), [0, 0, 0, 0]);
        assert_eq!(px(s, 1, 1), [3, 2, 1, 0xFF]);
    }

    #[test]
    fn an_h264_surface_never_allocates_its_pixels() {
        // gnome-remote-desktop's shape: every picture into the unmapped
        // render surface, then a copy onto the mapped one. Neither buffer is
        // ever written, so neither is made; the budget counts both.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 64, 64);
        stream.extend(create_surface(0, 64, 48));
        stream.extend(map_surface(0, 0, 0));
        stream.extend(start_frame(1));
        stream.extend(avc420_wts1(1, (0, 0, 64, 64)));
        stream.extend(surface_to_surface(1, 0, (0, 0, 64, 48), (0, 0)));
        stream.extend(end_frame(1));
        let (bitmaps, nals, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(nals.len(), 1);
        assert!(
            bitmaps.is_empty(),
            "a copy out of pixels core does not hold draws nothing"
        );
        assert_eq!(surface(&gfx, 1).data.capacity(), 0);
        assert_eq!(surface(&gfx, 0).data.capacity(), 0);
        assert_eq!(gfx.surface_bytes, 64 * 64 * 4 + 64 * 48 * 4);
    }

    #[test]
    fn a_copy_out_of_a_fresh_surface_is_the_black_it_holds() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 2, 2);
        stream.extend(create_surface(2, 2, 2));
        stream.extend(map_surface(2, 0, 0));
        stream.extend(surface_to_surface(1, 2, (0, 0, 2, 2), (0, 0)));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 1);
        assert_eq!(bitmaps[0].data, [0u8; 16]);
        assert_eq!(
            surface(&gfx, 1).data.capacity(),
            0,
            "a read allocates nothing"
        );
        assert_eq!(
            surface(&gfx, 2).data.len(),
            16,
            "the destination was written"
        );
    }

    #[test]
    fn create_surface_shorter_than_its_header_is_ignored() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&pdu(CMDID_CREATE_SURFACE, &[1, 0, 4, 0, 4, 0]));
        assert!(gfx.surfaces.is_empty());
    }

    #[test]
    fn create_surface_with_an_existing_id_replaces_it() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(map_surface(1, 9, 9));
        stream.extend(solid_fill(1, (1, 1, 1), &[(0, 0, 4, 4)]));
        stream.extend(create_surface(1, 2, 2));
        gfx.dispatch_pdus(&stream);
        let s = surface(&gfx, 1);
        assert_eq!((s.width, s.height), (2, 2));
        assert!(!s.mapped, "the replacement starts unmapped");
        assert_eq!(s.data.capacity(), 0, "the replacement holds nothing yet");
    }

    #[test]
    fn a_zero_sized_surface_is_created_with_an_empty_buffer() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 0, 8));
        assert!(surface(&gfx, 1).data.is_empty());
    }

    // MS-RDPEGFX 2.2.2.10 RDPGFX_DELETE_SURFACE_PDU

    #[test]
    fn delete_surface_removes_it_and_tolerates_unknown_ids_and_short_bodies() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 4, 4));
        gfx.dispatch_pdus(&pdu(CMDID_DELETE_SURFACE, &[1]));
        assert_eq!(gfx.surfaces.len(), 1, "one byte is not a surface id");
        gfx.dispatch_pdus(&pdu(CMDID_DELETE_SURFACE, &le16(&[2])));
        assert_eq!(gfx.surfaces.len(), 1);
        gfx.dispatch_pdus(&pdu(CMDID_DELETE_SURFACE, &le16(&[1])));
        assert!(gfx.surfaces.is_empty());
    }

    // MS-RDPEGFX 2.2.2.15 RDPGFX_MAP_SURFACE_TO_OUTPUT_PDU, the scaled output
    // form (2.2.2.22) and the window forms (2.2.2.20, 2.2.2.23)

    #[test]
    fn map_surface_to_output_records_the_origin_and_marks_it_mapped() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(map_surface(1, 100, 200));
        gfx.dispatch_pdus(&stream);
        let s = surface(&gfx, 1);
        assert!(s.mapped);
        assert_eq!((s.output_x, s.output_y), (100, 200));
    }

    #[test]
    fn map_surface_to_output_ignores_short_bodies_and_unknown_surfaces() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 4, 4));
        let mut short = map_surface(1, 5, 5);
        short.truncate(short.len() - 1);
        fix_len(&mut short);
        gfx.dispatch_pdus(&short);
        assert!(!surface(&gfx, 1).mapped);
        gfx.dispatch_pdus(&map_surface(2, 5, 5));
        assert!(!surface(&gfx, 1).mapped);
        assert_eq!(gfx.surfaces.len(), 1, "mapping does not create surfaces");
    }

    /// outputOriginX/Y are UINT32 (MS-RDPEGFX 2.2.2.15) and the coordinate
    /// space below this point is i32, so an origin at or above 2^31 used to
    /// wrap into a negative one and map the surface off the desktop.
    #[test]
    fn map_surface_to_output_refuses_an_origin_past_the_coordinate_space() {
        for (ox, oy) in [
            (0x8000_0000u32, 0u32),
            (0, 0x8000_0000),
            (u32::MAX, u32::MAX),
        ] {
            let mut gfx = RdpgfxHandler::new();
            gfx.dispatch_pdus(&create_surface(1, 4, 4));
            gfx.dispatch_pdus(&map_surface(1, ox, oy));
            let s = surface(&gfx, 1);
            assert!(!s.mapped, "origin ({ox},{oy}) must not map the surface");
            assert_eq!((s.output_x, s.output_y), (0, 0));
        }
        // The largest origin that does fit is still honoured; drawing at a
        // point offset from it saturates, which the next test covers.
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 4, 4));
        gfx.dispatch_pdus(&map_surface(1, 0x7FFF_FFFF, 0x7FFF_FFFF));
        let s = surface(&gfx, 1);
        assert!(s.mapped);
        assert_eq!((s.output_x, s.output_y), (i32::MAX, i32::MAX));
    }

    /// Every command that draws into a mapped surface offsets a point by the
    /// surface's output origin, and the offset is a UINT16 wire field:
    /// destRect (MS-RDPEGFX 2.2.2.1), fillRects (2.2.2.4) and the destPts of
    /// 2.2.2.5 and 2.2.2.7. `output_x + offset` overflowed i32 for an origin
    /// the UINT32 check lets through, which panics in a debug build.
    #[test]
    fn a_point_offset_from_the_largest_origin_does_not_overflow_the_coordinate() {
        const MAX_ORIGIN: u32 = 0x7FFF_FFFF;
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(map_surface(1, MAX_ORIGIN, MAX_ORIGIN));
        stream.extend(create_surface(2, 4, 4));
        stream.extend(map_surface(2, MAX_ORIGIN, MAX_ORIGIN));
        // WIRE_TO_SURFACE_1 destRect, SOLID_FILL fillRect, SURFACE_TO_SURFACE
        // destPt and CACHE_TO_SURFACE destPt, each one pixel off the origin.
        stream.extend(wts1_uncompressed(1, (1, 1, 3, 3), 0xAA));
        stream.extend(solid_fill(1, (1, 2, 3), &[(1, 1, 3, 3)]));
        stream.extend(surface_to_surface(1, 2, (0, 0, 2, 2), (1, 1)));
        stream.extend(surface_to_cache(1, 5, (0, 0, 2, 2)));
        stream.extend(cache_to_surface(5, 2, &[(1, 1)]));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 4);
        for b in &bitmaps {
            assert_eq!(
                (b.dest_left, b.dest_top),
                (i32::MAX, i32::MAX),
                "the offset saturates at the edge of the coordinate space"
            );
        }
    }

    #[test]
    fn map_surface_to_scaled_output_maps_like_the_unscaled_form() {
        let cmd = CMDID_MAP_SURFACE_TO_SCALED_OUTPUT;
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 4, 4));
        let mut b = le16(&[1, 0]);
        b.extend_from_slice(&30u32.to_le_bytes());
        b.extend_from_slice(&40u32.to_le_bytes());
        b.extend_from_slice(&800u32.to_le_bytes()); // targetWidth
        b.extend_from_slice(&600u32.to_le_bytes()); // targetHeight
        gfx.dispatch_pdus(&pdu(cmd, &b[..19]));
        assert!(!surface(&gfx, 1).mapped, "19 bytes is too short");
        gfx.dispatch_pdus(&pdu(cmd, &b));
        let s = surface(&gfx, 1);
        assert!(s.mapped);
        assert_eq!((s.output_x, s.output_y), (30, 40));
    }

    #[test]
    fn map_surface_to_window_changes_nothing() {
        for cmd in [
            CMDID_MAP_SURFACE_TO_WINDOW,
            CMDID_MAP_SURFACE_TO_SCALED_WINDOW,
        ] {
            let mut gfx = RdpgfxHandler::new();
            gfx.dispatch_pdus(&create_surface(1, 4, 4));
            let mut b = le16(&[1]);
            b.extend_from_slice(&[0; 16]);
            gfx.dispatch_pdus(&pdu(cmd, &b));
            gfx.dispatch_pdus(&pdu(cmd, &[1]));
            let s = surface(&gfx, 1);
            assert!(!s.mapped);
            assert_eq!((s.output_x, s.output_y), (0, 0));
        }
    }

    // ── MS-RDPEGFX 2.2.1.5 cmdId table, 0x0015 to 0x0018 ─────────────────────
    //
    // The four command ids of sections 2.2.2.20 to 2.2.2.23, written as
    // literals so these tests pin the wire numbers rather than the crate's
    // own names for them. 0x0014 is not assigned by the table.
    const WIRE_MAPSURFACETOWINDOW: u16 = 0x0015; // 2.2.2.20
    const WIRE_QOEFRAMEACKNOWLEDGE: u16 = 0x0016; // 2.2.2.21
    const WIRE_MAPSURFACETOSCALEDOUTPUT: u16 = 0x0017; // 2.2.2.22
    const WIRE_MAPSURFACETOSCALEDWINDOW: u16 = 0x0018; // 2.2.2.23

    #[test]
    fn the_map_surface_command_ids_match_the_spec_table() {
        assert_eq!(CMDID_MAP_SURFACE_TO_WINDOW, WIRE_MAPSURFACETOWINDOW);
        assert_eq!(CMDID_QOE_FRAME_ACKNOWLEDGE, WIRE_QOEFRAMEACKNOWLEDGE);
        assert_eq!(
            CMDID_MAP_SURFACE_TO_SCALED_OUTPUT,
            WIRE_MAPSURFACETOSCALEDOUTPUT
        );
        assert_eq!(
            CMDID_MAP_SURFACE_TO_SCALED_WINDOW,
            WIRE_MAPSURFACETOSCALEDWINDOW
        );
    }

    /// RDPGFX_MAP_SURFACE_TO_WINDOW_PDU (2.2.2.20): surfaceId (2),
    /// windowId (8), mappedWidth (4), mappedHeight (4) — an 18-byte body.
    fn map_surface_to_window(id: u16, window_id: u64, w: u32, h: u32) -> Vec<u8> {
        let mut b = id.to_le_bytes().to_vec();
        b.extend_from_slice(&window_id.to_le_bytes());
        b.extend_from_slice(&w.to_le_bytes());
        b.extend_from_slice(&h.to_le_bytes());
        pdu(WIRE_MAPSURFACETOWINDOW, &b)
    }

    #[test]
    fn a_conforming_map_surface_to_window_is_read_as_that_pdu() {
        const WINDOW_ID: u64 = 0x1122_3344_5566_7788;
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 4, 4));
        let stream = map_surface_to_window(1, WINDOW_ID, 640, 480);
        assert_eq!(
            stream.len(),
            GFX_HEADER_SIZE + 18,
            "2.2.2.20 body is surfaceId + windowId + mappedWidth + mappedHeight"
        );
        gfx.dispatch_pdus(&stream);

        let line = crate::test_log::records()
            .into_iter()
            .map(|(_, m)| m)
            .find(|m| m.contains("MAP_SURFACE_TO_WINDOW"))
            .unwrap_or_else(|| "<no MAP_SURFACE_TO_WINDOW record>".to_string());
        assert!(
            line.contains(&format!("windowId={WINDOW_ID}")),
            "the 8-byte windowId must be read at offset 2: {line}"
        );
        assert!(
            line.contains("mapped=640x480"),
            "mappedWidth/mappedHeight must be read at offsets 10 and 14: {line}"
        );

        // 3.3.1.15 Surface to Window Mapping is not 3.3.1.8 Surface to Output
        // Mapping: a window mapping never puts the surface on the output.
        let s = surface(&gfx, 1);
        assert!(!s.mapped);
        assert_eq!((s.output_x, s.output_y), (0, 0));
    }

    #[test]
    fn map_surface_to_window_never_maps_the_surface_to_the_output() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 4, 4));
        // The 20-byte body of RDPGFX_MAP_SURFACE_TO_SCALED_OUTPUT_PDU
        // (2.2.2.22), sent under the cmdId of 2.2.2.20. Whatever its length,
        // 0x0015 is a window mapping and must not move the output mapping.
        let mut b = le16(&[1, 0]);
        b.extend_from_slice(&30u32.to_le_bytes());
        b.extend_from_slice(&40u32.to_le_bytes());
        b.extend_from_slice(&800u32.to_le_bytes());
        b.extend_from_slice(&600u32.to_le_bytes());
        gfx.dispatch_pdus(&pdu(WIRE_MAPSURFACETOWINDOW, &b));
        let s = surface(&gfx, 1);
        assert!(
            !s.mapped,
            "0x0015 is RDPGFX_CMDID_MAPSURFACETOWINDOW, not a scaled output mapping"
        );
        assert_eq!((s.output_x, s.output_y), (0, 0));
    }

    #[test]
    fn the_scaled_output_mapping_is_0x0017_and_the_scaled_window_mapping_0x0018() {
        // 2.2.2.22: surfaceId (2), reserved (2), outputOriginX (4),
        // outputOriginY (4), targetWidth (4), targetHeight (4).
        let mut scaled_output = le16(&[1, 0]);
        scaled_output.extend_from_slice(&30u32.to_le_bytes());
        scaled_output.extend_from_slice(&40u32.to_le_bytes());
        scaled_output.extend_from_slice(&800u32.to_le_bytes());
        scaled_output.extend_from_slice(&600u32.to_le_bytes());
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 4, 4));
        gfx.dispatch_pdus(&pdu(WIRE_MAPSURFACETOSCALEDOUTPUT, &scaled_output));
        let s = surface(&gfx, 1);
        assert!(s.mapped, "0x0017 is RDPGFX_CMDID_MAPSURFACETOSCALEDOUTPUT");
        assert_eq!((s.output_x, s.output_y), (30, 40));

        // 2.2.2.23 adds targetWidth and targetHeight to the 2.2.2.20 body:
        // a 26-byte window mapping, which never reaches the output mapping.
        let mut scaled_window = 1u16.to_le_bytes().to_vec();
        scaled_window.extend_from_slice(&7u64.to_le_bytes());
        for v in [640u32, 480, 1280, 960] {
            scaled_window.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(scaled_window.len(), 26);
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 4, 4));
        gfx.dispatch_pdus(&pdu(WIRE_MAPSURFACETOSCALEDWINDOW, &scaled_window));
        let s = surface(&gfx, 1);
        assert!(!s.mapped, "0x0018 is a window mapping, not an output one");
        assert_eq!((s.output_x, s.output_y), (0, 0));
    }

    // MS-RDPEGFX 2.2.2.1 RDPGFX_WIRE_TO_SURFACE_PDU_1, uncompressed codec

    #[test]
    fn wts1_uncompressed_on_a_mapped_surface_emits_the_rect_at_its_screen_position() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(map_surface(1, 100, 50));
        stream.extend(wts1_uncompressed(1, (2, 3, 6, 5), 0x7A));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 1);
        let b = &bitmaps[0];
        assert_eq!(rect_of(b), (102, 53, 105, 54, 4, 2));
        assert_eq!(b.bits_per_pixel, 32);
        assert_eq!(b.data, vec![0x7A; 4 * 2 * 4]);
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 2, 3), [0x7A; 4]);
        assert_eq!(px(s, 5, 4), [0x7A; 4]);
        assert_eq!(px(s, 1, 3), [0; 4]);
        assert_eq!(px(s, 6, 4), [0; 4]);
    }

    #[test]
    fn wts1_planar_paints_its_rectangle_with_the_pixels_sent() {
        let (w, h) = (5usize, 3usize);
        for no_alpha in [false, true] {
            let mut bgra = super::rle_encode::synthetic_pixels(w * h * 4, 7);
            if no_alpha {
                // A stream with no alpha plane is opaque.
                bgra.as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .for_each(|p| p[3] = 0xFF);
            }
            let mut gfx = RdpgfxHandler::new();
            let mut stream = create_surface(1, 8, 8);
            stream.extend(map_surface(1, 100, 50));
            stream.extend(wts1(
                1,
                CODEC_PLANAR,
                (2, 3, 7, 6),
                &super::rle_encode::encode_planar(&bgra, w, h, no_alpha),
            ));
            let (bitmaps, nals, _) = gfx.dispatch_pdus(&stream);
            assert!(nals.is_empty());
            assert_eq!(bitmaps.len(), 1, "no_alpha {no_alpha}");
            assert_eq!(rect_of(&bitmaps[0]), (102, 53, 106, 55, 5, 3));
            // The encoder is the legacy path's, which reads its input bottom row
            // first; this channel's stream is top row first, so what it wrote
            // as its first scan line is the rectangle's top row.
            let top_first: Vec<u8> = bgra.chunks_exact(w * 4).rev().flatten().copied().collect();
            assert_eq!(bitmaps[0].data, top_first);
            let s = surface(&gfx, 1);
            assert_eq!(px(s, 2, 3), top_first[..4]);
            assert_eq!(px(s, 6, 5), top_first[top_first.len() - 4..]);
            assert_eq!(px(s, 1, 3), [0; 4]);
        }
    }

    /// A WireToSurface2 of a Progressive stream: one region over `rect`
    /// with one simple tile at the grid's (0, 0) and no coefficients, which
    /// decodes to mid grey.
    fn wts2_progressive_grey(surface: u16, rect: (u16, u16, u16, u16)) -> Vec<u8> {
        wts2_progressive_grey_at(surface, rect, 0)
    }

    /// The same with its tile at the grid's (`tile_x`, 0).
    fn wts2_progressive_grey_at(surface: u16, rect: (u16, u16, u16, u16), tile_x: u8) -> Vec<u8> {
        let block = |kind: u16, body: &[u8]| {
            let mut b = kind.to_le_bytes().to_vec();
            b.extend_from_slice(&(body.len() as u32 + 6).to_le_bytes());
            b.extend_from_slice(body);
            b
        };
        // quantIdx x 3, xIdx, yIdx, flags, the three lengths and tailLen.
        let mut tile = [0u8; 16];
        tile[3] = tile_x;
        let tile = block(0xCCC5, &tile);
        let mut region = vec![0x40, 1, 0, 1, 0, 0, 1, 0];
        region.extend_from_slice(&(tile.len() as u32).to_le_bytes());
        region.extend(le16(&[rect.0, rect.1, rect.2, rect.3]));
        region.extend_from_slice(&[0x66; 5]);
        region.extend(tile);
        let stream = block(0xCCC4, &region);
        let mut b = le16(&[surface, CODEC_CAPROGRESSIVE]);
        b.extend_from_slice(&7u32.to_le_bytes()); // codecContextId
        b.push(0x20);
        b.extend_from_slice(&(stream.len() as u32).to_le_bytes());
        b.extend_from_slice(&stream);
        pdu(CMDID_WIRE_TO_SURFACE_2, &b)
    }

    #[test]
    fn wts2_progressive_paints_its_regions_rectangle_and_keeps_its_tiles_with_the_surface() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 100, 80);
        stream.extend(map_surface(1, 10, 20));
        stream.extend(wts2_progressive_grey(1, (4, 6, 30, 100)));
        let (bitmaps, nals, _) = gfx.dispatch_pdus(&stream);
        assert!(nals.is_empty());
        assert_eq!(bitmaps.len(), 1);
        // The tile's 64 rows, from the rectangle's row 6 on.
        assert_eq!(rect_of(&bitmaps[0]), (14, 26, 43, 83, 30, 58));
        assert!(bitmaps[0]
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [128, 128, 128, 0xFF]));
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 4, 6), [128, 128, 128, 0xFF]);
        assert_eq!(px(s, 3, 6), [0; 4]);
        assert_eq!(px(s, 4, 64), [0; 4], "below the tile");
        // The tile's coefficients go when the surface does, and with a
        // reset of the graphics.
        assert_eq!(gfx.progressive.len(), 1);
        gfx.dispatch_pdus(&pdu(CMDID_DELETE_ENCODING_CONTEXT, &[1, 0, 7, 0, 0, 0]));
        assert_eq!(
            gfx.progressive.len(),
            1,
            "a codec context's end leaves them (3.3.1.3)"
        );
        gfx.dispatch_pdus(&pdu(CMDID_DELETE_SURFACE, &le16(&[1])));
        assert!(gfx.progressive.is_empty());
    }

    /// The regions of one frame share their tiles (MS-RDPEGFX 2.2.4.2.1.5),
    /// and the frame is the graphics channel's, START_FRAME to END_FRAME: a
    /// second stream of the same frame is painted from the first one's
    /// tile where its rectangle reaches it and it carries none there, as
    /// Windows Server 2025 sends a playing video (seen 2026-11-17). In the
    /// next frame, and outside any frame, a stream is painted from its own
    /// tiles alone.
    #[test]
    fn wts2_progressive_streams_of_one_frame_share_their_tiles() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 128, 64);
        stream.extend(map_surface(1, 0, 0));
        stream.extend(start_frame(3));
        // Tile (0, 0) under its left 16 columns; then tile (1, 0) under a
        // rectangle that begins in tile (0, 0).
        stream.extend(wts2_progressive_grey_at(1, (0, 0, 16, 64), 0));
        stream.extend(wts2_progressive_grey_at(1, (16, 0, 112, 64), 1));
        stream.extend(end_frame(3));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(0, 0, 15, 63, 16, 64), (16, 0, 127, 63, 112, 64)],
            "the first stream's corner; then the second's rectangle whole, its own tile and \
             the first's under it, the two handed on as the one rectangle they make"
        );
        assert_eq!(px(surface(&gfx, 1), 40, 10), [128, 128, 128, 0xFF]);

        let mut next = start_frame(4);
        next.extend(wts2_progressive_grey_at(1, (16, 0, 112, 64), 1));
        next.extend(end_frame(4));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&next);
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(64, 0, 127, 63, 64, 64)],
            "another frame's tile is not shared"
        );
        let (bitmaps, _, _) = gfx.dispatch_pdus(&wts2_progressive_grey_at(1, (16, 0, 112, 64), 1));
        assert_eq!(bitmaps.len(), 1, "nor is one shared outside any frame");
    }

    /// A Progressive stream of `across` x `down` simple tiles of no
    /// coefficients, mid grey, under one rectangle `rect`.
    fn wts2_progressive_tiles(
        surface: u16,
        rect: (u16, u16, u16, u16),
        across: u8,
        down: u8,
    ) -> Vec<u8> {
        let block = |kind: u16, body: &[u8]| {
            let mut b = kind.to_le_bytes().to_vec();
            b.extend_from_slice(&(body.len() as u32 + 6).to_le_bytes());
            b.extend_from_slice(body);
            b
        };
        let mut tiles = Vec::new();
        for y in 0..down {
            for x in 0..across {
                // quantIdx x 3, xIdx, yIdx, flags, the three lengths and tailLen.
                let mut tile = [0u8; 16];
                (tile[3], tile[5]) = (x, y);
                tiles.extend(block(0xCCC5, &tile));
            }
        }
        let mut region = vec![0x40, 1, 0, 1, 0, 0];
        region.extend_from_slice(&(u16::from(across) * u16::from(down)).to_le_bytes());
        region.extend_from_slice(&(tiles.len() as u32).to_le_bytes());
        region.extend(le16(&[rect.0, rect.1, rect.2, rect.3]));
        region.extend_from_slice(&[0x66; 5]);
        region.extend(tiles);
        let stream = block(0xCCC4, &region);
        let mut b = le16(&[surface, CODEC_CAPROGRESSIVE]);
        b.extend_from_slice(&7u32.to_le_bytes()); // codecContextId
        b.push(0x20);
        b.extend_from_slice(&(stream.len() as u32).to_le_bytes());
        b.extend_from_slice(&stream);
        pdu(CMDID_WIRE_TO_SURFACE_2, &b)
    }

    /// A stream's tiles are handed on as the rectangles they make together,
    /// not a bitmap a tile: a screen of tiles is one bitmap, where 260 of
    /// them 30 times a second was 7,800 calls a second into the frontend,
    /// each with its own copy and its own message to the thread that draws
    /// (SC-22 of docs/audit/2026-11-16-server-compatibility.md). The pixels
    /// are the surface's, which each tile was painted into.
    #[test]
    fn wts2_progressive_hands_on_the_rectangles_its_tiles_make_together() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 200, 150);
        stream.extend(map_surface(1, 10, 20));
        // Under the tiles, something the stream's rectangle leaves alone.
        stream.extend(solid_fill(1, (9, 9, 9), &[(0, 0, 200, 150)]));
        let (before, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(before.len(), 1);
        // Twelve tiles over the surface's 200 x 150, the last column's and
        // row's cut at its edges, under a rectangle that stops short of them.
        let (bitmaps, _, _) = gfx.dispatch_pdus(&wts2_progressive_tiles(1, (0, 0, 190, 140), 4, 3));
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(10, 20, 199, 159, 190, 140)],
            "one bitmap of the rectangle, at the surface's place on the desktop"
        );
        assert!(bitmaps[0]
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [128, 128, 128, 0xFF]));
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 189, 139), [128, 128, 128, 0xFF]);
        assert_eq!(
            px(s, 190, 139),
            [9, 9, 9, 0xFF],
            "past the rectangle, as it was"
        );
        // Two rectangles apart are two bitmaps, each its own tiles'.
        let mut two = wts2_progressive_tiles(1, (0, 0, 64, 64), 1, 1);
        two.extend(wts2_progressive_grey_at(1, (128, 0, 64, 64), 2));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&two);
        assert_eq!(
            bitmaps.iter().map(rect_of).collect::<Vec<_>>(),
            [(10, 20, 73, 83, 64, 64), (138, 20, 201, 83, 64, 64)]
        );
    }

    #[test]
    fn wts2_progressive_that_is_refused_paints_nothing_and_says_why() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 32, 32);
        stream.extend(map_surface(1, 0, 0));
        let mut cut = le16(&[1, CODEC_CAPROGRESSIVE]);
        cut.extend_from_slice(&[0, 0, 0, 0, 0x20, 4, 0, 0, 0, 0xC4, 0xCC, 9, 9]);
        stream.extend(pdu(CMDID_WIRE_TO_SURFACE_2, &cut));
        // A stream for a surface there is none of is not decoded at all.
        stream.extend(wts2_progressive_grey(9, (0, 0, 8, 8)));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty());
        let refused: Vec<_> = crate::test_log::records()
            .into_iter()
            .filter(|(level, line)| *level == log::Level::Warn && line.contains("Progressive"))
            .map(|(_, line)| line)
            .collect();
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(
            refused[0].contains("of 4 bytes on surface 1 is refused"),
            "{}",
            refused[0]
        );
        assert!(refused[0].contains("a block cut short"), "{}", refused[0]);
    }

    /// A ClearCodec stream of one residual run: `run` pixels of `bgr`.
    fn clear_run(seq: u8, bgr: [u8; 3], run: u8) -> Vec<u8> {
        let mut s = vec![0, seq];
        for len in [4u32, 0, 0] {
            s.extend_from_slice(&len.to_le_bytes());
        }
        s.extend_from_slice(&[bgr[0], bgr[1], bgr[2], run]);
        s
    }

    #[test]
    fn wts1_clearcodec_paints_over_what_the_surface_holds_and_keeps_the_rest() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(map_surface(1, 100, 50));
        stream.extend(wts1_uncompressed(1, (0, 0, 8, 8), 0x33));
        // Three of a 2 x 2 rectangle's four pixels: the fourth is the
        // surface's own, which no layer covers.
        stream.extend(wts1(
            1,
            CODEC_CLEARCODEC,
            (2, 3, 4, 5),
            &clear_run(0, [1, 2, 3], 3),
        ));
        let (bitmaps, nals, _) = gfx.dispatch_pdus(&stream);
        assert!(nals.is_empty());
        assert_eq!(bitmaps.len(), 2);
        assert_eq!(rect_of(&bitmaps[1]), (102, 53, 103, 54, 2, 2));
        let painted = [1, 2, 3, 0xFF];
        assert_eq!(
            bitmaps[1].data,
            [painted, painted, painted, [0x33; 4]].concat()
        );
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 2, 3), painted);
        assert_eq!(px(s, 3, 4), [0x33; 4]);
        assert_eq!(px(s, 4, 3), [0x33; 4]);
    }

    #[test]
    fn wts1_clearcodec_that_is_refused_paints_nothing_and_the_next_stream_is_taken() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(map_surface(1, 0, 0));
        // A run of five in a rectangle of four pixels, then a stream cut
        // short, then a good one: the count goes on through all three.
        stream.extend(wts1(
            1,
            CODEC_CLEARCODEC,
            (0, 0, 2, 2),
            &clear_run(0, [9, 9, 9], 5),
        ));
        stream.extend(wts1(1, CODEC_CLEARCODEC, (0, 0, 2, 2), &[0, 1, 4, 0]));
        stream.extend(wts1(
            1,
            CODEC_CLEARCODEC,
            (4, 4, 6, 6),
            &clear_run(2, [7, 8, 9], 4),
        ));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 1);
        assert_eq!(rect_of(&bitmaps[0]), (4, 4, 5, 5, 2, 2));
        assert_eq!(px(surface(&gfx, 1), 0, 0), [0; 4]);
        let refused: Vec<_> = crate::test_log::records()
            .into_iter()
            .filter(|(level, line)| *level == log::Level::Warn && line.contains("ClearCodec"))
            .map(|(_, line)| line)
            .collect();
        assert_eq!(refused.len(), 2, "{refused:?}");
        assert!(
            refused[0].contains("for 2x2 on surface 1 is refused"),
            "{}",
            refused[0]
        );
        assert!(
            refused[0].contains("past the rectangle's 4 pixels"),
            "{}",
            refused[0]
        );
    }

    #[test]
    fn wts1_planar_that_cannot_be_decoded_paints_nothing_and_says_so_once() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(map_surface(1, 0, 0));
        // An empty stream has no format header; YCoCg planes (a colour loss
        // level, MS-RDPEGDI 2.2.2.5.1) are not decoded.
        stream.extend(wts1(1, CODEC_PLANAR, (0, 0, 4, 4), &[]));
        stream.extend(wts1(1, CODEC_PLANAR, (0, 0, 4, 4), &[0x01, 0, 0, 0]));
        stream.extend(wts1(1, CODEC_PLANAR, (4, 4, 8, 8), &[0x09, 0, 0, 0]));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty());
        assert!(surface(&gfx, 1).data.iter().all(|&b| b == 0));
        let lines = crate::test_log::records();
        let warnings: Vec<_> = lines
            .iter()
            .filter(|(level, line)| *level == log::Level::Warn && line.contains("Planar"))
            .collect();
        assert_eq!(warnings.len(), 1, "{lines:?}");
    }

    #[test]
    fn wts1_uncompressed_on_an_unmapped_surface_only_updates_the_surface() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(wts1_uncompressed(1, (0, 0, 2, 2), 0x33));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty());
        assert_eq!(px(surface(&gfx, 1), 1, 1), [0x33; 4]);
    }

    #[test]
    fn wts1_ignores_short_headers_truncated_payloads_and_unknown_surfaces() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        let good = wts1_uncompressed(1, (0, 0, 2, 2), 0x33);

        let mut short = pdu(CMDID_WIRE_TO_SURFACE_1, &good[8..8 + 16]);
        fix_len(&mut short);
        let (b, _, _) = gfx.dispatch_pdus(&short);
        assert!(b.is_empty(), "16-byte header");

        let mut truncated = good.clone();
        truncated.truncate(truncated.len() - 1);
        fix_len(&mut truncated);
        let (b, _, _) = gfx.dispatch_pdus(&truncated);
        assert!(b.is_empty(), "bitmapDataLength past the body");

        let mut short_pixels = good;
        let declared = 2 * 2 * 4 - 1u32;
        short_pixels[8 + 13..8 + 17].copy_from_slice(&declared.to_le_bytes());
        let (b, _, _) = gfx.dispatch_pdus(&short_pixels);
        assert!(b.is_empty(), "fewer pixels than the rect needs");

        let (b, _, _) = gfx.dispatch_pdus(&wts1_uncompressed(9, (0, 0, 2, 2), 0x33));
        assert!(b.is_empty(), "unknown surface");
        assert!(surface(&gfx, 1).data.iter().all(|&v| v == 0));
    }

    #[test]
    fn wts1_uses_only_the_pixels_the_rect_needs_and_ignores_the_rest() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        let mut pixels = vec![0x11; 2 * 2 * 4];
        pixels.extend_from_slice(&[0xEE; 9]);
        let mut b = le16(&[1, CODEC_UNCOMPRESSED]);
        b.push(0x20);
        b.extend(le16(&[0, 0, 2, 2]));
        b.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
        b.extend_from_slice(&pixels);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&pdu(CMDID_WIRE_TO_SURFACE_1, &b));
        assert_eq!(bitmaps[0].data, vec![0x11; 16]);
    }

    #[test]
    fn wts1_with_an_empty_or_inverted_rect_emits_nothing() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        for rect in [(2u16, 2u16, 2u16, 4u16), (2, 2, 4, 2), (4, 4, 2, 2)] {
            let mut b = le16(&[1, CODEC_UNCOMPRESSED]);
            b.push(0x20);
            b.extend(le16(&[rect.0, rect.1, rect.2, rect.3]));
            b.extend_from_slice(&64u32.to_le_bytes());
            b.extend_from_slice(&[0x55; 64]);
            let (bitmaps, _, _) = gfx.dispatch_pdus(&pdu(CMDID_WIRE_TO_SURFACE_1, &b));
            assert!(bitmaps.is_empty(), "{rect:?}");
        }
    }

    #[test]
    fn many_codecs_not_decoded_in_one_message_write_sixteen_lines() {
        // The review of BUG-006's fix: each codec is said once a channel,
        // but the codec id is the server's u16, so one message of WTS1s
        // each naming another wrote a warning apiece.
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 8, 8));
        let message: Vec<u8> = (0x1000..0x1000 + 100u16)
            .flat_map(|codec| wts1(1, codec, (0, 0, 8, 8), &[]))
            .collect();
        crate::test_log::install();
        gfx.dispatch_pdus(&message);
        let warned: Vec<_> = crate::test_log::records()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .map(|(_, text)| text)
            .collect();
        assert_eq!(warned.len(), 17, "{warned:?}");
        assert!(warned[16].contains("84 more"), "{}", warned[16]);
    }

    #[test]
    fn wts1_with_an_unsupported_codec_emits_nothing() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        // Planar (0x000A) and ClearCodec (0x0008) left this list on 2026-11-16:
        // they are decoded.
        for codec in [0x0003u16, 0x0009, 0x000C, 0x0010] {
            let mut b = le16(&[1, codec]);
            b.push(0x20);
            b.extend(le16(&[0, 0, 2, 2]));
            b.extend_from_slice(&4u32.to_le_bytes());
            b.extend_from_slice(&[1, 2, 3, 4]);
            for _ in 0..2 {
                let (bitmaps, nals, _) = gfx.dispatch_pdus(&pdu(CMDID_WIRE_TO_SURFACE_1, &b));
                assert!(bitmaps.is_empty() && nals.is_empty());
            }
            assert!(surface(&gfx, 1).pixels_held);
        }
        // CH-14: each codec is said once a channel, at warn, by name.
        let warned: Vec<_> = crate::test_log::records_above_trace()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .map(|(_, text)| text)
            .collect();
        assert_eq!(warned.len(), 4, "{warned:?}");
        assert!(warned[1].contains("0x0009 (Progressive)"), "{}", warned[1]);
        assert!(warned[2].contains("0x000C (Alpha)"), "{}", warned[2]);
    }

    #[test]
    fn wts1_rows_below_the_surface_are_dropped_and_so_cut_from_the_bitmap() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(map_surface(1, 0, 0));
        stream.extend(wts1_uncompressed(1, (0, 2, 2, 6), 0x44));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        // CH-27: the bitmap is cut to the rows on the surface too (this test
        // used to pin the full 2x4 rect).
        assert_eq!(rect_of(&bitmaps[0]), (0, 2, 1, 3, 2, 2));
        assert_eq!(bitmaps[0].data, [0x44; 16]);
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 0, 3), [0x44; 4]);
        assert_eq!(s.data.len(), 64, "no growth");
    }

    // MS-RDPEGFX 2.2.2.2 RDPGFX_WIRE_TO_SURFACE_PDU_2, uncompressed codec

    #[test]
    fn wts2_with_any_codec_draws_nothing_and_hands_nothing_on() {
        // CH-26: MS-RDPEGFX 2.2.2.2 allows only CAPROGRESSIVE, which this
        // client does not decode, so AVC there is not handed on either.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 16, 8);
        stream.extend(map_surface(1, 10, 20));
        gfx.dispatch_pdus(&stream);
        let bmp = encode_avc420(&[(0, 0, 16, 8)], &IDR);
        for message in [
            wts2_uncompressed(1, 0x5C),
            avc_wts2_with(1, CODEC_AVC420, &bmp),
            avc_wts2_with(1, CODEC_AVC444, &bmp),
            avc_wts2_with(1, CODEC_AVC444V2, &bmp),
            avc_wts2_with(1, CODEC_CAPROGRESSIVE, &[0; 16]),
        ] {
            let (bitmaps, nals, _) = gfx.dispatch_pdus(&message);
            assert!(bitmaps.is_empty() && nals.is_empty());
        }
        assert!(surface(&gfx, 1).data.iter().all(|&v| v == 0));
    }

    #[test]
    fn wts2_ignores_short_headers_short_pixels_unknown_surfaces_and_unknown_codecs() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 16, 8);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        let good = wts2_uncompressed(1, 0x5C);

        let (b, _, _) = gfx.dispatch_pdus(&pdu(CMDID_WIRE_TO_SURFACE_2, &good[8..8 + 12]));
        assert!(b.is_empty(), "12-byte header");

        let mut truncated = good.clone();
        truncated.truncate(truncated.len() - 1);
        fix_len(&mut truncated);
        let (b, _, _) = gfx.dispatch_pdus(&truncated);
        assert!(b.is_empty(), "bitmapDataLength past the body");

        let mut short_pixels = good.clone();
        let declared = 16 * 8 * 4 - 1u32;
        short_pixels[8 + 9..8 + 13].copy_from_slice(&declared.to_le_bytes());
        let (b, _, _) = gfx.dispatch_pdus(&short_pixels);
        assert!(b.is_empty(), "fewer pixels than the surface");

        let (b, _, _) = gfx.dispatch_pdus(&wts2_uncompressed(2, 0x5C));
        assert!(b.is_empty(), "unknown surface");

        let mut unknown_codec = good;
        unknown_codec[8 + 2..8 + 4].copy_from_slice(&0x0003u16.to_le_bytes());
        let (b, _, _) = gfx.dispatch_pdus(&unknown_codec);
        assert!(b.is_empty(), "unsupported codec");
        assert!(surface(&gfx, 1).data.iter().all(|&v| v == 0));
    }

    // MS-RDPEGFX 2.2.2.4 RDPGFX_SOLIDFILL_PDU

    #[test]
    fn solid_fill_paints_each_rect_with_an_opaque_bgra_pixel() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(map_surface(1, 10, 10));
        stream.extend(solid_fill(
            1,
            (0x10, 0x20, 0x30),
            &[(0, 0, 2, 2), (4, 4, 8, 6)],
        ));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 2);
        assert_eq!(rect_of(&bitmaps[0]), (10, 10, 11, 11, 2, 2));
        assert_eq!(rect_of(&bitmaps[1]), (14, 14, 17, 15, 4, 2));
        let expected: Vec<u8> = [0x30, 0x20, 0x10, 0xFF].repeat(4);
        assert_eq!(bitmaps[0].data, expected);
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 1, 1), [0x30, 0x20, 0x10, 0xFF]);
        assert_eq!(px(s, 7, 5), [0x30, 0x20, 0x10, 0xFF]);
        assert_eq!(px(s, 2, 2), [0; 4]);
    }

    #[test]
    fn solid_fill_alpha_is_forced_opaque_whatever_the_xa_byte_says() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(map_surface(1, 0, 0));
        let mut fill = solid_fill(1, (1, 2, 3), &[(0, 0, 1, 1)]);
        fill[8 + 5] = 0x00; // XA
        stream.extend(fill);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps[0].data, [3, 2, 1, 0xFF]);
    }

    #[test]
    fn solid_fill_skips_empty_and_inverted_rects_and_stops_at_a_truncated_list() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);

        let rects = [(0, 0, 0, 4), (0, 0, 4, 0), (4, 4, 2, 2), (1, 1, 2, 2)];
        let (bitmaps, _, _) = gfx.dispatch_pdus(&solid_fill(1, (9, 9, 9), &rects));
        assert_eq!(bitmaps.len(), 1, "only the non-empty rect draws");
        assert_eq!(rect_of(&bitmaps[0]), (1, 1, 1, 1, 1, 1));

        let mut claims_three = solid_fill(1, (9, 9, 9), &[(0, 0, 1, 1), (2, 2, 3, 3)]);
        claims_three[8 + 6..8 + 8].copy_from_slice(&3u16.to_le_bytes());
        let (bitmaps, _, _) = gfx.dispatch_pdus(&claims_three);
        assert_eq!(bitmaps.len(), 2, "fillRectCount past the body stops early");

        let mut partial = solid_fill(1, (9, 9, 9), &[(0, 0, 1, 1), (2, 2, 3, 3)]);
        partial.truncate(partial.len() - 1);
        fix_len(&mut partial);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&partial);
        assert_eq!(bitmaps.len(), 1, "a partial trailing rect is dropped");
    }

    #[test]
    fn solid_fill_ignores_short_bodies_and_unknown_surfaces() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&pdu(CMDID_SOLID_FILL, &[1, 0, 1, 2, 3, 4, 1]));
        assert!(bitmaps.is_empty());
        let (bitmaps, _, _) = gfx.dispatch_pdus(&solid_fill(5, (9, 9, 9), &[(0, 0, 2, 2)]));
        assert!(bitmaps.is_empty());
        assert!(surface(&gfx, 1).data.iter().all(|&v| v == 0));
    }

    #[test]
    fn solid_fill_on_an_unmapped_surface_only_updates_the_surface() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(solid_fill(1, (1, 2, 3), &[(0, 0, 4, 4)]));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty());
        assert_eq!(px(surface(&gfx, 1), 3, 3), [3, 2, 1, 0xFF]);
    }

    #[test]
    fn rdpgfx_solid_fill_rect_size_does_not_overflow() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(map_surface(1, 0, 0));
        stream.extend(solid_fill(1, (1, 2, 3), &[(0, 0, 65535, 65535)]));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps
            .iter()
            .all(|b| b.width <= 4 && b.height <= 4 && b.data.len() <= 64));
        assert_eq!(bitmaps.len(), 1, "the fill is clipped, not dropped");
        assert_eq!(rect_of(&bitmaps[0]), (0, 0, 3, 3, 4, 4));
        assert_eq!(px(surface(&gfx, 1), 3, 3), [3, 2, 1, 0xFF]);
    }

    #[test]
    fn solid_fill_rects_are_clipped_to_the_surface() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(map_surface(1, 10, 20));
        // overhangs right and bottom; starts past the right edge; starts past the bottom
        stream.extend(solid_fill(
            1,
            (1, 2, 3),
            &[(2, 3, 9, 9), (4, 0, 9, 1), (0, 4, 1, 9)],
        ));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 1, "rects outside the surface draw nothing");
        assert_eq!(rect_of(&bitmaps[0]), (12, 23, 13, 23, 2, 1));
        assert_eq!(bitmaps[0].data, [3, 2, 1, 0xFF].repeat(2));
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 2, 3), [3, 2, 1, 0xFF]);
        assert_eq!(px(s, 3, 3), [3, 2, 1, 0xFF]);
        assert_eq!(px(s, 1, 3), [0; 4]);
    }

    // MS-RDPEGFX 2.2.2.5 / 2.2.2.6 / 2.2.2.7 / 2.2.2.8 SURFACE_TO_SURFACE, SURFACE_TO_CACHE,
    // CACHE_TO_SURFACE, EVICT_CACHE_ENTRY

    #[test]
    fn surface_to_cache_stores_the_rect_pixels_and_cache_to_surface_replays_them() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(map_surface(1, 100, 100));
        stream.extend(solid_fill(1, (1, 2, 3), &[(0, 0, 2, 2)]));
        stream.extend(surface_to_cache(1, 42, (0, 0, 2, 2)));
        stream.extend(cache_to_surface(42, 1, &[(4, 4), (6, 0)]));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        let ce = gfx.cache.get(42).expect("cache slot 42");
        assert_eq!((ce.width, ce.height), (2, 2));
        assert_eq!(ce.data, Some([3, 2, 1, 0xFF].repeat(4)));
        assert_eq!(bitmaps.len(), 3, "fill + two cache replays");
        assert_eq!(rect_of(&bitmaps[1]), (104, 104, 105, 105, 2, 2));
        assert_eq!(rect_of(&bitmaps[2]), (106, 100, 107, 101, 2, 2));
        assert_eq!(Some(&bitmaps[2].data), ce.data.as_ref());
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 5, 5), [3, 2, 1, 0xFF]);
        assert_eq!(px(s, 7, 1), [3, 2, 1, 0xFF]);
    }

    #[test]
    fn surface_to_cache_ignores_short_bodies_unknown_surfaces_and_empty_rects() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 8, 8));
        let good = surface_to_cache(1, 1, (0, 0, 2, 2));
        gfx.dispatch_pdus(&pdu(CMDID_SURFACE_TO_CACHE, &good[8..8 + 19]));
        gfx.dispatch_pdus(&surface_to_cache(2, 2, (0, 0, 2, 2)));
        gfx.dispatch_pdus(&surface_to_cache(1, 3, (2, 2, 2, 4)));
        gfx.dispatch_pdus(&surface_to_cache(1, 4, (4, 4, 2, 2)));
        assert!(gfx.cache.is_empty());
    }

    #[test]
    fn surface_to_cache_rect_below_the_surface_is_clipped_to_it() {
        // Before CP-05 the rect was taken as-is and the rows below the
        // surface were zero padded; now the entry holds only surface pixels.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(solid_fill(1, (1, 1, 1), &[(0, 0, 4, 4)]));
        stream.extend(surface_to_cache(1, 1, (0, 2, 2, 6)));
        gfx.dispatch_pdus(&stream);
        let ce = gfx.cache.get(1).unwrap();
        assert_eq!((ce.width, ce.height), (2, 2));
        assert_eq!(ce.data, Some([1, 1, 1, 0xFF].repeat(4)));
    }

    #[test]
    fn surface_to_cache_rect_size_does_not_overflow() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(surface_to_cache(1, 1, (0, 0, 65535, 65535)));
        gfx.dispatch_pdus(&stream);
        let ce = gfx.cache.get(1).expect("the clipped rect is cached");
        assert!(
            ce.data.as_ref().is_some_and(|d| d.len() <= 64),
            "an entry is at most the surface"
        );
        assert_eq!((ce.width, ce.height), (4, 4));
    }

    #[test]
    fn cache_to_surface_with_a_missing_slot_or_short_body_draws_nothing() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&cache_to_surface(9, 1, &[(0, 0)]));
        assert!(bitmaps.is_empty());
        let (bitmaps, _, _) = gfx.dispatch_pdus(&pdu(CMDID_CACHE_TO_SURFACE, &[0, 0, 1, 0, 1]));
        assert!(bitmaps.is_empty());
    }

    #[test]
    fn cache_to_surface_stops_at_a_truncated_point_list_and_needs_a_mapped_surface() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(create_surface(2, 8, 8));
        setup.extend(map_surface(1, 0, 0));
        setup.extend(solid_fill(1, (1, 1, 1), &[(0, 0, 1, 1)]));
        setup.extend(surface_to_cache(1, 1, (0, 0, 1, 1)));
        gfx.dispatch_pdus(&setup);

        let mut claims_three = cache_to_surface(1, 1, &[(1, 0), (2, 0)]);
        claims_three[8 + 4..8 + 6].copy_from_slice(&3u16.to_le_bytes());
        let (bitmaps, _, _) = gfx.dispatch_pdus(&claims_three);
        assert_eq!(bitmaps.len(), 2);

        let (bitmaps, _, _) = gfx.dispatch_pdus(&cache_to_surface(1, 2, &[(3, 3)]));
        assert!(bitmaps.is_empty(), "surface 2 is unmapped");
        assert_eq!(px(surface(&gfx, 2), 3, 3), [1, 1, 1, 0xFF]);

        let (bitmaps, _, _) = gfx.dispatch_pdus(&cache_to_surface(1, 7, &[(3, 3)]));
        assert!(bitmaps.is_empty(), "surface 7 does not exist");
    }

    #[test]
    fn evict_cache_entry_removes_the_slot_and_ignores_short_bodies() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(surface_to_cache(1, 1, (0, 0, 1, 1)));
        setup.extend(surface_to_cache(1, 2, (0, 0, 1, 1)));
        gfx.dispatch_pdus(&setup);
        gfx.dispatch_pdus(&pdu(CMDID_EVICT_CACHE_ENTRY, &[1]));
        assert_eq!(gfx.cache.len(), 2);
        gfx.dispatch_pdus(&evict_cache_entry(1));
        assert!(!gfx.cache.contains_key(&1) && gfx.cache.contains_key(&2));
        gfx.dispatch_pdus(&evict_cache_entry(1));
        assert_eq!(gfx.cache.len(), 1);
    }

    // ---- the cache's bound (MS-RDPEGFX 3.3.1.4) ----------------------------

    /// RDPGFX_CAPS_CONFIRM_PDU (2.2.2.19) with one capability set of the
    /// 2.2.1.6 layout and four bytes of data.
    fn caps_confirm(version: u32, flags: u32) -> Vec<u8> {
        let mut b = version.to_le_bytes().to_vec();
        b.extend_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(&flags.to_le_bytes());
        pdu(CMDID_CAPS_CONFIRM, &b)
    }

    /// The warnings this thread has logged since `test_log::install`.
    fn warnings() -> Vec<String> {
        crate::test_log::records()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .map(|(_, m)| m)
            .collect()
    }

    /// How many bitmaps replaying `slot` onto `surface` at its corner draws:
    /// one when the slot holds an entry with pixels, none when it does not.
    fn replayed(gfx: &mut RdpgfxHandler, slot: u16, surface: u16) -> usize {
        gfx.dispatch_pdus(&cache_to_surface(slot, surface, &[(0, 0)]))
            .0
            .len()
    }

    /// Slots are one-based, and a 16 MB cache has 4,096 of them (3.3.1.4).
    /// A SurfaceToCache to slot 0 or past the last is refused with one
    /// warning each, naming the command, its size and the slot.
    #[test]
    fn surface_to_cache_outside_the_slots_is_refused_with_a_warning() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let mut setup = caps_confirm(CAP_VERSION_107, CAP_FLAG_SMALL_CACHE);
        setup.extend(create_surface(1, 8, 8));
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        let mut stream = Vec::new();
        for slot in [0, 4_097, u16::MAX, 4_096, 1] {
            stream.extend(surface_to_cache(1, slot, (0, 0, 2, 2)));
        }
        gfx.dispatch_pdus(&stream);
        for (slot, drawn) in [(0, 0), (4_097, 0), (u16::MAX, 0), (4_096, 1), (1, 1)] {
            assert_eq!(replayed(&mut gfx, slot, 1), drawn, "slot {slot}");
        }
        let refused = |slot: u16| {
            format!(
                "[rdpgfx] SURFACE_TO_CACHE of 2x2 to slot {slot} refused: \
                 MS-RDPEGFX 3.3.1.4 gives this connection slots 1 to 4096"
            )
        };
        assert_eq!(warnings(), [refused(0), refused(4_097), refused(u16::MAX)]);
    }

    /// The bitmaps in the cache "MUST NOT exceed the total size of the
    /// cache" (3.3.1.4), 16 MB here. An entry replaced in its slot frees
    /// its bytes, and so does an evicted one (3.3.5.8). One refused for its
    /// size leaves its slot empty: the server means the refused bitmap by
    /// it now, and the one it replaced would draw the wrong pixels.
    #[test]
    fn surface_to_cache_past_the_byte_budget_is_refused_with_a_warning() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let mut setup = caps_confirm(CAP_VERSION_107, CAP_FLAG_SMALL_CACHE);
        setup.extend(create_surface(1, 1024, 1024));
        setup.extend(map_surface(1, 0, 0));
        setup.extend(create_surface(2, 1024, 1025));
        gfx.dispatch_pdus(&setup);
        let whole = |surface: u16, slot: u16| {
            let rows = if surface == 1 { 1024 } else { 1025 };
            surface_to_cache(surface, slot, (0, 0, 1024, rows))
        };

        // Four 4 MiB entries are the 16 MiB exactly, and a fifth is past it.
        for slot in 1..=5 {
            gfx.dispatch_pdus(&whole(1, slot));
        }
        assert_eq!(replayed(&mut gfx, 5, 1), 0, "past the budget");
        // A replacement frees what it replaces, so it fits.
        gfx.dispatch_pdus(&whole(1, 1));
        assert_eq!(replayed(&mut gfx, 1, 1), 1, "replaced in its slot");
        // An eviction frees its bytes.
        gfx.dispatch_pdus(&evict_cache_entry(2));
        gfx.dispatch_pdus(&whole(1, 5));
        assert_eq!(replayed(&mut gfx, 5, 1), 1, "after an eviction");
        // A replacement 4 KiB larger than what it replaces is past it, and
        // takes the old entry with it.
        gfx.dispatch_pdus(&whole(2, 3));
        assert_eq!(replayed(&mut gfx, 3, 1), 0, "refused and emptied");

        assert_eq!(
            warnings(),
            [
                "[rdpgfx] SURFACE_TO_CACHE of 1024x1024 (4194304 bytes) to slot 5 refused: \
                 the cache would hold 20971520 bytes, past the 16777216 \
                 MS-RDPEGFX 3.3.1.4 gives this connection",
                "[rdpgfx] SURFACE_TO_CACHE of 1024x1025 (4198400 bytes) to slot 3 refused: \
                 the cache would hold 16781312 bytes, past the 16777216 \
                 MS-RDPEGFX 3.3.1.4 gives this connection",
            ]
        );
    }

    /// The bound is the confirmed capability set's (3.3.1.4): 4,096 slots
    /// with SMALL_CACHE set, or THINCLIENT in 8 or 8.1, or for 10.3
    /// whatever its flags,
    /// and 25,600 otherwise, which of this client's sets is 10.1 alone. A
    /// set 2.2.3 does not specify is ignored (3.3.5.19), and the cache
    /// keeps the 4,096 it has before any confirm.
    #[test]
    fn the_confirmed_capability_set_gives_the_cache_its_slots() {
        let cases = [
            (CAP_VERSION_8, CAP_FLAG_THIN_CLIENT, 4_096),
            (CAP_VERSION_81, CAP_FLAG_SMALL_CACHE, 4_096),
            (CAP_VERSION_10, 0, 25_600),
            (CAP_VERSION_101, 0, 25_600),
            (CAP_VERSION_103, 0, 4_096),
            (CAP_VERSION_107, CAP_FLAG_SMALL_CACHE, 4_096),
            (CAP_VERSION_107, 0, 25_600),
            (CAP_VERSION_107, CAP_FLAG_THIN_CLIENT, 25_600),
            (CAP_VERSION_106_ERR, CAP_FLAG_SMALL_CACHE, 4_096),
            (CAP_VERSION_106_ERR, 0, 25_600),
            (0x000A_0800, 0, 4_096),
        ];
        for (version, flags, last) in cases {
            let mut gfx = RdpgfxHandler::new();
            let mut setup = caps_confirm(version, flags);
            setup.extend(create_surface(1, 8, 8));
            setup.extend(map_surface(1, 0, 0));
            setup.extend(surface_to_cache(1, last, (0, 0, 2, 2)));
            setup.extend(surface_to_cache(1, last + 1, (0, 0, 2, 2)));
            gfx.dispatch_pdus(&setup);
            let case = format!("{version:#010x} flags {flags:#x}");
            assert_eq!(replayed(&mut gfx, last, 1), 1, "{case}");
            assert_eq!(replayed(&mut gfx, last + 1, 1), 0, "{case}");
        }
    }

    mod cache_bound {
        use super::*;
        use proptest::prelude::*;

        /// What a server can send that the cache answers to, on surfaces 0
        /// to 3.
        #[derive(Clone, Copy, Debug)]
        enum Op {
            /// A surface and its side, square.
            Create(u16, u16),
            /// A picture of a surface, which the frontend draws, so the
            /// surface stops holding its pixels.
            Picture(u16),
            ToCache(u16, u16),
            FromCache(u16, u16),
            Evict(u16),
            /// A confirm from `CONFIRMS`.
            Confirm(usize),
            Reset,
        }

        /// The last slot and the bytes 3.3.1.4 gives a cache.
        type Gives = (u16, usize);

        /// Capability sets and what 3.3.1.4 gives each, as the spec states
        /// it; `None` is a set 3.3.5.19 ignores.
        const CONFIRMS: [(u32, u32, Option<Gives>); 7] = [
            (CAP_VERSION_107, CAP_FLAG_SMALL_CACHE, Some(SMALL)),
            (CAP_VERSION_107, 0, Some(LARGE)),
            (CAP_VERSION_8, CAP_FLAG_THIN_CLIENT, Some(SMALL)),
            (CAP_VERSION_103, 0, Some(SMALL)),
            (CAP_VERSION_101, 0, Some(LARGE)),
            (CAP_VERSION_107, CAP_FLAG_THIN_CLIENT, Some(LARGE)),
            (0x000A_0800, 0, None),
        ];
        const SMALL: Gives = (4_096, 16 * 1024 * 1024);
        const LARGE: Gives = (25_600, 100 * 1024 * 1024);

        fn op() -> impl Strategy<Value = Op> {
            let surface = || 0u16..4;
            // A side of 2100 is past 16 MiB on its own, of 1500 two are,
            // and an entry costs nothing to make once its surface's pixels
            // are the frontend's.
            let side = prop_oneof![Just(8u16), Just(64), Just(700), Just(1500), Just(2100)];
            let slot = prop_oneof![
                Just(0u16),
                1u16..=12,
                Just(4_096),
                Just(4_097),
                Just(25_600),
                Just(25_601),
                any::<u16>(),
            ];
            prop_oneof![
                2 => (surface(), side).prop_map(|(s, n)| Op::Create(s, n)),
                1 => surface().prop_map(Op::Picture),
                6 => (surface(), slot.clone()).prop_map(|(s, n)| Op::ToCache(s, n)),
                2 => (slot.clone(), surface()).prop_map(|(n, s)| Op::FromCache(n, s)),
                1 => slot.prop_map(Op::Evict),
                1 => (0..CONFIRMS.len()).prop_map(Op::Confirm),
                1 => Just(Op::Reset),
            ]
        }

        /// The slots the cache holds and the bytes they count, a cache
        /// entry being its bitmap at 32 bpp whether or not core has its
        /// pixels, as the server counts it.
        fn holds(gfx: &RdpgfxHandler) -> (Vec<u16>, usize) {
            let mut slots = Vec::new();
            let mut bytes = 0usize;
            for (&slot, entry) in gfx.cache.iter() {
                slots.push(slot);
                bytes += entry.width * entry.height * 4;
            }
            (slots, bytes)
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(48))]

            /// Whatever a server sends, the cache never holds a slot the
            /// confirmed set does not give, nor more bytes than it gives.
            #[test]
            fn the_cache_never_holds_more_than_its_bound(
                ops in proptest::collection::vec(op(), 0..48),
            ) {
                let mut gfx = RdpgfxHandler::new();
                let mut bound = SMALL;
                for op in ops {
                    let message = match op {
                        Op::Create(s, n) => create_surface(s, n, n),
                        Op::Picture(s) => avc420_wts1(s, (0, 0, 8, 8)),
                        Op::ToCache(s, slot) => surface_to_cache(s, slot, (0, 0, u16::MAX, u16::MAX)),
                        Op::FromCache(slot, s) => cache_to_surface(slot, s, &[(0, 0)]),
                        Op::Evict(slot) => evict_cache_entry(slot),
                        Op::Confirm(i) => {
                            let (version, flags, gives) = CONFIRMS[i];
                            if let Some(gives) = gives {
                                bound = gives;
                            }
                            caps_confirm(version, flags)
                        }
                        Op::Reset => reset_graphics(64, 64),
                    };
                    gfx.dispatch_pdus(&message);
                    let (slots, bytes) = holds(&gfx);
                    prop_assert!(
                        slots.iter().all(|&s| (1..=bound.0).contains(&s)),
                        "slots {:?} past 1 to {} after {:?}", slots, bound.0, op
                    );
                    prop_assert!(bytes <= bound.1, "{} bytes past {} after {:?}", bytes, bound.1, op);
                }
            }
        }
    }

    #[test]
    fn surface_to_surface_copies_to_every_dest_point_and_clamps_the_source_rect() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(create_surface(2, 8, 8));
        stream.extend(map_surface(2, 50, 60));
        stream.extend(solid_fill(1, (1, 2, 3), &[(0, 0, 4, 4)]));
        // rect runs past the 4x4 source: clamped to (2,2)-(4,4)
        let mut b = le16(&[1, 2, 2, 2, 9, 9, 2]);
        b.extend(le16(&[0, 0, 6, 6]));
        stream.extend(pdu(CMDID_SURFACE_TO_SURFACE, &b));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 2);
        assert_eq!(rect_of(&bitmaps[0]), (50, 60, 51, 61, 2, 2));
        assert_eq!(rect_of(&bitmaps[1]), (56, 66, 57, 67, 2, 2));
        assert_eq!(bitmaps[0].data, [3, 2, 1, 0xFF].repeat(4));
        let s = surface(&gfx, 2);
        assert_eq!(px(s, 1, 1), [3, 2, 1, 0xFF]);
        assert_eq!(px(s, 7, 7), [3, 2, 1, 0xFF]);
        assert_eq!(px(s, 2, 2), [0; 4]);
    }

    #[test]
    fn surface_to_surface_with_a_rect_outside_the_source_copies_nothing() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 4);
        stream.extend(create_surface(2, 8, 8));
        stream.extend(map_surface(2, 0, 0));
        stream.extend(surface_to_surface(1, 2, (4, 4, 8, 8), (0, 0)));
        stream.extend(surface_to_surface(1, 2, (3, 3, 1, 1), (0, 0)));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty());
    }

    #[test]
    fn surface_to_surface_ignores_short_bodies_missing_points_and_unknown_surfaces() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 4, 4);
        setup.extend(create_surface(2, 8, 8));
        setup.extend(map_surface(2, 0, 0));
        setup.extend(solid_fill(1, (1, 1, 1), &[(0, 0, 4, 4)]));
        gfx.dispatch_pdus(&setup);
        let good = surface_to_surface(1, 2, (0, 0, 4, 4), (0, 0));

        let (b, _, _) = gfx.dispatch_pdus(&pdu(CMDID_SURFACE_TO_SURFACE, &good[8..8 + 13]));
        assert!(b.is_empty(), "13-byte body");

        let mut claims_two = good;
        claims_two[8 + 12..8 + 14].copy_from_slice(&2u16.to_le_bytes());
        let (b, _, _) = gfx.dispatch_pdus(&claims_two);
        assert!(
            b.is_empty(),
            "destPtsCount past the body drops the whole PDU"
        );

        let (b, _, _) = gfx.dispatch_pdus(&surface_to_surface(3, 2, (0, 0, 4, 4), (0, 0)));
        assert!(b.is_empty(), "unknown source");
        let (b, _, _) = gfx.dispatch_pdus(&surface_to_surface(1, 3, (0, 0, 4, 4), (0, 0)));
        assert!(b.is_empty(), "unknown destination");
        assert!(surface(&gfx, 2).data.iter().all(|&v| v == 0));
    }

    #[test]
    fn surface_to_surface_within_one_surface_reads_before_it_writes() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 1);
        stream.extend(map_surface(1, 0, 0));
        stream.extend(wts1_uncompressed(1, (0, 0, 1, 1), 0xAA));
        stream.extend(surface_to_surface(1, 1, (0, 0, 2, 1), (1, 0)));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 2);
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 1, 0), [0xAA; 4]);
        assert_eq!(
            px(s, 2, 0),
            [0; 4],
            "the overlapping copy used the old pixels"
        );
    }

    #[test]
    fn surface_to_surface_onto_an_unmapped_destination_only_updates_the_surface() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 2, 2);
        stream.extend(create_surface(2, 2, 2));
        stream.extend(solid_fill(1, (1, 1, 1), &[(0, 0, 2, 2)]));
        stream.extend(surface_to_surface(1, 2, (0, 0, 2, 2), (0, 0)));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty());
        assert_eq!(px(surface(&gfx, 2), 1, 1), [1, 1, 1, 0xFF]);
    }

    #[test]
    fn blit_to_surface_clips_rows_and_ignores_unknown_surfaces_and_short_sources() {
        let mut gfx = RdpgfxHandler::new();
        gfx.dispatch_pdus(&create_surface(1, 2, 2));
        gfx.blit_to_surface(9, 0, 0, 1, 1, &[1; 4]);
        gfx.blit_to_surface(1, 0, -1, 1, 2, &[2; 8]);
        gfx.blit_to_surface(1, 1, 1, 1, 2, &[3; 8]);
        gfx.blit_to_surface(1, 1, 0, 1, 1, &[4; 3]);
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 0, 0), [2; 4], "row -1 skipped, row 0 written");
        assert_eq!(px(s, 1, 1), [3; 4], "row 2 skipped, row 1 written");
        assert_eq!(px(s, 1, 0), [0; 4], "three source bytes fill nothing");
        assert_eq!(px(s, 0, 1), [0; 4]);
    }

    // ── H.264 handed on raw ──────────────────────────────────────────────────

    fn avc420_wts1_with(
        surface: u16,
        rect: (u16, u16, u16, u16),
        regions: &[(u16, u16, u16, u16)],
        h264: &[u8],
    ) -> Vec<u8> {
        wts1(surface, CODEC_AVC420, rect, &encode_avc420(regions, h264))
    }

    /// RDPGFX_WIRE_TO_SURFACE_PDU_1 (MS-RDPEGFX 2.2.2.1) of `codec`, XRGB,
    /// carrying `bmp`: the one builder every WTS1 helper here goes through.
    /// The names of the codecs a count carries.
    fn codec_names(painted: Painted) -> Vec<&'static str> {
        painted.codecs.names().collect()
    }

    /// xrdp sends START_FRAME, each WireToSurface and END_FRAME as messages
    /// of their own (seen 2026-11-17: 45 frames as 961 rectangles), so a
    /// picture is counted at the frame's end and never by its rectangles
    /// or messages.
    #[test]
    fn a_frame_of_bitmaps_is_one_picture_at_its_end_frame_however_it_arrived() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        assert!(gfx.take_painted().is_empty());

        gfx.dispatch_pdus(&start_frame(7));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&wts1_uncompressed(1, (0, 0, 2, 2), 0x33));
        assert!(bitmaps.is_empty(), "held for the frame's end (SC-25)");
        assert!(gfx.take_painted().is_empty(), "the frame is still open");
        let (bitmaps, _, _) = gfx.dispatch_pdus(&wts1(
            1,
            CODEC_CLEARCODEC,
            (2, 3, 4, 5),
            &clear_run(0, [1, 2, 3], 3),
        ));
        assert!(bitmaps.is_empty(), "held for the frame's end (SC-25)");
        assert!(gfx.take_painted().is_empty(), "the frame is still open");
        let (bitmaps, _, _) = gfx.dispatch_pdus(&end_frame(7));
        assert_eq!(bitmaps.len(), 2, "the frame's bitmaps, with its end");
        let painted = gfx.take_painted();
        assert_eq!(painted.pictures, 1);
        assert_eq!(codec_names(painted), ["Uncompressed", "ClearCodec"]);
        assert!(gfx.take_painted().is_empty(), "taken once");

        // Two whole frames in one message are two pictures.
        let mut two = Vec::new();
        for id in [8, 9] {
            two.extend(start_frame(id));
            two.extend(wts2_progressive_grey(1, (0, 0, 8, 8)));
            two.extend(end_frame(id));
        }
        gfx.dispatch_pdus(&two);
        let painted = gfx.take_painted();
        assert_eq!(painted.pictures, 2);
        assert_eq!(codec_names(painted), ["Progressive"]);
    }

    #[test]
    fn a_frame_that_sends_the_frontend_no_bitmap_is_no_picture() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(0, 64, 64);
        stream.extend(map_surface(0, 0, 0));
        // An empty frame, a frame of H.264 alone, which the frontend
        // counts, and a frame whose only stream is refused.
        stream.extend(start_frame(1));
        stream.extend(end_frame(1));
        stream.extend(start_frame(2));
        stream.extend(avc420_wts1(0, (0, 0, 64, 64)));
        stream.extend(end_frame(2));
        stream.extend(start_frame(3));
        stream.extend(wts1(0, CODEC_PLANAR, (0, 0, 4, 4), &[]));
        stream.extend(end_frame(3));
        let (bitmaps, nals, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty());
        assert_eq!(nals.len(), 1);
        assert!(gfx.take_painted().is_empty());
    }

    #[test]
    fn bitmaps_outside_a_frame_are_one_picture_a_message() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(map_surface(1, 0, 0));
        stream.extend(wts1_uncompressed(1, (0, 0, 2, 2), 0x33));
        stream.extend(wts1_uncompressed(1, (2, 2, 4, 4), 0x44));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 2);
        let painted = gfx.take_painted();
        assert_eq!(painted.pictures, 1);
        assert_eq!(codec_names(painted), ["Uncompressed"]);
        // And what is painted before a START_FRAME is not that frame's.
        let mut stream = wts1_uncompressed(1, (0, 0, 2, 2), 0x55);
        stream.extend(start_frame(1));
        stream.extend(wts1_uncompressed(1, (0, 0, 2, 2), 0x66));
        stream.extend(end_frame(1));
        gfx.dispatch_pdus(&stream);
        assert_eq!(gfx.take_painted().pictures, 2);
    }

    #[test]
    fn a_frame_left_open_is_counted_when_the_next_one_starts() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(map_surface(1, 0, 0));
        stream.extend(start_frame(1));
        stream.extend(wts1_uncompressed(1, (0, 0, 2, 2), 0x33));
        gfx.dispatch_pdus(&stream);
        assert!(gfx.take_painted().is_empty());
        gfx.dispatch_pdus(&start_frame(2));
        assert_eq!(gfx.take_painted().pictures, 1);
        gfx.dispatch_pdus(&end_frame(2));
        assert!(gfx.take_painted().is_empty(), "frame 2 painted nothing");
    }

    #[test]
    fn a_fill_is_a_picture_of_no_codec_and_a_copy_shows_what_was_decoded_unseen() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 8, 8);
        stream.extend(map_surface(1, 0, 0));
        stream.extend(start_frame(1));
        stream.extend(solid_fill(1, (1, 2, 3), &[(0, 0, 4, 4)]));
        stream.extend(end_frame(1));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 1);
        let painted = gfx.take_painted();
        assert_eq!(painted.pictures, 1);
        assert!(painted.codecs.is_empty());

        // Decoded into a surface with no mapping, where the frontend sees
        // nothing, then copied to the one that shows: the picture is the
        // copy's frame, its codec the decoded stream's.
        let mut stream = create_surface(2, 8, 8);
        stream.extend(start_frame(2));
        stream.extend(wts1_uncompressed(2, (0, 0, 4, 4), 0x77));
        stream.extend(end_frame(2));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty());
        assert_eq!(gfx.take_painted().pictures, 0);
        let mut stream = start_frame(3);
        stream.extend(surface_to_surface(2, 1, (0, 0, 4, 4), (0, 0)));
        stream.extend(end_frame(3));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 1);
        let painted = gfx.take_painted();
        assert_eq!(painted.pictures, 1);
        assert_eq!(codec_names(painted), ["Uncompressed"]);
    }

    fn wts1(surface: u16, codec: u16, rect: (u16, u16, u16, u16), bmp: &[u8]) -> Vec<u8> {
        let mut b = le16(&[surface, codec]);
        b.push(0x20);
        b.extend(le16(&[rect.0, rect.1, rect.2, rect.3]));
        b.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
        b.extend_from_slice(bmp);
        pdu(CMDID_WIRE_TO_SURFACE_1, &b)
    }

    fn avc_wts2_with(surface: u16, codec: u16, bmp: &[u8]) -> Vec<u8> {
        let mut b = le16(&[surface, codec]);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.push(0x20);
        b.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
        b.extend_from_slice(bmp);
        pdu(CMDID_WIRE_TO_SURFACE_2, &b)
    }

    const P_SLICE: [u8; 6] = [0, 0, 0, 1, 0x41, 0x9A];

    fn lc0_packet(regions: &[(u16, u16, u16, u16)], h264: &[u8], aux: &[u8]) -> Vec<u8> {
        let s1 = encode_avc420(regions, h264);
        let s2 = encode_avc420(regions, aux);
        encode_avc444(0, s1.len() as u32, &s1, &s2)
    }

    fn lc1_packet(regions: &[(u16, u16, u16, u16)], h264: &[u8]) -> Vec<u8> {
        let s1 = encode_avc420(regions, h264);
        encode_avc444(1, s1.len() as u32, &s1, &[])
    }

    fn lc2_packet(regions: &[(u16, u16, u16, u16)], aux: &[u8]) -> Vec<u8> {
        let s2 = encode_avc420(regions, aux);
        encode_avc444(2, s2.len() as u32, &s2, &[])
    }

    fn delete_surface(id: u16) -> Vec<u8> {
        pdu(CMDID_DELETE_SURFACE, &id.to_le_bytes())
    }

    #[test]
    fn an_h264_frame_for_a_missing_surface_hands_nothing_on() {
        // CH-3: a WTS1 naming a surface that does not exist is dropped
        // before its payload is read, whatever the id.
        let mut gfx = RdpgfxHandler::new();
        let mut message = Vec::new();
        for id in 100..200u16 {
            let mut body = id.to_le_bytes().to_vec();
            body.extend_from_slice(&CODEC_AVC420.to_le_bytes());
            message.extend(pdu(CMDID_WIRE_TO_SURFACE_1, &body));
            message.extend(avc420_wts1_with(id, (0, 0, 8, 8), &[(0, 0, 8, 8)], &IDR));
        }
        let (bitmaps, nals, _) = gfx.dispatch_pdus(&message);
        assert!(bitmaps.is_empty() && nals.is_empty());
        assert!(gfx.surfaces.is_empty());
    }

    // ---- pixels core does not hold ----------------------------------------

    /// The colour the surfaces core fills start with, and how it reads back.
    const FILL: (u8, u8, u8) = (1, 2, 3);
    const FILLED: [u8; 4] = [3, 2, 1, 0xFF];

    /// grd's NVENC shape at a size a test can afford: H.264 goes into
    /// surface 2, unmapped and padded to 64 rows, and is copied into surface
    /// 1, a 64x48 monitor mapped at (100, 0). The frontend draws the
    /// picture, and core's buffer of surface 2 stays as it was made. Surface
    /// 3, 16x16 at (0, 100), is one core fills, and 1 and 3 start filled, so
    /// that what a copy writes into them shows.
    fn drawn_by_the_frontend() -> RdpgfxHandler {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 64, 48);
        setup.extend(map_surface(1, 100, 0));
        setup.extend(create_surface(2, 64, 64));
        setup.extend(create_surface(3, 16, 16));
        setup.extend(map_surface(3, 0, 100));
        setup.extend(solid_fill(1, FILL, &[(0, 0, 64, 48)]));
        setup.extend(solid_fill(3, FILL, &[(0, 0, 16, 16)]));
        setup.extend(avc420_wts1_with(2, (0, 0, 64, 64), &[(0, 0, 64, 64)], &IDR));
        gfx.dispatch_pdus(&setup);
        gfx
    }

    /// A copy takes "the pixels in the source rectangle" (MS-RDPEGFX
    /// 3.3.5.5), and core has none of a picture the frontend draws: its
    /// buffer is black there. So a copy out of such a surface draws nothing,
    /// neither a bitmap nor into its destination, where it would draw that
    /// black. grd's identity copy of a damage rect is the first.
    #[test]
    fn a_copy_out_of_a_surface_whose_pixels_core_does_not_hold_draws_nothing() {
        let mut gfx = drawn_by_the_frontend();
        let mut copies = surface_to_surface(2, 1, (8, 8, 24, 24), (8, 8));
        copies.extend(surface_to_surface(2, 1, (0, 0, 16, 16), (40, 30)));
        copies.extend(surface_to_surface(2, 3, (0, 0, 16, 16), (0, 0)));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&copies);
        assert!(bitmaps.is_empty(), "no black bitmap");
        for (s, x, y) in [(1, 8, 8), (1, 40, 30), (3, 0, 0)] {
            assert_eq!(px(surface(&gfx, s), x, y), FILLED);
        }
    }

    /// The same for the bitmap cache (3.3.5.6 and 3.3.5.7): an entry taken
    /// from such a surface holds nothing core could draw, so replaying it
    /// draws nothing. It still takes its slot, since the server now means
    /// it by that slot, and the pixels it replaced must not come back.
    #[test]
    fn a_cache_entry_out_of_a_surface_whose_pixels_core_does_not_hold_draws_nothing() {
        let mut gfx = drawn_by_the_frontend();
        let mut stream = surface_to_cache(3, 7, (0, 0, 8, 8));
        stream.extend(surface_to_cache(2, 7, (0, 0, 8, 8)));
        stream.extend(cache_to_surface(7, 1, &[(0, 0), (32, 16)]));
        stream.extend(surface_to_cache(2, 8, (8, 8, 16, 16)));
        stream.extend(cache_to_surface(8, 3, &[(4, 4)]));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert!(bitmaps.is_empty());
        for (s, x, y) in [(1, 0, 0), (1, 32, 16), (3, 4, 4)] {
            assert_eq!(px(surface(&gfx, s), x, y), FILLED);
        }
    }

    /// Where a copy or a cache entry without pixels lands, core's buffer
    /// no longer says what the surface holds: the server put the frontend's
    /// picture there, which core never saw. So that surface's pixels are
    /// not held either, and a copy or a cache entry out of it draws nothing
    /// rather than what the buffer held before.
    #[test]
    fn a_surface_reached_by_pixels_core_does_not_hold_holds_none_either() {
        let reaches = [
            surface_to_surface(2, 3, (0, 0, 16, 16), (0, 0)),
            [
                surface_to_cache(2, 9, (0, 0, 16, 16)),
                cache_to_surface(9, 3, &[(0, 0)]),
            ]
            .concat(),
        ];
        for (i, reach) in reaches.iter().enumerate() {
            let mut gfx = drawn_by_the_frontend();
            gfx.dispatch_pdus(reach);
            let mut out = surface_to_surface(3, 1, (0, 0, 16, 16), (0, 0));
            out.extend(surface_to_cache(3, 10, (0, 0, 16, 16)));
            out.extend(cache_to_surface(10, 1, &[(16, 0)]));
            let (bitmaps, _, _) = gfx.dispatch_pdus(&out);
            assert!(bitmaps.is_empty(), "reach {i}");
            for (x, y) in [(0, 0), (16, 0)] {
                assert_eq!(px(surface(&gfx, 1), x, y), FILLED, "reach {i}");
            }
        }
    }

    // ---- what the whole picture does not honour ----------------------------

    /// What this thread logged at debug saying a command is not honoured.
    fn unhonoured() -> Vec<String> {
        crate::test_log::records()
            .into_iter()
            .filter(|(level, m)| *level == log::Level::Debug && m.contains("is not honoured"))
            .map(|(_, m)| m)
            .collect()
    }

    /// RDPGFX_SURFACE_TO_SURFACE_PDU (2.2.2.5) to every one of `points`.
    /// RDPGFX_SURFACE_TO_SURFACE_PDU (MS-RDPEGFX 2.2.2.5) to every point.
    fn surface_to_surface_points(
        src: u16,
        dst: u16,
        rect: (u16, u16, u16, u16),
        points: &[(u16, u16)],
    ) -> Vec<u8> {
        let count = u16::try_from(points.len()).unwrap();
        let mut b = le16(&[src, dst, rect.0, rect.1, rect.2, rect.3, count]);
        for p in points {
            b.extend(le16(&[p.0, p.1]));
        }
        pdu(CMDID_SURFACE_TO_SURFACE, &b)
    }

    /// On `drawn_by_the_frontend`'s surfaces, where surface 2 is the frontend's, one of
    /// each command a picture drawn whole cannot honour, in the order the
    /// line for each is expected.
    fn commands_the_whole_picture_does_not_honour() -> Vec<Vec<u8>> {
        vec![
            surface_to_surface(2, 1, (0, 0, 16, 16), (40, 30)),
            surface_to_surface_points(2, 1, (8, 8, 24, 24), &[(8, 8), (8, 8)]),
            surface_to_surface(3, 2, (0, 0, 8, 8), (0, 0)),
            solid_fill(2, FILL, &[(0, 0, 8, 8)]),
            surface_to_cache(2, 7, (0, 0, 8, 8)),
            [
                surface_to_cache(3, 8, (0, 0, 8, 8)),
                cache_to_surface(8, 2, &[(0, 0)]),
            ]
            .concat(),
            wts1_uncompressed(2, (0, 0, 4, 4), 0x11),
        ]
    }

    /// The raw H.264 path draws each H.264 picture where its surface
    /// shows, in the rectangles its stream names, which is exact for what
    /// grd sends and for a Windows server's video on its desktop's surface
    /// (SC-19), and for nothing that takes pixels out of a picture. Each command that needs more is
    /// named at debug, once a channel for each, however often it comes, so
    /// that a server that composes shows in a log rather than mis-rendering
    /// in silence: a copy out of an H.264 surface that its picture cannot
    /// follow or to more than one point (2.2.2.5), and a copy, a fill
    /// (2.2.2.4), a cache command (2.2.2.6, 2.2.2.7) or uncompressed data
    /// (2.2.2.1) onto one. A picture's regionRects (2.2.4.4) are not among
    /// them (`a_picture_that_leaves_part_of_its_surface_out_says_nothing`).
    #[test]
    fn each_command_the_whole_picture_does_not_honour_is_said_once_a_channel() {
        let said = |what: &str| {
            format!(
                "[rdpgfx] {what} (surface 2) is not honoured: the frontend draws each \
                 H.264 picture where its surface shows (said once a channel)"
            )
        };
        let expected = [
            said("SURFACE_TO_SURFACE out of an H.264 surface that its picture cannot follow"),
            said("SURFACE_TO_SURFACE of an H.264 surface to more than one point"),
            said("SURFACE_TO_SURFACE onto an H.264 surface"),
            said("SOLIDFILL onto an H.264 surface"),
            said("SURFACE_TO_CACHE out of an H.264 surface"),
            said("CACHE_TO_SURFACE onto an H.264 surface or of an entry taken from one"),
            said("WIRE_TO_SURFACE of uncompressed data onto an H.264 surface"),
        ];
        let mut gfx = drawn_by_the_frontend();
        crate::test_log::install();
        let commands = commands_the_whole_picture_does_not_honour();
        for command in commands.iter().chain(&commands) {
            gfx.dispatch_pdus(command);
        }
        assert_eq!(unhonoured(), expected);
    }

    /// A cache entry taken from an H.264 surface is not honoured wherever
    /// it is replayed, a surface core fills included, since it draws
    /// nothing there; that is the same line as one replayed onto an H.264
    /// surface.
    #[test]
    fn an_entry_without_pixels_replayed_anywhere_is_said() {
        let mut gfx = drawn_by_the_frontend();
        gfx.dispatch_pdus(&surface_to_cache(2, 7, (0, 0, 8, 8)));
        crate::test_log::install();
        gfx.dispatch_pdus(&cache_to_surface(7, 3, &[(0, 0)]));
        assert_eq!(
            unhonoured(),
            [
                "[rdpgfx] CACHE_TO_SURFACE onto an H.264 surface or of an entry taken \
              from one (surface 3) is not honoured: the frontend draws each H.264 \
              picture where its surface shows (said once a channel)"
            ]
        );
    }

    /// grd sends a picture of its render surface and then one
    /// SurfaceToSurface per damage rect, each to its own place
    /// (`blit_surface_to_surface`, grd-rdp-dvc-graphics-pipeline.c), which
    /// the whole picture already shows, so nothing is said. Nor for a copy
    /// of the whole surface to another place, which only moves where the
    /// picture shows (`shown_at`). This test's pictures cover their surface;
    /// grd's real ones carry its damage rects as regionRects, and say
    /// nothing either (below). A pin: nothing said it before.
    #[test]
    fn grds_identity_copies_and_a_whole_surface_moved_say_nothing() {
        let mut gfx = drawn_by_the_frontend();
        crate::test_log::install();
        for frame in 1..=3 {
            gfx.dispatch_pdus(&start_frame(frame));
            gfx.dispatch_pdus(&avc420_wts1_with(
                2,
                (0, 0, 64, 64),
                &[(0, 0, 64, 64)],
                &P_SLICE,
            ));
            for rect in [(8, 8, 24, 24), (0, 0, 64, 48), (32, 0, 64, 16)] {
                gfx.dispatch_pdus(&surface_to_surface(2, 1, rect, (rect.0, rect.1)));
            }
            gfx.dispatch_pdus(&end_frame(frame));
        }
        gfx.dispatch_pdus(&surface_to_surface(2, 1, (0, 0, 64, 64), (16, 0)));
        assert_eq!(unhonoured(), Vec::<String>::new());
    }

    /// grd's real pictures carry its damage as regionRects
    /// (`set_region_rects`, grd-rdp-dvc-graphics-pipeline.c) and its
    /// bounding box as the destRect from the surface's corner, and are each
    /// followed by one copy per damage rect, in place. Drawing them whole is
    /// exact for grd, whose picture outside the damage is what was there,
    /// and a line for the regionRects would come in every grd session, where
    /// it could not tell grd from a server that composes. So a grd session
    /// says nothing at all (CLAUDE.md: "`regionRects` (MS-RDPEGFX 2.2.4.4)
    /// are not applied and not logged").
    #[test]
    fn grds_real_pictures_say_nothing() {
        let damage = [(8, 8, 24, 24), (32, 0, 64, 16)];
        let mut gfx = drawn_by_the_frontend();
        crate::test_log::install();
        for frame in 1..=3 {
            gfx.dispatch_pdus(&start_frame(frame));
            gfx.dispatch_pdus(&avc420_wts1_with(2, (0, 0, 64, 24), &damage, &P_SLICE));
            for rect in damage {
                gfx.dispatch_pdus(&surface_to_surface(2, 1, rect, (rect.0, rect.1)));
            }
            gfx.dispatch_pdus(&end_frame(frame));
        }
        assert_eq!(unhonoured(), Vec::<String>::new());
    }

    /// Surfaces 1 and 3, 16x16, mapped at (100, 0) and (0, 100), and a
    /// picture of 1 that the frontend draws at 1's place.
    fn mapped_h264_surface() -> RdpgfxHandler {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 16, 16);
        setup.extend(map_surface(1, 100, 0));
        setup.extend(create_surface(3, 16, 16));
        setup.extend(map_surface(3, 0, 100));
        setup.extend(avc420_wts1_with(1, (0, 0, 16, 16), &[(0, 0, 16, 16)], &IDR));
        gfx.dispatch_pdus(&setup);
        gfx
    }

    /// A copy out of an H.264 surface draws nothing, so it is honoured only
    /// where the frontend's picture goes with it: out of an unmapped surface
    /// whose pictures the frontend draws, onto a mapped one, in place or
    /// whole, since `shown_at` then shows the picture there (grd's shape,
    /// above); and a copy of a surface onto itself in place, which changes
    /// nothing. A mapped surface's picture stays at its mapping, so a copy
    /// out of one into another surface draws nothing there, whole or in
    /// place, and so does one out of a surface that has no picture of its
    /// own, having lost its pixels to a copy. Each of those is said.
    #[test]
    fn a_copy_out_of_an_h264_surface_is_said_unless_its_picture_goes_with_it() {
        let said = |surface: u16| {
            vec![format!(
                "[rdpgfx] SURFACE_TO_SURFACE out of an H.264 surface that its picture \
                 cannot follow (surface {surface}) is not honoured: the frontend draws \
                 each H.264 picture where its surface shows (said once a channel)"
            )]
        };
        let none = Vec::<String>::new;
        let mapped_cases = [
            (surface_to_surface(1, 3, (0, 0, 16, 16), (0, 0)), said(1)),
            (surface_to_surface(1, 3, (0, 0, 8, 8), (0, 0)), said(1)),
            (surface_to_surface(1, 3, (4, 4, 12, 12), (4, 4)), said(1)),
            (surface_to_surface(1, 1, (0, 0, 8, 8), (8, 8)), said(1)),
            (surface_to_surface(1, 1, (4, 4, 12, 12), (4, 4)), none()),
        ];
        for (i, (copy, expected)) in mapped_cases.into_iter().enumerate() {
            let mut gfx = mapped_h264_surface();
            crate::test_log::install();
            let (bitmaps, _, _) = gfx.dispatch_pdus(&copy);
            assert!(bitmaps.is_empty());
            assert_eq!(unhonoured(), expected, "case {i}");
        }

        // Surface 4, unmapped, loses its pixels to a copy out of grd's
        // render surface, which shows its picture nowhere new by it.
        let mut gfx = drawn_by_the_frontend();
        crate::test_log::install();
        gfx.dispatch_pdus(&create_surface(4, 16, 16));
        gfx.dispatch_pdus(&surface_to_surface(2, 4, (0, 0, 16, 16), (0, 0)));
        assert_eq!(unhonoured(), said(2));
        gfx.unhonoured = UnhonouredSaid::default();
        crate::test_log::install();
        gfx.dispatch_pdus(&surface_to_surface(4, 3, (0, 0, 16, 16), (0, 0)));
        assert_eq!(unhonoured(), said(4));
    }

    /// On `drawn_by_the_frontend`'s surfaces, a fill, uncompressed data, a copy and a
    /// cache entry onto `dst`, each taken from `src`, which holds its pixels.
    fn commands_onto(dst: u16, src: u16) -> Vec<Vec<u8>> {
        vec![
            solid_fill(dst, FILL, &[(0, 0, 8, 8)]),
            wts1_uncompressed(dst, (0, 0, 4, 4), 0x11),
            surface_to_surface(src, dst, (0, 0, 8, 8), (8, 8)),
            [
                surface_to_cache(src, 9, (0, 0, 8, 8)),
                cache_to_surface(9, dst, &[(0, 0)]),
            ]
            .concat(),
        ]
    }

    /// A command onto a surface is not honoured where the frontend draws
    /// H.264 pictures over it, since the next of them covers it: the
    /// surface's own, or those of a surface whose latest copy put them on
    /// it (`shown_at`), as grd's render surface's are on its monitor. Where
    /// the frontend draws none, core's bitmap is what shows, so nothing is
    /// said: on a surface that lost its pixels only to a copy or a cache
    /// entry without them.
    #[test]
    fn a_command_onto_a_surface_is_said_only_under_the_frontends_pictures() {
        let said = |what: &str| {
            format!(
                "[rdpgfx] {what} (surface 1) is not honoured: the frontend draws each \
                 H.264 picture where its surface shows (said once a channel)"
            )
        };
        let under_pictures = [
            said("SOLIDFILL onto an H.264 surface"),
            said("WIRE_TO_SURFACE of uncompressed data onto an H.264 surface"),
            said("SURFACE_TO_SURFACE onto an H.264 surface"),
            said("CACHE_TO_SURFACE onto an H.264 surface or of an entry taken from one"),
        ];
        let mut gfx = drawn_by_the_frontend();
        gfx.dispatch_pdus(&surface_to_surface(2, 1, (0, 0, 64, 48), (0, 0)));
        crate::test_log::install();
        for command in commands_onto(1, 3) {
            gfx.dispatch_pdus(&command);
        }
        assert_eq!(unhonoured(), under_pictures);

        // Surface 3 loses its pixels to a copy out of grd's monitor, or
        // to a cache entry out of the render surface; surface 4 is one
        // core fills. What the reach itself said is not what is tested.
        let reaches = [
            [
                surface_to_surface(2, 1, (0, 0, 64, 48), (0, 0)),
                surface_to_surface(1, 3, (0, 0, 16, 16), (0, 0)),
            ]
            .concat(),
            [
                surface_to_cache(2, 7, (0, 0, 16, 16)),
                cache_to_surface(7, 3, &[(0, 0)]),
            ]
            .concat(),
        ];
        for (i, reach) in reaches.iter().enumerate() {
            let mut gfx = drawn_by_the_frontend();
            gfx.dispatch_pdus(&create_surface(4, 16, 16));
            gfx.dispatch_pdus(reach);
            assert!(!surface(&gfx, 3).pixels_held);
            gfx.unhonoured = UnhonouredSaid::default();
            crate::test_log::install();
            for command in commands_onto(3, 4) {
                gfx.dispatch_pdus(&command);
            }
            assert_eq!(unhonoured(), Vec::<String>::new(), "reach {i}");
        }
    }

    /// A handler with surface 1, 16x16, mapped at (0, 0).
    fn one_surface() -> RdpgfxHandler {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 16, 16);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        gfx
    }

    /// A picture of surface 1 in `codec` with `regions`, by WTS1 with its
    /// destRect at `origin` and reaching the surface's corner.
    fn picture_of_surface_1(
        codec: u16,
        origin: (u16, u16),
        regions: &[(u16, u16, u16, u16)],
    ) -> Vec<u8> {
        let bmp = if codec == CODEC_AVC420 {
            encode_avc420(regions, &IDR)
        } else {
            lc1_packet(regions, &IDR)
        };
        wts1(1, codec, (origin.0, origin.1, 16, 16), &bmp)
    }

    /// A picture's regionRects (2.2.4.4) are not applied, and nothing is
    /// said of them, whatever of its surface they leave out: of every codec,
    /// with rects that cover the surface, rects that leave part of it out,
    /// none at all, and rects that would cover it from the surface's corner
    /// but start at a destRect's further in (2.2.2.1). Each picture is still
    /// handed on.
    #[test]
    fn a_picture_that_leaves_part_of_its_surface_out_says_nothing() {
        for codec in [CODEC_AVC420, CODEC_AVC444, CODEC_AVC444V2] {
            let cases = vec![
                ((0, 0), vec![(0, 0, 16, 16)]),
                ((0, 0), vec![(0, 0, 16, 8)]),
                ((0, 0), vec![]),
                ((8, 8), vec![(0, 0, 16, 16)]),
            ];
            for (origin, regions) in cases {
                let case = format!("codec {codec:#x}, origin {origin:?}, regions {regions:?}");
                let mut gfx = one_surface();
                crate::test_log::install();
                let (bitmaps, nals, _) =
                    gfx.dispatch_pdus(&picture_of_surface_1(codec, origin, &regions));
                assert_eq!((bitmaps.len(), nals.len()), (0, 1), "{case}");
                assert_eq!(unhonoured(), Vec::<String>::new(), "{case}");
            }
        }
    }

    /// Uncompressed data onto an H.264 surface is said (2.2.2.1); WTS2
    /// carries none (2.2.2.2, CH-26).
    #[test]
    fn uncompressed_data_onto_an_h264_surface_is_said_by_wts1() {
        let said = vec![
            "[rdpgfx] WIRE_TO_SURFACE of uncompressed data onto an H.264 surface (surface 1) \
             is not honoured: the frontend draws each H.264 picture where its surface \
             shows (said once a channel)"
                .to_string(),
        ];
        let mut gfx = one_surface();
        gfx.dispatch_pdus(&picture_of_surface_1(
            CODEC_AVC420,
            (0, 0),
            &[(0, 0, 16, 16)],
        ));
        crate::test_log::install();
        gfx.dispatch_pdus(&wts1_uncompressed(1, (0, 0, 4, 4), 0x11));
        assert_eq!(unhonoured(), said);
    }

    /// Raw H.264 is drawn by the frontend, so the surface it is for no
    /// longer holds its pixels in core, from its first command on, whether
    /// or not that one parses.
    #[test]
    fn a_surface_the_frontend_draws_holds_no_pixels_even_when_unparseable() {
        for codec in [CODEC_AVC420, CODEC_AVC444, CODEC_AVC444V2] {
            let mut gfx = RdpgfxHandler::new();
            gfx.dispatch_pdus(&create_surface(1, 8, 8));
            let (_, nals, _) = gfx.dispatch_pdus(&wts1(1, codec, (0, 0, 8, 8), &[1]));
            assert!(nals.is_empty());
            assert!(!surface(&gfx, 1).pixels_held, "codec {codec:#x}");
        }
    }

    #[test]
    fn avc444_forwards_stream1_and_drops_lc2() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 8, 8);
        setup.extend(map_surface(1, 3, 4));
        gfx.dispatch_pdus(&setup);
        for codec in [CODEC_AVC444, CODEC_AVC444V2] {
            let lc0 = lc0_packet(&[(0, 0, 8, 8)], &IDR, &P_SLICE);
            let (_, nals, _) = gfx.dispatch_pdus(&wts1(1, codec, (2, 2, 8, 8), &lc0));
            assert_eq!(nals.len(), 1);
            assert_eq!((nals[0].dest_left, nals[0].dest_top), (3, 4));
            assert!(nals[0].is_key);
            assert_eq!(nals[0].data, IDR);
            let lc1 = lc1_packet(&[(0, 0, 8, 8)], &P_SLICE);
            let (_, nals, _) = gfx.dispatch_pdus(&wts1(1, codec, (0, 0, 8, 8), &lc1));
            assert_eq!(nals.len(), 1);
            assert!(!nals[0].is_key);
            assert_eq!(nals[0].data, P_SLICE);
            let lc2 = lc2_packet(&[(0, 0, 8, 8)], &P_SLICE);
            let (_, nals, _) = gfx.dispatch_pdus(&wts1(1, codec, (0, 0, 8, 8), &lc2));
            assert!(nals.is_empty(), "LC=2 has nothing a browser can decode");
        }
    }

    // ── surface blits clip to the right edge ─────────────────────────────────

    #[test]
    fn a_rect_past_the_right_edge_is_clipped_not_wrapped_into_the_next_row() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 2);
        stream.extend(map_surface(1, 0, 0));
        stream.extend(wts1_uncompressed(1, (2, 0, 6, 1), 0xAA));
        gfx.dispatch_pdus(&stream);
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 2, 0), [0xAA; 4]);
        assert_eq!(px(s, 3, 0), [0xAA; 4]);
        assert_eq!(px(s, 0, 1), [0; 4], "row 1 must not get row 0's overhang");
        assert_eq!(px(s, 1, 1), [0; 4]);
    }

    #[test]
    fn solid_fill_and_cache_replays_past_the_right_edge_are_clipped() {
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 2);
        stream.extend(solid_fill(1, (1, 1, 1), &[(2, 0, 5, 1)]));
        gfx.dispatch_pdus(&stream);
        let s = surface(&gfx, 1);
        assert_eq!(px(s, 2, 0), [1, 1, 1, 0xFF]);
        assert_eq!(px(s, 3, 0), [1, 1, 1, 0xFF]);
        assert_eq!(px(s, 0, 1), [0; 4], "solid fill wrapped");

        // a 2-wide cache entry replayed at x=3 of a 4-wide surface
        let mut stream = create_surface(2, 4, 2);
        stream.extend(surface_to_cache(1, 2, (2, 0, 4, 1)));
        stream.extend(cache_to_surface(2, 2, &[(3, 0)]));
        gfx.dispatch_pdus(&stream);
        let s = surface(&gfx, 2);
        assert_eq!(px(s, 3, 0), [1, 1, 1, 0xFF]);
        assert_eq!(px(s, 0, 1), [0; 4], "cache replay wrapped");
    }

    fn total_bytes(bitmaps: &[Bitmap]) -> usize {
        bitmaps.iter().map(|b| b.data.len()).sum()
    }

    #[test]
    fn copies_and_fills_overhanging_a_surface_emit_only_what_lies_on_it() {
        // CH-27: the blit was clipped but the bitmap kept the full rect, so
        // an overhang painted the desktop past the surface.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = create_surface(1, 4, 2);
        stream.extend(map_surface(1, 0, 0));
        stream.extend(solid_fill(1, (1, 1, 1), &[(2, 0, 5, 1)]));
        stream.extend(surface_to_cache(1, 2, (2, 0, 4, 1)));
        stream.extend(cache_to_surface(2, 1, &[(3, 0)]));
        stream.extend(surface_to_surface_points(1, 1, (2, 0, 4, 1), &[(3, 1)]));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&stream);
        assert_eq!(bitmaps.len(), 3);
        assert_eq!(rect_of(&bitmaps[0]), (2, 0, 3, 0, 2, 1));
        assert_eq!(rect_of(&bitmaps[1]), (3, 0, 3, 0, 1, 1));
        assert_eq!(rect_of(&bitmaps[2]), (3, 1, 3, 1, 1, 1));
        assert_eq!(bitmaps[1].data, [1, 1, 1, 0xFF]);
    }

    #[test]
    fn overlapping_copy_points_emit_no_more_than_their_bounding_box() {
        // CH-5: 64 points at (0, 0) of a 64x64 copy were 64 full bitmaps;
        // the painted area is one 64x64 block, read back from the surface.
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 64, 64);
        setup.extend(create_surface(2, 64, 64));
        setup.extend(map_surface(2, 0, 0));
        setup.extend(solid_fill(1, (1, 2, 3), &[(0, 0, 64, 64)]));
        gfx.dispatch_pdus(&setup);
        let points = vec![(0u16, 0u16); 64];
        let copy = surface_to_surface_points(1, 2, (0, 0, 64, 64), &points);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&copy);
        assert_eq!(bitmaps.len(), 1);
        assert_eq!(rect_of(&bitmaps[0]), (0, 0, 63, 63, 64, 64));
        assert_eq!(bitmaps[0].data, [3, 2, 1, 0xFF].repeat(64 * 64));

        gfx.dispatch_pdus(&surface_to_cache(1, 1, (0, 0, 64, 64)));
        let (bitmaps, _, _) = gfx.dispatch_pdus(&cache_to_surface(1, 2, &points));
        assert_eq!(bitmaps.len(), 1);
        let fills = vec![(0u16, 0u16, 64u16, 64u16); 64];
        let (bitmaps, _, _) = gfx.dispatch_pdus(&solid_fill(2, (9, 9, 9), &fills));
        assert_eq!(bitmaps.len(), 1);
        assert_eq!(total_bytes(&bitmaps), 64 * 64 * 4);
    }

    #[test]
    fn scattered_copy_points_still_emit_one_bitmap_each() {
        // The other side of the bounding box: disjoint small rects whose box
        // would be larger go out one by one, as before.
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 64, 64);
        setup.extend(map_surface(1, 0, 0));
        setup.extend(solid_fill(1, (1, 2, 3), &[(0, 0, 2, 2)]));
        gfx.dispatch_pdus(&setup);
        let copy = surface_to_surface_points(1, 1, (0, 0, 2, 2), &[(10, 10), (60, 60)]);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&copy);
        assert_eq!(bitmaps.len(), 2);
        assert_eq!(rect_of(&bitmaps[0]), (10, 10, 11, 11, 2, 2));
        assert_eq!(rect_of(&bitmaps[1]), (60, 60, 61, 61, 2, 2));
    }

    #[test]
    fn the_copies_of_one_message_are_held_to_a_budget() {
        // CH-5: past the budget a copy still paints the surface but emits no
        // bitmap, with one warning a message; the next message starts afresh.
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        gfx.copy_budget = 3 * 16 * 16 * 4;
        let mut setup = create_surface(1, 16, 16);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        let fill = solid_fill(1, (1, 2, 3), &[(0, 0, 16, 16)]);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&fill.repeat(5));
        assert_eq!(bitmaps.len(), 3);
        let warned: Vec<_> = crate::test_log::records_above_trace()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .collect();
        assert_eq!(warned.len(), 1, "{warned:?}");
        let (bitmaps, _, _) = gfx.dispatch_pdus(&fill);
        assert_eq!(bitmaps.len(), 1);
    }

    #[test]
    fn the_copy_budget_holds_every_surface_repainted_once() {
        assert_eq!(RdpgfxHandler::new().copy_budget, MAX_SURFACE_BYTES);
    }

    /// The pixel at (`x`, `y`) of surface `id`, BGRA.
    fn pixel(gfx: &RdpgfxHandler, id: u16, x: usize, y: usize) -> [u8; 4] {
        let s = &gfx.surfaces[&id];
        let at = (y * usize::from(s.width) + x) * 4;
        s.data[at..at + 4].try_into().unwrap()
    }

    /// Painting, not only emitting, is held to a budget a message: a
    /// SOLIDFILL of 65,535 full-surface rects costs the server 512 KB and
    /// the client 16 TiB of writes otherwise. Past the budget the rest of
    /// the message's fills, copies and cache replays paint nothing, with
    /// one warning, and the surface no longer holds what the server drew;
    /// the next message starts afresh.
    #[test]
    fn the_paint_of_one_message_is_held_to_a_budget() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        gfx.paint.budget = 2 * 4 * 4 * 4;
        let mut setup = create_surface(1, 16, 16);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);
        let fill = solid_fill(1, (1, 2, 3), &[(0, 0, 4, 4), (4, 0, 8, 4), (8, 0, 12, 4)]);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&fill);
        assert_eq!(pixel(&gfx, 1, 0, 0), [3, 2, 1, 0xFF]);
        assert_eq!(pixel(&gfx, 1, 4, 0), [3, 2, 1, 0xFF]);
        assert_eq!(pixel(&gfx, 1, 8, 0), [0, 0, 0, 0], "past the budget");
        assert_eq!(bitmaps.len(), 2, "only what was painted is emitted");
        assert!(!gfx.surfaces[&1].pixels_held);
        let warned: Vec<_> = crate::test_log::records_above_trace()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .collect();
        assert_eq!(warned.len(), 1, "{warned:?}");
        // A fresh message has the budget again.
        let (bitmaps, _, _) = gfx.dispatch_pdus(&solid_fill(1, (1, 2, 3), &[(8, 0, 12, 4)]));
        assert_eq!(pixel(&gfx, 1, 8, 0), [3, 2, 1, 0xFF]);
        assert_eq!(bitmaps.len(), 1);
    }

    /// The same budget holds SURFACE_TO_SURFACE's destination points and
    /// CACHE_TO_SURFACE's: charged by the part of each that lies on the
    /// surface, before the write.
    #[test]
    fn the_paint_budget_holds_copies_and_cache_replays_too() {
        crate::test_log::install();
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 16, 16);
        setup.extend(map_surface(1, 0, 0));
        setup.extend(create_surface(2, 16, 16));
        setup.extend(solid_fill(2, (9, 9, 9), &[(0, 0, 4, 4)]));
        setup.extend(surface_to_cache(2, 1, (0, 0, 4, 4)));
        gfx.dispatch_pdus(&setup);
        gfx.paint.budget = 2 * 4 * 4 * 4;
        let copies = surface_to_surface_points(2, 1, (0, 0, 4, 4), &[(0, 0), (4, 0), (8, 0)]);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&copies);
        assert_eq!(pixel(&gfx, 1, 4, 0), [9, 9, 9, 0xFF]);
        assert_eq!(pixel(&gfx, 1, 8, 0), [0, 0, 0, 0], "past the budget");
        assert_eq!(bitmaps.len(), 2);
        let replays = cache_to_surface(1, 1, &[(0, 4), (4, 4), (8, 4)]);
        let (bitmaps, _, _) = gfx.dispatch_pdus(&replays);
        assert_eq!(pixel(&gfx, 1, 4, 4), [9, 9, 9, 0xFF]);
        assert_eq!(pixel(&gfx, 1, 8, 4), [0, 0, 0, 0], "past the budget");
        assert_eq!(bitmaps.len(), 2);
        let warned: Vec<_> = crate::test_log::records_above_trace()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .collect();
        assert_eq!(warned.len(), 2, "one a message: {warned:?}");
    }

    #[test]
    fn the_paint_budget_holds_every_surface_repainted_once() {
        assert_eq!(RdpgfxHandler::new().paint.budget, MAX_SURFACE_BYTES);
    }

    // ── length checks that cannot overflow a 32-bit usize ────────────────────

    #[test]
    fn a_maximum_pdu_length_after_the_first_pdu_stops_the_stream() {
        // With `offset + pdu_len` the sum wrapped on wasm32 for
        // pduLength = 0xFFFFFFFF at any offset > 0 and the body slice panicked.
        let mut gfx = RdpgfxHandler::new();
        let mut stream = end_frame(1);
        let mut bad = end_frame(2);
        bad[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        stream.extend(bad);
        stream.extend(end_frame(3));
        let (_, _, out) = gfx.dispatch_pdus(&stream);
        assert_eq!(out, vec![build_frame_ack(1, 0, 1)]);
    }

    #[test]
    fn a_maximum_bitmap_data_length_in_wts1_and_wts2_is_ignored() {
        let mut gfx = RdpgfxHandler::new();
        let mut setup = create_surface(1, 4, 4);
        setup.extend(map_surface(1, 0, 0));
        gfx.dispatch_pdus(&setup);

        let mut wts1 = wts1_uncompressed(1, (0, 0, 1, 1), 0x11);
        wts1[8 + 13..8 + 17].copy_from_slice(&u32::MAX.to_le_bytes());
        let (bitmaps, _, _) = gfx.dispatch_pdus(&wts1);
        assert!(bitmaps.is_empty());

        let mut wts2 = wts2_uncompressed(1, 0x22);
        wts2[8 + 9..8 + 13].copy_from_slice(&u32::MAX.to_le_bytes());
        let (bitmaps, _, _) = gfx.dispatch_pdus(&wts2);
        assert!(bitmaps.is_empty());
        assert!(surface(&gfx, 1).data.iter().all(|&v| v == 0));
    }

    // ---- the hold: bounded, and nothing lost or reordered ----------------

    mod hold {
        use super::*;
        use proptest::prelude::*;
        use std::collections::HashSet;

        /// Surfaces 0 to 3, 64x64: 0 mapped, the others unmapped, which is
        /// the shape of grd's padded monitors at a size a property can
        /// afford to make hundreds of times.
        fn small_surfaces() -> Vec<u8> {
            let mut setup = Vec::new();
            for id in 0..4 {
                setup.extend(create_surface(id, 64, 64));
            }
            setup.extend(map_surface(0, 0, 424));
            setup
        }

        /// A frame of `surface` whose access unit ends in `tag`.
        fn tagged_frame(surface: u16, tag: u16) -> Vec<u8> {
            let [hi, lo] = tag.to_be_bytes();
            avc420_wts1_with(
                surface,
                (0, 0, 64, 64),
                &[(0, 0, 64, 64)],
                &[0, 0, 0, 1, 0x41, hi, lo],
            )
        }

        /// The tags of what one dispatch handed on.
        fn tags(gfx: &mut RdpgfxHandler, message: &[u8]) -> Vec<u16> {
            let (_, nals, _) = gfx.dispatch_pdus(message);
            let tag = |data: &[u8]| match data {
                [.., hi, lo] => u16::from_be_bytes([*hi, *lo]),
                _ => u16::MAX,
            };
            nals.iter().map(|n| tag(&n.data)).collect()
        }

        fn within_the_bound(gfx: &RdpgfxHandler) -> bool {
            gfx.held.nals.len() <= MAX_HELD_EVENTS
        }

        /// Past the bound the oldest goes out where it is, which only a
        /// server doing what grd does not can cause. Said once for the
        /// handler, not once a frame: a server that goes past it in one
        /// frame goes past it in every one, 30 to 60 a second, and the first
        /// line says all there is to say.
        #[test]
        fn going_past_the_bound_is_said_once() {
            crate::test_log::install();
            let mut gfx = RdpgfxHandler::new();
            gfx.dispatch_pdus(&small_surfaces());
            let past = u16::try_from(MAX_HELD_EVENTS).unwrap() + 3;
            for frame in [1, 2] {
                gfx.dispatch_pdus(&start_frame(frame));
                for tag in 0..past {
                    gfx.dispatch_pdus(&tagged_frame(1, tag));
                }
                gfx.dispatch_pdus(&end_frame(frame));
            }
            let said = crate::test_log::records()
                .into_iter()
                .filter(|(level, m)| *level == log::Level::Warn && m.contains("held"))
                .count();
            assert_eq!(said, 1, "once");
        }

        /// What a server can send that the hold answers to, on surfaces 0 to
        /// 3.
        #[derive(Clone, Copy, Debug)]
        enum Op {
            Start,
            End,
            /// A surface and how many of its frames in a row, so that a frame
            /// often holds more than the bound.
            Frames(u16, u16),
            Copy(u16, u16),
            Map(u16),
            Create(u16),
            Delete(u16),
            Reset,
        }

        fn op() -> impl Strategy<Value = Op> {
            let surface = || 0u16..4;
            prop_oneof![
                1 => Just(Op::Start),
                1 => Just(Op::End),
                8 => (surface(), 1u16..=8).prop_map(|(s, n)| Op::Frames(s, n)),
                3 => (surface(), surface()).prop_map(|(a, b)| Op::Copy(a, b)),
                1 => surface().prop_map(Op::Map),
                1 => surface().prop_map(Op::Create),
                1 => surface().prop_map(Op::Delete),
                1 => Just(Op::Reset),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(128))]

            /// A frame that never ends, full of frames of a surface no copy
            /// places, holds no more than the bound, and what the bound lets
            /// out goes oldest first: nothing lost, nothing reordered.
            #[test]
            fn a_frame_that_never_ends_holds_no_more_than_the_bound(
                n in 0u16..60,
            ) {
                let mut gfx = RdpgfxHandler::new();
                gfx.dispatch_pdus(&small_surfaces());
                gfx.dispatch_pdus(&start_frame(1));
                let mut out = Vec::new();
                for tag in 0..n {
                    out.extend(tags(&mut gfx, &tagged_frame(1, tag)));
                    prop_assert!(within_the_bound(&gfx), "after {}", tag);
                }
                let held = gfx.held.nals.len();
                prop_assert_eq!(out.len() + held, usize::from(n));
                prop_assert_eq!(out, (0..n).take(usize::from(n) - held).collect::<Vec<_>>());
            }

            /// Whatever order these PDUs come in, and however they are split
            /// into messages, every event made comes out exactly once, each
            /// surface's in the order sent, the hold stays within its bound,
            /// and nothing is held once a frame has ended.
            #[test]
            fn every_event_comes_out_once_in_its_surfaces_order(
                messages in proptest::collection::vec(proptest::collection::vec(op(), 1..6), 0..60),
            ) {
                let mut gfx = RdpgfxHandler::new();
                gfx.dispatch_pdus(&small_surfaces());
                let mut alive: HashSet<u16> = (0..4).collect();
                let mut sent: HashMap<u16, u16> = HashMap::new();
                let (mut next_tag, mut frame_id) = (0u16, 0u32);
                let mut out = Vec::new();
                for ops in &messages {
                    let mut message = Vec::new();
                    for op in ops {
                        message.extend(match *op {
                            Op::Start => {
                                frame_id += 1;
                                start_frame(frame_id)
                            }
                            Op::End => end_frame(frame_id),
                            Op::Frames(s, n) => {
                                let mut frames = Vec::new();
                                for _ in 0..n {
                                    if alive.contains(&s) {
                                        sent.insert(next_tag, s);
                                    }
                                    frames.extend(tagged_frame(s, next_tag));
                                    next_tag += 1;
                                }
                                frames
                            }
                            Op::Copy(a, b) => surface_to_surface(a, b, (0, 0, 64, 64), (0, 0)),
                            Op::Map(s) => map_surface(s, u32::from(s) * 64, 0),
                            Op::Create(s) => {
                                alive.insert(s);
                                create_surface(s, 64, 64)
                            }
                            Op::Delete(s) => {
                                alive.remove(&s);
                                delete_surface(s)
                            }
                            Op::Reset => {
                                alive.clear();
                                reset_graphics(256, 64)
                            }
                        });
                    }
                    out.extend(tags(&mut gfx, &message));
                    prop_assert!(within_the_bound(&gfx));
                }
                out.extend(tags(&mut gfx, &end_frame(frame_id)));
                prop_assert!(gfx.held.nals.is_empty());

                let mut once = out.clone();
                once.sort_unstable();
                let mut made: Vec<u16> = sent.keys().copied().collect();
                made.sort_unstable();
                prop_assert_eq!(once, made, "each event once, and only those made");
                let mut last: HashMap<u16, u16> = HashMap::new();
                for tag in out {
                    let surface = sent[&tag];
                    if let Some(before) = last.insert(surface, tag) {
                        prop_assert!(before < tag, "surface {}: {} after {}", surface, tag, before);
                    }
                }
            }
        }
    }
}
