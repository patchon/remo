# The test suite

2026-11-17. The maintainer's ask, after a video on Windows Server 2025 left
blocks of an earlier picture on screen while a page was scrolled: before
that is fixed, a suite that tests everything that can be tested without a
person, on every platform, "efficient and reliable": sound, the pointer,
video, and the picture above all. "No side artifacts, the screen should be
crystal clear, and no observable lag": the one or two pixels gnome-remote-
desktop's pictures were off by, and the colours that looked a bit off, are
what it has to catch by itself, since no person can.

## 0. Status

Steps 1 to 6 of section 12 are built, and step 7 in part (2026-11-18).
Layer 1: every guest of the lab that signs in (Windows 10, 11, Server
2016, 2019 and 2025, gnome-remote-desktop on Fedora and Ubuntu, xrdp) is
recorded at rest and scrolling a page under a video, and every recording
replays to the page equal to FreeRDP's desktop, or within section 5's
bound, at one hold a second and at every frame (sections 13, 14 and 23),
and every recording with no H.264 shows only whole frames while it plays
at its pace (section 24). Layer 2: `input`, `sound`, `sizes`, `clipboard` and `reconnect` pass on
every guest, but for the two GNOME guests' clipboard beyond ASCII, which
is upstream's (sections 16 to 21). Layer 3: the page's own share of a
picture's delay on every scrolled recording (section 15) and a key or a
press to its picture on every live guest (section 22) are within budget.
Since 2026-11-19 `sizes` and `input` hold every guest at the ratios
1.25 and 1.5 as well (section 25), and the key-to-picture budget holds on
a path of 40 ms each way and through a stall of 1.5 s (section 26). Since
the same day pictures and files cross the clipboard both ways on every
guest, held to the guest's own word (sections 27 and 28), and the picture
at rest is held to the guest's own screenshot on the six guests that give
one (section 29). Other browsers are not tested (section 11). This file is the
rule the building is held to, and is brought up to date as each step
lands.

## 1. What decides

Every check compares remo with something that knows the answer. Nothing
passes because it looks right.

| What | What knows the answer | Passes when |
|---|---|---|
| The picture, any content | The same bytes from the server, drawn by FreeRDP's whole client (section 4) | remo's canvas is FreeRDP's desktop at every hold: pixel for pixel where no H.264 is, and within section 5's bound where it is |
| The picture at rest, live | A screenshot taken inside the guest, and for a drawn pattern its own arithmetic | the canvas is that picture, by the same rule |
| Sharpness and colour | Patterns of the stage (section 7): 1-pixel grids, lines at every offset, patches of known sRGB values, at pixel ratios 1, 1.25, 1.5 and 2 | every edge where it was drawn; the page's own screenshot is the canvas, so nothing scaled it; each colour exact, or within the H.264 bound |
| Lag | A counter the stage draws as pixels each frame, and our own input as the stimulus | a key or a click to its changed pixel within 100 ms at the 95th percentile on the LAN; no gap between pictures over 100 ms while a scene scrolls or plays; nothing queued |
| Sound | A signal the stage plays: tones, a sweep, clicks | its frequencies and level; no gap, no block dropped; its start, and its distance from the picture, within a budget |
| Pointer and keys | The stage, which reports every event it got | each coordinate exact at a grid of points and at every scale; every key, modifier, wheel step and typing mode as sent |
| Clipboard, size, reconnect | The guest's own clipboard and screen, read inside the guest | text, images and files the same both ways; every size and scale 1:1; a dropped connection back at the same picture |

The budgets are the maintainer's of 2026-11-17 (100 ms and 100 ms). They
are numbers in one place, section 6, and a change to one is a decision.

## 2. Three layers

1. **Replay.** A session recorded once is played back, byte for byte, to
   the page as it ships and to FreeRDP, and the two pictures are compared
   hold by hold. No server, no guest, seconds a recording, the same result
   every run: a defect found once is a test from then on. Built first.
2. **Live.** Each lab guest in turn (in parallel): one sign-in, then the
   stage's scenes, each checked against what the guest itself says. Every
   live session is recorded, so a failure there becomes a replay.
3. **Budgets.** The same scenes through `tools/netem_relay.py` (the LAN,
   40 ms, a stall), holding section 6's numbers.

## 3. A recording, and its replay

**A recording is everything the server sent, as core's transport read it:**
each `recv_exact`'s bytes with the millisecond it returned, and the moment
TLS began, a connection after another where a redirect made a second. It is
taken by a wrapper round the transport (`session_capture::Recording`),
which reads nothing and changes nothing. One format, `remo-session-capture
1`, in core behind the `testing` feature beside `gfx_capture`, which stays
what it is (a graphics channel's messages, for the decoders' own oracle).

**The replay server needs to know almost nothing of RDP.** It answers the
Connection Request with the recorded Connection Confirm, its selected
protocol turned to plain TLS (CredSSP cannot be played back: its proof
binds the keys of the day); does a TLS handshake with a fixture key, which
the client is given as a pin; skips the recorded CredSSP messages, which
are DER and so tell themselves apart from the TPKT that follows; and writes
the rest as it was read, at the recorded pace. What the client sends it
reads and drops. A session is consistent with this for as long as the
client asks for what the recording's client asked for: **the same static
channels in the same order** (channel ids go by position), so a recording
names its options and a replay connects with them.

It is an example of `remo-live` (`session_replay`), as the recorder is
(`session_record`): the harness crate, never a build that ships. Its TLS is
rustls's server on aws-lc-rs with `remo-live`'s fixture certificate, both
dev-dependencies there already. It takes the browser's first suite,
ChaCha20-Poly1305, as gnome-remote-desktop does, or with `--suite`
(`replay.py --server-suite`, since 2026-11-20) AES-256-GCM alone under TLS
1.3 or 1.2, as a Windows server takes it whatever the browser offers: the
recording holds the session's bytes after TLS, so the suite is the
replay's to choose, and AES-GCM puts the browser's own decryption of a
Windows server's records under the same checks
(`docs/design/2026-11-20-records-decrypted-by-the-browser.md`).

**Holds.** The server stops at chosen points and waits to be told to go
on, and both clients are read while it waits, so each has drawn exactly
the same bytes. A hold is at the end of a PDU with no graphics frame open:
a frame is drawn whole or not at all (MS-RDPEGFX 3.3.5.12), FreeRDP
presents at END_FRAME, and a picture compared mid-frame would differ for
no fault. The server finds those points by running the recording through
core itself before it serves it (a session over the scripted transport,
fed a PDU at a time), which is used for where to stop, never for what is
right. Of them it takes each that is followed by 200 ms of silence (the
picture at rest), one a second of recorded time while a scene moves, and
the end; `--every-ms` sets that second, and 0 holds every frame
(section 23). None stands until every pixel of the desktop has been
painted since its size last changed (2026-11-18, section 23): a client's
desktop before that is its own.

**Viewing one.** `make suite_view CAPTURE=…` plays a recording with no
holds behind a proxy on loopback: the maintainer connects their own
browser and watches it in remo itself.

## 4. The second opinion

FreeRDP's whole client, not its decoders alone: the surfaces, the cache,
the fills and the copies between them are where the defect that started
this was. `tools/suite/oracle/` is a small client on libfreerdp, after
FreeRDP's own sample client: software decoding into its GDI buffer, every
channel in the main thread, and on a line of standard input it writes its
desktop once nothing has come from the server for a while. It connects to
the replay server as the page does, so it has the same bytes.

Two things it is made to do, both found by the spike: it names the
dynamic-channel static channel alone (FreeRDP's own loader adds `rdpdr`
and `rdpsnd` for a client that takes auto-detect requests or heartbeats,
and the recording has neither channel), and it still takes those requests,
which a recording of Windows is full of.

So **a recording made for the picture is made without sound and without
the clipboard**: one static channel, the one both clients name. A
recording with sound is for the sound's own checks, where FreeRDP is not
the oracle.

Its FreeRDP, as `make gfx_oracle`'s, is Fedora's, rebuilt from Fedora's
own source package with one patch (`tools/freerdp/`, 2026-11-19): the
one change remo makes to FreeRDP's arithmetic, Reduce-Extrapolate's
first-level corner, which 16 bits lose (SC-31 of the server
compatibility audit). FreeRDP drew that corner light where the guest's
screen had it dark, so held to FreeRDP as it is, remo would fail where it
is right; with the patch both oracles hold remo to FreeRDP value for
value everywhere else, and the corner is held by core's own tests and the
guest's screenshot (section 29). A FreeRDP the patch no longer applies
to stops the image's build, and the pictures are made again when the
image changes.

Its pictures are kept beside the recording (`NAME.oracle/hold-0007.png`)
and made again only when the recording, the hold rule or the oracle
changes.

## 5. Comparing two pictures

- **Without H.264 in the recording, equality.** ClearCodec, Planar,
  Progressive at its last pass and uncompressed pixels are exact, and so
  are fills, copies and cache entries of them.
- **With H.264, a bound, and only from where it is needed.** A decoder's
  output is exact by ITU-T H.264; what differs between two clients is the
  conversion to RGB and how chroma, coded at half resolution, is brought
  up to full. So from the first hold with an H.264 picture before it, a
  pixel that is not equal passes only if its luma is within 3 levels of
  FreeRDP's and its chroma lies within 3 levels of what FreeRDP's own
  pixels around it span. Luma is held at every pixel, since it is coded at
  every pixel: a picture one pixel out of place fails at each of its
  edges, whatever its neighbours span (a rule that let a pixel pass by its
  neighbours' red, green and blue was written first and taken out for
  exactly that). The numbers are a start, to be set from the first
  recordings with video and written here with what they were measured on.
- **A failure is evidence.** The two pictures and a third that marks every
  pixel that failed are written under `recordings/runs/`, with the hold's
  place in the recording, so it can be looked at and replayed to that
  point.

A picture *in motion* is held to every frame's state by holding every
frame (section 23): the server stops after each, and both clients are
read once they have drawn it. What that does not see is a picture the
page shows between two of its own animation frames while it draws one
frame, since a hold waits for the page to settle. The clock strip
(section 15) is read at every animation frame for the delay alone: a read
that makes no count is dropped, and the strip is too small to see a
picture torn anywhere else.

## 6. The numbers

| Budget | Value | Where |
|---|---|---|
| A key or a click to its picture, 95th percentile, LAN | 100 ms | live, and replay for the page's share of it |
| The longest gap between two pictures while a scene scrolls or plays | 100 ms | live and replay |
| A picture at rest after the server went quiet | settles within 500 ms | replay holds |

## 7. The stage

One page the guests' own browser shows full screen, served from testhost to
the lab's network, with the scenes in it and a way back to the harness for
what it saw: the events it got, the frame it is drawing, what it played.
A scene is a short script with places where it stands still. The first
scenes: a long page scrolled by itself with a video in it (the defect that
started this), text, gradients and 1-pixel patterns, a window dragged, the
Start menu or the overview, sound, the pointer's grid, every key.

Where a guest's own screenshot is the truth (layer 2): a program in the
session on Windows, the X server on xrdp (section 29). GNOME on Wayland
gives no screenshot to a script without changing the desktop under test,
so there the drawn patterns and layer 1 carry the picture.

## 8. Who signs in, and what a recording holds

- **The suite's desktop is its own test account's, never the maintainer's**. On Windows 10 and 11, where one person at a time has the
  desktop, a guest someone else is signed in to is left alone and said so.
  gnome-remote-desktop's own credential in the lab is used to
  reach its sign-in window and for nothing else (section 18).
- **A recording holds everything the server sent**: the screen, sound, a
  redirect's one-time credential, a clipboard if it was shared. It holds
  nothing the client sent, so no password. It lives under `recordings/`,
  which git ignores, written for its owner alone, and is never committed
  (the maintainer's word of 2026-11-17: in the checkout, ignored, so they
  can look at them too). FreeRDP's pictures and a run's are the same kind
  of thing and live there as well.

## 9. The question this stood on, and its answer

*Does a client accept a session played back byte for byte by something
that is no RDP server?* Spiked 2026-11-17, with ten seconds of Windows 11
recorded by the native harness:

- remo's native client logged in to the replay and reached "the session is
  ready"; the page as shipped, through the proxy with the fixture pinned,
  drew the recorded desktop.
- A recording made with sound could not be replayed to a page without it:
  `MCS recv_data: unexpected type 15`, one Channel Join Confirm too many.
  Hence "the same static channels".
- Stock `xfreerdp` asks for three static channels whatever it is told, and
  took the one id it got for the wrong one. A client of our own on
  libfreerdp, naming one, played the recording to its end.
- **The page's canvas and FreeRDP's desktop for that recording differ in 0
  of 1,024,000 pixels.**

Had the answer been no, the fallback was the graphics channel alone fed to
FreeRDP's `rdpgfx` plugin through hand-made channel interfaces, and to the
page through a build of the wasm with a replay transport in it: more code
of ours on both sides, and nothing but graphics.

## 10. Not chosen

- **Test hooks in the wasm that ships.** The page under test is the page
  that ships, through the proxy that ships.
- **A fake server that speaks RDP** (its own Connect Response, licence and
  Demand Active). The recorded ones are real and cost nothing.
- **FreeRDP's decoders alone** (`make gfx_oracle`): it stays for the
  decoders, and sees no surface, cache or copy.
- **A person's eye.** A screenshot in a report is for understanding a
  failure, never for passing a test.

## 11. Limits, said plainly

- A browser's hardware decoder and a real screen are not on testhost. The
  suite can drive a browser elsewhere over its debugging port, as
  `tools/perf_session.py` drives the phone's; that run is started by a
  person.
- FreeRDP is the practical reference, not Microsoft's client. Where it is
  wrong, layer 2's screenshot from the guest says so.
- Chrome alone (decided 2026-11-18, the maintainer's ask): remo supports
  and tests Chrome, and every other browser is best effort, kept to the
  specifications the page cites (`CLAUDE.md`, Browser page). Firefox and
  Safari were once planned here as the next and the last.

## 12. The order of work

1. This file, the rule in `CLAUDE.md` for where recordings live, and
   `.gitignore`.
2. `session_capture` in core: the format, its reader and writer, the
   recording transport. `session_record` and `session_replay` in
   `remo-live`.
3. The oracle client and its container. `tools/suite/replay.py`: the
   server, a proxy, the page and the oracle run together, the pictures
   compared, a report written.
4. The stage's first scene, the scrolled page with a video, recorded on
   Windows Server 2025: the first failing test. Then the fix, against it.
5. Recordings of every guest that signs in, at rest and in each scene:
   layer 1's base.
6. Layer 2: the stage's way back, the guests' screenshots, input, sound,
   clipboard, sizes, reconnect.
7. Layer 3: the budgets under the relay, and pictures held in motion.
8. Other machines: Chrome on another desktop and on the phone, driven
   over its debugging port as `tools/perf_session.py` drives the phone's.
   Other browsers are not tested (section 11).

## 13. What it found, its first evening

2026-11-17, on recordings of Windows Server 2025 made with the stage:

- **FreeRDP against itself.** The scrolled page with no H.264 in it failed
  22 of 23 holds by one level in up to 17,000 pixels: the oracle was using
  FreeRDP's vector colour conversion, which rounds differently from its
  portable one. With the portable arithmetic all 23 holds are equal. The
  suite sees one level.
- **Every colour of a Windows video was wrong**, and the fix made that
  afternoon had done nothing (`CLAUDE.md`, H.264 / AVC; SC-19 of the
  server compatibility audit). After the fix in core the page is FreeRDP's
  picture to within one level of luma and chroma: 75,000 to 90,000 pixels
  of the video differ at a hold, none by more. The bound of 3 and 3 has
  room, and stays until more servers are recorded.
- **A page scrolled while Windows codes its video as H.264 is drawn
  wrong**, the defect that started this: 340,000 to 600,000 pixels fail
  at each hold from the first scroll to the jump back to the top, where
  the whole page is repainted and the two agree again. The commands that
  move pixels of a surface (a scroll's copies, the cache) take from a
  surface whose video the frontend painted and core never held. Its fix
  is its own design.
- **Left after the colour fix on the video scene:** two holds with 520 and
  11 pixels out of bound, a block and a line at the video's edge. Where a
  frame carries a bitmap and a picture for one place, the page has lost
  which came first. The same design answers it.


## 14. What it found next

That design is `docs/design/2026-11-17-a-video-among-the-desktop.md`
(SC-20 of the server compatibility audit), built against these recordings
the same night:

- **The scroll and the order inside a frame are mended**: a picture on a
  surface core paints is read back into core, which composes the surface
  alone (since 2026-11-20 the picture is kept by the page and read only
  where a command takes from it, SC-34,
  `docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`). The three recordings pass, 68 holds, each equal to FreeRDP's
  picture or within one level of luma and chroma.
- **Four holds still failed with that done, all before any H.264 had
  come**, and nothing in the picture said which part of remo was wrong.
  So the suite got a step that does: **`make suite_decoders`** writes each
  recording's graphics channel as a capture (`session_replay
  --graphics-out`, under `recordings/gfx/`) and runs `make gfx_oracle` and
  `make gfx_replay` over them, core's three decoders against FreeRDP's,
  stream for stream. It named Progressive and the first stream that
  differed, and from there the two decoders' surfaces after that stream,
  compared tile by tile, and the stream's own regions and tiles, showed
  the rule core had missed: the regions of one frame share their tiles
  (MS-RDPEGFX 2.2.4.2.1.5). The captures made for the decoders' design had
  no frame of two streams; a video on Windows has one every few frames.
- **Chrome shifts a rectangle by a pixel without saying so**:
  `VideoFrame.copyTo` asked for an odd corner of a 4:2:0 picture copies
  from the even corner before it (measured; WebCodecs has it throw). Core
  asks for even corners alone, and a test holds each pixel to its place.

What that says of the suite itself: a recording finds what nobody thought
to look for, and a picture that differs wants a second tool that says
where. `make suite_decoders` goes with every new recording.

## 15. What the page takes to show a picture

A picture compared at rest says nothing of when it came, and "no
observable lag" was half of what was asked. The first measure of it is
built on the replay, so it times remo and nothing else.

**The stage draws a clock.** In the bar that stays at the top of a scene's
page is a strip of 21 square cells of 8 pixels, white or black: two that
never change at each end, and between them a count of the frames the scene
has drawn while it moves, 16 bits, and their parity. It stands while the
scene stands. A scene says where its strip is on the screen as it begins,
which the recorder keeps beside the recording (`NAME.scene.json`).

**The recording says when each count was sent.** Core's own run of a
recording, the one that finds the holds, reads the strip off the bitmaps
each PDU brought (`examples/support/clock.rs`) and marks the PDU that first
showed each count. A count is marked where core hands its cells to a
frontend: until 2026-11-18 where its cells came, a frame open or not,
since core handed a bitmap on as it came (marked at the frame's end then,
a count the page had shown 40 ms before its mark read as two seconds
late); since SC-25, at the end of its frame, where core hands on what the
frame painted (`docs/design/2026-11-18-a-frame-shown-whole.md`). As the
replay server sends a marked PDU it flushes and says the moment
(`session_replay --clock`).

**The page says when each count was there to see.** The harness asks the
page's canvas the strip's row at every animation frame, through the hook
the page has for the tools (`window.remoPixels`), and keeps each new count
with its moment. Nothing in the page knows of it.

**The time between the two is what the page took**: the proxy, the TLS,
core's decoding, the browser's decoder and the copy back where a kept
picture is read, and the drawing, to the animation frame that shows it, on
loopback. A count the page skipped is on screen from the first moment the
page shows one sent after it. `make suite_lag` (`tools/suite/replay.py
lag`) holds 95 in 100 of them to the budget of section 6, 100 ms, and says
the median and the longest.

**It is shown to see a delay.** With 150 ms added between the replay
server and the proxy (`SUITE_DELAY_MS=150`, `tools/netem_relay.py`) the
same recording read 163.5 ms at the median for 12.6 without, 187.8 for
35.1 at 95 in 100, and failed, every count over the budget. Getting there
found the relay holding a steady stream for up to twice the delay asked
(298 ms at the median for 150): it read the next chunk only once the one
before had been sent. It is a delay line now.

Measured 2026-11-18 on the test host, Chrome 158 headless, the scenes
recorded on the lab's guests, 1280 x 800:

| Recording | Counts | Median | 95 in 100 | Longest |
|---|---|---|---|---|
| Windows Server 2025, scroll under a video | 284 | 12.6 ms | 35.1 ms | 53.3 ms |
| Windows Server 2025, a video | 281 | 12.8 ms | 31.4 ms | 56.4 ms |
| Windows 10, scroll under a video | 310 | 12.8 ms | 30.5 ms | 50.1 ms |
| Windows 11, scroll under a video | 323 | 12.8 ms | 34.8 ms | 50.4 ms |
| Windows 11, a video | 176 | 13.2 ms | 33.8 ms | 47.2 ms |

An animation frame is 16.7 ms, so the median is within one. The strip is
outside the video and comes as ClearCodec; where a frame holds an H.264
picture before it, core draws the strip only once that picture's pixels
are back, so the times hold the reading back too.

What it is not: the server's share and the network's, which a live
measure has to take (the page's own Key to picture in Monitor, and a
stage that answers a key); the picture in motion held to a frame's state;
and a surface the server codes whole as H.264, gnome-remote-desktop's,
where core's run of the recording decodes no picture and so reads no
strip. Those are layer 3's next steps.

## 16. Layer 2 begins: what reaches the guest of a mouse and a keyboard

The first live check (`tools/suite/live.py input`, 2026-11-18): the page
as it ships, in headless Chrome, signs in to a guest through a proxy of
its own; the guest's browser shows the stage's `input` scene, a white
page that says every pointer press and release, wheel step and key as it
gets it, with where; and the harness presses, turns the wheel and types
through the page's canvas, as a person's mouse and keyboard reach it.

- **A press lands on the pixel it was made on.** Ten presses, the
  desktop's four corners among them, with the left, middle and right
  buttons: the guest's own word for each has to be that pixel and that
  button, a press and a release, and nothing more.
- **The page shows it there.** The scene marks each press with a cross
  one pixel wide in its button's colour, its own pixel black, and the
  page's canvas is read at that pixel, on the cross's arms and beside
  them. So the same pixel is held twice, once going in and once coming
  back, which is where a picture one pixel out of place would show.
- **The wheel turns the way it was turned**, and **each key is the key
  pressed**: fifteen keys by their code, letters, digits, the keys that
  edit and move, two with Shift held, each pressed and released.

The scene is laid out only once the guest's browser window has its full
size: Edge in its kiosk mode on Windows 10 was 1026 x 648 when its page
first ran. A scene whose size is not the desktop's, or whose ratio is
not 1, is refused, since no press could be held to its pixel then.

**Shown to see a fault**: `--shift 1` makes every press one pixel to the
right of where it is held to be, and the check fails at each press that
has a pixel to its right, by the guest's word and by the mark alike
(16 faults for 8 such presses).

**At two pixels to each of the page's own** (`--scale 2`): the page is
shown a display of that ratio, asks for a desktop of 2560 x 1600 at
200 %, and a pointer's place comes to it in halves of its own pixel. The
scene counts in the screen's pixels, and every press lands on its own,
the odd ones too: (2559, 1599), (1239, 767), (641, 1200), (77, 301). A
client that read whole page pixels would reach every other one.

Passing 2026-11-18, at a ratio of 1 and of 2, on Windows 10, Windows 11
and Windows Server 2025.
The sign-in is the caller's (`RDP_*`, as `make live_login`), and how a
guest's browser is started is too; for the lab both are the lab's own `scripts/lab_suite.sh input GUEST`.

Synthetic input through the DevTools protocol is what a harness has. It
holds the page's arithmetic and the wire; it is no person's hand, and
what a real pointer feels like stays a desk check.

Next in this layer, in the order they are wanted: sound, by a signal
whose frequencies say what was played; the clipboard both ways; the sizes;
a reconnect.

## 17. Sound, by a tone that says what it is

`tools/suite/live.py sound` (2026-11-18): the page signs in with sound
asked for, the guest's browser shows the stage's `sound` scene, and one
press on it, made through the page, plays three seconds of 440 Hz on the
left and 880 Hz on the right (a browser plays nothing before a press).

What the page plays is taken where it hands each block to the browser to
be played: a script the harness puts in the page before it loads hears
every `AudioBufferSourceNode.start`, with the block's samples and the
moment it is to sound. Nothing in the page knows of it, and it is past
everything the page does to sound: the channel, core's formats, the
wasm, the page's queue and its mute.

- **Each side plays its own tone and not the other's**: the share of a
  side's power at its frequency is at least 90 %, and at the other side's
  at most 5 % (Goertzel's filter over what sounded). Sides swapped, or
  mixed to one, fail.
- **For as long as it sounded there**: from the first loud sample to the
  last, three seconds to within 0.3.
- **With no gap**: no block is to start more than a millisecond after
  the one before it ends, where the page's queue ran dry and a click is
  heard.

A connection never heard begins muted, so the harness opens the bar's
speaker and presses its Mute, as a person would. **Shown to see a
fault**: `--muted` leaves it, and the check fails with nothing played.

Passing 2026-11-18 on Windows 10, Windows 11 and Windows Server 2025:
44.1 kHz PCM, 27 blocks, three seconds loud at a peak of 0.5, which is
the scene's own level, each side 100 % its own tone, no gap and no block
dropped.

It holds what is played, not when: a delay between the guest's sound and
the page's is a live measure of its own, as the picture's is.

### A paste under the tone (2026-11-23)

`live.py sound --paste-bytes BYTES` (`2026-11-23-a-paste-in-slices.md`,
where its first numbers are): the page schedules its sound on the thread a
paste is prepared and sent on, so a paste that holds the thread is heard.
The stage's `sound-paste` scene plays the tone for ten seconds and says
each paste its page gets by its length and the CRC-32 of its UTF-16 units,
a text of a megabyte being too long to say whole. Two seconds into the tone
the page pastes a text of that many bytes on the wire, lines of uneven
length with characters past ASCII among them, which the harness put on
this browser's clipboard before the tone began. Held: the tone as above;
the guest's paste to the text, by length and CRC-32; and every task of the
page's main thread while the paste crosses to 50 ms, by the page's own
record of its long tasks (Long Tasks API). `--cpu-slowdown N` is a slower
computer. A server whose own side escapes characters past ASCII (SC-24) is
told with `--paste-ascii`, and the clipboard check stays the one that says
that fault. The check was shown the fault before any fix: it fails as the
page stood that day, on the task's length at full speed and on the tone as
well at a quarter of the speed.

The connection's Largest text is set to the smallest of the page's sizes
that takes the paste (`largest_text_for`), since a text past the default
2 MiB is otherwise refused. From about 6 MiB the browser's own hand-over
of the text is past 50 ms by itself (58 ms at 8 MiB on the lab's host), so
a larger paste is run with the budget it is to be held to
(`--task-budget-ms`); the tone and the text are held at every size. Once
the paste is judged, the session window's Largest text has to read the
size the connection was given, and another size chosen there, by a press
on its choice, has to be what the control and Statistics then say and
what the wasm says it set, in the page's Logs (`largest_text_faults`).
gnome-remote-desktop 46.3 on Ubuntu fails the tone's own check with a
paste of 256 KiB or more whatever the page does, the sound broken where it
is made (section 15 of `2026-11-23-a-paste-in-slices.md`).

## 18. The Linux guests: a sign-in that is typed, and a session of several connections

A Windows server signs a client in at the login. The two Linux servers
show a window of their own first, and the suite reached neither until
2026-11-18.

- **xrdp** takes no password in the login without CredSSP, and shows its
  own sign-in window with the user filled in and the cursor in Password.
- **gnome-remote-desktop**, as a remote login, is three connections: the
  login is the daemon's, with the daemon's own credential, and ends at
  once with a redirect (MS-RDPBCGR 2.2.13.1) to GNOME's sign-in window;
  there a person signs in, and a second redirect leads to their desktop.

**The sign-in is typed from a script**, the same words for the recorder
(`SESSION_RECORD_SIGN_IN`, `remo-live/examples/support/sign_in.rs`) and
the live checks (`tools/suite/live.py --sign-in`), steps parted by spaces:
`wait:MS`, `key:NAME` (enter, tab, escape, space, up, down),
`type-env:NAME` and `redirect`.

- What is typed is a password, so a step names the environment variable
  and never its value, and a character the keyboard has no key for is
  named by its place in the text, never itself. Keys go as scancodes, as
  a US keyboard has them (2.2.8.1.1.3.1.1.1 carries a scancode; which
  character it is, is the server's layout's to say).
- **A redirect is said where it comes.** The recorder fails if one comes
  while steps before the script's next `redirect` are still to do, or if
  the script ends with a `redirect` that never came. The live check
  types through the page, which follows a redirect by itself, and waits
  at a `redirect` until the page's own count of them says it has
  (`window.remoStatistics()`, Network's Redirects).
- The recorder says `ready`, which is what starts a scene, only once
  every step is done. A recording holds what a server sent and nothing a
  client did, so nothing typed is in one.

**Who signs in** (section 8, amended by the maintainer's word of
2026-11-18): the desktop the suite uses is its own test account's,
and the only sessions it ends are that account's. gnome-remote-desktop's
own credential in the lab is used to reach its sign-in
window and for nothing else. It was kept out because the suite logs its
own account off before a run, and a sign-in as the account someone sits
in takes their session over.

**A recording of several connections is replayed as the logins it was.**

- Each connection's bytes after TLS begin with its sign-in, which a
  replay leaves out: CredSSP's TSRequests, or on a redirected login that
  selected it RDSTLS's two PDUs of the server's (2.2.17.1 and 2.2.17.4),
  read by core's own reading of them (`session_capture::sign_in_len`).
  The three begin 0x30, 0x01 and, for the TPKT that follows either,
  0x03, so none is taken for another.
- Server Core Data says back the protocols a login asked for
  (2.2.1.4.2), and core holds a server to that (3.2.5.3.4). A login
  following gnome-remote-desktop's redirect asks for RDSTLS too, so
  core's own run of a connection logs in with the redirect the
  connection before it ended with (`Play::follows`, `Play::login`), for
  the holds and for its graphics capture alike. Run without, the login
  is refused at its first PDU, which is how this was found.
- A client leaves a connection at its redirect, so only the last
  connection, where the desktop is, is held. The page and FreeRDP's
  client each follow the redirect themselves, to the same replay
  server, which plays the next connection to whoever connects next.

**The suite's tools are release builds.** A debug-build recorder
throttled the server it recorded: core decodes as it records, and xrdp
sent it 8 MB and 56 counts of the stage's clock for a scene it sent the
release build 63 MB and 449 counts of. The replay's index of that
recording took 28 s in a debug build and 0.9 s in a release one, and
`make gfx_replay` had not read through 100 MB of tiles in a quarter of
an hour. The scene on Windows was recorded again the same day by the
release recorder (22, 20 and 25 MB from Server 2025, Windows 11 and
Windows 10) and passes as before: 36, 38 and 38 holds equal to FreeRDP's
or within the bound, and the page 14.8 to 16.4 ms behind at the median,
25.0 to 37.2 at 95 in 100 and 64.9 at most. The debug recorder's
recordings are kept beside them (`NAME-slow.rcap`): they are what a
server sends a slow client, and one of them is the scroll under a video
that SC-20 was found on.

**What a server's own side does is told to a check, not excused by it.**
Each of these was read off the guest, and is the server's:

- `--far-edge PIXELS`: xorgxrdp keeps the pointer off the desktop's last
  column and row ("without the minus 2, strange things happen when
  dragging past the width or height", `rdpMouse.c`: it bounds a move to
  `width - 2` and `height - 2`). Presses at 1276, 1277 and 1278 of 1280
  landed on their own pixel and one at 1279 on 1278. With `--far-edge 1`
  a press past the bound has to land on the bound, and its mark to show
  there.
- `--key-names`: xrdp's X server numbers its keys as XFree86 did, and
  Firefox in the guest reads the arrows' places off those numbers as
  `Convert`, `NonConvert`, nothing and `NumpadEnter`, while it names the
  keys right (`ArrowLeft` and so on). So each key is held by the name
  the guest gives it, which is what an application there goes by.
- The guest's own ratio is the server's choice: xrdp, and Ubuntu's
  GNOME, show a desktop asked for at 200 % at a ratio of 1 with twice
  the room, where Fedora's GNOME shows it at 2. The scene counts in the
  screen's pixels either way, and the check says the ratio as a note.
- A GNOME session begins in its overview on Fedora, where a window is a
  thumbnail of itself and takes no input: whoever starts the guest's
  browser closes the overview first. Found by the lag check reading no
  clock off a recording, and the input check losing its first press.

**What it found, 2026-11-18.** The picture is right on all three: every
hold equal to FreeRDP's whole client, with no H.264 from any of them
(the lab's guests have no hardware encoder; each sends Progressive's
simple tiles).

| | xrdp | GNOME, Fedora | GNOME, Ubuntu |
|---|---|---|---|
| Desktop at rest, holds | 6 of 6 | 2 of 2 | 4 of 4 |
| A page with a video, scrolled, holds | 38 of 38 | 32 of 32 | 32 of 32 |
| Streams decoded as FreeRDP decodes them | 1,150 of 1,150 | 1,047 of 1,047 | 1,010 of 1,010 |
| Input at 1 and at 2 | exact, the far edge and key names told | exact | exact |
| Sound | each side its tone, 3.0 s, no gap | the same | the same |
| Lag, median / 95 in 100 / most | 25.8 / 76.9 / 120.0 ms | 22.9 / 1,635.5 / 1,744.3 ms | 19.1 / 1,310.6 / 1,463.7 ms |
| Counts over 100 ms | 8 of 449 | 353 of 828 | 282 of 813, 4 never shown |

**The lag check fails on all three, and that is a finding** (SC-22 of
`docs/audit/2026-11-16-server-compatibility.md`). While the video alone
plays, GNOME's page is 17 to 19 ms behind at the median and never more
than 62; once the whole page scrolls, every picture is the whole screen
in tiles, 260 of them, and the page falls further behind with each, to
1.7 s, and catches up only where the scene rests. Core's own run of
Fedora's recording, natively, takes 11.0 s for a scene of 27.5 s:
120,750 tiles at 91 µs each, 24 ms for a whole screen, which leaves
little of the 33 ms a picture has at 30 a second before the same code
runs as wasm in a browser.

**A replay is open-loop, and that is the stricter test.** It plays what
the server sent the recorder, at the pace it sent it, whatever the page
acknowledges. gnome-remote-desktop paces by acknowledgements, so the
live server sends a slower page fewer pictures, and the delay there is
bounded by its window rather than growing; what a person sees live is
not measured yet (a key to its picture on a live server, not built). What
the replay does say is exact: the page does not keep up with what these
servers send a client that does.

**Fixed the same day** (`2026-11-18-a-screen-of-tiles-in-time.md`): the
check's `--profile`, added for it, said where the page's main thread spent
the time, and after the three changes it led to the same recordings pass,
95 in 100 at 23.9, 24.6 and 31.9 ms and none over the budget.

## 19. Every size, and every pixel of it where the page shows it

`tools/suite/live.py sizes` (2026-11-18): the page signs in at 1280 × 800,
the guest's browser shows the stage's `sizes` scene, and the page asks, as
a person would from its session window's Desktop size, for 1024 × 768,
1440 × 900, 1920 × 1080, Fit to browser window and 1280 × 800 again: one
smaller, two larger than the browser's window (the page then scrolls),
the window's own size, and back.

The scene draws, in the screen's own pixels, a band of 4 pixels along
each edge in a colour of its own, each corner in its own, and cells of 16
pixels in two greys inside, and draws it again whenever its window
changes, which is how a new desktop size lands in the guest; it says each
drawing's size. Every edge lies on an even pixel, so no 2 x 2 block of a
4:2:0 codec's chroma straddles two colours. At each size:

- **One size.** The page says the size runs (its list moves only when a
  resize confirms it), and the guest's window, the page's canvas and the
  size asked for are one size, in the screen's pixels (the page's ratio
  times the size's numbers, Use full resolution being on).
- **The page's pixels.** Every pixel of the page's canvas is the colour
  the scene drew there, the nearest of its ten. A pixel cut off, a row or
  a column shifted, or a picture scaled moves an edge and fails; a lossy
  codec's small errors do not. How far the page's pixels are from the
  scene's, and in how many, is recorded at each size, to judge each
  server's codec by.
- **The browser's pixels.** Every pixel of the desktop the browser shows
  is the page's own, exactly: the browser's screenshot in its device
  pixels, where the canvas lies, inside the scroll area (a larger desktop
  has scrollbars, which are the page's). A canvas placed at a fraction of
  a device pixel, or shown at another size than its own, is said as such
  before any pixel is read. The session bar is hidden for the check, as
  Appearance's Hide the session bar and Show where it hides: None hide
  it, set before the page loads, and the check waits for it to tuck away:
  its shadow reaches some 85 pixels below it, too much to leave out.

**Shown to see a fault**: `--soften` blurs the page's canvas by a pixel on
its way to the screen. The page's own pixels stay as they came, and the
browser's screen fails at every size, about 45 % of its pixels by up to
142 levels. Half a pixel of blur passed: Chrome 158 draws it as none
(the computed filter said 0.5 px, and the screenshot was the page's to the
last pixel), which is a fact about Chrome and no fault of the check's. A
first version that held the screen to the scene's nearest colour, as it
holds the page's pixels, passed under both blurs; it holds the screen to
the page's pixels exactly since.

With `--scale 2` the page is shown a display of two pixels to each of its
own, every size is asked for at twice its pixels and 200 %, and the
browser's screenshot is in those device pixels: the desktop has to reach
the screen one pixel to one there too.

**What it found, 2026-11-18.** Every guest of the lab passes at every
size: Windows 10, 11, Server 2016 (with its updates), 2019 and 2025,
gnome-remote-desktop on Fedora and on Ubuntu, and xrdp, and Server 2025
and Fedora's GNOME at two pixels to one as well (up to 3840 x 2160). On
every one the browser shows every pixel of the desktop the page holds,
exactly. The page's pixels against the scene's:

| | Pixels that differ from the scene's | By at most |
|---|---|---|
| Windows Server 2016, 2019 and 2025, Windows 10 | none | 0 |
| Windows 11 | none, but 63 at 1920 x 1080 | 57 |
| gnome-remote-desktop, Fedora and Ubuntu (Progressive, no hardware encoder) | about 60 % | 22 |
| xrdp (Progressive) | about 60 % | 24 |

Every one of those is still the scene's colour: a lossy codec's error in
a flat area, which the nearest colour forgives and an edge out of place
would not.

What lay over the scene was each guest's own, and each is now told to the
check or kept off the guest's desktop, as section 18 has it:

- Windows 10 is not activated in the lab, and draws "Activate Windows"
  over every window at the desktop's bottom right: told to the check by
  place (`--guest-overlay`, from the bottom-right corner, which the lab's
  script passes for that guest).
- Windows 10 draws its taskbar over a full-screen browser after a change
  of size, until the browser is pressed: the check presses the scene once
  after each size, as a person would, before it reads anything.
- Ubuntu shows "Welcome to Ubuntu: Initial Setup is ready" over the first
  desktop of an account: the lab's script marks the account's initial
  setup done before the sign-in, and turns GNOME's banners off for it.
- Server 2016 has the account's desktop some seconds after the RDP login,
  and the browser started before it never ran: the lab's script waits for
  the account's Explorer.

And the check's own faults, found on the way: a wait that took a resize
landing between two reads for done (now the same answer twice running,
and the size read held to the size waited for); and the stage's address,
whose `&seconds=` a shell took for a command's end, so that a slow run's
scene ended under it (now quoted for the shell, in the tools and in the
lab's script on its way to a guest over ssh).

## 20. The clipboard, by the guest's word

`tools/suite/live.py clipboard` (2026-11-18): the page signs in with the
clipboard shared both ways, and the guest's browser shows the stage's
`clipboard` scene. Its left half is a field, whose every paste the scene
says whole from the paste event's own text; its right half copies, each
press putting the next of its texts on the guest's clipboard (through the
selection: the stage is plain http, where `navigator.clipboard` is not).
The texts are the scene's, said in `ready`, so the harness keeps no copy:
plain, beyond ASCII with an emoji, three lines, tabs, control characters,
and 60,000 characters.

- **To the remote desktop**: each text is put on this browser's clipboard
  and pasted into the field with the paste chord, which Chrome's paste
  command turns into the page's paste event; what the guest's field got
  has to be the text, line breaks compared as LF (a Windows clipboard
  holds CR LF). A person's pause of 1.5 s comes between two pastes (SC-23
  of `docs/audit/2026-11-16-server-compatibility.md`).
- **From the remote desktop**: each press copies a text there, and this
  browser's clipboard has to become the text as the page hands it on,
  under its default with the control characters a terminal could run
  taken out (core's `strip`), written by the page under the activation of
  the press.

Nothing of a text is said when one differs but its length and the code
points where the two part. **Shown to see a fault** by what it found: a
server that escapes the text fails, character for character.

**What it found, 2026-11-18.** Windows 10, 11, Server 2016, 2019 and 2025
and xrdp pass, all six texts each way, the 60,000 characters whole. Both
GNOME guests fail two texts going to the remote desktop, the one beyond
ASCII and the one with a C1 control: FreeRDP's WinPR has escaped every
character beyond ASCII since 3.32.2, which gnome-remote-desktop's
conversion goes through (SC-24, upstream's). Two faults of the check's own
were found and mended: the scene's reports went with `keepalive`, whose
64 KiB a paste of the long text with CR LF line breaks passes, so that
report was dropped; and the first run pasted every 15 ms, at which
Windows pastes the copy before (SC-23).

**A copy made while the session is coming back** (`--away`, 2026-12-04;
`docs/design/2026-10-19-reconnect.md`, A copy made on the way back). The
session syncs the clipboard automatically (the connection's Sync
automatically, the permission granted to the harness's Chrome). A text is
copied in this browser and pasted in the guest by Ctrl+V's keys alone,
made as key events with no default action, so that no paste event comes
here and what the field gets is what the remote clipboard holds: a key
press made through the DevTools protocol runs the browser's Paste command,
whose paste event has the page offer this browser's clipboard then and
there, which is how a keyboard mends a stale remote clipboard and a phone
does not. Then the check's proxy is killed, another text is copied here
one second into the cut, the proxy comes back after three, and once the
page says Reconnected the guest's paste, by keys alone again, has to be
that second text. Both texts are ASCII, SC-24 being no part of what it
asks. **Shown to see a fault**: `--away-no-copy` copies nothing during
the cut, and the guest pastes the text from before. What it found on the
lab's gnome-remote-desktop 51.0: the page as it was failed, nothing
offered once back and the old text pasted; with the copy kept for the
session's return, 3 runs of 3 pass.

**The same over a path longer than a LAN** (`--delay-ms 40`, 2026-12-07;
`docs/design/2026-10-19-reconnect.md`, Lists that cross). A phone's return
is over the internet, and there the copy is offered before the server's
own announcement of its clipboard has arrived, which on the lab's LAN it
is in one run of several: a check that passed on the LAN said nothing of
it. `--delay-ms` puts a delay each way between the check's proxy and the
server (`tools/netem_relay.py`), as `latency`'s does. What it found: with
40 ms each way, 2 runs of 2 failed, the copy offered and the guest pasting
nothing, core having taken the server's announcement, which crossed the
offer, for a newer copy there; with core's rule for lists that cross,
3 runs of 3 pass. The check also prints what the page itself counted of
automatic mode's steps (Statistics' Clipboard: the copies heard and the
reads made of them), a desktop Chrome's numbers to read a phone's against.

**Run against gnome-remote-desktop alone.** On the lab's Windows 11 the
check does not pass as written, with the delay or without (one run each,
2026-12-07): the page is back in 3 to 4 s and offers the copy, the keys
are sent 0.2 s later, and the guest says nothing of them, no paste and no
request for the text, where before the cut the same keys pasted. No list
of the server's came, so the rule for lists that cross had no part in it.
Not looked into: whether Windows is not yet showing its desktop that soon
after a reconnect, which is the check's to wait for, or does not take an
offer made then, which would be remo's. The ordinary clipboard check
passes there.

## 21. A lost connection, and the same session back

`tools/suite/live.py reconnect` (2026-11-18): the page signs in, the
guest shows the stage's `input` scene, and three presses mark it. Then the
connection is cut as a network cuts it: the check's own proxy is killed,
so the page's socket and the server's end at once with nothing said, and
started again on its port 3 s later. The page has to come back by itself
(Reconnect automatically, on by default), and then:

- **the same session**: the guest's scene did not start again, and the
  three marks made before the cut are on the page's canvas at their
  pixels, which only the session left behind can show;
- **input as before**: two new presses land on their pixels by the
  guest's word, and their marks show there.

The page's "Reconnected" is read off the bar's live region through an
observer the check puts in the page before the cut, since the next word
the bar says replaces it within a poll's 100 ms (a first version that
polled missed it on four guests whose page had come back in 3 s). xrdp
asks for its password again at its own window, which the check types
(`--reconnect-sign-in`, the lab's script giving the sign-in's steps).

**Shown to see a fault**: `--kill-scene` closes the guest's scene while
the connection is down; the marks are gone and new presses go nowhere,
and the check fails by seven faults.

**What it found, 2026-11-18.** Every guest passes: Windows 10, 11, Server
2016, 2019 and 2025, both GNOME guests (rejoining the session by its
routing token) and xrdp. The page is back 3.1 s after the cut, the proxy
having been down 3 s, or 8.2 to 8.3 s where its attempt at 3 s found the
proxy not yet listening and the next comes 5 s later
(`RECONNECT_DELAYS_MS`).

## 22. A key or a press to its picture, on a live server

`tools/suite/live.py latency` (2026-11-18): the lag check of section 15
times the page's own share of a picture's delay on a recording; this one
times the whole round on a live server, which the budget of section 6 is
about (a key or a click to its picture within 100 ms at 95 in 100 on the
LAN). The guest shows the stage's `echo` scene: the clock strip on white,
counting every key and press the scene gets and drawn again at once for
each. After a first press gives it the keyboard, the check types 30 keys
and makes 20 presses through the page, 0.4 s apart; the page's canvas is
read at every animation frame for the strip (the lag check's reader), and
the page hears each key and press first, in its window's capture phase,
both on the page's own clock. The time from each to the first frame
showing its count is the client, the network, the server, the guest's
browser drawing, the server's encoder, the way back and the page's own
drawing, together.

**Shown to see a fault**: `--delay-ms 75` puts 75 ms each way between the
proxy and the server (`tools/netem_relay.py`), 150 ms a round. On Server
2025 the median went from 29 to 164 ms and 95 in 100 from 32 to 197, and
the check failed: 135 ms more at the median for 150 added, a difference
not looked into.

**What it found, 2026-11-18.** Every guest is within the budget:

| | Median | 95 in 100 | At most |
|---|---|---|---|
| Windows Server 2025 | 29 ms | 32 ms | 33 ms |
| Windows 11 | 30 ms | 46 ms | 47 ms |
| gnome-remote-desktop, Fedora | 46 ms | 63 ms | 69 ms |
| gnome-remote-desktop, Ubuntu | 46 ms | 63 ms | 72 ms |
| Windows Server 2016 | 46 ms | 72 ms | 81 ms |
| xrdp | 47 ms | 74 ms | 74 ms |
| Windows Server 2019 | 47 ms | 80 ms | 97 ms |
| Windows 10 | 61 ms | 83 ms | 97 ms |

The page's own share of it is the lag check's (15 to 20 ms at the median
on the same servers' recordings); the rest is the servers' and their
guests'.


## 23. The picture held at every frame

`tools/suite/replay.py run --every-ms 0` (2026-11-18): a replay holds the
picture at rest and one a second of recorded time while a scene moves
(section 3), so a picture drawn wrong for less than a second between two
holds was never compared. `--every-ms` sets that second, and 0 holds at
every frame's end: every point where the picture is whole and has changed.
FreeRDP's pictures are kept for each spacing beside the recording
(`NAME.oracle-every-MS/`), so the default's are not made again.

**What the first run found was the suite's own.** Its first hold on
Windows Server 2025's scrolled page stood after the graphics reset and
before the surface was created: FreeRDP's desktop was white and the
page's black, every pixel apart. Neither is wrong. MS-RDPEGFX says
nothing of a desktop no surface covers, FreeRDP fills a new desktop with
white, and the page's canvas starts black. The hold had been taken because
a new size counted as a change of picture. So no hold stands now until
every pixel of the desktop has been painted since its size last changed,
counting only the monitors the reset names (`Coverage` in
`examples/support/replay.rs`), and `session_replay.rs` holds the rule
(`no_hold_stands_on_a_new_desktop_before_every_pixel_of_it_was_painted`).
At one hold a second this never came up, since the first hold came later.
FreeRDP was suspected first of drawing a frame late, and was not: each
hold releases one graphics message, and FreeRDP had drawn every message it
was sent.

**What it found, 2026-11-18.** Every server's scrolled page under a
playing video, held at every frame: every hold passes. Equal is FreeRDP's desktop pixel for pixel;
within the bound is section 5's, after the first H.264 picture. The worst
pixel of any hold is one level of luma and one of chroma.

| Server | Holds | Equal | Within the bound | With H.264 |
|---|---|---|---|---|
| gnome-remote-desktop, Fedora | 979 | 979 | 0 | 0 |
| gnome-remote-desktop, Ubuntu | 945 | 945 | 0 | 0 |
| xrdp | 550 | 550 | 0 | 0 |
| Windows 11 | 672 | 381 | 291 | 479 |
| Windows 10 | 622 | 563 | 59 | 427 |
| Windows Server 2025 | 605 | 265 | 340 | 445 |
| Windows Server 2019 | 596 | 165 | 431 | 459 |
| Windows Server 2016 | 547 | 547 | 0 | 0 |

The two gnome-remote-desktops send no H.264 in the lab (no hardware
encoder), and Windows Server 2016 sends none either: their pictures are
core's decoders' alone, and every one is FreeRDP's exactly. The seven
runs after Windows Server 2025's took 77 minutes: 58 of them the page's
replays, about 0.7 s a hold, and 18 FreeRDP's pictures, made once for this
spacing and kept.

## 24. What the page shows while a scene moves

`make suite_motion`, `tools/suite/replay.py motion` (2026-11-18): a hold
waits for the page to settle, so it sees what the page draws in the end
and not what it shows on the way. This check replays a recording at its
own pace with no holds and reads the page's whole canvas at every
animation frame, through the hook the page has for the tools
(`window.remoPixels`), hashing it in the page and keeping each new
picture with its moment. FreeRDP's pictures at every frame's end
(`NAME.oracle-every-0/`, section 23) are the frames there are; from the
picture that is the scene's first frame on:

- **every picture the page shows is one of them**: one that is none is a
  frame shown in part, said with how long it was up;
- **none is a frame older than one shown before it**: a picture shown
  again is taken as the earliest frame that had it and is not older than
  the frame shown last;
- **the page comes to the last frame.**

A recording with H.264 is left out and said so, since two correct clients
draw it alike only within a bound (section 5), where this check needs
equal. Each picture that is no frame is kept for the report, the first
three of them.

**Shown to see a fault** by what it found, and by `--forget N`, which
leaves out every Nth of FreeRDP's frames as if it had never shown it: on
Windows Server 2016's scrolled page with `--forget 10`, after the fix
below, 51 of the page's pictures were no frame, and the check failed.

**What it found, 2026-11-18** (SC-25 of the server compatibility audit):
on master `0045e99`, 273 of the 802 pictures Windows Server 2016's
scrolled page showed were no frame's end: each, pixel for pixel, the
frame before it or the frame after it, up a median 17 ms and at most
42 ms. Core handed on what it painted as each message came, frame open or
not, where MS-RDPEGFX 3.3.5.12 copies a frame to the screen at its
END_FRAME (`docs/design/2026-11-18-a-frame-shown-whole.md`). With core
holding a frame's bitmaps for its end, every recording at hand with no
H.264 shows whole frames alone:

| Recording | Pictures shown | Frames among them | Of FreeRDP's | No frame's end |
|---|---|---|---|---|
| gnome-remote-desktop, Fedora, scrolled | 641 | 641 | 979 | 0 |
| gnome-remote-desktop, Ubuntu, scrolled | 656 | 656 | 945 | 0 |
| xrdp, scrolled | 539 | 539 | 550 | 0 |
| Windows Server 2016, scrolled | 528 | 528 | 547 | 0 (273 of 802 before) |
| the eight at rest or still (both GNOMEs, xrdp, Windows 10, 11, Server 2016, 2019, 2025) | 4 to 140 | all | | 0 |

A frame the page never showed is no fault to this check: frames that
reach the page in one message are drawn in one turn of its thread, and
only the last of them is there to see. How often that happens, against
how often the reading (13 to 17 ms a read of the whole canvas) misses a
frame, was not measured.

## 25. The scaled desktops: 125 % and 150 %

`live.py sizes --scale` and `input --scale` (2026-11-19): section 1 holds
the picture at the ratios 1, 1.25, 1.5 and 2, and only 1 and 2 had run;
a fractional ratio is where a picture goes soft. The page is shown that
ratio by Chrome, and asks each size at that many screen pixels and that
percent, so the guest's window is the size times the ratio; every pixel
of it, the page's and the browser's screen's, has to be the scene's.

What it took of the suite itself:

- **The stage measures itself in screen pixels.** `innerWidth` and
  `innerHeight` are whole CSS pixels, so at 1.5 a window 1250 pixels tall
  read as 834 x 1.5 = 1251, and the scene's canvas was a row taller than
  the screen. The stage now measures with ResizeObserver's
  `devicePixelContentBoxSize` (`watchDevicePixels`, `windowCanvas`,
  `windowPixels`), its canvases laid over the window by their style.
- **The sizes asked for are the page's own.** The page rounds each side
  down to an even number (`displaySize` in `static/store.mjs`), so at 1.25
  1440 x 900 is 1800 x 1124, which the check's `asked_size` now does too.
- **A guest's own overlay scales with it.** Windows 10's "Activate
  Windows" is half as large again at 150 %: `--guest-overlay` is given in
  the guest's CSS pixels and scaled by its ratio, and what moves inside it
  (Windows redraws it after a sign-in) is left out of the reads that wait
  for the picture to stand still.

What the guests do, each told to the check (section 18's rule):

- **Edge on Windows sizes its window in whole CSS pixels** (SC-26): at 1.5
  a desktop 1250 tall, 833 1/3 CSS pixels, has a window of 834, a row past
  the screen; at 1.25, 1124 has 1125. `--whole-css-pixels` holds the
  window to the desktop rounded up so and the scene to what it drew for
  it, cut to the desktop. The page's canvas and the browser's screen are
  the desktop's size to the pixel.
- **GNOME on Fedora reads a press up to two pixels off at 1.5, one at
  1.25** (SC-27), up and to the left; the same page lands every press on
  its pixel on all five Windows guests by their own word. `--pointer-within
  2` holds the guest's word to within two pixels and the page's mark to
  where the guest drew it, exactly. Ubuntu's GNOME and xrdp show the scene
  at a ratio of 1 whatever is asked, which is said as a note.

**What it found, 2026-11-19.** Every guest passes `sizes` and `input` at
1.25 and at 1.5: Windows 10, 11, Server 2016, 2019 and 2025,
gnome-remote-desktop on Fedora and on Ubuntu, and xrdp, up to 2880 x 1620.
At every size the browser's screen is the page's own pixels, one to one.
`--soften` at 1.5 fails at every size, as it must.

## 26. A path's delay and a stall

`live.py latency --delay-ms 40 --delay-in-budget` and `--stall-ms 1500`
(2026-11-19): layer 3 holds section 6's numbers on a path that is not the
LAN (section 2). Both go through `tools/netem_relay.py`, between the
check's proxy and the server.

- **40 ms each way.** The path adds its round trip, 80 ms, to every key's
  picture, which no client can take back, so the budget is 100 ms plus
  twice the delay (`--delay-in-budget`) and what is held to the 100 ms is
  still what remo and the server add. Untold, the same run has to fail.
- **A stall of 1.5 s.** The relay holds every byte both ways from a moment
  the check chooses, halfway through the presses (`--control`, `stall MS`
  on its standard input), and the presses go on through it. Every press
  has to reach the guest and be counted, and each picture the stall held
  is timed from the stall's end (`across_stall`): what is left is what the
  page took once the path was back, a backlog it drained slowly included.
  Untold (`--stall-untold`), the same run has to fail.

**What it found, 2026-11-19.**

| Guest | 40 ms each way, 95 in 100 (budget 180) | Stall of 1.5 s, 95 in 100 (budget 100) |
|---|---|---|
| Windows 11 | 109 | 64.9 |
| Windows 10 | 180 | 97 |
| Windows Server 2016 | 147 | 82 |
| Windows Server 2019 | 159 | 80 |
| Windows Server 2025 | 110 | 64.4 |
| gnome-remote-desktop, Fedora | 146 | 81.9 |
| gnome-remote-desktop, Ubuntu | 131 | 64.4 |
| xrdp | 137 | 73 |

Every key and press reached the guest and showed its count. Each stall
held three presses, and the page showed each of them within 65 to 97 ms
of the path coming back, in one picture: no backlog. Windows 10 sits on
its budget at 40 ms, as it is the slowest to paint on the LAN as well
(section 22): the server's share, which the budget holds with remo's.
Shown to see a fault: untold, the stall read 230 ms at 95 in 100 and
1430 at most, and 40 ms read 114 against the LAN's 100; both failed.

## 27. Pictures through the clipboard

`live.py images` (2026-11-19): section 1 holds the clipboard to text,
images and files both ways, and only text had a check. The stage's
`images` scene takes pastes in its left half and copies its own picture
from its right; the harness has a picture of its own. Each is 96 x 64 or
120 x 80, every pixel computed from where it is, so no two neighbours are
alike, and each side says a picture by the SHA-256 of its pixels, decoded
with no colour conversion, the alpha made 255.

- **To the remote desktop**: the harness's picture on this browser's
  clipboard as a PNG, pasted into the scene's field with the paste chord;
  what the guest decoded has to be it, pixel for pixel.
- **From the remote desktop**: a press copies the scene's picture there
  as a PNG, and this browser's clipboard, written by the page under the
  press's activation, has to hold it, pixel for pixel.

The async clipboard and SubtleCrypto are a secure context's alone, and
the stage is served over plain http, so the lab starts the guest's
browser taking the stage's address as one (Edge's
`--unsafely-treat-insecure-origin-as-secure` for this scene alone, since
Chromium may bar the window with a word on the flag; Firefox's
`dom.securecontext.allowlist`), and the scene says in `ready` whether it
is. **Shown to see a fault**: `--alter-image` changes one pixel on the
way each way, and both fail.

**What it found, 2026-11-19.** Windows 10, 11, Server 2016, 2019 and
2025 and both GNOME guests pass both ways, pixel for pixel. xrdp failed
both ways, for two reasons:

- From xrdp, its list named CF_DIBV5 and CF_DIB and it failed a request
  for CF_DIBV5, upon which remo gave up: core now asks for the list's next
  image format after a failed one (SC-28, remo's), and xrdp's picture
  arrives pixel for pixel.
- To xrdp, the picture reaches it (CF_DIB, asked for twice), and xrdp
  gives the X clipboard image/bmp alone, which Firefox does not paste
  (SC-29, read over libX11 in the session). The check is told
  (`--guest-reads-no-bmp`) and holds the page to sending the picture and
  the paste to coming empty.

## 28. Files through the clipboard

`live.py files` (2026-11-19): two files of computed bytes, 2 KiB of text
and 1.5 MiB, so that one crosses in more than one range of the page's
1 MiB.

- **To the remote desktop**: the files dropped on the page as a person
  drags them in (CDP's `Input.dispatchDragEvent`); the page offers them
  and pastes them into the window last pressed, the scene's field. What
  reached the guest is read in the guest's own session (`--guest-read`,
  the lab's `read-files`): on Windows the clipboard's file list over OLE
  (the lab's `scripts/lab_read_files.ps1`), on xrdp and GNOME the
  session's X clipboard, GNOME's through Xwayland, and each file it names
  read whole (`scripts/lab_x_clipboard.py`), every one held to its name,
  size and SHA-256. Without the lab's command, what the scene's field got.
- **From the remote desktop**: the same two copied in the guest's own
  session (`--guest-copy`, the lab's `copy-files`: `Set-Clipboard -Path`
  on Windows, the X clipboard owned with them as `text/uri-list` on xrdp
  and GNOME), the page told of them, while presses on the field go on
  since core fetches a copy only after the person's own key or button
  (copy intent); brought here by opening the page's clipboard box, and
  saved into a download folder set over CDP: one zip of both, held byte
  for byte.

**Shown to see a fault**: `--alter-file` holds the small file to one a
byte longer, and both ways fail.

**What it found, 2026-11-19.** Every guest passes both ways. From every
guest the files are saved byte for byte. To xrdp and both GNOME guests
they are read back off the session's clipboard byte for byte. To the five
Windows guests the guest names and sizes them exactly and Windows pulls
every byte, but rdpclip serves their content to no reader of ours, and
Edge pastes none of them into a page (SC-30): there the check holds the
names, the sizes and the page's sending every byte, and says the content
was not read back. Firefox on Linux pasted one file of the two, or none,
into the scene's field, which is why the guest's own reading is the
judge and not the guest's browser.

## 29. The picture at rest, by the guest's own screenshot

`live.py shot` (2026-11-19): the one row of section 1's table that no
check stood on. Layer 1 holds remo to FreeRDP's whole client on the same
bytes, so a fault the two share is no difference there; this holds the
page's canvas to what the guest itself has on its screen.

- **The scene.** The stage's `picture`: over a canvas of the window's
  screen pixels, patterns of one pixel (black and white, red and a green of
  the same luma, lines at every offset, lone pixels), a ramp of each
  primary and of grey and a field of hue against lightness, 24 patches of a
  colour checker's sRGB values over noise computed pixel by pixel, and the
  browser's own text at six sizes and in colours beside a frame of the
  stage's video, paused. Nothing in it moves or reacts to the pointer.
- **The screenshot.** On Windows, BitBlt of the screen as DWM composed it,
  which is what the server encodes, per monitor DPI aware, by a program the
  lab compiles in the guest (the lab's `scripts/lab_screenshot.cs`)
  and runs by a task of the account's, since a screen is the session's: a
  PowerShell script was the first, and its console window, hidden at once,
  raised Windows 10's taskbar over the full-screen browser it was to
  screenshot. On xrdp, XGetImage of xorgxrdp's root window. Both leave the
  pointer out, which the server sends apart. Read back in pieces of 96 KB:
  Server 2016's guest agent answers 140 KB and not 400.
- **At rest on both sides.** The canvas has to stand unchanged for 3 s
  before the screenshot and again after it, and be the same picture both
  times; else the screenshot is taken again, three times at most. Once on
  Windows 10 a notification came in and raised the taskbar, and the server
  sent the whole screen again at its first pass's quality.

**The rule.** The screenshot is the truth, and the server's codec lost
what it lost: on every Windows guest the patterns and most text come
through exactly (ClearCodec) and the gradients, the noise and the video's
frame do not (Progressive at the server's quality), and on xrdp almost
nothing is exact. So the canvas is held to the screen by what a lossy
codec does and a fault does not (`compare_to_screen` in remo-live's
`examples/support/pictures.rs`, `picture_compare --screen`):

| Held | Reach | A codec's loss, six guests | A fault it sees |
|---|---|---|---|
| Each pixel's channels | 128 levels | 74 | a pixel lost or made up |
| Each block of 16 pixels, luma, as a mean | 12 levels | 6.2 | a block left from another picture |
| Each tile of 64, each channel's signed mean | 6 levels | 4.1 | colours off one way |
| Each tile with detail of its own (a mean step of 8 levels of luma) | no one-pixel move of the canvas fits it better, by half and a level | the ramps' half a level dark fits a pixel along them a little better, and is no move | a picture moved |

The numbers are the six guests' loss with room, measured on this scene,
whose noise is a codec's worst; a change to one is a decision. The tiles
the canvas has pixel for pixel are counted: each server's share of
lossless coding.

**Shown to see a fault**: `--alter-shot` alters the canvas on its way to
the comparison, and each kind fails on every guest's picture by its own
criterion: `shift` (moved a pixel right) by the move, about 157 tiles, and
by blocks and pixels; `colour` (read through BT.601 where BT.709 was
written) by 53 tiles' bias; `stale` (a block of 32 left from elsewhere in
the noise) by 6 blocks; `pixel` (one pixel of the margin made black) by
that pixel.

**What it found, 2026-11-19.** The five Windows guests pass; xrdp failed by
three pixels (SC-31), and passes since remo mended them the same day:

| Guest | Tiles exact | Worst pixel | Worst block | Worst tile's bias | Faults |
|---|---|---|---|---|---|
| Windows Server 2025 | 103 of 260 | 74 | 5.68 | 4.10 | 0 |
| Windows 11 | 103 of 260 | 74 | 5.68 | 4.10 | 0 |
| Windows 10 | 106 of 260 | 66 | 6.17 | 3.15 | 0, at the second screenshot |
| Windows Server 2019 | 107 of 260 | 74 | 5.68 | 3.66 | 0 |
| Windows Server 2016 | 93 of 260 | 74 | 5.68 | 3.03 | 0 |
| xrdp | 34 of 260 | 255 | 2.97 | 2.34 | 3 pixels |
| xrdp, SC-31 mended | 34 of 260 | 40 | 2.97 | 2.34 | 0 |

- **A dark pixel at a Progressive tile's last place came out light**
  (SC-31 of the server compatibility audit): the scene's diagonal lines
  pass through three tiles' bottom-right pixel, and at all three the page
  drew white where xrdp's screen had black. Core and FreeRDP decoded the
  stream alike, so layer 1 could not see it. Under Reduce-Extrapolate
  both dimensions' extrapolated samples meet at that corner, nine times
  the largest sample at most, past 16 bits: xrdp's encoder keeps it in 16
  and wraps it before coding it, and a decoder's 16 bits wrap one an
  encoder computed whole. Core now takes the corner whole and, where it
  came wrapped, takes the sample made from half of it where a sample can
  lie; the suite's FreeRDP carries the same change, so layer 1 still holds
  every other value to FreeRDP's.
- **The page is half a level darker than the guest's screen on average
  where Progressive coded it**, on Windows Server 2025 and xrdp, the two
  looked at tile by tile (the tiles' signed means about -0.5 to -0.7 on
  each channel in Windows' gradients, to -1.9 in xrdp's). The codec's
  quantization, the encoder's rounding or the decoder's arithmetic: which
  is not known, and it is well within the reach.

What it does not hold: GNOME, whose screen no script can take without
changing it; a picture in motion (section 24); and H.264, which a paused
video is not coded as.

## 30. A failed live check keeps what the remote screen showed

Found 2026-12-04, on the lab's Fedora guest just rebuilt: its first
`microphone` run ended with `the guest's scene did not open a microphone
within 30 s`, and each of the eleven after it passed. The report had the
one clue, the scene's `ready` saying it began without the focus, and
nothing of what was on the screen.

- **A live check that ends with an error keeps the page's canvas as it
  then was**: `failure.png` beside the run's report (`Live.close` in
  `tools/suite/live.py`), under `recordings/` as everything of a run is,
  since it is the remote screen. The run says where it is, and that the
  scene began without the focus where it did. It is for the person
  reading the failure and decides nothing (section 10).
- **What it showed**: GNOME Shell's welcome dialog, `Welcome to Fedora
  Linux`, offering the tour, over the stage. The shell shows it at an
  account's first desktop where the tour is installed and records that it
  has (`org.gnome.shell welcome-dialog-last-shown-version`); it holds the
  keyboard until answered, so the stage behind it never has the focus and
  a press lands on the dialog. Firefox gives a page without the focus no
  list of devices (`enumerateDevices()` stays pending), which is where the
  scene waited: its first `getUserMedia()` had opened the microphone, and
  the page under test showed the remote desktop listening. With the
  shell's record taken away the run failed the same way again, and with
  it put back it passed.
- **The remedy is the lab's**, as every way a guest's desktop is prepared
  is (section 16): the lab's runner records the dialog as shown
  before the account's desktop starts, as a person who has answered it
  once. On the guest rebuilt once more, the first check of all was the
  `microphone` check, and it heard both tones. Any check run first on a
  rebuilt GNOME guest would have met the dialog; the microphone's was the
  one that happened to be first.

