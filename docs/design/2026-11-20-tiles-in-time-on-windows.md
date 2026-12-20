# Tiles in time on Windows

2026-11-20. The maintainer's ask, after the page's own keeping of a Windows
video's pictures (SC-34 of `docs/audit/2026-11-16-server-compatibility.md`):
a Windows server sends the first seconds of anything that moves as
Progressive tiles before its video starts, and the page fell behind there.
Making tile decoding faster starts with the codec's own benchmark.

## 1. What a Windows server sends

Not what GNOME Remote Desktop and xrdp send (`2026-11-18-a-screen-of-tiles-in-time.md`,
section 1: simple tiles, whole in one pass). A Windows server sends a
picture that moves in passes (MS-RDPEGFX 2.2.4.2.1.5.4 and 2.2.4.2.1.5.5):
a coarse first pass of every tile it changes, then upgrades of the same
tiles, each adding bits to every coefficient, all under Reduce-Extrapolate.
On Windows Server 2025's recording of a video filling the screen
(`recordings/ws2025/fullvideo.rcap`, its graphics channel 210 Progressive
streams, 17 MB): 44,851 first passes and 38,524 upgrades.

An upgrade reads, for each of a tile's 12,288 coefficients, the bits
between the last pass's bit position and its own: raw bits for a
coefficient the passes so far made nonzero, a value of the run-length
(SRL) stream for one still zero (3.3.8.2.1.2). Counted over the recording:

| | coefficients |
|---|---|
| read from the SRL stream | 361,224,580 |
| of which the stream gave a value that is not 0 | 5,944,423 |
| read as raw bits | 1,505,330 |
| LL3's, always raw | 9,012,870 |

So an upgrade is almost all zeros: of the 372 million coefficients it
reaches, 355 million (95 in 100) are zeros of the SRL stream, which leave
a coefficient as it is.

## 2. Where the time went

`make suite_lag` on the recording: the stage's clock shown 621 ms late at
the median and 989 ms at 95 in 100, 85 of its 94 counts over the 100 ms
budget and 5 never shown. The page's main thread (`tools/suite/replay.py lag
--profile`, the wasm's functions named from a bundle finished with its
names kept, `tools/wasm_size.py`) was busy every millisecond of the tiles'
seconds, and of five of them:

| | before |
|---|---|
| `Progressive::blocks`: entropy decoding, the upgrade passes, dequantising | 1,857 ms |
| the inverse transform's rows (`line_extrapolated`) | 791 ms |
| the page's `onBitmap` | 583 ms |
| the colour conversion (`colours`) | 554 ms |
| the inverse transform's columns (`level_extrapolated`) | 341 ms |
| painting into the surface and reading back (`blit_into_surface`, `extract_region`) | 295 ms |

Natively, timers put in the decoder for the measurement and taken out
again, over the recording's graphics channel (`make live_capture`'s
capture of it), the whole of core's decoding 4,385 ms:

| | before |
|---|---|
| the upgrade passes' coefficients | 1,297 ms |
| the inverse transform | 1,161 ms |
| the colour conversion | 593 ms |
| entropy decoding (RLGR1) | 318 ms |
| dequantising, LL3's sum, the coefficients kept | 250 ms |

The upgrade passes were 33.7 µs a tile, 2.7 ns for each coefficient, when
95 in 100 of them stay as they are: the walk was the cost, a coefficient
at a time, each one's state read and the same value written back to a
tile's memory last touched at its first pass.

## 3. What was changed

1. **An upgrade pass takes a run of zeros at once** (`refine` in
   `progressive/mod.rs`). Inside a run of the SRL stream's zeros, each
   coefficient still zero takes a 0, which leaves it as it is and its
   sign 0, so the run is taken over in one step up to the next
   coefficient a pass made nonzero, which reads its raw bits as before.
   Where that next one lies is found sixteen signs at a time
   (`first_nonzero`), one vector test where the target has them. Nothing
   is written for a coefficient that stays as it is.
2. **Each level of the inverse transforms is a constant**
   (`level::<N>`, `level_extrapolated::<LOW, HIGH, LANES>`, the sizes
   `extrapolated` gives), so that every loop has a length the compiler
   knows, and **every sample of a row is its loop's**: what set each
   row's ends apart is a neighbour the loop can be given. The first even
   sample has one high coefficient beside it, taken whole, which is half
   of it twice; Reduce-Extrapolate's even sample past the last high
   coefficient takes it whole or halved, which is the loop's sum with it
   again or with a 0 (the 32nd high coefficient "taken as 0"); the last
   odd sample of a line with two more low coefficients is half the last
   even one and the last low one. So a first-level row of
   Reduce-Extrapolate is 32 lanes of each loop, four vectors of eight,
   and nothing done a sample at a time.

Each is held value for value to the code as first written, kept in the
tests: the upgrade pass over arbitrary signs, bit positions, shifts and
streams, against the loop it replaced, a coefficient at a time by its
index; the transforms over any 16 bits, as before, against FreeRDP's
written a sample at a time. And on the recordings: `make gfx_replay`, every
stream of the 22 captures at hand decoded as FreeRDP decodes it, 12,304
streams, the Windows Server 2025 recording's 644 among them, whose
FreeRDP hashes `make gfx_oracle` made for this.

## 4. What it measured after

`cargo bench -p remo-core --bench gfx_codecs -- progressive`, a 1280 x 800
screen through the graphics handler, natively; the `passes` cases are new
with this change and shaped as a Windows server sends a moving picture: a
first pass of every tile, then an upgrade of each to full quality, the
first pass leaving every coefficient zero (`sparse`) or carrying about the
bytes the recording's first passes have (`dense`). With
`REMO_GFX_CAPTURES` naming the recording's graphics channel, the bench
replays it whole as well.

| | before | the upgrade pass | and the transform |
|---|---|---|---|
| passes, sparse | 32.68 ms | 23.58 ms | 21.01 ms |
| passes, dense | 37.06 ms | 28.16 ms | 25.88 ms |
| simple tiles, no coefficients | 8.50 ms | 8.50 ms | 6.64 ms |
| simple tiles, a first frame's bytes | 10.20 ms | 10.02 ms | 8.14 ms |
| simple tiles, a scrolled page's bytes | 18.83 ms | 18.62 ms | 16.33 ms |
| Reduce-Extrapolate, no coefficients | 7.79 ms | 7.78 ms | 6.67 ms |
| Reduce-Extrapolate, a first frame's bytes | 9.26 ms | 9.43 ms | 8.01 ms |
| Reduce-Extrapolate, a scrolled page's bytes | 17.77 ms | 18.08 ms | 16.73 ms |
| Windows Server 2025's recording, whole | 4.488 s | 3.460 s | 3.029 s |

Natively by phase, the timers of section 2 over the same recording:

| | before | after |
|---|---|---|
| the upgrade passes' coefficients | 1,297 ms | 376 ms |
| the inverse transform | 1,161 ms | 754 ms |
| the colour conversion | 593 ms | 592 ms |
| entropy decoding (RLGR1) | 318 ms | 312 ms |
| dequantising, LL3's sum, the coefficients kept | 250 ms | 250 ms |

`make suite_lag`, the page's delay at each count of the stage's clock,
median / 95 in 100 / most, and counts over the 100 ms budget; the recording
of section 1, and the same scene recorded again with the server at 60
frames a second (`DWMFRAMEINTERVAL` 15, `fullvideo-60.rcap`):

| | before | after |
|---|---|---|
| Server 2025, video filling the screen | 621 / 989 / 1,077 ms, 85 of 94, 5 never shown | 62.0 / 99.1 / 107.2 ms, 4, 0 never shown |
| the same at 60 frames a second | 748 / 1,455 / 1,580 ms, 104 of 129, 16 never shown | 63.8 / 146.5 / 182.4 ms, 18, 0 never shown |

Over seven runs of the first after the change, in its final form and the
forms measured on the way to it (section 5), 92.9 to 104.4 ms at 95 in
100, six of them within the budget: it passes, by little. The second
fails it, its tiles' seconds asking twice the first's decoding (section
6). The page's main thread over
the tiles' seconds of the first, the final build:

| | before (five seconds, saturated) | after (seven seconds) |
|---|---|---|
| `Progressive::blocks` | 1,857 ms | 1,296 ms |
| the inverse transform, rows and columns | 1,132 ms | 1,280 ms |
| the page's `onBitmap` | 583 ms | 918 ms |
| the colour conversion | 554 ms | 738 ms |
| busy | every millisecond | 5,600 of 7,000 ms |

Before, the page could not do in the tiles' five seconds what they asked,
so it did less: it fell behind and dropped what it could not reach. After,
it does all of it in seven seconds (the clock's counts, every one shown),
which is why every row but the decoder's own grew.

Every other recording at hand is as before: `make suite_lag` passes the
other 13 with a clock (95 in 100 within 16.8 and 28.6 ms), `make
suite_replay` all 26, every picture equal to FreeRDP's at every hold, and
`make suite_motion` all 14 with no H.264, every picture shown a frame of
FreeRDP's.

## 5. Tried and not kept

- **A bit reader over a 64-bit window** again (the earlier tile work
  tried one, section 6 of `2026-11-18-a-screen-of-tiles-in-time.md`),
  with a run of 1s or of 0s counted in one step: natively 2 % of the
  recording (entropy decoding 316 to 274 ms, the upgrade passes 378 to
  345, two runs each, alternated), and in the page nothing. Over the
  tiles' seconds of the recording the page's main thread was busy 5,556
  and 5,441 ms with the reader that takes a bit a call and 5,477 and
  5,530 ms with the window, each pair interleaved with the other, the
  four runs within the budget. So the reader stays as it was.
- **A tile's working buffers kept** from one tile to the next, its three
  components and the transform's scratch, 32 KiB that each tile allocates
  and zeroes: 3,135 and 3,120 ms of the recording natively against 3,114
  and 3,116 kept, inside what the same code measures from one run to the
  next (3,098 to 3,137 ms).
- **The colour conversion written as one walk over the three components
  together**, each pixel's four bytes written at once: 9.3 µs a tile
  natively where the first-written loop takes 7.6, and in a browser no
  form measured apart from another (7.8 µs a tile in node's V8, four
  forms, each held to the first one's bytes). There the first-written
  loop is already four pixels an instruction: its wasm multiplies with
  `i32x4.mul` and nothing else, so it stays as it was.
- **A tile's sign memory kept from its last passes** rather than made
  afresh at each first pass: dequantising went from 250 to 311 ms of the
  recording, since a tile's memory has gone cold by its next first pass
  and a block the allocator just took back is warm.
- **The transform's rows inlined** into their levels: no difference
  natively or in node's V8.

## 6. What is left

- The page keeps up with the recording's tiles on the computer this was
  measured on, with little to spare: its main thread is busy 89 to 94 in
  100 of each of their seconds. A slower one falls behind there, where a
  server that paces by acknowledgements then sends fewer pictures; and the
  same scene at 60 frames a second, replayed at its pace, asks more than
  the main thread has in those seconds (`make suite_lag` fails it, 146.5
  ms at 95 in 100, where it failed by 1,455 before). Live, the server
  sends what the page acknowledges. With SC-34's pictures kept by the page
  beneath this, merged the same day, both recordings are at the budget:
  over three runs each, 92.9 to 103.8 ms at 95 in 100 for the first and
  98.4 to 104.0 for the second, five runs of nine within it, the slower
  runs those of a busier machine.
- The transform's rows cost four times its columns a sample in the page
  (in node's V8: rows 73 in 100 of the Reduce-Extrapolate inverse), the
  interleaving and the shifts by a neighbour each row needs. A transposed
  layout would spend on its transposes what it saves on them, so none was
  written.
- The colour conversion is at what its arithmetic allows in wasm: four
  pixels an instruction, its 32-bit products exact for any input, as
  FreeRDP's are.
- Outside the decoder: the page's `onBitmap`, the copy out of wasm
  memory, and painting into the surface and reading back
  (`blit_into_surface`, `extract_region`), 918 and 434 ms of the tiles'
  seven seconds; and decoding tiles on several threads (`ideas.md`).
