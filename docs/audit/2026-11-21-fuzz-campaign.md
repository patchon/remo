# Audit 2026-11-21: the fuzzing campaign

Scope: every fuzz target of the tree, seven of them new (`gfx_ops`,
`gfx_clear`, `gfx_planar`, `gfx_progressive`, `avc_sps`, `session_all`,
`frame_name`), run together for six hours, and the three bitmap codecs of
the graphics channel held to FreeRDP's on what the fuzzers made.

Status: **done**. The run of 2026-11-21 15:53, the second, ran its six
hours to 21:53 (the first ended with the host's memory,
`docs/audit/2026-11-21-fuzz-campaign-oom.md`): no crash and no
out-of-memory file from any of the 25 targets; nine files from `gfx_ops`,
six timeouts and three slow units, all of one kind that is no fault
(FZ-6). The comparison with FreeRDP is read to its end (FZ-3 to FZ-5): no
difference on a stream an encoder makes. A line below that is a reading
and not a measurement says so.

## How it is run

Everything a run starts goes through `tools/fuzz_run.sh` (CLAUDE.md,
Fuzzing). The campaign's own scripts, binaries, logs and crash files are
under `recordings/fuzz/run/`, which git ignores: `campaign.sh` (one
container a target, libFuzzer in fork mode), `podrun.sh` (a command in the
fuzz image over this worktree), `diff.sh` (the comparison with FreeRDP),
and the scratch programs under `src/`. A target with a corpus cut from
recordings keeps its corpus and crashes under `recordings/fuzz/` too.

The comparison gives FreeRDP's oracle what a fuzzer made, so each oracle
process has 4 GiB of address space and a minute (`ulimit -v`, `timeout`)
inside a container of 24 GiB inside the total. With that the pass of
2026-11-21 16:03 took the slice to 39.7 GiB of 62.9 at its most and the
kernel stopped nothing.

## The run

25 targets, one container each, 62 libFuzzer workers between them, under
the one total (62.9 GiB, half the processors). The slice's memory peaked at
47.2 GiB, the kernel stopped nothing in it during the run, and the deployed
proxy answered each time it was asked, the last at the run's end.
11,459,854,613 runs in all. Each target's last line
(the four graphics targets' from their restart at 16:09, FZ-2):

| Target | Runs | Edges covered | Features | Corpus | oom/timeout/crash |
|---|---:|---:|---:|---:|---|
| `autodetect` | 340,547,185 | 247 | 1446 | 180 | 0/0/0 |
| `avc_sps` | 8,911,037 | 581 | 3623 | 695 | 0/0/0 |
| `cliprdr` | 9,684,143 | 5944 | 23887 | 1993 | 0/0/0 |
| `drdynvc` | 55,199,993 | 4086 | 17945 | 2830 | 0/0/0 |
| `fastpath` | 20,846,856 | 4038 | 11026 | 1305 | 0/0/0 |
| `frame_name` | 3,162,008,652 | 502 | 1270 | 376 | 0/0/0 |
| `gcc_response` | 173,131,054 | 746 | 1673 | 194 | 0/0/0 |
| `gfx_clear` | 3,298,173 | 1932 | 23156 | 2781 | 0/0/0 |
| `gfx_ops` | 3,518,583 | 8884 | 58065 | 4323 | 0/6/0 |
| `gfx_planar` | 839,180 | 1534 | 17777 | 1349 | 0/0/0 |
| `gfx_progressive` | 10,277,393 | 5071 | 31288 | 1255 | 0/0/0 |
| `login` | 32,350,596 | 3253 | 10629 | 542 | 0/0/0 |
| `policy_frame` | 1,796,338,712 | 553 | 1490 | 340 | 0/0/0 |
| `rdpedisp` | 11,357,064 | 3472 | 9993 | 269 | 0/0/0 |
| `rdpgfx_dispatch` | 2,652,458 | 6012 | 26981 | 1665 | 0/0/0 |
| `rdpsnd` | 123,848,896 | 522 | 2619 | 283 | 0/0/0 |
| `rdstls` | 23,853,623 | 3471 | 10186 | 541 | 0/0/0 |
| `redirection` | 1,226,299,526 | 464 | 1134 | 145 | 0/0/0 |
| `rle` | 1,030,031,427 | 293 | 1274 | 316 | 0/0/0 |
| `session` | 36,245,441 | 8030 | 21872 | 2169 | 0/0/0 |
| `session_all` | 60,134,755 | 10149 | 30141 | 3196 | 0/0/0 |
| `spki` | 2,966,194,730 | 746 | 892 | 291 | 0/0/0 |
| `ts_request` | 185,207,410 | 1309 | 2029 | 156 | 0/0/0 |
| `x224_confirm` | 136,284,384 | 447 | 1293 | 111 | 0/0/0 |
| `zgfx` | 40,793,342 | 322 | 1045 | 159 | 0/0/0 |

## What the corpora reach

After the run, each target's corpus (what the six hours left, the seeds,
and for a target fed from recordings its captures: 40,674 inputs over the
25 targets) through a build with coverage counters and no sanitizer
(`cargo fuzz coverage`, under the total), merged into one report of the
workspace's own sources. A line is counted to the nearest `fn` above it.

Of the 16,987 lines of `remo-core`, `remo-tls` and `remo-spki` the targets
compile in, 13,681 ran, 80 in 100. What reads the graphics channel is
reached nearly whole: `rdpgfx/mod.rs` 95 in 100 of its lines, ClearCodec
and Progressive 98, RLGR, the regions, the cache and the PDU reader every
line, Planar's decoder (`core/rle.rs`) all but one, ZGFX 95, the
parameter set's rewrite all but one.

Most of what did not run is not a reader of the server's bytes: what the
client sends (input events, the display-control and monitor builders,
Client Core Data's monitor blocks, NTLM's and RDSTLS's builders), the
display geometry, `Debug` implementations, and the `testing` harness's
unused parts. What did not run and does read them:

| Lines | Function | Reads |
|---:|---|---|
| 35 | `connection_sequence` (`client/login.rs`) | the login's branches no script takes |
| 24 | `parse_dib` (`cliprdr/dib.rs`) | a remote image as a DIB |
| 23 | `on_file_response` (`cliprdr/handler.rs`) | a remote file's size or range |
| 16 | `parse_surface_bits_cmd` (`client/surface.rs`) | a legacy Surface Bits command |
| 15 | `on_data_request` (`cliprdr/handler.rs`) | the remote's request for our copy |
| 12 | `gif_size` (`cliprdr/gif.rs`) | a remote GIF's dimensions |
| 11 | `authenticate` (`nla/cssp.rs`) | CredSSP's answers |
| 11 | `on_create_surface` (`rdpgfx/mod.rs`) | a surface past the bounds |
| 10 | `on_end_frame` (`rdpgfx/mod.rs`) | a frame's end |
| 9 | `handle_data_first` (`drdynvc.rs`) | a dynamic channel's first chunk |
| 9 | `put_read`, 9 `dispatch_message`, 8 `emit_painted` (`rdpgfx/mod.rs`) | a read's pixels, a queued message, the budget's end |
| 9 | `wait_for_fontmap` (`client/login.rs`) | the activation's last wait |
| 5 | `jpeg_size` (`cliprdr/jpeg.rs`) | a remote JPEG's dimensions |

Which lines of each, and every other function, is in the report
(`recordings/fuzz/run/coverage/missed.txt`, made by `coverage.sh` and
`coverage-missed.py` there). Not read line by line: whether each of these
is a branch a target could reach with a seed, or one its driver's set-up
rules out. `ideas.md` has the list as where a next seed or target would
pay.

## Findings

### FZ-1: the timeouts of the first run were the host's, not the targets'

The first run left 25 `timeout-*` and `slow-unit-*` files, all written
between 13:04:16 and 13:08:01, while the host had no memory left. Run again
through the same binaries with `-timeout=10`, each takes 4 ms to 2.1 s. None
is a finding.

Five of them, 13 to 1906 bytes long, take 0.25 to 0.7 s in a release build
with no sanitizer (`src/time_input`), through the harness. Measured since
(`src/per_message`, core alone over the messages the input makes): each
makes a surface of about 4000 x 4000 and fills or paints all of it, and core
spends 85 to 300 ms handing on 79 to 144 MiB of bitmaps; the rest is the
driver's, which hashes every bitmap and runs a small input twice. That is
FZ-6's cost, not a fault of its own.

### FZ-2: the four graphics targets formatted no log record

`gfx_ops.rs` never called `logging::all()`, so `gfx_ops`, `gfx_clear`,
`gfx_planar` and `gfx_progressive` ran with the log macros closed, against
the rule this campaign wrote (CLAUDE.md, Fuzzing: every target formats
every log record). Found when a tool that prints core's lines printed none.
Fixed in `Run::new`; the four were restarted on the new binaries at 16:09.

### FZ-3: ClearCodec against FreeRDP: no difference on a well-formed stream

1930 captures, 9662 streams. Counting only the first stream of a capture
the two treat differently (state diverges after it):

- **913 of 915 "FreeRDP decodes, core refuses" are the first sequence
  number.** Core refuses a first stream whose sequence number is not 0, as
  CLAUDE.md states the rule; FreeRDP takes whatever number comes first
  (`clear.c`: an expected number of 0 is replaced by the stream's). The
  other 2 are a subcodec bitmap cut short.
- **6 of 8 "decoded differently" are a V-Bar hit on a stored column of
  another height than the band, an empty one included** (measured: with a
  probe refusing such a hit, the 6 leave the class). MS-RDPEGFX
  2.2.4.1.1.2.1.1.1 has the two equal. Core draws as far as both go and
  leaves the rest; FreeRDP resizes the stored column, which shows black
  for an empty one and what an older, longer column left for a shorter.
- **2 of 8 are an NSCodec plane whose data ends before the plane is full,
  or whose run passes its end** (measured the same way, and 41 of the 73
  "core decodes, FreeRDP refuses" with them). Core clamps and leaves
  zeros; FreeRDP reads on.
- The rest of "core decodes, FreeRDP refuses" is mostly a rectangle of no
  pixels, which the campaign's oracle reads as refused by construction.

Nothing here is a fault of core's on a stream a server following the
specification sends. Core is left as it is in the three cases the
specification excludes; `ideas.md` has the question (A malformed bitmap
stream refused whole in every case).

### FZ-4: Progressive against FreeRDP: every difference is a stream no encoder makes

835 captures, 3114 streams. With no stream refused before them in their
capture (FreeRDP paints a stream's tiles as it reads them, so one it then
refuses may have painted):

- "FreeRDP decodes, core refuses", 35: an upgrade of a tile that had no
  first pass (40 of all 59 first differences), a quantisation table past
  those the region has (16), a tile off its surface (2), a quality table
  past those the region has (1). Core refuses the stream whole, as its
  rule is.
- "decoded differently", 36. Each cause below was measured: a temporary
  refusal or flag in core for the case, the comparison run over every
  capture, the streams that leave the class counted, the probe taken out.

| the stream has | of the 36 | core | FreeRDP |
|---|---|---|---|
| a region with no RFX_PROGRESSIVE_FRAME_BEGIN before it | 10 | paints it | says so and ignores the region |
| a tile with a component of no bytes | 2 more (4 with those above) | all zeros, a grey tile | its RLGR decoder fails, the tile keeps the 0xFF it was made with |
| a first pass whose band is shifted by 16 bits or more (quantisation value and bit position less one) | 5 more | shifts by 15 (`shift.min(15)`) | its shift refuses 16 and more, the tile keeps what it held |
| a sum of the Reduce-Extrapolate inverse past 16 bits | 14 | wraps | clamps (`clampi16`): the difference `dwt.rs` already states |
| a nonzero RLGR term cut by the end of its data | 3 | reads zeros past the end and finishes the term | stops, the term dropped |
| a tile sent twice in one region | 2 | decodes each in turn | by a reading of `progressive_surface_tile_replace`, keeps the second's bytes for both |

That is all 36. The first three were run together (36 to 19), the others
each alone: the overflow flag (the transform a sample at a time in 32 bits
on a copy) takes 14 and is set in none of the 588 streams the two decode
the same; the cut term takes 9, three of them nothing else does, and is set
in 7 streams that are the same; the tile sent twice takes the last two and
is in 12 that are the same. In the three streams of the cut term the
pixels show it: core's tile has one 5 x 3 blob more than FreeRDP's, one
coefficient more from the same 14 bytes.

Two readings were wrong, and measured so: a quantisation value and its
progressive one together under 1 (`progressive_rfx_quant_lsub`) is in no
stream of the 36; and the colour conversion's order of wrap and shift
changed no count.

What the first three have in common is FreeRDP's:
`progressive_process_tiles_tile_work_callback` drops the tile decode's
result, so a tile FreeRDP gives up keeps what it held, 0xFF white when it
is new, and the stream still counts as decoded.

Nothing here is a fault of core's on a stream an encoder following the
specification makes: none has a region outside a frame, an empty
component, such a shift, coefficients past the transform's range, a term
cut short or a tile twice. Core is left as it is: it paints them, and
`ideas.md` has the question of refusing them whole.

Seven of the campaign's own Progressive seeds are among the 36
(`reduce_extrapolate.bin`, `first_then_upgrade.bin`, `difference.bin`,
`four_tiles.bin`, `shared_tile.bin`: no frame begin; `frame.bin`,
`frame_browser.bin`: an empty component), so FreeRDP ignores what they
were written to show. Written again the same day (`seed.rs`:
`progressive_framed`, every component the specification's RLGR1 example,
the upgrade's three components its luma's): all ten of their streams are
now the same in both decoders, none refused. The run under way began on
the old ones; its corpus has framed streams from the recordings' cuts.

### FZ-5: Planar against FreeRDP: the same pixels wherever both decode

1361 captures, 1150 compared (the oracle had no memory for 100 captures'
rectangles under its 4 GiB and made no Planar context for 111), 2855
streams. Where both decode, they agree: 125 streams the same, none decoded
differently.

- **"core decodes, FreeRDP refuses", 1245, is four cases, measured** with
  a flag in core's plane decoders (`core::rle`) and the stream refused
  where one is set: with the first three, 1245 fall to 156 and the 125 the
  same stay the same; with the fourth, to 0.
  - an RLE segment whose run passes its row's end: core cuts it at the
    row, FreeRDP refuses the stream (`planar plane x exceeds width`, 910
    of its messages over all captures);
  - RLE data that ends before its plane is full: core leaves the rest as
    it is, FreeRDP refuses (`planar plane used exceeds SrcSize`, 161);
  - a raw plane cut short: the same (`plane size mismatch`, `Alpha plane
    size mismatch`, 399);
  - a rectangle of no height, 156: core paints nothing and calls it
    decoded, and the campaign's oracle reads a rectangle of nothing as
    refused by construction.
- **"FreeRDP decodes, core refuses", 1**: a 256 x 1 stream whose format
  header is 0x01, a colour loss level of 1, so YCoCg planes, which core
  does not decode by its rule (CH-38; CLAUDE.md, Bitmap codecs in the
  graphics channel) and FreeRDP does.

Nothing here is a fault of core's on a well-formed stream. As in FZ-3 and
FZ-4, core draws what a cut stream still says where FreeRDP refuses it
whole, which is the legacy path's decoder's behaviour from before this
channel used it. Left as it is, with the same entry of `ideas.md`.

### FZ-6: a timeout that is the host's no longer: what core hands on a message

`gfx_ops` wrote the second run's first file at 17:34,
`timeout-3ca114c5…`, 52,110 bytes, with the slice at 33.7 GiB of 62.9 and
nothing stopped by the kernel. It reproduces: 11.6 s through the fuzz
build, 3.4 to 4.1 s through the driver in a release build with no
sanitizer.

Where the time goes, measured two ways. 200 stack samples of the release
build (`eu-stack`): 112 in core's `extract_region` under `emit_painted`
(the bitmap of what a copy painted, read back from its surface), 22 in
`blit_into_surface`, 64 in the driver's model, 55 of them its hash of each
bitmap. And core alone, a message at a time (`src/per_message`): the input
is 969 messages, 84,934 bytes on the wire; core hands on 2080 MiB of
bitmaps in 2.9 s. The costliest message is 1578 bytes, one SurfaceToCache,
81 CacheToSurface of 18 bytes each and six CreateSurface: 129 MiB of
bitmaps in 180 ms, the others like it within 5 ms.

So nothing hangs and nothing grows without bound: the time is the sum of
messages each inside the bounds core already has (a surface's pixels within
256 MiB, what one message's copies hand on within `MAX_SURFACE_BYTES`,
1 GiB: CH-5). It is not a fault against a written rule. What the
measurement adds to CH-5 is the price of its bound: a server's 1.6 kB buys
129 MiB of copying and 180 ms of the thread core runs on (67 ms in the
second file's run, twenty minutes later: 0.5 to 1.4 ms a MiB natively on
this host while the campaign loaded it), so a message at the bound would
be 0.5 to 1.4 s; in the browser, where the same bitmaps are then
copied out of wasm memory and sent to the thread that draws, it is not
measured. The bound is left as it is: a slow tab on a server the person
chose, nothing unsafe. `ideas.md` has a lower bound as an idea, with what
to measure first.

For the campaign it meant that `gfx_ops` ran slowly, 25 runs a second over
its eight workers, and wrote more files of this kind: nine by the run's
end, six timeouts and three slow units, 32 to 52 kB each. Each was read
with `per_message` before it was called anything: in every one the
costliest messages are this one, about 1.6 kB in (one SurfaceToCache and
70 to 81 CacheToSurface) and 128 to 129 MiB of bitmaps out, in 56 to 167
ms. None is copied to `fuzz/artifacts/`: `check_fuzz` would replay 2 GiB
of bitmaps in a debug build on every gate.

## Tools the campaign added

- `fuzzed_streams_against_freerdp` in `rdpgfx/replay.rs` (ignored, needs
  `REMO_GFX_DIFF`): the tallies above, each capture's first difference
  apart, core's reasons counted, written beside the captures as
  `report.txt`, and with `REMO_GFX_DUMP` core's pixels for each stream.
- Scratch, under `recordings/fuzz/run/src/`, not the tree's: `time_input`
  (a driver's time over an input, release, no sanitizer), `why_input`
  (core's log lines for an input), `oracle-dump` (the oracle writing
  FreeRDP's pixels where asked), `per_message` (core alone over a graphics
  input's messages: each one's bytes, time and the bytes of bitmaps handed
  on, and the costliest's commands), `diff_capture`, `capture_corpus`.
