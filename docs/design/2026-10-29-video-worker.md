# Design: decode and present the picture off the main thread

Date: 2026-10-29
Status: built 2026-10-30, measured below
Scope: the page (`static/index.html`, `static/input.mjs`, a new `static/video-worker.mjs`), the proxy's asset list, `tools/browser_repro.py`. Core and the wasm are unchanged.

## The problem, measured

Every picture the server sends is decoded by a `VideoDecoder` asked for
`prefer-software` (`H264_ACCELERATION`), so its frames are CPU memory.
Drawing one onto the 2D canvas (`drawPicture`) converts and uploads it on
the main thread, every frame, in time proportional to the picture:

| desktop | `drawImage` a frame | of the main thread at the server's rate | main thread busy |
|---|---|---|---|
| 1280x800, 51 fps | 0.66 ms | 3.4% | 11% |
| 2600x1472, 59 fps | 2.3 ms | 13.2% | 21% |
| 3880x2192, 51 fps | 4.6 ms | 23.3% | 38% |

(perf_session.py on testhost, headless Chrome on the host GPU, a maximized
terminal scrolling `seq`, performance_worklog.md section 3.) While a frame
uploads, no pointer or key handler runs and no animation frame of the
page's own UI is produced; at 4K that is a 4.6 ms block up to 60 times a
second, and more on a laptop or a phone, whose CPUs are slower and whose
main thread is busier. Everything else of the client's is under 2% of the
main thread at every size.

Cheaper ways of presenting the same CPU frame on the main thread were
measured (`draw_bench.py`, main-thread ms a frame, host GPU):

| | 1280x800 | 1920x1080 | 2560x1440 | 3840x2160 |
|---|---|---|---|---|
| 2D canvas `drawImage(frame)` (today) | 1.88 | 3.75 | 6.43 | 13.29 |
| `createImageBitmap(frame)` then `drawImage` | 1.08 | 1.94 | 6.42 | 9.68 |
| WebGL2 `texImage2D(frame)` and a quad | 2.81 | 4.23 | 2.65 | 4.70 |
| a worker's `drawImage` on an OffscreenCanvas | 0.47 | 0.73 | 0.99 | 2.15 |

None of the in-place alternatives is cheap at every size, and each keeps
the cost proportional to the picture and on the main thread. A worker
leaves the main thread the cost of posting the frame.

## The rule

**The one-window session's pictures are decoded and drawn in a dedicated
worker that owns `#rdp-canvas`'s drawing surface.** The main thread hands
the worker each H.264 chunk as it comes from the wasm (its buffer
transferred, not copied), and gets back each chunk's decode report, which
it hands to `controller.frame_decoded` as today. The worker runs the page's
own `surfaceDecoders`, unchanged, with the browser's `VideoDecoder`,
`EncodedVideoChunk`, `VideoFrame` and `requestAnimationFrame` of its own
global, drawing with `drawPicture`'s rule onto the `OffscreenCanvas` the
page transferred from `#rdp-canvas` (`transferControlToOffscreen`, HTML
4.12.5.3).

Where the worker cannot run, the page keeps the path it has: the decoders
and the presenter on the main thread drawing on the element's own context.
That is one wiring choice at start-up (`newVideo`), not two renderers.

## Decisions

1. **What moves.** `surfaceDecoders`, `framePresenter`, `decodeLedger` and
   `drawPicture`'s clip-and-draw run in the worker; nothing in them changes,
   since every browser object they touch is injected (that is what they
   were built for). The message protocol and the proxy object the page
   holds in their place are new, as pure functions with tests.
2. **Who stays.** The wasm, the session task, the input path, the cursor
   (a CSS cursor on the element), the status line and Statistics stay on
   the main thread. The legacy bitmap path (`onBitmap`, `putImageData`)
   posts its pixels to the worker, copied out of wasm memory first as the
   rule already demands. `carryPicture` (the stretch across a resize) runs
   in the worker, which has the pixels.
3. **Use all screens keeps the main-thread path.** Its views draw on the
   animation frames of the window that shows each picture
   (`windowSchedule`), because a hidden tab's frames stop; a worker's
   `requestAnimationFrame` runs on its owner window's frames (HTML, "run
   the animation frame callbacks" for a dedicated worker) and so would
   stop with the tab. The companion's canvas belongs to another document
   too. `newVideo(inViews)` already wires C apart.
4. **Feature detection, not user agents.** The worker is used when the page
   can make one (`Worker`, `OffscreenCanvas`,
   `HTMLCanvasElement.prototype.transferControlToOffscreen`) and the worker
   answers that its global has `VideoDecoder` and `requestAnimationFrame`;
   the canvas is transferred only then, since a transferred element can
   never give a 2D context again. Chrome 69, Firefox 105 and Safari 16.4
   have the transfer; WebCodecs in dedicated workers is the spec's
   `[Exposed=(Window,DedicatedWorker)]`, in Firefox from 130 on desktop and
   Safari from 16.4; `requestAnimationFrame` in dedicated workers is Chrome
   69, Firefox 99, Safari 16.4 (MDN, web-features: Baseline 2023).
5. **The acknowledgement path is unchanged in meaning.** Every chunk is
   still reported exactly once (docs/design/2026-09-23-frame-acks.md): the
   worker's `report` posts `decoded(frameId)` and the page's `reportDecoded`
   takes it, including the `reportsBeforeLive` rule. One message a chunk;
   the cost measured is far under a millisecond.
6. **Presentation.** The worker presents from its own
   `requestAnimationFrame`, as the page does today, so a burst is still one
   draw a refresh per surface, the newest picture. The placeholder canvas
   shows the worker's frame at the compositor's next frame, as an
   element-drawn canvas does; the end-to-end latency is measured before and
   after (key to decoded picture, output to draw) and the change is kept
   only if it is no worse.
7. **Reading the pixels.** A transferred canvas has no context for
   `getImageData` or `toDataURL`, which `tools/browser_repro.py` and
   `perf_session.py` use for screenshots and the latency probes. The page
   exposes `window.remoPixels(x, y, w, h)` (a promise of the pixels,
   answered by whoever draws) and `window.remoScreenshot()` (a PNG data
   URL), and both tools read through them. Each is answered on the main
   thread path too, so the tools read one way.
8. **Statistics.** `counts()` and `codecs()` become what the worker last
   reported: the page's 500 ms tick asks and the worker answers, and the
   proxy object holds the answer. Decoder events the page logs
   (`configured`, `failed`, `warn`, `decoded` ms) cross as messages, and
   so does `gone`, a decoder dropped, which ends the page's wait for its
   first picture (R1-41 of `docs/audit/2026-11-06-release-review/`); at a
   session's end, whose generation the page no longer hears, the page's
   object says each decoder the worker had configured gone at its close.
9. **One worker for the page's life.** Made at start-up beside `init()`;
   a session's end posts `close` (every decoder dropped), a new session
   reuses it; the canvas is transferred once. Terminated with the page.
10. **Not done here.** Hardware decoding (`hardwareAcceleration`), which
    would make the upload nearly free where it works, stays as it is:
    `prefer-software` was chosen against a VideoToolbox that outputs nothing
    for this stream, and no hardware decoder is reachable on testhost to
    measure another choice. The worker makes the software path cheap on
    the main thread wherever software decoding remains.

## What is measured, before and after

With `perf_session.py` at 3880x2192, 2600x1472 and 1280x800 on the host
GPU, the scroll and typing workloads: main thread busy (`TaskDuration`),
`drawImage`'s share of the main-thread profile, frames painted of frames
decoded, output-to-draw, key-to-decoded-picture, UI click processing during
the scroll, long tasks and long animation frames, renderer and GPU process
CPU, JS and wasm heap. Kept only if the main-thread share falls as the
benchmark predicts and no latency grows.

## Measured, before and after (testhost, headless Chrome on the host GPU, `perf_session.py`, 2026-10-30)

The scroll workload (a maximized terminal running `seq`), the page's own
path (run_cur_*) against the worker (run_worker_*):

| desktop | | frames decoded / painted | decode p50 | last byte -> decode p50 | main thread busy | `drawImage` on the main thread | renderer / GPU process, % of a core |
|---|---|---|---|---|---|---|---|
| 1280x800 | page | 935 / 928 (52 fps) | 3.1 ms | 0.1 ms | 9.4% | 3.3% | 35 / 15 |
| 1280x800 | worker | 887 / 886 (45 fps) | 3.2 ms | 0.0 ms | **4.1%** | none | 31 / 14 |
| 3880x2192 | page | 932 / 928 (52 fps) | 8.1 ms | 0.2 ms | 37.6% | 24.3% | 91 / 43 |
| 3880x2192 | worker | 881 / 875 (44 fps) | 7.8 ms | 0.1 ms | **7.5%** | none | 77 / 37 |

The frame rates differ by the server's (the same workload, measured minutes
apart); every decoded frame was painted in all four. Typing (110 keys at
120 ms): key to wire 0.1 ms and key to decoded picture p50 27.0 / 27.5 ms
at 1280x800 and 52.0 / 52.5 ms at 4K, page / worker, unchanged. No long
task and no long animation frame either way. A pointer move's visible
change (the terminal's close button lighting up, read through
`remoPixels`): 45 to 46 ms with the page's path, 28 to 29 ms with the
worker. Idle main thread 0.5% both. The worker's rAF holds a decoded
picture a half frame longer on average before its draw (output to draw p50
0.6 -> 7.0 ms at 1280x800), as the page's held it at its next animation
frame, and the end-to-end numbers above do not move. wasm memory is the
same (the page's own record of the canvas's store aside).

## Tests

- `input.test.mjs`: the message protocol's pure functions (a chunk's
  transfer list, the proxy object's bookkeeping, the counts it holds), the
  fake-DOM run of the page with a fake `Worker` (the start-up choice, the
  transfer made once and only on the worker path, every `onH264` chunk
  posted with its buffer transferred, every `decoded` message reaching
  `reportDecoded`, `close` at the session's end), the wiring guard's new
  pieces.
- `video-worker.test.mjs`: the worker script under node with a fake global,
  as `sw.test.mjs` runs the service worker: a chunk decodes and draws, a
  report goes back once, `dropAll` on resize, pixels and screenshot
  answers.
- The browser loop (docs/test-server.md) and `perf_session.py` at the three
  sizes; the maintainer's desk checks on a Mac, Windows and the phone,
  where the real gain is.

## What it does not fix

The CPU cost of converting a software frame is paid all the same, on
another thread; a machine with one free core gains less. Decoding itself
was never on the main thread. The upload stays proportional to the
picture; hardware decoding is the lever for that, measured elsewhere.
