# A screen of tiles in time

2026-11-18. The test suite's lag check on its first Linux recordings
(SC-22 of `docs/audit/2026-11-16-server-compatibility.md`): the page fell
1.7 s behind a gnome-remote-desktop with no hardware encoder while a page
with a video in it scrolled, and missed the 100 ms budget on xrdp too. The
picture was right at every hold; it was late.

## 1. What these servers send

Neither sends H.264 in the lab: each sends Progressive's simple tiles
(MS-RDPEGFX 2.2.4.2.1.5.3), 64 x 64, whole in one pass. While a page
scrolls every picture is the whole screen: 260 tiles for 1280 x 800, about
830 bytes a tile at the quality GNOME sends, 30 pictures a second. That is
7,800 tiles and 6.5 MB a second, decoded by core in the browser's main
thread.

## 2. Where the time went

`tools/suite/replay.py lag --profile` samples the page's main thread while
the recording plays (DevTools' Profiler; the wasm's functions named from a
bundle finished with its names kept, `tools/wasm_size.py`). On GNOME's
recording, 27.5 s of scene, the thread was busy 21 s:

| | before |
|---|---|
| Progressive's tile decoding (entropy decoding, dequantising, colours) | 7.9 s |
| Its inverse transform, down the columns | 4.2 s |
| Its inverse transform, along the rows | 3.1 s |
| The page's `onBitmap`, a call a tile | 1.6 s |
| `postMessage` to the thread that draws, a message a tile | 0.5 s |

A whole screen cost 45 ms of a thread that has 33 for it.

## 3. What was changed

1. **The inverse transforms go a row of the tile at a time, in 16 bits**
   (`progressive/dwt.rs`). They went down each column in turn, a sample at
   a time in 32 bits, which is how FreeRDP's portable C has them and the
   slowest order memory can be read in. Now a row is one loop over slices
   of one length with no sample depending on its neighbour, and each
   halving is the 32-bit one without the sum that does not fit 16 bits:
   `(a | b) - ((a ^ b) >> 1)` for `(a + b + 1) >> 1`, `(a & b) + ((a ^ b)
   >> 1)` for `(a + b) >> 1`, and for Reduce-Extrapolate's `(a + b) / 2`
   the second and one more where it went below a negative odd sum. The
   compiler makes eight samples an instruction of such a loop.
2. **The bundle is built with wasm's 128-bit vector instructions**
   (`-Ctarget-feature=+simd128`, the Makefile's `WASM_SIMD`). Without them
   the first change is nothing in a browser: measured, the transforms took
   6.6 s of the recording before and after it. With them, 3.2 s, and the
   colour conversion 1.3 s where it took 2.6.
3. **A stream's tiles are handed on as the rectangles they make together**
   (`regions::merged`, `emit_painted`): each tile is painted into the
   surface and the frontend gets one bitmap of each rectangle the stream's
   tiles make, read from the surface, where it got a bitmap a tile. A
   scrolled screen is one bitmap and not 260: one call into the page, one
   copy out of wasm memory, one message to the thread that draws.
   `postMessage` went from 0.5 s to 0.06 s and `onBitmap` from 1.6 s to
   1.2 s, which is now the copy alone. Natively it costs: the bitmap is
   read back from the surface, a copy more, 0.5 ms a screen in the
   benchmark, which no page is there to earn back.

The arithmetic is value for value what it was: the transforms as first
written are kept in the tests, the ones that run are held to them over any
16 bits, and every stream of the suite's 21 captures decodes as FreeRDP
decodes it (`make gfx_replay`, 13,493 streams).

## 4. What it measured after

`cargo bench -p remo-core --bench gfx_codecs -- progressive`, a 1280 x 800
screen of simple tiles through the graphics handler, natively:

| | before | after |
|---|---|---|
| no coefficients | 15.42 ms | 8.33 ms |
| a first frame's bytes | 17.20 ms | 10.24 ms |
| the same, Reduce-Extrapolate | 16.36 ms | 9.41 ms |
| a scrolled page's bytes | 25.84 ms | 18.49 ms |

`make suite_lag`, the page's delay at each count of the stage's clock,
median / 95 in 100 / most, and counts over the 100 ms budget:

| | before | after |
|---|---|---|
| GNOME, Fedora | 22.9 / 1,635.5 / 1,744.3 ms, 353 of 828 | 19.8 / 24.6 / 47.2 ms, 0 |
| GNOME, Ubuntu | 19.1 / 1,310.6 / 1,463.7 ms, 282 of 813 | 18.3 / 31.9 / 67.2 ms, 0 |
| xrdp | 25.8 / 76.9 / 120.0 ms, 8 of 449 | 21.1 / 23.9 / 42.8 ms, 0 |
| Windows Server 2025 | 16.4 / 30.1 / 55.1 ms, 0 | 16.0 / 20.8 / 37.5 ms, 0 |
| Windows 11 | 14.8 / 25.0 / 51.1 ms, 0 | 13.9 / 20.2 / 44.9 ms, 0 |
| Windows 10 | 15.9 / 37.2 / 64.9 ms, 0 | 14.8 / 21.7 / 63.9 ms, 0 |

The page's main thread on GNOME's recording: 21 s busy before, 15 s after.
The bundle: 1,774,550 bytes to 1,811,915 (2.1 % more), 691,962 to 697,599
in gzip (0.8 %), 515,057 to 521,712 in brotli (1.3 %).

**Where the server sends H.264 nothing changed**, which is the working
rules' benchmark for a change to the bundle as a whole:
`tools/perf_session.py`'s scroll workload against testhost's
gnome-remote-desktop, which has a hardware encoder, the bundle before and
the bundle after served by two proxies and alternated, three runs of each,
the wasm's main-thread time a websocket message:

| | before | after |
|---|---|---|
| 1280 x 800 | 0.066, 0.070, 0.064 ms | 0.065, 0.070, 0.069 ms |
| 3840 x 2160 | 0.058, 0.066, 0.072 ms | 0.074, 0.056, 0.063 ms |

Each side's runs lie inside the other's, so it is no result either way:
there the browser decodes the picture, and what core does to a message is
too little for vector instructions to move. All twelve runs measured the
terminal (5.4 to 5.6 MB at 1280 x 800, 14.7 to 15.4 MB at 4K) on the
host's GPU.

## 5. What the vector instructions ask of a browser

A bundle built with them does not compile in a browser without them, and
the page then says it could not start: its `await init()` rejects, which
is the page's rule for a module that cannot start (T2-05 of
`docs/audit/2026-11-06-release-review/`). Not seen in such a browser, none
being at hand. Chrome has had them since 91 and
Firefox since 89 (2021), Safari since 16.4 (2023), which is also the first
Safari with the video decoder the page uses. `make check_wasm` and the
browser tests build without the flag: the same code, a sample at a time.

## 6. Tried and not kept

- **A bit reader over a 64-bit window** for RLGR's entropy decoding, and
  its choices made values instead of branches: neither measured faster,
  natively or in the page, than the reader that takes a bit a call, and
  both were taken out. A whole rewrite of the decoder, the window loaded
  afresh at each term and the run of 1s counted in one step, measured 22 %
  faster natively in a harness of its own (10.0 to 7.9 ms a screen) and
  was not taken either: a new entropy decoder for a fifth of a third.

## 7. What is left

- Entropy decoding is now the largest part: 5.7 s of the main thread's 15
  on GNOME's recording, and serial by its nature.
- A whole screen of tiles still takes about 30 ms of a thread that has 33,
  on the machine this was measured on. A slower one falls behind, where a
  server that paces by acknowledgements then sends fewer pictures. Tiles
  are independent of one another, so they could be decoded on several
  threads (`ideas.md`).
- What a person sees on the live server is still not measured: a replay
  sends what the server sent the recorder, whatever the page acknowledges.
