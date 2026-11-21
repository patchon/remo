//! The graphics channel as a server and a frontend drive it together, a
//! command at a time: `RdpgfxHandler` through its public API, in the mode the
//! browser runs it (frames acknowledged once decoded, pictures on a surface
//! core composes kept by the frontend, their pixels read back where core
//! reads them) or the mode the live harness runs it (core acknowledges at
//! END_FRAME, nothing kept), and every output held to the handler's
//! contract (`gfx_support::Model`).
//!
//! The `rdpgfx_dispatch` target hands the dispatcher bytes, so most of its
//! inputs end at a length field; this one builds each command well formed
//! from the input's fields (MS-RDPEGFX 2.2.2), its lengths its own, so the
//! fuzzer's mutations land in what a command says: which surfaces exist and
//! where they are mapped, which frames are open, what is cached, which
//! pictures are kept, and what each codec's stream holds. A command of raw
//! bytes keeps malformed PDUs in reach.
//!
//! # `gfx_ops`'s input
//!
//! The first byte's low bit picks the mode: set for the browser's. Then
//! commands, each a tag byte, taken modulo 26, and its operands. Surface ids
//! are taken modulo 8 and cache slots are 1 to 16, so that commands meet; a
//! rectangle is four bytes, left, top, right and bottom, but for the codecs'
//! streams, whose rectangles a real server's reach past 255 and are four
//! little-endian u16; lengths are little-endian u16. PDUs gather into one
//! message until tag 0 or the end.
//!
//! | tag | command | operands |
//! |---|---|---|
//! | 0 | the message so far, to the handler | none |
//! | 1 | CreateSurface, 1 to 256 a side | `id`, `w`, `h`, `format` |
//! | 2 | CreateSurface, up to 4,096 a side | `id`, `w: u16`, `h: u16` |
//! | 3 | DeleteSurface | `id` |
//! | 4 | MapSurfaceToOutput | `id`, `x: u16`, `y: u16` |
//! | 5 | StartFrame | `frame` |
//! | 6 | EndFrame | `frame` |
//! | 7 | SolidFill, 0 to 4 rectangles | `id`, `r`, `g`, `b`, `n`, rectangles |
//! | 8 | WireToSurface1, uncompressed, the size its rectangle says | `id`, rectangle, `fill` |
//! | 9 | WireToSurface1, AVC420 (2.2.4.4), 0 to 5 regions | `id`, rectangle, `n`, regions, picture |
//! | 10 | WireToSurface1, AVC444 or AVC444v2 (2.2.4.5) | `lc`, `id`, rectangle, `n`, regions, two pictures |
//! | 11 | SurfaceToSurface, 0 to 3 points | `src`, `dst`, rectangle, `n`, points |
//! | 12 | SurfaceToCache | `id`, `slot`, rectangle |
//! | 13 | CacheToSurface, 0 to 3 points | `slot`, `id`, `n`, points |
//! | 14 | EvictCacheEntry | `slot` |
//! | 15 | ResetGraphics, 0 to 3 monitors | `w: u16`, `h: u16`, `n`, monitors |
//! | 16 | WireToSurface1, ClearCodec (2.2.4.1) | `id`, rectangle of u16, `len: u16`, stream |
//! | 17 | WireToSurface1, Planar (2.2.4.3) | `id`, rectangle of u16, `len: u16`, stream |
//! | 18 | WireToSurface2, Progressive (2.2.4.2) | `id`, `context`, `len: u16`, stream |
//! | 19 | any command, its body raw | `cmd`, `len: u16`, body |
//! | 20 | CapsConfirm, one of the eleven versions | `version`, `flags: u32` |
//! | 21 | DeleteEncodingContext (2.2.2.3) | `id`, `context` |
//! | 22 | CacheImportReply, 0 to 7 slots | `n`, slots |
//! | 23 | the frontend answers the read awaited | `how`: pixels, none, too few, another ticket |
//! | 24 | the frontend has decoded a picture of a frame an event carried | `which` |
//! | 25 | WireToSurface1 of any codec id | `id`, `codec: u16`, rectangle of u16, `len: u16`, stream |
//!
//! A picture is `kind`: an IDR slice, a P slice, nothing, or `len: u8` bytes
//! of its own.
//!
//! # The codec targets' input
//!
//! `gfx_clear`, `gfx_planar` and `gfx_progressive` spend the input on one
//! codec's streams: the first byte picks the mode (bit 0), the surface (bits
//! 1 and 2: 64 x 64, 256 x 256, 1,280 x 800, or `w: u16`, `h: u16` next, up
//! to 4,096), a second surface of 64 x 64 (bit 3) and a fill under the first
//! (bit 4). Then the streams, each behind a little-endian u16 length (the
//! last taking what is left), each its control byte, a rectangle of four
//! little-endian u16 (ClearCodec and Planar) or a context byte
//! (Progressive), and the stream, each sent as a
//! message of its own. The control byte's bits: 0 a StartFrame before it, 1
//! an EndFrame after it, 2 onto the second surface, 3 a ResetGraphics and
//! the surfaces made again before it, 4 a DeleteEncodingContext (Progressive)
//! or the surface made again (the others) before it, 5 a copy of its
//! rectangle into the second surface after it, 6 the read awaited answered,
//! 7 the frontend's report for the last frame's pictures.

use crate::gfx_support::{message, wire, Input, Model};
use crate::session_support::chunks;
use remo_core::protocol::rdpgfx::RdpgfxHandler;

/// The codecs core decodes in the graphics channel (MS-RDPEGFX 2.2.2.1).
const CLEARCODEC: u16 = 0x0008;
const PROGRESSIVE: u16 = 0x0009;
const PLANAR: u16 = 0x000A;
/// RDPGFX_CMDID_DELETEENCODINGCONTEXT (MS-RDPEGFX 2.2.2.3).
const CMDID_DELETE_ENCODING_CONTEXT: u16 = 0x0003;
/// The capability sets' versions (MS-RDPEGFX 2.2.3), FreeRDP's erroneous
/// 10.6 number among them, as the client advertises it.
const VERSIONS: [u32; 11] = [
    0x0008_0004,
    0x0008_0105,
    0x000A_0002,
    0x000A_0100,
    0x000A_0200,
    0x000A_0301,
    0x000A_0400,
    0x000A_0502,
    0x000A_0600,
    0x000A_0601,
    0x000A_0701,
];
/// The widest side a command of this target makes a surface: 64 MiB of
/// pixels, so that a few of them stay within libFuzzer's 2 GiB.
const WIDEST: u16 = 4096;

type Rect = (u16, u16, u16, u16);

fn surface(b: u8) -> u16 {
    u16::from(b % 8)
}

fn slot(b: u8) -> u16 {
    1 + u16::from(b % 16)
}

fn rect(input: &mut Input) -> Option<Rect> {
    Some((
        u16::from(input.u8()?),
        u16::from(input.u8()?),
        u16::from(input.u8()?),
        u16::from(input.u8()?),
    ))
}

/// A rectangle of four little-endian u16, for a codec's stream.
fn rect16(input: &mut Input) -> Option<Rect> {
    Some((input.u16()?, input.u16()?, input.u16()?, input.u16()?))
}

fn rects(input: &mut Input, most: u8) -> Option<Vec<Rect>> {
    let n = input.u8()? % (most + 1);
    (0..n).map(|_| rect(input)).collect()
}

fn points(input: &mut Input) -> Option<Vec<(u16, u16)>> {
    let n = input.u8()? % 4;
    (0..n)
        .map(|_| Some((u16::from(input.u8()?), u16::from(input.u8()?))))
        .collect()
}

/// A picture's Annex B bytes, by its kind byte.
fn picture(input: &mut Input) -> Option<Vec<u8>> {
    Some(match input.u8()? % 4 {
        0 => wire::IDR.to_vec(),
        1 => wire::P_SLICE.to_vec(),
        2 => Vec::new(),
        _ => {
            let len = usize::from(input.u8()?);
            input.up_to(len).to_vec()
        }
    })
}

fn sized_bytes<'a>(input: &mut Input<'a>) -> Option<&'a [u8]> {
    let len = usize::from(input.u16()?);
    Some(input.up_to(len))
}

fn create_surface(id: u16, w: u16, h: u16, format: u8) -> Vec<u8> {
    let mut b = wire::le16(&[id, w, h]);
    b.push(format);
    wire::pdu(wire::CMDID_CREATE_SURFACE, &b)
}

fn wts2(id: u16, codec: u16, context: u32, stream: &[u8]) -> Vec<u8> {
    let mut b = wire::le16(&[id, codec]);
    b.extend_from_slice(&context.to_le_bytes());
    b.push(0x20);
    b.extend_from_slice(
        &u32::try_from(stream.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    b.extend_from_slice(stream);
    wire::pdu(wire::CMDID_WIRE_TO_SURFACE_2, &b)
}

fn reset_graphics(w: u32, h: u32, monitors: &[Rect]) -> Vec<u8> {
    let mut b = w.to_le_bytes().to_vec();
    b.extend_from_slice(&h.to_le_bytes());
    b.extend_from_slice(&u32::try_from(monitors.len()).unwrap_or(0).to_le_bytes());
    for (i, m) in monitors.iter().enumerate() {
        for v in [m.0, m.1, m.2, m.3] {
            b.extend_from_slice(&(u32::from(v) * 8).to_le_bytes());
        }
        b.extend_from_slice(&u32::from(i == 0).to_le_bytes());
    }
    wire::pdu(wire::CMDID_RESET_GRAPHICS, &b)
}

fn uncompressed(id: u16, r: Rect, fill: u8) -> Vec<u8> {
    let pixels = usize::from(r.2.saturating_sub(r.0)) * usize::from(r.3.saturating_sub(r.1));
    wire::wts1(id, wire::CODEC_UNCOMPRESSED, r, &vec![fill; pixels * 4])
}

/// One handler, what the model knows of it, and the PDUs gathered for its
/// next message.
struct Run {
    gfx: RdpgfxHandler,
    model: Model,
    pending: Vec<u8>,
    /// Every message sent, kept when the input is wanted as a capture.
    sent: Option<Vec<Vec<u8>>>,
}

impl Run {
    fn new(decode: bool) -> Self {
        // Every record the handler writes is formatted, as in the browser
        // (`crate::logging`): the four graphics targets all begin here.
        crate::logging::all();
        let mut gfx = RdpgfxHandler::new();
        gfx.set_ack_frames_when_decoded(decode);
        Self {
            gfx,
            model: Model::new(decode),
            pending: Vec::new(),
            sent: None,
        }
    }

    fn add(&mut self, pdu: &[u8]) {
        self.pending.extend_from_slice(pdu);
    }

    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let pdus = std::mem::take(&mut self.pending);
        let message = message(&pdus);
        // Every message here is a well-formed ZGFX segment, so the handler
        // refuses none; one it did would be its own finding, which the
        // model's next call would show as output after a lost stream.
        if let Ok(out) = self.gfx.process(&message) {
            self.model.after(&mut self.gfx, out, true);
        }
        if let Some(sent) = &mut self.sent {
            sent.push(message);
        }
    }

    /// The frontend's answer to the read awaited, `how`: its pixels, none,
    /// a row too few, or pixels under a ticket not awaited.
    fn answer(&mut self, how: u8) {
        let Some(read) = self.model.waiting else {
            return;
        };
        let size = usize::from(read.width) * usize::from(read.height) * 4;
        let pattern = |len: usize| -> Vec<u8> {
            (0..len)
                .map(|i| u8::try_from(i % 251).unwrap_or(0))
                .collect()
        };
        let out = match how % 4 {
            0 => self.gfx.picture_pixels(read.ticket, Some(&pattern(size))),
            1 => self.gfx.picture_pixels(read.ticket, None),
            2 => self.gfx.picture_pixels(
                read.ticket,
                Some(&pattern(size.saturating_sub(usize::from(read.width) * 4))),
            ),
            _ => self
                .gfx
                .picture_pixels(read.ticket.wrapping_add(1), Some(&pattern(size))),
        };
        self.model.after(&mut self.gfx, out, false);
    }

    /// The frontend has decoded one picture of a frame an event carried.
    fn report(&mut self, which: u8) {
        if self.model.frames.is_empty() {
            self.gfx.frame_decoded(u32::from(which));
            return;
        }
        let at = usize::from(which) % self.model.frames.len();
        self.gfx.frame_decoded(self.model.frames[at]);
    }
}

/// One command of `gfx_ops`'s input; `None` once the input ends.
fn command(run: &mut Run, input: &mut Input) -> Option<()> {
    let tag = input.u8()? % 26;
    match tag {
        0 => run.flush(),
        1 => {
            let id = surface(input.u8()?);
            let (w, h) = (1 + u16::from(input.u8()?), 1 + u16::from(input.u8()?));
            let format = input.u8()?;
            run.add(&create_surface(id, w, h, format));
        }
        2 => {
            let id = surface(input.u8()?);
            let (w, h) = (input.u16()? % (WIDEST + 1), input.u16()? % (WIDEST + 1));
            run.add(&create_surface(id, w, h, 0x20));
        }
        3 => run.add(&wire::delete_surface(surface(input.u8()?))),
        4 => {
            let id = surface(input.u8()?);
            let (x, y) = (input.u16()?, input.u16()?);
            run.add(&wire::map_surface(id, u32::from(x), u32::from(y)));
        }
        5 => run.add(&wire::start_frame(u32::from(input.u8()?))),
        6 => run.add(&wire::end_frame(u32::from(input.u8()?))),
        7 => {
            let id = surface(input.u8()?);
            let rgb = (input.u8()?, input.u8()?, input.u8()?);
            let rs = rects(input, 4)?;
            run.add(&wire::solid_fill(id, rgb, &rs));
        }
        8 => {
            let id = surface(input.u8()?);
            let r = rect(input)?;
            run.add(&uncompressed(id, r, input.u8()?));
        }
        9 => {
            let id = surface(input.u8()?);
            let r = rect(input)?;
            let regions = rects(input, 5)?;
            let h264 = picture(input)?;
            let stream = wire::encode_avc420(&regions, &h264);
            run.add(&wire::wts1(id, wire::CODEC_AVC420, r, &stream));
        }
        10 => {
            let lc = input.u8()?;
            let id = surface(input.u8()?);
            let r = rect(input)?;
            let regions = rects(input, 5)?;
            let (main, aux) = (picture(input)?, picture(input)?);
            let stream = match lc % 3 {
                0 => wire::lc0_packet(&regions, &main, &aux),
                1 => wire::lc1_packet(&regions, &main),
                _ => wire::lc2_packet(&regions, &aux),
            };
            let codec = if lc & 0x80 == 0 {
                wire::CODEC_AVC444
            } else {
                wire::CODEC_AVC444V2
            };
            run.add(&wire::wts1(id, codec, r, &stream));
        }
        11 => {
            let (src, dst) = (surface(input.u8()?), surface(input.u8()?));
            let r = rect(input)?;
            let ps = points(input)?;
            run.add(&wire::surface_to_surface(src, dst, r, &ps));
        }
        12 => {
            let id = surface(input.u8()?);
            let s = slot(input.u8()?);
            let r = rect(input)?;
            run.add(&wire::surface_to_cache(id, s, r));
        }
        13 => {
            let s = slot(input.u8()?);
            let id = surface(input.u8()?);
            let ps = points(input)?;
            run.add(&wire::cache_to_surface(s, id, &ps));
        }
        14 => run.add(&wire::evict_cache_entry(slot(input.u8()?))),
        15 => {
            let (w, h) = (input.u16()?, input.u16()?);
            let monitors = rects(input, 3)?;
            run.add(&reset_graphics(u32::from(w), u32::from(h), &monitors));
        }
        16 | 17 => {
            let codec = if tag == 16 { CLEARCODEC } else { PLANAR };
            let id = surface(input.u8()?);
            let r = rect16(input)?;
            let stream = sized_bytes(input)?;
            run.add(&wire::wts1(id, codec, r, stream));
        }
        18 => {
            let id = surface(input.u8()?);
            let context = u32::from(input.u8()?);
            let stream = sized_bytes(input)?;
            run.add(&wts2(id, PROGRESSIVE, context, stream));
        }
        19 => {
            let cmd = u16::from(input.u8()?);
            let body = sized_bytes(input)?;
            run.add(&wire::pdu(cmd, body));
        }
        20 => {
            let version = VERSIONS[usize::from(input.u8()?) % VERSIONS.len()];
            let flags = input.u32()?;
            let mut b = version.to_le_bytes().to_vec();
            b.extend_from_slice(&4u32.to_le_bytes());
            b.extend_from_slice(&flags.to_le_bytes());
            run.add(&wire::pdu(wire::CMDID_CAPS_CONFIRM, &b));
        }
        21 => {
            let id = surface(input.u8()?);
            let mut b = id.to_le_bytes().to_vec();
            b.extend_from_slice(&u32::from(input.u8()?).to_le_bytes());
            run.add(&wire::pdu(CMDID_DELETE_ENCODING_CONTEXT, &b));
        }
        22 => {
            let n = input.u8()? % 8;
            let mut b = u16::from(n).to_le_bytes().to_vec();
            for _ in 0..n {
                b.extend_from_slice(&slot(input.u8()?).to_le_bytes());
            }
            run.add(&wire::pdu(wire::CMDID_CACHE_IMPORT_REPLY, &b));
        }
        23 => {
            run.flush();
            run.answer(input.u8()?);
        }
        24 => run.report(input.u8()?),
        _ => {
            let id = surface(input.u8()?);
            let codec = input.u16()?;
            let r = rect16(input)?;
            let stream = sized_bytes(input)?;
            run.add(&wire::wts1(id, codec, r, stream));
        }
    }
    Some(())
}

/// The longest input a target runs twice, since a handler given the same
/// commands has to hand on the same output. A longer one runs once: a
/// second run of every input halved the targets' speed on a real server's
/// streams, and the fuzzer cuts its inputs down to where this holds.
const TWICE_UP_TO: usize = 4096;

/// One input, one run of `gfx_ops` (two, up to `TWICE_UP_TO` bytes).
pub fn run(data: &[u8]) {
    let first = ops(data, None);
    if data.len() <= TWICE_UP_TO {
        assert_eq!(first, ops(data, None), "the same commands, another output");
    }
}

fn ops(data: &[u8], capture: Option<&mut Vec<Vec<u8>>>) -> u64 {
    let mut input = Input::new(data);
    let Some(mode) = input.u8() else {
        return 0;
    };
    let mut run = Run::new(mode & 1 == 1 && capture.is_none());
    run.sent = capture.as_ref().map(|_| Vec::new());
    while command(&mut run, &mut input).is_some() {}
    run.flush();
    if let (Some(capture), Some(sent)) = (capture, run.sent.take()) {
        *capture = sent;
    }
    run.model.digest()
}

/// The messages an input of the graphics target `target` sends the
/// handler, in order, each as the graphics channel carries it: what a
/// capture of it holds (`remo_core::gfx_capture`), so that FreeRDP's
/// decoders can be run over the same streams (`tools/gfx_oracle`). Run in
/// the live harness's mode whatever the input's first byte says, since
/// FreeRDP keeps no picture for core; `None` for a target that is not one
/// of the four.
pub fn messages(target: &str, data: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut sent = Vec::new();
    match target {
        "gfx_ops" => ops(data, Some(&mut sent)),
        "gfx_clear" => streams(CLEARCODEC, data, Some(&mut sent)),
        "gfx_planar" => streams(PLANAR, data, Some(&mut sent)),
        "gfx_progressive" => streams(PROGRESSIVE, data, Some(&mut sent)),
        _ => return None,
    };
    Some(sent)
}

/// `gfx_clear`: ClearCodec streams (MS-RDPEGFX 2.2.4.1).
pub fn clear(data: &[u8]) {
    codec_twice(CLEARCODEC, data);
}

/// `gfx_planar`: Planar streams (MS-RDPEGFX 2.2.4.3).
pub fn planar(data: &[u8]) {
    codec_twice(PLANAR, data);
}

/// `gfx_progressive`: Progressive streams (MS-RDPEGFX 2.2.4.2).
pub fn progressive(data: &[u8]) {
    codec_twice(PROGRESSIVE, data);
}

fn codec_twice(codec: u16, data: &[u8]) {
    let first = streams(codec, data, None);
    if data.len() <= TWICE_UP_TO {
        assert_eq!(
            first,
            streams(codec, data, None),
            "the same streams, another output"
        );
    }
}

/// The surfaces a codec target's first byte asks for, made again.
fn surfaces(run: &mut Run, head: u8, (w, h): (u16, u16)) {
    run.add(&wire::create_surface(1, w, h));
    run.add(&wire::map_surface(1, 0, 0));
    if head & 0x08 != 0 {
        run.add(&wire::create_surface(2, 64, 64));
    }
    if head & 0x10 != 0 {
        run.add(&wire::solid_fill(1, (0x10, 0x80, 0xF0), &[(0, 0, w, h)]));
    }
}

fn streams(codec: u16, data: &[u8], capture: Option<&mut Vec<Vec<u8>>>) -> u64 {
    let mut input = Input::new(data);
    let Some(head) = input.u8() else {
        return 0;
    };
    let size = match (head >> 1) & 3 {
        0 => Some((64, 64)),
        1 => Some((256, 256)),
        2 => Some((1280, 800)),
        _ => input
            .u16()
            .zip(input.u16())
            .map(|(w, h)| (1 + w % WIDEST, 1 + h % WIDEST)),
    };
    let Some(size) = size else {
        return 0;
    };
    let mut run = Run::new(head & 1 == 1 && capture.is_none());
    run.sent = capture.as_ref().map(|_| Vec::new());
    surfaces(&mut run, head, size);
    run.flush();
    let mut frame = 0u32;
    for chunk in chunks(input.rest()) {
        let mut c = Input::new(chunk);
        let Some(control) = c.u8() else {
            continue;
        };
        let target: u16 = if control & 0x04 != 0 { 2 } else { 1 };
        if control & 0x08 != 0 {
            run.add(&wire::reset_graphics(u32::from(size.0), u32::from(size.1)));
            surfaces(&mut run, head, size);
        }
        if control & 0x01 != 0 {
            frame = frame.wrapping_add(1);
            run.add(&wire::start_frame(frame));
        }
        let mut copied = (0, 0, size.0.min(64), size.1.min(64));
        if codec == PROGRESSIVE {
            let context = u32::from(c.u8().unwrap_or(0));
            if control & 0x10 != 0 {
                let mut b = target.to_le_bytes().to_vec();
                b.extend_from_slice(&context.to_le_bytes());
                run.add(&wire::pdu(CMDID_DELETE_ENCODING_CONTEXT, &b));
            }
            run.add(&wts2(target, codec, context, c.rest()));
        } else {
            let Some(r) = rect16(&mut c) else {
                continue;
            };
            if control & 0x10 != 0 {
                run.add(&wire::delete_surface(target));
                run.add(&wire::create_surface(target, size.0, size.1));
            }
            run.add(&wire::wts1(target, codec, r, c.rest()));
            copied = r;
        }
        if control & 0x20 != 0 {
            run.add(&wire::surface_to_surface(1, 2, copied, &[(0, 0)]));
        }
        if control & 0x02 != 0 {
            run.add(&wire::end_frame(frame));
        }
        run.flush();
        if control & 0x40 != 0 {
            run.answer(control >> 3);
        }
        if control & 0x80 != 0 {
            run.report(u8::MAX);
        }
    }
    run.flush();
    if let (Some(capture), Some(sent)) = (capture, run.sent.take()) {
        *capture = sent;
    }
    run.model.digest()
}

/// A picture of `gfx_ops`'s input (its `kind` byte and, for bytes of its
/// own, their length and the bytes).
pub enum Picture<'a> {
    Idr,
    PSlice,
    Empty,
    Bytes(&'a [u8]),
}

/// `gfx_ops`'s input, written: what its seeds are made with, beside the
/// reader above so that the two say one format. Each method writes one
/// command of the table in the module's documentation.
pub struct Ops(Vec<u8>);

impl Ops {
    /// An input in the browser's mode (frames acknowledged once decoded,
    /// pictures kept) or the live harness's.
    pub fn new(browser: bool) -> Self {
        Self(vec![u8::from(browser)])
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    fn tag(&mut self, tag: u8, operands: &[u8]) -> &mut Self {
        self.0.push(tag);
        self.0.extend_from_slice(operands);
        self
    }

    fn sized(&mut self, bytes: &[u8]) -> &mut Self {
        let len = u16::try_from(bytes.len()).expect("a seed's stream within a u16");
        self.0.extend_from_slice(&len.to_le_bytes());
        self.0.extend_from_slice(bytes);
        self
    }

    fn rect16(&mut self, r: Rect) -> &mut Self {
        for v in [r.0, r.1, r.2, r.3] {
            self.0.extend_from_slice(&v.to_le_bytes());
        }
        self
    }

    fn rects(&mut self, rs: &[(u8, u8, u8, u8)]) -> &mut Self {
        self.0
            .push(u8::try_from(rs.len()).expect("a few rectangles"));
        for r in rs {
            self.0.extend_from_slice(&[r.0, r.1, r.2, r.3]);
        }
        self
    }

    fn picture(&mut self, p: &Picture) -> &mut Self {
        match p {
            Picture::Idr => self.0.push(0),
            Picture::PSlice => self.0.push(1),
            Picture::Empty => self.0.push(2),
            Picture::Bytes(b) => {
                self.0.push(3);
                self.0
                    .push(u8::try_from(b.len()).expect("a picture within a u8"));
                self.0.extend_from_slice(b);
            }
        }
        self
    }

    pub fn flush(&mut self) -> &mut Self {
        self.tag(0, &[])
    }

    /// A surface `w` x `h`, each 1 to 256.
    pub fn create(&mut self, id: u8, w: u16, h: u16) -> &mut Self {
        let side = |v: u16| u8::try_from(v - 1).expect("a side of 1 to 256");
        self.tag(1, &[id, side(w), side(h), 0x20])
    }

    pub fn create_wide(&mut self, id: u8, w: u16, h: u16) -> &mut Self {
        self.tag(2, &[id]);
        self.0.extend_from_slice(&w.to_le_bytes());
        self.0.extend_from_slice(&h.to_le_bytes());
        self
    }

    pub fn delete(&mut self, id: u8) -> &mut Self {
        self.tag(3, &[id])
    }

    pub fn map(&mut self, id: u8, x: u16, y: u16) -> &mut Self {
        self.tag(4, &[id]);
        self.0.extend_from_slice(&x.to_le_bytes());
        self.0.extend_from_slice(&y.to_le_bytes());
        self
    }

    pub fn start(&mut self, frame: u8) -> &mut Self {
        self.tag(5, &[frame])
    }

    pub fn end(&mut self, frame: u8) -> &mut Self {
        self.tag(6, &[frame])
    }

    pub fn fill(&mut self, id: u8, rgb: (u8, u8, u8), rs: &[(u8, u8, u8, u8)]) -> &mut Self {
        self.tag(7, &[id, rgb.0, rgb.1, rgb.2]).rects(rs)
    }

    pub fn uncompressed(&mut self, id: u8, r: (u8, u8, u8, u8), fill: u8) -> &mut Self {
        self.tag(8, &[id, r.0, r.1, r.2, r.3, fill])
    }

    pub fn avc420(
        &mut self,
        id: u8,
        r: (u8, u8, u8, u8),
        regions: &[(u8, u8, u8, u8)],
        p: &Picture,
    ) -> &mut Self {
        self.tag(9, &[id, r.0, r.1, r.2, r.3])
            .rects(regions)
            .picture(p)
    }

    /// `lc` 0, 1 or 2, as AVC444v2 when `v2`.
    #[expect(
        clippy::too_many_arguments,
        reason = "the command's operands, one argument each, in its table's order"
    )]
    pub fn avc444(
        &mut self,
        lc: u8,
        v2: bool,
        id: u8,
        r: (u8, u8, u8, u8),
        regions: &[(u8, u8, u8, u8)],
        main: &Picture,
        aux: &Picture,
    ) -> &mut Self {
        let lc = lc | if v2 { 0x80 } else { 0 };
        self.tag(10, &[lc, id, r.0, r.1, r.2, r.3])
            .rects(regions)
            .picture(main)
            .picture(aux)
    }

    pub fn copy(
        &mut self,
        src: u8,
        dst: u8,
        r: (u8, u8, u8, u8),
        points: &[(u8, u8)],
    ) -> &mut Self {
        self.tag(11, &[src, dst, r.0, r.1, r.2, r.3]);
        self.0
            .push(u8::try_from(points.len()).expect("a few points"));
        for p in points {
            self.0.extend_from_slice(&[p.0, p.1]);
        }
        self
    }

    /// Slot `slot` is 1 + `slot` % 16.
    pub fn to_cache(&mut self, id: u8, slot: u8, r: (u8, u8, u8, u8)) -> &mut Self {
        self.tag(12, &[id, slot, r.0, r.1, r.2, r.3])
    }

    pub fn from_cache(&mut self, slot: u8, id: u8, points: &[(u8, u8)]) -> &mut Self {
        self.tag(13, &[slot, id]);
        self.0
            .push(u8::try_from(points.len()).expect("a few points"));
        for p in points {
            self.0.extend_from_slice(&[p.0, p.1]);
        }
        self
    }

    pub fn evict(&mut self, slot: u8) -> &mut Self {
        self.tag(14, &[slot])
    }

    /// Monitors in eighths of what their bytes say.
    pub fn reset(&mut self, w: u16, h: u16, monitors: &[(u8, u8, u8, u8)]) -> &mut Self {
        self.tag(15, &[]);
        self.0.extend_from_slice(&w.to_le_bytes());
        self.0.extend_from_slice(&h.to_le_bytes());
        self.rects(monitors)
    }

    pub fn clear(&mut self, id: u8, r: Rect, stream: &[u8]) -> &mut Self {
        self.tag(16, &[id]).rect16(r).sized(stream)
    }

    pub fn planar(&mut self, id: u8, r: Rect, stream: &[u8]) -> &mut Self {
        self.tag(17, &[id]).rect16(r).sized(stream)
    }

    pub fn progressive(&mut self, id: u8, context: u8, stream: &[u8]) -> &mut Self {
        self.tag(18, &[id, context]).sized(stream)
    }

    pub fn raw(&mut self, cmd: u8, body: &[u8]) -> &mut Self {
        self.tag(19, &[cmd]).sized(body)
    }

    /// The capability set `VERSIONS[version]` and its flags.
    pub fn caps(&mut self, version: u8, flags: u32) -> &mut Self {
        self.tag(20, &[version]);
        self.0.extend_from_slice(&flags.to_le_bytes());
        self
    }

    pub fn delete_context(&mut self, id: u8, context: u8) -> &mut Self {
        self.tag(21, &[id, context])
    }

    pub fn import_reply(&mut self, slots: &[u8]) -> &mut Self {
        self.tag(22, &[u8::try_from(slots.len()).expect("a few slots")]);
        self.0.extend_from_slice(slots);
        self
    }

    /// 0 pixels, 1 none, 2 a row too few, 3 another ticket.
    pub fn answer(&mut self, how: u8) -> &mut Self {
        self.tag(23, &[how])
    }

    pub fn report(&mut self, which: u8) -> &mut Self {
        self.tag(24, &[which])
    }

    pub fn codec(&mut self, id: u8, codec: u16, r: Rect, stream: &[u8]) -> &mut Self {
        self.tag(25, &[id]);
        self.0.extend_from_slice(&codec.to_le_bytes());
        self.rect16(r).sized(stream)
    }
}

/// A codec target's input, written: its first byte, then each stream with
/// its control byte and its rectangle or context.
pub struct Streams(Vec<u8>);

impl Streams {
    /// A first byte whose size bits are 3 is followed by the size given,
    /// each side one less than said.
    pub fn new(head: u8, size: Option<(u16, u16)>) -> Self {
        let mut v = vec![head];
        if let Some((w, h)) = size {
            v.extend_from_slice(&(w - 1).to_le_bytes());
            v.extend_from_slice(&(h - 1).to_le_bytes());
        }
        Self(v)
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// A ClearCodec or Planar stream into `r`.
    pub fn rect(&mut self, control: u8, r: Rect, stream: &[u8]) -> &mut Self {
        let mut chunk = vec![control];
        for v in [r.0, r.1, r.2, r.3] {
            chunk.extend_from_slice(&v.to_le_bytes());
        }
        chunk.extend_from_slice(stream);
        self.chunk(&chunk)
    }

    /// A Progressive stream under `context`.
    pub fn context(&mut self, control: u8, context: u8, stream: &[u8]) -> &mut Self {
        let mut chunk = vec![control, context];
        chunk.extend_from_slice(stream);
        self.chunk(&chunk)
    }

    fn chunk(&mut self, chunk: &[u8]) -> &mut Self {
        let len = u16::try_from(chunk.len()).expect("a seed's stream within a u16");
        self.0.extend_from_slice(&len.to_le_bytes());
        self.0.extend_from_slice(chunk);
        self
    }
}
