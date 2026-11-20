# A video among the desktop

Revised 2026-11-20 by `docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`
(SC-34): a picture on a surface core composes is no longer read back as it
comes, but kept by the page, shown at its step in core's order, and read
only where a command takes from it. Section 3 named the case that made it
needed; the rest of this design, core alone composing the surface, stands.

2026-11-17. The fault that started the test suite
(`docs/design/2026-11-17-the-test-suite.md`), now a recording that fails:
on Windows Server 2025 a page scrolled while its video plays is drawn
wrong, 325,000 to 600,000 pixels at a hold against FreeRDP's picture of
the same bytes (`recordings/ws2025/scroll-video.rcap`).

## 1. What goes wrong

A Windows server draws the desktop on one surface and, once a video has
played in place for a few seconds, codes that video's rectangle on the
same surface as H.264 (AVC420, MS-RDPEGFX 2.2.4.4), while it goes on
drawing everything else there in ClearCodec and Progressive, and moving
what is already there: a scroll is SurfaceToSurface copies, repeated
content comes out of the bitmap cache, into which it was put with
SurfaceToCache from the surface.

Core links no H.264 decoder, so those pixels are the frontend's. Since SC-19
the page paints them where the stream says, and core knows which part of
its buffer it does not hold. But a copy or a cache entry that *takes* from
that part has nothing to take: core draws nothing, the page is not told to
move what it painted, and what should have scrolled stays where it was.
Two more things follow from the same split: a frame's bitmap and its
picture for one place reach the page as two lists, their order lost; and a
bitmap is painted at once while a picture waits for its decode.

## 2. What was chosen

**The pixels of such a picture are read back into core, and core alone
composes the surface.** For a picture on a surface core paints, the page
decodes and does not draw: it copies the picture's rectangles out of the
decoded frame as RGBA (`VideoFrame.copyTo`, WebCodecs 9.4.5, with the
`rect` and `format` of 9.6) and hands them to core, which puts them on the surface and
goes on. What the page then draws of that surface is bitmaps, in the order
core made them, as for every other codec, where the page already is
FreeRDP's picture pixel for pixel.

**Everything behind a picture waits for it.** From the picture's command
until its pixels are in, core dispatches nothing more of the graphics
channel: the rest of the message and the messages after it are
decompressed as they come, since ZGFX's history is in their order, and
kept. So a copy that takes from the video's rectangle takes what the
decoder produced, a bitmap that follows a picture is drawn after it, and a
frame is acknowledged when it has been drawn whole. FreeRDP decodes in
line; this is the same order with the decoder somewhere else.

**A surface that is H.264 alone stays as it is.** gnome-remote-desktop
codes whole surfaces and nothing else on them; its pictures are drawn by
the page straight from the decoder, with no copy, as before. The rule: a
picture is read back when its surface holds something core painted, and a
surface that has had nothing but H.264 is the page's to draw, whatever its
pictures name (gnome-remote-desktop's name the monitor's part of a surface
padded past it, which is why "names the whole surface" was tried as the
rule and was wrong). A surface of that kind that is later painted by core
becomes core's piece by piece: all of it counts as not yet held, and each
picture read back and each bitmap gives a part back.

**Only a frontend that decodes is asked.** The reading back is tied to
`ack_frames_when_decoded`, which a frontend sets when it decodes H.264
itself. The live harness decodes nothing and is never made to wait; for it
a picture's rectangles stay what core does not hold, as since SC-19.

## 3. What it costs

Measured 2026-11-17 in headless Chrome on the test host, an I420 frame to
RGBA with `copyTo`:

| What is copied | Each frame |
|---|---|
| A video's 848 x 480 of a 1280 x 800 picture | 0.8 ms |
| A whole 1280 x 800 picture | 1.9 ms |
| A whole 3840 x 2160 picture | 14.6 ms |

Drawing the frame to a canvas and reading the canvas back, the way without
`copyTo`'s conversion, took 5.5, 8.4 and 58.7 ms: the fallback where a
browser's `copyTo` gives no RGBA.

Then the rectangle crosses into the wasm, core puts it on the surface and
hands it back as a bitmap, as it does a Progressive tile today. A video a
Windows server sends *without* H.264 already takes that road, decoded in
the wasm besides. What it does to the picture's pace is layer 3's to hold
to the budget; the one case with a known cost is a video filling a 4K
screen on Windows, where the 15 ms would show, and the answer there is to
let such a surface go back to the page's own drawing while nothing else
paints it. Not built until it is measured as needed.

## 4. Not chosen

- **Composing in the page**: copies on the canvas, a cache of canvases, an
  ordered queue of drawing with pictures in it. A second compositor, in
  JavaScript, to be held to the first in every case; the video would stay
  on the GPU. Kept in mind for the 4K case.
- **A decoder in the wasm.** No hardware decoding, a codec in the bundle,
  and its licence.
- **Leaving it**, since scrolling under a playing video is one case. It is
  the case the maintainer met in the first minute.

## 5. What the browser does with a rectangle

Two things about `VideoFrame.copyTo` decided the shape of the request,
both measured 2026-11-17 in Chrome 158:

- **The rectangle's corner has to be even.** H.264's pictures are 4:2:0,
  and WebCodecs lets a rectangle begin only on the chroma grid (Verify
  Rect Offset Alignment: any other "throw a TypeError"). Chrome does not
  throw: asked for a corner at (3, 5) of an I420 or NV12 frame it copies
  from (2, 4) and says nothing, which is a picture one pixel out of
  place. So core asks only for rectangles whose left and top are even,
  the bound of the picture's regions grown by a pixel where it has to be,
  and puts each region where it belongs within what comes back; and the
  page refuses an odd corner rather than pass it on (`framePixels`).
- **A copyTo that does not know `format` copies the frame's own planes**
  into the buffer and resolves. The page takes the answer as RGBA only
  when the layout that comes back is one plane of four bytes a pixel, and
  otherwise draws the rectangle to a canvas of its own and reads that
  back, the slower road of section 3.

The decoder has to give each picture as it is fed, since core feeds it
nothing more until the answer. The page configures every decoder with
`optimizeForLatency`, and Chrome's software decoder, which the page asks
for unless the person chooses Hardware, answers each chunk at once: the
replays below settle within 110 ms of a hold. Windows' stream names
`pic_order_cnt_type` 2, pictures in the order they are sent, but carries
no bitstream restriction saying so, and a hardware decoder is free to
hold a picture until the next comes. Where one does, the picture is
answered without pixels after a second (the page's wait for any chunk)
and its rectangle goes stale until the server repaints it. **Not
measured on a hardware decoder yet**; if one holds pictures back, the
remedy is to say `max_num_reorder_frames` 0 in the parameter set core
already rewrites for its colours, which is its own step.

## 6. What else the recording found

With the pictures read back, the recording still failed at four holds,
all before any H.264 had come, in the video's own rectangle. `make
suite_decoders`, added for this, put it to core's Progressive decoder:
43 of the recording's 58 streams decoded otherwise than FreeRDP decodes
them, from the first frame that came as two streams.

MS-RDPEGFX 2.2.4.2.1.5 says the regions of one frame "can share the
tiles defined in the tiles field of each entry. In this scenario, tiles
are not repeated in successive RFX_PROGRESSIVE_REGION entries", that a
region's rectangles are "completely covered by the tiles enumerated in
the tiles field of this RFX_PROGRESSIVE_REGION entry and by tiles that
were specified in RFX_PROGRESSIVE_REGION entries that previously appeared
within the current frame", and that the frame is the graphics channel's:
"bracketed between the RDPGFX_START_FRAME_PDU and the
RDPGFX_END_FRAME_PDU, and can span multiple" streams. Windows Server
2025 sends a playing video so: one stream with a row of tiles under
rectangles that cover their corner, then a second, in another codec
context, whose rectangles cover the rest of those tiles and which
carries none of them. Core painted each region from its own tiles alone,
so that band of the video kept the picture before.

Core now paints each region from its own tiles and, where its rectangles
reach them, from those decoded earlier in the frame, each by the
transform it was decoded with. FreeRDP does the same for the tiles of
one frame id. The twelve captures made for the decoders' design decode
as before.

## 7. How it is held

- `recordings/ws2025/scroll-video.rcap`, `video.rcap` and
  `w11/rest.rcap` pass `make suite_replay`: 68 holds, every one equal to
  FreeRDP's picture or within one level of luma and chroma of it. Before,
  23 of the first's 43 failed, 19 of them by 325,000 to 600,000 pixels
  (the scroll) and 4 by 35,000 to 61,000 (the shared tiles), and 2 of the
  second's 21, by up to 520 (a bitmap and a picture of one frame out of
  their order).
- `make suite_decoders`: every ClearCodec and Progressive stream of the
  three decodes as FreeRDP decodes it.
- Core's own tests: a picture on a painted surface is asked back and what
  follows waits; its pixels land, converted from the browser's red-first
  to the surface's blue-first, each where its region is, and a copy out
  of them carries them; a picture the decoder lost leaves its rectangles
  unheld and the rest goes on; a picture never answered is given up once
  too much waits; gnome-remote-desktop's surface of H.264 alone and a
  frontend that decodes nothing are as before; the regions of a frame
  share their tiles and those of another do not.
- The wasm's: the answer crosses under its ticket and is never printed;
  one queued across a login is dropped with the keys.
- The page's: a picture marked for reading back is copied and handed
  over, never drawn or reported as a frame; every such picture is
  answered once, with its pixels or without, however it ends.
- The graphics handler's benchmark (`benches/rdpgfx.rs`) is unchanged
  within its own spread: 88 to 98 us on master and 86 to 95 us with this
  for a 1080p AVC444 picture once glibc's trimming is held still (it
  moved either build by 15 % from run to run until then), 1.60 ms for a
  1080p copy on both.
