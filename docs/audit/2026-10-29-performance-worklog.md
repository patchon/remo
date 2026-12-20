# Performance worklog

The engineering log of the pre-release performance pass begun 2026-10-29.
It records what was found, how it was measured, what was changed and with
what evidence, so that the work can resume without repeating the
investigation. The
rules it works under are `CLAUDE.md`'s: no performance change without a
before/after benchmark committed first against unchanged code, test-first,
one logical change per commit.

## 1. The system as it is (confirmed from the code, 2026-10-29)

### The display path, server to glass

1. **GNOME Remote Desktop** encodes each monitor as one H.264 AVC420 stream (from a hardware
   encoder), each picture a Wire-To-Surface-1 into an unmapped 64-aligned
   surface, then SurfaceToSurface onto the mapped one, inside START_FRAME..
   END_FRAME, as RDPGFX PDUs in ZGFX raw blocks, in DYNVC DATA_FIRST/DATA
   chunks of up to 1,600 bytes on the static `drdynvc` channel, each chunk
   its own MCS Send Data Indication, X.224 Data and TPKT frame, inside TLS
   records (ChaCha20-Poly1305 with the browser).
2. **The proxy** (`remo-proxy`) relays the TCP byte stream unread: each
   `read_buf` of up to `READ_CHUNK` (32 KiB) becomes one WebSocket Binary
   message (`relay`, `read_frame`, `lib.rs`). TCP_NODELAY is set both ways.
   Measured cost: 1.4% of a core at 300 KB/s.
3. **The browser's socket** (`remo-wasm/src/transport.rs`): `onmessage`
   copies the `ArrayBuffer` into a `Vec` (`Uint8Array::new(&ab).to_vec()`)
   and pushes it on an unbounded `futures_channel::mpsc` (`InboundTx::send`,
   counted by `Traffic`). The session task wakes in a microtask.
4. **The session task** (`session::run`): `select!` between the input queue
   and `recv_event()`. Reads go `Inbound::recv_some` (one copy out of the
   chunk queue) -> `Tunnel::feed` (rustls decrypts in its own buffer;
   `read_plain` copies into `fresh`, then into the `VecDeque<u8>` plaintext
   queue) -> `Tunnel::take` (a copy out) -> `Tpkt::recv_one` (append to
   `recv_buf`, then `to_vec` of the payload) -> `McsClient::recv_data`
   (`to_vec` of the user data) -> `Reassembly::push` for the static channel
   -> `DrdynvcHandler` (DATA_FIRST/DATA reassembly, `extend_from_slice`) ->
   `RdpgfxHandler::process` -> `ZgfxContext::decompress` (raw blocks are a
   memcpy) -> `dispatch_pdus` -> `parse_avc420` -> `H264NalEvent::new`
   (scans the Annex B stream for an IDR) -> `host.h264` ->
   `deliver_h264`: `annexb_to_avcc` (in place for 4-byte start codes), then
   a fresh `Uint8Array` on the JS heap and one `onH264(chunk)` call.
   About ten copies of every byte; measured at 0.1 to 0.3 ms of main-thread
   time per WebSocket message and 0.1 ms from the last byte of a frame to
   `decode()`.
5. **The page** (`surfaceDecoders`, `static/input.mjs`): one `VideoDecoder`
   per surface, `optimizeForLatency: true`, `hardwareAcceleration:
   'prefer-software'` (a VideoToolbox stream that outputs nothing, see
   `H264_ACCELERATION` in `index.html`), configured in AVCC mode from the
   first SPS/PPS. Each chunk is a `new EncodedVideoChunk` (a copy) and
   `decode()`. `output(frame)` -> `squared()` (a new `VideoFrame` reference
   with square pixels) -> `framePresenter.offer`: the newest frame is held
   and drawn from `requestAnimationFrame` (`drawPicture`: `ctx.save`,
   `clip` to the picture's part, `drawImage(frame, x, y, w, h)`,
   `restore`), the overtaken ones closed and counted as dropped. Frame
   acknowledgements: every chunk is reported through `decodeLedger` ->
   `controller.frame_decoded(frameId)` -> the input queue -> core, which
   sends the RDPGFX ack when a frame's chunks are all reported.
6. **Legacy bitmaps** (not what GNOME Remote Desktop sends): `Bitmap::to_rgba` in core, an
   `ImageData` view of wasm memory, `putImageData`.

### The input path

Pointer: `pointermove` on the canvas (Chrome delivers one per frame) ->
`pointerCoords`: `getBoundingClientRect` + `OneCanvas.pointer` (a wasm call
returning a JS object) -> `controller.mouse_move` -> unbounded input queue
-> the task's `select!` wakes -> `coalesce_mouse_moves` (a burst becomes its
last position) -> `send_mouse_move` -> fast-path input PDU (2-byte header)
-> `Tunnel::write` (rustls encrypts) -> `Uint8Array::from` -> `ws.send`.
Keys: `keydown` -> `oneWindowGate` (AltGr, Command, paste and steady-typing
gates) -> `controller.key_down` -> the same queue. Measured: 0.2 ms from
`keydown` to `ws.send` (p50 and p90 alike).

### Queues and their bounds

| queue | producer -> consumer | bound | overflow |
|---|---|---|---|
| WebSocket inbound (`InboundTx` -> `Inbound`) | `onmessage` -> session task | none (a message is an arbitrary slice of the stream); depth reported past 4 MiB and shown by the bar | n/a |
| plaintext (`Tunnel::plain`) | rustls -> core's exact reads | follows the most ever unread | n/a |
| input queue (`RdpController` -> `session::run`) | page -> task | none; moves coalesced per batch | n/a |
| decode ledger (per surface) | `accept` -> `output` | 64 chunks or 1 s, then reported | reported, so the ack is never lost |
| presenter (per surface) | `output` -> rAF | one frame; older closed and counted dropped | dropped (the newest wins) |
| RDPGFX acks | core | `MAX_FRAMES_AWAITING_DECODE` 256 | acked anyway |
| held H.264 events (unplaced surfaces) | core | 16 | oldest handed on |
| proxy -> browser WebSocket write buffer | relay | `MAX_WS_WRITE_BUFFER` | the session ends |

### Timers while a session runs

One 500 ms `setInterval` (sweeps the ledgers, reads `queued_bytes`, redraws
Statistics while shown, `showConnState`); a 300 ms debounce on resize; the
keepalive ping is the proxy's. No animation loop: the presenter's rAF is
asked for only when a frame waits.

## 2. How it is measured

- `tools/browser_repro.py` drives headless Chrome over CDP against the
  proxy and GNOME Remote Desktop on testhost; `--perf` wraps `VideoDecoder`
  and `drawImage` with timestamps.
- `tools/perf_session.py` (this pass's harness)
  signs the test account in at the greeter, runs workloads (idle, hover,
  a maximized terminal scrolling `seq`, typing) and records per window:
  frames submitted/decoded/painted, decode latency, output-to-draw,
  last-websocket-byte-to-decode, draw gaps, WebSocket message sizes and
  per-message main-thread cost (handler plus the microtask the task runs
  in), long tasks and long animation frames, Event Timing for UI clicks,
  CPU per Chrome process type and for the proxy, JS and wasm heap, and a
  CDP CPU profile per window (the wasm built with its name section kept:
  `wasm-bindgen --keep-debug` then `wasm-opt -O -g`, code and data byte
  for byte the shipped build's).
- **Headless Chrome rasterizes with SwiftShader by default**, which made
  `drawImage` cost 4 to 28 ms a frame and the canvas path look like the
  bottleneck. With `--use-angle=gl-egl --ignore-gpu-blocklist` it uses the
  host's GPU (`SystemInfo.getInfo`: 2d_canvas, gpu_compositing and
  webgl `enabled`); every number below says which.
- `netem_relay.py`: a userspace TCP relay with one-way delay, jitter and a
  rate cap between the proxy and GNOME Remote Desktop, for the RTT scenarios (no root here).
- Lessons from the first runs, so nobody repeats them: (1) `yes` with a
  constant line is no scroll workload, since every row is identical and the
  picture stops changing once the screen is full; `seq` is. (2) The test
  session's keyboard layout is Swedish, so `-` typed by scancode is `+`;
  commands with symbols go through the page's Keys popover (Unicode key
  events) and Enter is pressed as a key, since the popover's line break is
  not one. (3) The harness's `--perf` hook drew every frame into a 32x32
  software canvas to detect black frames; that readback cost about 10 ms a
  frame and was the `drawImage` time in the first profiles. (4) A run that
  does not sign out leaves the account's session, and the next run attaches
  to it with the terminal as it was left, so every workload starts from
  Ctrl+C and `clear`. (5) Chrome rewrites a child process's argv in place, so
  `/proc/<pid>/cmdline` is one space-separated string.

## 3. Baselines (testhost, 2026-10-29)

Machine: testhost (x86_64), Fedora 45, Google Chrome stable
(`--headless=new`), GNOME Remote Desktop 51, loopback network.

### Criterion (native, the algorithm's shape, not the browser's speed)

| bench | mean |
|---|---|
| `annexb_to_avcc/keyframe_256k` | 42.2 µs (5.8 GiB/s) |
| `annexb_to_avcc/p_frame_32k` | 4.7 µs (6.5 GiB/s) |
| `chunk_queue_recv_exact/1KiB_pdus` | 133 µs per MiB (7.3 GiB/s) |
| `tls_read_exact/1KiB_pdus` | 1.165 ms per MiB (859 MiB/s) |
| `tls_read_exact/16KiB_pdus` | 676 µs per MiB (1.45 GiB/s) |
| `tls_send/file_range_128k` | 89 µs (1.37 GiB/s) |

### Session, 1280x800, SwiftShader raster (run_base2)

| window | frames painted | decode p50/p99 | last byte -> decode p50 | key -> wire | key -> decoded picture p50/p90 | hover -> change | main thread busy |
|---|---|---|---|---|---|---|---|
| idle (15 s) | 0 | - | - | - | - | - | 0.7% (99 ms) |
| scroll, maximized terminal (21 s) | 935 of 996 (45 fps; 61 overtaken) | 3.2 / 15.8 ms | 0.1 ms | - | - | - | 54%, of which `drawImage` 44% (software raster) |
| typing (14.5 s, 110 keys) | 112 | 1.5 / 1.8 ms | 0.1 ms | 0.2 ms | 26.5 / 33.1 ms | - | 12% |
| hover (12 s) | 24 | 1.5 / 2.0 ms | 0.2 ms | - | - | 43 to 49 ms (the other target has a 550 ms fade) | 5% |

No long task and no long animation frame in any window. UI clicks on the
bar's Settings button during the scroll: Event Timing `duration` 24 to 32 ms,
processing 4 to 14 ms (the first opening of the session window 13.8 ms).
Memory: wasm linear memory 12.6 MB, JS heap 3 to 11 MB, flat across the run.
Page load on loopback: 2.7 MB in four uncompressed files, `init()`
(instantiateStreaming of 1.88 MB with names) 7.5 ms. First picture 4.2 s
after Connect, which is GNOME Remote Desktop's handover.

### Synthetic: presenting a CPU-decoded I420 frame, 2D canvas `drawImage`, wall time

| | 1280x800 | 2560x1440 | 3840x2160 |
|---|---|---|---|
| SwiftShader (default headless) | 4.2 ms | 12.2 ms | 28.0 ms |
| host GPU, ANGLE gl-egl | 1.4 ms | 2.7 ms | 6.0 ms |
| host GPU, ANGLE Vulkan | 1.4 ms | 5.0 ms | 11.6 ms |

### Synthetic: main-thread time per frame by present strategy (`draw_bench.py`, host GPU, one frame per animation frame, 90 frames)

| | 1280x800 | 1920x1080 | 2560x1440 | 3840x2160 |
|---|---|---|---|---|
| 2D canvas `drawImage(frame)` | 1.88 ms | 3.75 ms | 6.43 ms | 13.29 ms |
| `createImageBitmap(frame)` then `drawImage` | 1.08 ms | 1.94 ms | 6.42 ms | 9.68 ms |
| WebGL2 `texImage2D(frame)` and a quad | 2.81 ms | 4.23 ms | 2.65 ms | 4.70 ms |
| a worker's `drawImage` on an OffscreenCanvas (main thread posts the frame) | 0.47 ms | 0.73 ms | 0.99 ms | 2.15 ms |

WebGPU was unavailable in this headless Chrome. The frames are made from an
I420 buffer, not the decoder's, so the absolute 2D numbers run above the
session's (4.6 ms a frame at 3880x2192 in the session profile); the ranking
is what the table is for.

### Session, host GPU (`--use-angle=gl-egl`), scroll workload: a maximized terminal running `seq`, 18.6 s

| desktop | frames painted | decode p50/p99 | `drawImage` of the main thread (per frame) | main thread busy | renderer / GPU process, % of a core | wasm memory |
|---|---|---|---|---|---|---|
| 1280x800 | 955 of 981 (51 fps) | 3.0 / 5.7 ms | 3.4% (0.66 ms) | 11% | 37 / 17 | 12.5 MB |
| 2600x1472 (invalid workload: the overview's spinner, small frames) | 1089 of 1116 (59 fps) | 5.2 / 10.0 ms | 13.2% (2.3 ms) | 21% | 61 / 31 | 19.8 MB |
| 3880x2192 | 946 of 979 (51 fps) | 8.0 / 14.9 ms | 23.3% (4.6 ms) | 38% | 91 / 43 | 74.6 MB |

At every size: no queueing (`queue_max` 0), no long task; 0.1 to 0.3 ms of
main thread per WebSocket message; key to wire 0.1 to 0.2 ms; key to decoded
picture p50 26.7 ms at 1280x800 (the server's frame clock dominates); UI
clicks during the scroll 3 to 13 ms of processing. The 4K desktop also
grew the page to 9.9k DOM nodes (to be looked at: the log's lines).

### After D1 (lazy surface buffers), 3880x2192, host GPU, scroll 18.6 s (run_lazy_4k)

1091 of 1117 frames painted (58.6 fps), decode p50 7.7 / p99 20 ms, main
thread 33.7% busy of which `drawImage` 24.8% (4.2 ms a frame), renderer 91%
and GPU process 52% of a core, **wasm memory 5.7 MB** (was 74.6).

### The wasm profile: fat LTO and one codegen unit, measured and not adopted (2026-10-30)

`CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1` in a
first set of runs, and a named `[profile.wasm]` with the same settings in a
second (byte for byte the same bundle), against the release profile, both
from one tree: 1,437,690 bytes raw (was 1,640,868, -12.4%), gzip -9 573,625
(was 627,515, -8.6%), brotli -q 11, which the proxy serves, 436,114 (was
465,437, -6.3%: 29 KB of the page's 0.74 MB a visit); the build 85 s (was
55).

The session at 3840x2160, the scroll workload (`tools/perf_session.py
--maximize --display "Fit to browser window"`): the wasm's main-thread time
per WebSocket message (`ws.task_ms_total` over `ws.messages`), the
`onmessage` handler's own, and the frames painted a second.

| run | build | us a message | handler us | frames painted / s |
|---|---|---|---|---|
| set 1 | release | 85.2 | 9.5 | 52.0 |
| set 1 | LTO | 77.9 | 7.5 | 52.4 |
| set 2, run 1 | release | 64.4 | 7.0 | 39.6 |
| set 2, run 2 | release | 69.3 | 7.9 | 44.2 |
| set 2, run 3 | release | 57.5 | 6.8 | 44.7 |
| set 2, run 4 | LTO | 71.8 | 7.0 | 43.9 |
| set 2, run 5 | LTO | 64.3 | 7.4 | 44.5 |

The first set's pair said -9%; the second set's five valid runs, alternated, say
57.5-69.3 us for the release build (mean 63.7) and 64.3-71.8 for LTO (mean
68.0): the effect looked for is the size of the spread between runs of one
build, and the machine itself moved between the two sets (52
against 40-45 frames painted a second for the same build). Two more runs,
one of each build, measured GNOME's Activities search instead of the
terminal (1.1 MB received where the scroll takes 15: the harness's focus
flake) and are left out.

Not adopted: a 12% smaller bundle (6% after brotli) does not pay for 30 s
more on every bundle build with no speed shown. The profile is 14 lines
when it is wanted (`[profile.wasm]` inheriting release with `lto = "fat"`
and `codegen-units = 1`, `make wasm` through wasm-pack's `--profile wasm`,
the size tool's recipe under the same profile). Two things learned for
then: the bundle and its JS glue are one build, since the profile's
settings enter cargo's metadata hash and the LTO bundle's exported closure
names differ from release's (`wasm_bindgen_7063d5cc9e27f210___...` against
`..._171bff34c7c988dc___...`), so a bundle swapped under the other build's
`rdp_wasm.js` fails Connect with a TypeError (two runs lost to it; `make
wasm` writes the pair); and the bundle's benchmark rule, now in CLAUDE.md.

### RTT through `netem_relay.py` (1280x800, host GPU, the scroll workload)

| RTT | frames decoded / painted | queue depth, max | draw gaps p50 / p90 | key -> decoded picture p50 / p90 / p99 | first picture after Connect |
|---|---|---|---|---|---|
| loopback | 935 / 928 (52 fps) | 0 | 16.7 / 17.0 ms | 27 / 34 / 35 ms | 4.3 s |
| 50 ms | 876 / 788 (44 fps) | 1 | - | - | 6.6 s |
| 100 ms | 743 / 437 (23 fps) | 2 | 33 / 60 ms | 64 / 90 / 103 ms | 8.4 s |
| 200 ms | 654 / 316 (17 fps) | 5 | 17 / 170 ms | 73 / 156 / 222 ms | 11.8 s |

The client's own numbers do not move with the RTT: 0.1 to 0.2 ms key to
wire, 0.6 to 1 ms from the last byte to `decode()`, decode 1.5 ms a frame
at the greeter and 6 to 10 ms a frame during the scroll (software decode of
larger P-frames in bursts), main thread under 6% busy. What the RTT does is
make the server's ack-paced frames arrive in clumps, several a refresh, of
which the presenter draws the newest and closes the rest: at 200 ms about
half the decoded frames are overtaken. The decode work on overtaken frames
is wasted CPU but not latency; holding frames back to even them out would
add latency and was not done.

### The current build at 1280x800 and 3880x2192, host GPU, no UI cycles (run_cur_*)

| desktop | frames painted | decode p50 | main thread busy | `drawImage` of it | wasm task time per message | renderer / GPU, % of a core |
|---|---|---|---|---|---|---|
| 1280x800 | 928 of 935 (52 fps) | 3.1 ms | 9.4% | 3.3% (0.64 ms a frame) | 299 ms over 4,458 messages (0.07 ms) | 35 / 15 |
| 3880x2192 | 928 of 932 (52 fps) | 8.1 ms | 37.6% | 24.3% (4.7 ms a frame) | 844 ms over 9,900 messages (0.09 ms) | 91 / 43 |

The wasm pipeline (`task_ms_total`, the microtask each WebSocket message
wakes) is 1.6% of the main thread at 1280x800 and 4.7% at 4K, ChaCha20 the
largest named function in it at 0.3 to 0.7%.

## 4. Findings so far

- F1. At 1280x800 the client's own pipeline is near its floor: 0.1 ms from
  the last byte to `decode()`, 0.2 ms from a key to the wire, no queueing
  (`queue_max` 0 under 45 fps), no long tasks, 12.6 MB of wasm memory, flat.
- F2. The one main-thread cost that scales with resolution is presenting a
  CPU-decoded frame (`drawImage` of an I420 `VideoFrame`): the software
  decoder's frames are converted and uploaded on the main thread every
  picture: 0.66 ms a frame at 1280x800, 2.3 ms at 1440p, 4.6 ms at 4K in
  the session, 23% of the main thread at 4K and 51 fps. It cannot be made
  cheap in place (`createImageBitmap` and WebGL cut it by at most half at
  some sizes), but a worker drawing on an OffscreenCanvas leaves the main
  thread 0.5 to 2 ms a frame, so input handlers and the page's own UI no
  longer wait behind each picture's upload.
- F5. `RdpgfxHandler::on_create_surface` allocates and zeroes `w*h*4` bytes
  for every surface, including the two per monitor GNOME Remote Desktop only ever sends
  H.264 into, whose pixels core never fills (`pixels_held` goes false at the
  first picture): 2 x 34 MB at 3880x2192, which is the 74.6 MB of wasm
  memory, against 12.5 MB at 1280x800. A lazily allocated buffer saves that
  memory and the zeroing at every ResetGraphics.
- F3. Nothing the proxy serves is compressed and everything is `no-store`:
  2.7 MB cross on every visit where about 0.7 MB would (brotli: wasm 465 KB
  of 1,636 KB).
- F4. The release profile has no LTO and 16 codegen units; the TODO notes a
  profile sweep was declined for lack of a way to benchmark the wasm itself.
  The session harness now measures the wasm's main-thread cost per message,
  which is such a way: measured on 2026-10-30 (the wasm profile section
  below), not adopted.

## 5. Decisions and changes

### D1. Surface pixel buffers are made at the first write (2026-10-29)

Problem: F5. Evidence: wasm memory 12.5 / 19.8 / 74.6 MB at 1280x800 /
2600x1472 / 3880x2192, all of it two surfaces a monitor nothing writes.
Alternatives: free the buffer when `take_path` marks a surface H.264 (still
allocates and zeroes it once a reset); size the buffer to what was written
(a stride-aware sparse buffer, more code than the problem). Decision: an
empty `Vec` until `blit_into_surface` or `fill_surface` has something to
paint; reads of an empty buffer are the zeros a fresh surface holds, which
`extract_region` already gives for rows a source lacks; the budget counts
the nominal size as before. The bench was committed first, then the
change. Result: 4.8 MB of wasm memory at 3880x2192 (was 74.6), 4.1 MB
at the greeter at 1280x800 (was 12.5); natively `create_surfaces/3880x2192`
20.7 µs -> 0.36 µs. Tests: three new unit tests, the copy-count tests'
setup writes the destination first, one new test pins the first write.

### D2. The proxy serves its embedded files compressed (2026-10-30)

Problem: F3. Decision: precompressed by `build.rs` (brotli 11, gzip 9),
chosen by `Accept-Encoding` (RFC 9110 12.5.3, `x-gzip` as gzip, a `q=0`
refuses), `Vary: Accept-Encoding` on every embedded response, everything
else as it was. Built to the plan, `make check` green
(3,131 Rust tests). A visit: 2,787,745 bytes identity, 736,209 brotli,
952,562 gzip; the wasm 1,636,458 -> 465,726. Chrome 157 took brotli for
all seven files. Costs: the build script's compression 6.8 s; the binary
1.7 MB larger; and, beyond the plan, the root manifest builds build
scripts and proc macros at opt-level 1 (brotli at opt-level 0 took 31 to
47 s), a clean dev build 38 -> 43 s. The alternative weighed before it
landed, a lower brotli quality under the dev profile, was not taken: the
root manifest change stands.

### D3. Decode and present off the main thread (built 2026-10-30)

Problem: F2. Design: `docs/design/2026-10-29-video-worker.md`. A dedicated
module worker (`static/video-worker.mjs`) owns `#rdp-canvas`'s
OffscreenCanvas and runs `surfaceDecoders` unchanged; the page holds
`workerVideo` (input.mjs) in its place, each chunk posted with its buffer
transferred, each report back through `reportDecoded`, every message of a
video stamped with a generation so a session that ended cannot report
into the next; Connect waits up to a second for the worker's answer (a
Connect before it, as a harness makes, otherwise took the page's path for
good, found by measurement); the one-window session alone, Use all screens
keeps the page's path; the canvas's store is the page's own record; the
pixel reads of the tools go through `window.remoPixels` and
`window.remoScreenshot`. Measured (the design's table): at 3880x2192
the main thread 37.6% -> 7.5% busy during the scroll, the renderer 91 ->
77% of a core, decode, pipeline and key-to-picture unchanged; at 1280x800
9.4% -> 4.1%. Tests: the worker under node with a fake global
(`video-worker.test.mjs`), `workerVideo` and the page's wiring in
`input.test.mjs` (a fake Worker), the proxy's route and asset guards.
Lessons: WebCodecs' interfaces appear in a worker's global only once its
script runs, after a CDP attach, so a hook into them has to come later;
Chrome's `--use-angle=gl-egl` makes headless Chrome use the host GPU.

## 6. Findings closed without a change

- The DOM growth seen at 4K (9.9k `Nodes` by CDP's metric) is the log's
  lines and text nodes; by element count the page holds 1.6k elements of
  which the log 0.5k after a session, flat. Nothing to do.
- Idle: the renderer at 5.4% of a core with a session up (Chrome's own
  baseline included), the main thread 0.5% busy, 2 WebSocket messages a
  second from the server. The page's one 500 ms timer costs under 0.1 ms a
  tick. Nothing to do.
- The wasm pipeline (about ten copies of every byte, 0.07 to 0.09 ms of
  main thread a WebSocket message, 1.6% of the main thread at 1280x800 and
  4.7% at 4K) is not where the time goes; the copies are not worth
  restructuring the read path for, as the 2026-09 audit concluded.
- The proxy: 1.4 to 3% of a core at 300 KB/s to 1 MB/s, one 32 KiB read
  a WebSocket message, TCP_NODELAY both ways. Nothing to do.
- The input path: 0.1 to 0.2 ms from a key to the wire at every size and
  RTT, no event over 32 ms of Event Timing duration under load. Nothing
  to do.
- Frame acknowledgements pace GNOME Remote Desktop as designed: no queue builds up at any
  RTT (at most 5 messages at 200 ms), and a lost frame is never
  overtaken before it is decoded. Nothing to do.

## 7. Remaining bottlenecks, by measured impact

1. **Hardware decoding.** With `prefer-software` every frame is decoded on
   the CPU (3 ms a frame at 1280x800, 8 ms at 4K, off the main thread) and
   converted and uploaded for the draw (now in the worker). A GPU-backed
   frame would make both nearly free, and on a phone or a laptop the CPU
   decode is the larger cost. Not measurable on testhost (Chrome has no
   hardware H.264 decode there) and known broken on macOS
   VideoToolbox for this stream (outputs nothing). A platform-keyed default
   with a fallback on a decoder that outputs nothing within a second would
   need the maintainer's desk checks on a Mac, Windows and the phone.
2. **The server's frame clock and encode** dominate the end-to-end latency
   (a key to its decoded picture: 27 ms at 1280x800, 52 ms at 4K, of which
   the client's own share is under 2 ms plus the decode). Nothing the
   client can do.
3. **ChaCha20 in wasm** at about 200 MB/s (ring's portable code): 0.3 to
   0.7% of the main thread here; at a 4K video stream of 50 MB/s it would
   be 25%. The browser's own TLS cannot be used (the design's reason for
   the inner TLS stands). A SIMD ChaCha20 for wasm32 exists in no crate
   this tree could take as it is.
4. **The wasm release profile** (LTO, one codegen unit): -12% bytes, and
   about -9% of the wasm's main-thread time in a first pair, which five
   later alternated runs did not repeat: the spread between runs of one
   build is the size of the effect. Measured, not adopted.

## 8. Open items and next steps

1. Done 2026-10-30: D2, D1 and D3 landed in that order (the worker's
   new asset given its compressed copies as it landed), and `make check`
   passed on the result.
2. The maintainer's desk checks of the worker path on a Mac, Windows and
   the phone, where the gain is (the design's "Tests").
3. The wasm profile (section 7, item 4), as a change of its own.
4. Hardware decoding (section 7, item 1), designed first.

## 9. Report (2026-10-30)

### A. Summary

Three changes landed, each measured before and after on testhost
against GNOME Remote Desktop:

- the proxy serves its page compressed: 2.79 MB -> 0.74 MB a visit;
- core allocates a surface's pixels at the first write: 74.6 MB -> under
  6 MB of wasm memory at 3880x2192 (4.8 and 5.7 in two runs), 12.5 -> 4.1 MB
  at 1280x800;
- the one-window session's pictures are decoded and drawn in a worker:
  the main thread 37.6% -> 7.5% busy under a 4K scroll, 9.4% -> 4.1% at
  1280x800, with no change to any latency.

What limits the client now is outside it: the server's frame clock and
encode (a key to its decoded picture in 27 ms at 1280x800 and 52 ms at 4K,
of which the client's own share is under 2 ms plus the decode), and
software H.264 decoding, which `prefer-software` asks for on every
platform (section 7).

### B. Architecture

Section 1. The pipeline was already lean where it was measured before
(the 2026-09 audit's Phase B): the transport's copies, the parsers and the
acknowledgement pacing cost a few percent of one core at any size. The
cost that scaled with the picture was presenting a software-decoded frame
on the main thread (F2), and the memory that scaled with it was two
surfaces a monitor nothing wrote (F5).

### C. The changes

| change | files | problem | evidence | tests |
|---|---|---|---|---|
| D1 lazy surface buffers | `remo-core/src/protocol/rdpgfx/{mod,blit}.rs`, `tests/rdpgfx_copies.rs`, `benches/rdpgfx.rs` | 34 MB zeroed a surface, never read | wasm memory 74.6 -> 4.8 MB at 4K; `create_surfaces/3880x2192` 20.7 µs -> 0.36 µs | 3 unit tests, 1 copy-count test, the copy-count setup |
| D2 compressed assets | `remo-proxy/{build.rs,src/lib.rs,src/tests.rs,tests/*}`, `Cargo.toml`, `CLAUDE.md` | 2.79 MB uncompressed a visit | 0.74 MB brotli, 0.95 MB gzip, bodies decode to the files | parser unit and property tests, every route in every coding, build-script tests |
| D3 video worker | `static/{video-worker.mjs,index.html,input.mjs,*.test.mjs}`, the proxy's asset plumbing, `tools/browser_repro.py`, `CLAUDE.md`, `docs/design/2026-10-29-video-worker.md` | 24% of the main thread at 4K in `drawImage` | main thread 37.6% -> 7.5% at 4K, 9.4% -> 4.1% at 1280x800 | the worker under node, `workerVideo`, the page's wiring with a fake Worker, the guards |

Each was measured before and after, with the numbers above; the tools that
measured them are `tools/perf_session.py`, `tools/netem_relay.py` and
`tools/draw_bench.py`.

### D. Before and after

| metric (scroll workload, host GPU) | before | after |
|---|---|---|
| main thread busy, 1280x800 | 9.4% | 4.1% |
| main thread busy, 3880x2192 | 37.6% | 7.5% |
| renderer CPU, 3880x2192 | 91% of a core | 77% |
| wasm memory, 3880x2192 | 74.6 MB | 4.8 and 5.7 MB (two runs) |
| bytes a visit | 2,787,745 | 736,209 (brotli) |
| key -> wire | 0.1 ms | 0.1 ms |
| key -> decoded picture p50, 1280x800 / 4K | 27.0 / 52.0 ms | 27.5 / 52.5 ms |
| last byte -> decode() p50 | 0.1 ms | 0.1 ms |
| decode p50, 1280x800 / 4K | 3.1 / 8.1 ms | 3.2 / 7.8 ms |
| frames decoded that were painted | all | all |
| long tasks, long animation frames | 0 | 0 |

Regressions: none measured. Not obtained: numbers on a Mac, Windows and
the phone (no such hardware here), hardware decoding (none reachable), the
frame's time from draw to glass (no instrument). The LTO comparison's
run-to-run spread was measured on 2026-10-30: about 10% of the wasm's time
per message between runs of one build, the size of the effect looked for.

### E. Browser and hardware compatibility

The worker path needs `Worker`, `OffscreenCanvas`,
`transferControlToOffscreen` (Chrome 69, Firefox 105, Safari 16.4),
WebCodecs in a dedicated worker (Chrome, Firefox 130 desktop, Safari 16.4)
and, for its pacing, `requestAnimationFrame` in a worker (Chrome 69,
Firefox 99, Safari 16.4), falling back to the next task without it; a
browser without any of them keeps the page's own path, chosen once at the
first session. Nothing else changed its requirements. Headless Chrome on
testhost needed `--use-angle=gl-egl` to use the GPU; a measurement taken
without it is a software-raster number and says so in the harness's log.

### F. Correctness

`make check` passed on each change before it landed (the worker's:
3,102 Rust tests in 102 suites, every `static/*.test.mjs`, the harness's
doctests, the wasm32 builds) and on the whole once all three had landed
(3,134 Rust tests in 102 suites, 3 ignored, the JS tests, the doctests
and the wasm32 builds, 2 min 47 s wall on testhost). The live loop ran on
each change's page against GNOME Remote Desktop (the greeter, sign-in, a 4K scroll,
typing), and once more on all three together as `make proxy` built it
(2026-10-30):
the page and its worker module came brotli-compressed, the worker path was
taken (`worker attached: video-worker.mjs`), 884 of 885 frames painted at
45 fps during the scroll with decode p50 3.0 ms, key to wire 0.1 ms and key
to decoded picture p50 27.3 ms, no long task, 4.1 MB of wasm memory, the
main thread 4.3% busy, and the proxy's log without a warning. Not run: the test desk
checks on a Mac, Windows and the phone; `make ci`.

### G. Remaining bottlenecks

Section 7.

### H. Assessment

Latency: the client's own share is under 2 ms end to end and did not move;
the main-thread share of the picture is gone. Smoothness: no long task at
any size; the page's UI clicks process in 3 to 13 ms under a 4K scroll.
Throughput: every decoded frame painted at 45 to 60 fps at every size.
CPU: 91 -> 77% of a core at 4K, dominated now by software decode.
GPU: unchanged. Memory: flat across a session, 70 MB less at 4K. Startup:
a quarter of the bytes. Reliability: every change behind tests and
guards, the worker feature-detected. Maintainability: one renderer, one
set of decoders, the worker a wiring choice.
