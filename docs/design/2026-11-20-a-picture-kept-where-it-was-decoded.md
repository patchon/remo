# A picture kept where it was decoded

2026-11-20, the maintainer's ask: a YouTube video full screen on testhost's own
desktop (GNOME Remote Desktop, H.264 from the GPU) is "almost lag free, it's
hard to see that I'm over RDP", and the same on Windows 11 and Windows Server
2025 "doesn't feel smooth at all"; explain it, and fix what is ours. It
revises `docs/design/2026-11-17-a-video-among-the-desktop.md`, whose section
3 named this as the case its cost would show in, "not built until it is
measured as needed". It is measured below. The rule is in `CLAUDE.md`, H.264 /
AVC.

## 1. What was measured

The lab's Windows Server 2025 (4 vCPUs, no GPU) as the suite's test account, the test suite's
`fullvideo` scene (the stage's video filling a 1920 x 1080 desktop, 30
frames a second), recorded by the suite's recorder, which acknowledges every
frame at its END_FRAME:

- **Windows sends 32 frames a second, its own cap** (MS-RDPBCGR says
  nothing of a rate; Microsoft documents a default of 30 for remote
  sessions, raised by the `DWMFRAMEINTERVAL` value). Every lab recording of
  Windows 10, 11, 2016 and 2025 tops out at 32 or 33; GNOME Remote Desktop
  sends up to 59 (the lab's Fedora, no hardware encoder), xrdp 25.
- **The first 4.5 s of the video are Progressive tiles** at 3.4 MB a second,
  then the video's rectangle comes as AVC420 at 1.8 MB a second. Every
  picture of the run names the whole surface, (0, 0)-(1920, 1080); in the
  scroll recordings of Windows 10, 11 and 2025 every picture names the
  video's own rectangle, (0, 64)-(864, 608), and Windows 10 also a small
  rectangle beside it.

That recording replayed to the page at its own pace (`replay.py lag
--profile`), and the page signed in live from headless Chrome on testhost to the
same server playing the same scene:

| | Progressive | AVC420 |
|---|---|---|
| Replay at the server's pace: the page's main thread | 100 % busy, behind by up to 1 s (the clock's 95th percentile 1017 ms) | 52 % busy at 28 pictures a second |
| Live, testhost's CPU | ~20 pictures a second | 30 pictures a second |
| Live, Chrome's CPU throttled 4 x (a slower computer) | ~6 pictures a second | ~13 pictures a second, the main thread 93 % busy |

Windows paces its frames by the page's acknowledgements (MS-RDPEGFX
2.2.2.13), so a page that cannot keep up gets fewer frames, not later ones.
Where the main thread went, per AVC420 picture of 1920 x 1080 on testhost's
CPU, read off the profile by second: about 17 ms, of which `onBitmap` (the bitmap's copy out of wasm
memory) 6.6, core's `put_picture` 3.4, the session's poll with the bitmap's
conversion to RGBA 1.8, `extract_region` 1.1 and the pixels' copy into the
wasm 1.1. Every one of them is the read-back of 2026-11-17: the page decodes
the picture, copies it out of the frame, hands it to core, core puts it on
its surface and hands it back as a bitmap, and the page draws the bitmap.
None of it happens for GNOME Remote Desktop's pictures, which the page draws
straight from the decoder in its worker.

The maintainer's own Monitor, from Chrome on a Windows computer over the
internet to Windows 11 playing YouTube full screen: 24 pictures shown a
second and none skipped, decode 1.4 ms a picture, 1.1 to 3.0 MiB a second,
the round trip to the proxy 50 ms rising to 136. A fast computer keeps up
with the video's own rate; what is left there is the pace's evenness: a 30
fps capture of a 24 fps video, the path's bursts, and the read-back's own
time on every picture.

## 2. What was chosen

**A picture on a surface core composes is kept by the page where it was
decoded, and its pixels go to core only when core takes them.**

1. **Kept, not read back.** For a frontend that decodes
   (`ack_frames_when_decoded`), an AVC picture on a surface that holds
   something core painted is handed on at once with a ticket
   (`H264NalEvent::kept`), and its rectangles on the surface become that
   ticket's (`Surface::kept`): out of what core's buffer holds, and known to
   be in the frontend's hands. Nothing waits for it: the rest of the
   channel is dispatched as it comes, and the frame is acknowledged when
   the page has decoded the picture, as one it draws alone is
   (`frame_decoded`).
2. **Shown in core's order.** The picture is drawn where its frame puts it:
   a step `Show(ticket)` goes into what the open frame holds for its
   END_FRAME (`frame_steps`, each at its place among 2026-11-18's
   `frame_bitmaps`), between what was painted before and after it, and
   outside a frame among the message's bitmaps, in the same order. The page draws the kept
   picture in its rectangles at that step, and nothing after it until it
   has. So a frame is still shown whole (MS-RDPEGFX 3.3.5.12), and a bitmap
   and a picture of one place are drawn in the order the server painted
   them, which the two lists of 2026-11-17 could not say.
3. **Read only where taken.** Before a command that takes pixels from a
   surface meets a kept picture's rectangles, core asks the page for that
   picture's pixels (`RdpEvent::PictureRead`, the bound of what is kept of
   it, on its chroma grid) and dispatches nothing until they come, as
   2026-11-17's wait did for every picture: SurfaceToSurface's source
   (2.2.2.5), SurfaceToCache's source (2.2.2.6), and a ClearCodec stream's
   rectangle (2.2.4.1), whose layers paint over what the surface holds.
   The pixels go on the surface and the command runs. A video under a
   scrolled page is read once a frame; a video alone, never.
4. **Let go when gone.** What is kept of a picture shrinks as anything is
   painted over it: a later picture, a bitmap, a fill, a copy, a cache
   entry, its own read. When nothing is left, core puts `Release(ticket)`
   into the paints after whatever shows it, and the page closes the frame.
   A ResetGraphics and a surface's deletion release its pictures with it.
   A surface keeps at most `MAX_KEPT_PICTURES` (4): past them, the oldest
   is read and let go. What is left of a picture is kept exactly, never
   as the rectangle that bounds it (what core does not hold may be said
   coarser, since that says core holds less than it does; a kept picture
   said coarser would be put over what core painted since); cut into more
   than `MAX_KEPT_RECTS` (512) pieces, the picture is let go and what was
   left of it is nothing core holds, so a message of many small paints
   makes no work without bound. Windows names the same rectangle every
   picture, so each new picture lets the one before go and the page holds
   one or two frames a surface.
5. **A picture that never decoded** (dropped before a key frame, refused,
   lost with its decoder) shows nothing, and its pixels come back as none:
   its rectangles join what core does not hold (`Surface::frontend`), as a
   lost picture's did.
6. **Counted once.** A frame that showed a kept picture is a picture core
   counts (`RdpEvent::Painted`), as any frame that painted; the page does
   not count the pictures it shows for core.

What stays: a surface that has had nothing but H.264 is the page's to draw
straight from the decoder, as before (GNOME Remote Desktop); a frontend that
decodes nothing (the live harness) is never asked, and a picture's
rectangles stay what core does not hold, as since SC-19.

## 3. The page

- **One paint queue a session** (`surfaceDecoders`): bitmaps, shows and
  releases in the order they came. A bitmap or a release is done at once
  when nothing waits before it; a show waits for its picture's decode, and
  everything after it with it, never longer than a chunk may wait for its
  decode (`DECODE_MAX_AGE_MS`), after which the picture is taken as lost.
  A bitmap queued behind a show is copied out of wasm memory first, which
  the page does for every bitmap the worker draws already.
- **A read is answered from the kept frame** by `framePixels`
  (`VideoFrame.copyTo`, WebCodecs 9.4.5), as soon as the picture has
  decoded, not through the queue: core waits on nothing else, and a
  release of the picture cannot come before the answer.
- **A release closes the frame**; a reset, a redirect and the session's end
  close every kept frame.
- **The decoder fallback's** keyframes fed again keep nothing and show
  nothing (no ticket, no rectangle).

## 4. What it costs

The benchmark is `python3 tools/suite/replay.py cost` (added with this
design, against unchanged code first): a recording replayed at its own pace,
the page's main thread sampled, and its busy time a second, the pictures
shown a second and what was still to show when the server's bytes ended,
with `--cpu-slowdown` for a slower computer; and the live run of the same
scene, closed-loop, where the server's pace follows the page's. The numbers
before and after are in section 7.

## 5. Not chosen

- **A cheaper read-back** (a copy fewer here, a conversion there): every
  copy core needs only sometimes stays on every picture.
- **Reading the page's canvas** instead of the kept frame: before a read,
  the page would have to draw what the open frame holds, which shows a
  frame in part (SC-25), and the canvas holds a surface's pixels only where
  that surface is mapped, unscaled, and alone.
- **2026-11-17's own answer for a full-screen video** (the surface back to
  the page while nothing else paints it): a guess at when nothing else
  will. This is exact wherever.
- **Composing in the page**, as there: core still decides every copy,
  every cache entry and every order; the page only draws a picture where
  and when it is told.

## 6. Open

- A decoder that holds a picture back until the next is fed (hardware): a
  show waits for it, a read too, as 2026-11-17's wait did. Not measured on
  a hardware decoder.
- The browser's pool of decoded frames: the page holds the frames of at
  most `MAX_KEPT_PICTURES` kept pictures a surface, and of those decoding,
  and lets each go as core says. Not measured on a hardware decoder, which
  may hand out fewer.

## 7. Measured after

`replay.py cost` on the recordings of Windows Server 2025 at 1920 x 1080,
headless Chrome on testhost, before (master `ed1a890`) and after, each second's
busy time of the page's main thread over the pictures it showed:

| | Before | After |
|---|---|---|
| `fullvideo`, AVC420 seconds | ~530 ms busy, 27 pictures: ~20 ms a picture | 60 to 80 ms busy, 27 pictures: ~2.6 ms a picture |
| `fullvideo`, Progressive seconds | 1000 ms busy, 25 pictures | the same: not this design's (section 8) |
| `fullvideo`, Chrome's CPU throttled 4 x, AVC420 seconds | 14 to 15 pictures, ~80 % busy, 81 pictures still to show 5 s after the last bytes | 27 to 28 pictures, ~7 % busy, none left to show |
| `scroll-video`, a video under a page scrolled, read every frame | 14.3 ms a picture | 13.3 ms a picture |

The scrolled page's video is small and read once a frame, so it saves
little there; what it costs is the page's own tiles. A full-screen video,
which nothing reads, now costs the page's main thread what a picture of
GNOME Remote Desktop's does: the chunk's way to the worker.

Live, the page signed in from headless Chrome on testhost to the same server
playing the same scene, closed-loop:

| | Before | After |
|---|---|---|
| AVC420 seconds, testhost's CPU | 30 pictures a second | 32, Windows' own cap |
| AVC420 seconds, Chrome's CPU throttled 4 x | 13 to 14 pictures a second, the main thread 93 % busy | 32, the main thread 40 % busy |
| Progressive seconds | ~20, and ~6 throttled | the same |

What is left of the throttled 40 % is mostly TLS: Windows Server 2025
chose TLS_AES_256_GCM_SHA384 though the browser offers ChaCha20 first
(Schannel takes its own order, where GNOME Remote Desktop takes the client's), and ring
decrypts AES-GCM in software on wasm32, five to seven times slower than
ChaCha20 (S3 of `docs/design/2026-10-09-browser-tls.md`). The replay's
server takes the browser's ChaCha20, so `replay.py cost` does not see it.

What the suite holds it to, on the final build: `make suite_replay`, every
recording's pictures equal to FreeRDP's or within the H.264 bound at every
hold (25 of 25; the 18 of Windows again after the exact region of rule 4);
`make suite_motion`, every picture the 14 recordings with no H.264 show a
frame of FreeRDP's; `make suite_lag`, 13 of 14 within the budget, the
Windows recordings with video a few milliseconds quicker at the 95th
percentile than the run of 2026-11-18 (Windows 11's video 25.3 to 17.4 ms,
Server 2025's 23.5 to 16.7), and `fullvideo` failing it in its tile
seconds, before and after (section 8); and `live.py shot` on Server 2025,
the canvas at rest against the guest's own screenshot, 0 faults.

## 8. What else the measurement found

None is this design's, and each gets its own step:

- **Windows' 30 frames a second** is the server's setting, not the page's.
  At 60 (`DWMFRAMEINTERVAL` 15 on Server 2025, the lab's `fullvideo` scene
  recorded again as `fullvideo-60.rcap`) the AVC420 seconds came at 63 to
  66 frames a second for about 10 % more bytes, and the page signed in live
  took 63 to 65 pictures a second, 50 to 61 with Chrome's CPU throttled four
  times. The lab's Windows guests have it since, through the lab's setup script (`terraform/lab/windows/lab-setup.ps1`), and the readme says
  how a server is given it.
- **Progressive's first seconds** are decoded on the page's main thread,
  which they fill at 1920 x 1080 (`Progressive::blocks` alone 35 to 40 %
  of it). Faster decoding is the codec's own benchmark first
  (`gfx_codecs`), as 2026-11-18's was.
- **Windows' AES-GCM**: every byte a Windows server sends is decrypted in
  ring's software AES, about 60 MB/s in Chrome where ChaCha20 does 400
  (S3). Offering AES-128-GCM alone after ChaCha20 would take a quarter
  off where Windows takes AES; offering ChaCha20 alone would need every
  server to have it, which no guest has been asked yet. A TLS policy
  change, and `ideas.md`'s until measured.
