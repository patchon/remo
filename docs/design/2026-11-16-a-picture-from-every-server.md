# A picture from every server

2026-11-16. The maintainer's ask, after the server compatibility round's
first screens (`docs/audit/2026-11-16-server-compatibility.md`): get remo
working in every scenario the round found, with a plan and with tests for
what has to be built.

## 0. Status

Steps 1 to 5 are built (2026-11-16, uncommitted): Planar, ClearCodec and
Progressive are decoded, and every one of the 743 recorded bitmap streams
decodes to the same pixels as in FreeRDP (`make gfx_replay`). Headless, all
seven servers that sign in show their whole desktop as installed: Windows
11, Windows 10, Server 2025, Server 2019, GNOME Remote Desktop on Fedora
and on Ubuntu, and xrdp. Of step 6, the card's words for the two refusals
and the logon notice are done; the loading view's words for a codec core
skipped (SC-5) are not, and no server here reaches them any more.

Still owed before this is done: what section 6's numbers ask for (a 4K
first frame holds the browser's main thread for 0.6 s); seeds of the three
codecs for the `rdpgfx_dispatch` fuzz target; the maintainer's pass with
real input; and section 7.

Two things turned out other than this plan first said, and the text below
has them as built:

- **The arithmetic is FreeRDP's portable decoder's, not "the
  specification's".** The specifications leave the integer arithmetic of
  Progressive open (what a quantisation value shifts by, how the transforms
  round, the colour conversion's fixed point; their own worked example
  differs from their equations by one in places). So "right" is defined as
  what FreeRDP's portable C decodes, and the oracle forces that path
  (`PRIMITIVES_PURE_SOFT`): FreeRDP's SSE colour conversion rounds
  differently from its own portable one.
- **A tile's coefficients are its surface's**, not a codec context's
  (MS-RDPEGFX 3.3.1.3: kept "until the off-screen surface ... has been
  deleted"), so the Progressive decoder is one a surface and
  DeleteEncodingContext drops nothing of them.

## 1. Where it stands

Nine servers, the same client. A picture comes from one kind alone:

| Server | Today | Why |
|---|---|---|
| Windows 11, Server 2025, Server 2019, Windows 10, with the AVC 444 policy | Whole | H.264, which the browser decodes |
| The same four as installed | Blank blocks on black (SC-6) | ClearCodec and Progressive, not decoded |
| GNOME Remote Desktop 51 and 46 with no hardware encoder | Nothing (SC-3) | Progressive, not decoded |
| xrdp 0.10.1 | Nothing (SC-3, SC-4) | Planar and Progressive, not decoded |
| Windows Server 2016 without the 2018 updates | Refused (SC-8) | CredSSP below version 5: stays refused |
| Windows Server 2012 R2 | Refused (SC-9) | No cipher suite in common: stays refused |

"Working in every scenario" is then three things:

1. **Every server that signs in shows its whole desktop**, as installed, with
   no setting changed on it.
2. **Every server that is refused is refused in words a person can act on.**
3. **When a picture cannot come, the page says why**, whatever the reason.

The two refusals stay. Version 4 of CredSSP lacks the binding of
CVE-2018-0886, and a server with CBC suites alone has no suite this client
offers (CLAUDE.md, remo-tls: known refusals).

## 2. What the servers send (measured)

`make live_capture` records a session's graphics channel
(`remo_core::gfx_capture`), and `remo-live`'s `gfx_summary` example counts
what a recording holds. From twelve to twenty seconds of each server on
2026-11-16, a click and a menu included:

| | GNOME Remote Desktop 51, GNOME Remote Desktop 46 | xrdp 0.10.1 | Windows 11, 2025, 2019, 10 as installed |
|---|---|---|---|
| Planar (`0x000A`) | | Sign-in window and session: RLE, RGB, an alpha plane, no colour loss, no chroma subsampling | |
| Progressive (`0x0009`) | TILE_SIMPLE alone, no difference, the ordinary transform, no sub-band diffing | TILE_SIMPLE, about one in ten a difference tile; reduce-extrapolate transform; sub-band diffing in the context | TILE_FIRST and TILE_UPGRADE, qualities 0 and 255, a difference tile; reduce-extrapolate; sub-band diffing; a progressive quality table |
| ClearCodec (`0x0008`) | | | Residual and bands layers, subcodecs RLEX and NSCodec, glyph index and glyph hit |
| Cache commands | | | SurfaceToCache and CacheToSurface in their hundreds (core has them) |
| H.264 | None | None | None in these sessions |

So the order of work is the order of what unlocks a server, cheapest first:

| Step | Builds | Unlocks |
|---|---|---|
| 1 | Planar in the graphics channel | xrdp's sign-in window |
| 2 | Progressive: TILE_SIMPLE, the ordinary transform | GNOME Remote Desktop without a hardware encoder |
| 3 | Progressive: the reduce-extrapolate transform, difference tiles, sub-band diffing | xrdp's sessions |
| 4 | ClearCodec, all three layers and the glyph cache | Windows' text, icons and menus |
| 5 | Progressive: TILE_FIRST and TILE_UPGRADE | Windows' pictures: with step 4, Windows as installed |
| 6 | The page's words (SC-5, SC-8, SC-9), the log line (SC-7) | Every case with no picture or no sign-in |
| 7 | What the round has not measured yet (section 7) | |

Not built, because no server here sends it: Alpha (`0x000C`), RemoteFX in
the graphics channel (`0x0003`), Planar's YCoCg forms, ClearCodec's cache
reset beyond what the specification makes of it. Each stays said once a
channel, as today, and each has a capture waiting if a server appears that
sends it.

## 3. Where the decoders go

Core already has the shape. `RdpgfxHandler` keeps each surface's pixels as
BGRA, and an uncompressed WireToSurface is decoded, blitted into its surface
(`blit_to_surface`) and handed on as a `Bitmap` of what it painted
(`painted_part`). A new codec is a function from its bitmap stream to the
pixels of a rectangle, and everything after it is that path, the bitmap
cache and the copies included: Windows' hundreds of CacheToSurface commands
paint what ClearCodec decoded once the decoded pixels are in the surface.

| Codec | Module | State it keeps |
|---|---|---|
| Planar | `core::rle` (there already, for the legacy path) | None |
| ClearCodec | `protocol/rdpgfx/clear.rs` | A session's: the glyph cache (4,000 entries), the V-bar and short V-bar caches (32,768 and 16,384), per MS-RDPEGFX 3.3.8.1 |
| Progressive | `protocol/rdpgfx/progressive/` (`mod.rs` the blocks and tiles, `rlgr.rs`, `dwt.rs`) | A surface's: each tile's coefficients (MS-RDPEGFX 3.3.1.3) and, between a first pass and its upgrades, each coefficient's sign and each band's bit position (3.3.1.2); dropped at DeleteSurface and ResetGraphics |

Rules they are held to, each from CLAUDE.md:

- **The specification is the authority**, cited beside each parser and each
  step of arithmetic: MS-RDPEGFX 2.2.4.1 and 3.3.8.1 (ClearCodec), 2.2.4.2
  and 3.3.8.2 (Progressive), MS-RDPRFX 3.1.8 (RLGR, the transform,
  quantisation, colour conversion), MS-RDPEGDI 2.2.2.5.1 and 3.1.9 (Planar),
  MS-RDPNSC (NSCodec, which core has). Where FreeRDP and the text differ,
  the text wins and the difference is written down.
- **Server bytes are untrusted.** No `unwrap`, no unchecked index; every
  count is checked against the bytes left before anything is allocated;
  every decoder's output is bounded by its rectangle, and a context's memory
  by its surface (a tile's coefficients are 3 x 4,096 `i16` on the surface's
  grid alone, at most six bytes for each pixel of a surface that is itself
  within the surfaces' budget: about 50 MB for a 4K surface).
- **One message writes a bounded number of lines** (`core::lines`).
- **A fault is the stream's, not the session's**: a bitmap stream that does
  not parse is skipped with its warning and its area stays as it was, as a
  malformed AVC420 picture is today. Only ZGFX's loss ends a session.
- **Never claim more than was decoded**: a tile or a layer left out is said.
- **wasm32**: no threads, no SIMD intrinsics; integer arithmetic only.

**Mixed surfaces.** The raw H.264 path draws each picture whole and core
"never takes pixels from a surface whose buffer it does not fill". No
server here mixed H.264 with these codecs on one surface in a session, with
or without the policy. If Windows does so for video (section 7), the page
has to compose a decoded H.264 rectangle with core's bitmaps by their
region rectangles; that is a design of its own and is not part of steps 1
to 5.

Windows does (2026-11-17, SC-19 of
`docs/audit/2026-11-16-server-compatibility.md`): a playing video is
AVC420 on the desktop's own surface. Built the same day: the page paints
each picture in its region rectangles alone, and core counts only those
rectangles as pixels it does not hold (`rdpgfx/regions.rs`), so fills,
copies and cache entries beside a video are drawn as on any surface.

## 4. The tests

Three layers. The first two are in the tree and in `make check`; the third
needs recordings, which hold the remote screen and so live outside it.

**In the tree, for each decoder:**

- The specification's own examples as fixtures where it has them, the
  annotated bytes as the test's input (CLAUDE.md, Specs).
- A round trip against an encoder written in the test module, as
  `core::rle` has for Planar (`enc::encode_planar`): RLGR1 and RLGR3 of
  arbitrary coefficients; the transform's forward and inverse, both forms;
  a TILE_SIMPLE stream of an arbitrary tile; ClearCodec's residual, bands
  and RLEX of arbitrary pixels.
- A `proptest` that arbitrary bytes neither panic nor allocate past the
  rectangle, and a fuzz target each (`clearcodec`, `progressive`; Planar's
  rides `rdpgfx_dispatch`), seeded from the encoders.
- Through `RdpgfxHandler::process`: a WireToSurface of the codec paints its
  rectangle and emits its `Bitmap`; a malformed one paints nothing and
  warns once; contexts go when their surface goes.

**Outside the tree, against FreeRDP on real recordings** (the layer that
says the picture is right):

- `make live_capture` writes a session's graphics channel to a file
  (`LIVE_CAPTURE_OUT`).
- `make gfx_oracle` replays each recording of a directory through core's
  own handler, hands every ClearCodec, Planar and Progressive bitmap stream
  to FreeRDP's decoders in a container (`tools/gfx_oracle`), and writes
  beside the recording the SHA-256 of what each stream decodes to
  (`.expected`).
- `make gfx_replay` runs core's decoders over the same streams and compares
  hash for hash: a ClearCodec or Planar stream's own rectangle, and for
  Progressive the whole surface after each stream, so that a refining pass
  is checked against the tile it refines. The first difference is named by
  recording, stream number, codec and rectangle.

The comparison is equality. ClearCodec and Planar are lossless, so there
is one right answer; Progressive's arithmetic is defined here as FreeRDP's
portable decoder's (section 0).

The recordings of 2026-11-16 are the first set: 743 bitmap streams from
eight sessions, every one of which FreeRDP 3.33.1 decodes. Today
`make gfx_replay` fails on all of them, which is the failing test each step
starts from: a step is done when its codec's streams all match, `make
check` passes, and the server it unlocks shows its desktop in the headless
run (`tools/browser_repro.py ... stats shot:first`).

**In the browser, per server:** the round's S1 again, now with a number to
hold: the canvas is not blank and not blocks. `browser_repro.py` gains a
`painted` action that prints the share of the canvas that is not black, and
the acceptance for a server is that share, the same within a few percent as
the reference picture of the same session.

## 5. The page's words (step 6)

- **A codec core skipped and nothing drawn** (SC-5): core says which codec
  through the session's status (`onStatus('picture', 'undecoded:<name>')`,
  once a channel, as its warning is), and the loading view says `The remote
  desktop sends its picture in a form this page cannot show (<name>)` in
  `noPicture`'s place. After steps 1 to 5 no server here reaches it; it is
  for the next codec.
- **CredSSP below version 5** (SC-8): `explainFailure` gains the row `The
  remote computer is missing a security update from 2018`, `Install Windows
  updates on it, then connect again`.
- **A connection that ends between the server's Connection Confirm and the
  end of the TLS handshake** (SC-9): `The remote computer ended the
  connection while agreeing on encryption`, `It may be too old for this
  page: Windows Server 2012 R2 and earlier are`. The proxy's close reason
  stays as it is; the wasm knows which step the end came in.
- **The logon notice** (SC-7): LOGON_MSG_SESSION_CONTINUE is logged at
  `debug` as a notice; the other types stay `warn`.

## 6. Performance

Measured 2026-11-16 on testhost (an AMD EPYC 7702), the code as first
built, nothing tuned.

**Natively** (`cargo bench -p remo-core --bench gfx_codecs`, each a whole
message through `RdpgfxHandler::process`: decoding, the blit into the
surface, the bitmaps handed on):

| Bench | Time |
|---|---|
| Progressive, a 1280 x 800 first frame of 260 simple tiles, no coefficients | 15.7 ms |
| The same with about a real frame's bytes a tile, ordinary transform | 17.3 ms |
| The same, Reduce-Extrapolate | 15.9 ms |
| ClearCodec, 300 rectangles of 78 x 17 (the specification's example) | 2.3 ms |
| Recording: GNOME Remote Desktop 51, two first frames, 520 tiles | 32.8 ms |
| Recording: xrdp, 20 s of a session, 1,170 tiles and 298 Planar rectangles | 76 ms |
| Recording: Windows 11 as installed, 20 s | 8.1 ms |

So a Progressive tile costs about 60 microseconds whatever it holds: the
transforms, the colour conversion and the painting, not the entropy
decoding. ClearCodec and Planar are small beside it.

**In the browser** (headless Chrome on the same machine, the page's tasks of
50 ms or more by the Long Tasks API, `tools/browser_repro.py ... longtasks`;
every run also has one of 68 ms at the page's own start):

| Session | Long tasks while the first frame is drawn |
|---|---|
| GNOME Remote Desktop 51, 1280 x 800 | One of 65 ms in two runs of three, none of 50 ms in the third |
| GNOME Remote Desktop 51, 3880 x 2192 | Two, about 360 ms and 250 ms, in both of two runs |
| Windows 11 as installed, 1280 x 800, a menu opened | None |

**What that says.** At 1280 x 800 the first frame holds the main thread for
about four frames' time, once; at 4K for six tenths of a second, during
which no key, pointer move or frame of the page's own runs. That is a first
frame, not a steady state, a server sending only what changed after it; but
a 4K desktop that redraws whole (a window dragged, a video) would do the
same again. Two remedies, in the order to try them, each against these
numbers as its "before":

1. The cost a tile in the page's path, which the native bench does not
   show: each tile is its own `Bitmap`, converted and drawn by its own
   call. One bitmap a message's region, or drawing from the surface core
   already holds, would take most of the 260 (or 2,040) calls away.
2. Decoding off the main thread, in the worker that already draws the
   one-window session's pictures (`docs/design/2026-10-29-video-worker.md`).
   That is a design of its own.

Slower machines were not measured: a phone's main thread is several times
slower than this one's.

## 7. Still to measure

Each before its design:

- Whether Windows as installed sends H.264 for a playing video beside
  ClearCodec on one surface (the mixed case above).
- Whether a capability flag makes Windows choose full-screen H.264 without
  the policy: a spike, since it would also be the cheap answer for a slow
  client.
- The round's S2 to S8 on each server once it has a picture: the keyboard
  layout the login names, sound, the clipboard, resize, reconnect.
- AVC444's auxiliary view (`todo.md`, CH-13), now with Windows to test on.
