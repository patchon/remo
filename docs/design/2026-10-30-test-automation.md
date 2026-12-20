# What of the testing a machine can run

Status: proposed 2026-10-30, the maintainer's ask: As much of the testing automated as possible, an upload button like the logs' in place of screenshots, and a look at which parts of the testing a machine can do. Written after the performance pass (performance_worklog.md),
whose last question, what the phone's and a Mac's decoders cost, could
only be answered by a screenshot of Statistics from the phone.

## What runs without a person today

All of it on testhost, in headless Chrome, which decodes in software and has
one screen and no touch:

- `make check` and `make ci`: 3,134 Rust tests, the JS tests under node, the
  harness's doctests, the wasm32 builds. They see no page and no server.
- The browser loop (`docs/test-server.md`, "Verifying a browser change"):
  `tools/browser_repro.py` loads the page from a proxy, connects, replays
  input against the canvas through the DevTools protocol, reads `#status`,
  the pixels and the clipboard's words, and times input to a visible change.
- `tools/perf_session.py`: a whole session's numbers (decode, present,
  key to picture, the main thread, CPU per process, memory), signing the test
  account in and running workloads on the remote desktop.
- `make live_login` and `make live_clipboard`: core against GNOME Remote Desktop, no browser.
- The wasm crate's browser tests (`wasm-pack test --headless --firefox`),
  opt-in, run by hand.

## What a person does today, and what each check really needs

The "confirmed by the maintainer" entries of CLAUDE.md and the design docs'
"Desk checks" sections (eight lists, 39 items, the clipboard's alone) fall
into six kinds. What matters is not the device but what the check needs:

| kind | examples | what it needs | a machine can |
|---|---|---|---|
| **A. numbers the device produces** | decode ms and pictures a second on the phone, memory, the window's and the bar's numbers, first picture after Connect | the numbers read off the device | yes: the page can send them, or a driven browser can read them |
| **B. a look** | the picture sharp on Windows, the bar's place and the popovers' on the phone, a theme's colours | a screenshot, and a rule to judge it by | partly: a driven browser takes the screenshot; `tools/sharpness.py` and pixel probes judge what has a rule, a person the rest |
| **C. real input before the page** | AltGr on Windows, Chromium's reserved keys in full screen, Keyboard Lock, the mouse's back and forward buttons, taps, long presses, pinches, a finger dragging the bar, the phone's keyboard | events that enter at the OS, since the DevTools protocol's input is made inside the browser after the OS layer ("synthetic CDP input is not proof") | only by injecting at the OS on the device (below) |
| **D. the browser's own UI** | the password manager's save prompt, permission prompts, Document Picture-in-Picture, full screen ending on a prompt | the browser's chrome, outside any page | little: permissions can be granted ahead (`Browser.grantPermissions`), PiP windows attached to; the prompts themselves stay a person's |
| **E. platform codecs** | VideoToolbox outputting nothing, MediaCodec's latency, Windows' decoders | the device's own browser running the stream | yes, as A: the numbers say it |
| **F. feel** | smoothness, latency as felt, "does it look right" | a person | no; the harness's numbers (draw gaps, key to picture, long tasks) stand in for most of it |

A and E are most of what the performance work still needs; C is most of
what the phone's and Windows' desk checks are.

## Three mechanisms

### M1. The page sends its numbers to the proxy's journal (kind A, E)

The channel exists: Logs' Send to the server's log sends the page's layout
lines as WebSocket Text messages `DEBUG: <text>`, which a proxy started with
`--log-browser-debug` writes to its journal, 300 bytes a
line, 200 lines a session, quoted and escaped
(`docs/design/2026-10-28-debug-lines-to-the-proxy.md`); and every page sends
an end note at each go-live after the first, made of known parts only
(`docs/design/2026-10-21-end-reports.md`). Two additions, both numbers only,
nothing of the user, the address or the server's content:

1. **A Send button in Statistics' heading** (the same icon as Logs'): one
   press sends the pane as it stands, one line a section (`network: …`,
   `video: …`, `display: …`, `input: …`, and the clipboard's and screens'
   when shown), each made by one pure `statisticsLines(groups)` in
   `store.mjs` from the same groups the pane draws, so the journal never says
   other than the pane; six lines of the 200. The button shows while a
   session runs, as Logs' does. While Logs' Send is on, a snapshot could also
   go every 30 s and at the session's end (open question 3). **Built 2026-10-30** (the maintainer's
   choice): `#statsSend` at the end of the
   first section's heading, `statisticsLines` in `store.mjs` (a line a
   section within `DEBUG_LINE_BYTES`, a long section going on under its
   title, a warning row ending ` [warn]`), each line written to Logs as it
   is sent, a tick for a moment once sent; the proxy unchanged.
1b. **Stream to the server's log** (decided 2026-10-30, the maintainer's ask:
   a stream of the numbers instead): a second icon
   beside Send, pressed, sends the pane whole once and then, every 5 s
   (`STREAM_EVERY_MS`), one line of the numbers that move (`streamLine`:
   pictures shown, a second and skipped, decode ms, received and sent a
   second, queued), until pressed again, the session ends, or the journal's
   room is used. The room is the proxy's: `MAX_DEBUG_LINES` (200) a session,
   which the page keeps as `DEBUG_LINES_A_SESSION`, held to the proxy's by
   its grammar test, and counts against every debug line it sends on the
   socket (the layout lines, Send's, the stream's), starting over at a
   redirect, which is a new socket. At the 200th line the stream sends why
   it stops (`stats: stopped, the server's log takes 200 lines a session`)
   and stops, its button released; a Send past the room writes to Logs that
   nothing went. So a stream at 5 s runs about 16 minutes a session, and a
   reconnect starts it afresh; a longer one needs the proxy's bound made a
   rate, which is the operator's decision and not taken here. Nothing of the
   stream is stored; it is off at every page load.
   **Amended the same day**, after the test phone ended the session
   each time another app came to the front and every new session wanted its
   press again: the stream stays armed for the page's life. A session's end
   or the room pauses it, the next go-live (a reconnect's, a new Connect's)
   starts it again with the pane once more, and only its button, Disconnect
   or a reload releases it.
   **Built 2026-10-30**: `#statsStream` beside Send in the first heading's
   tools, `streamLine`, `streamStep`, `streamStopLine`, `STREAM_EVERY_MS` and
   `DEBUG_LINES_A_SESSION` in `store.mjs`, the page's `sendDebug` counting
   every debug line against the room, a Send past it saying so in Logs once a
   socket; stopped by its button, Disconnect, the session's close and the
   room; the proxy unchanged. **Since 2026-11-24** (the maintainer's ask,
   after a large paste whose cost to the sound could not be read off the
   pane's totals afterwards) a session that asked for sound ends the line
   with the sound's numbers, in the pane's words: the blocks played, those
   dropped and why, how often the queue ran dry, each a total, so that two
   lines say what the five seconds between them cost, and the lead buffered
   now (`sound 3000 played; dropped 3: 2 to catch up, 1 held by the
   browser; ran dry 1; buffered 142 ms`); where the reasons would take the
   line past the proxy's 300 bytes, the dropped blocks are said by their
   count alone. **Since 2026-11-02** Send and Stream, with
   Logs' Send, show only where the proxy says it logs debug lines (its
   `/proxy.json`, `docs/design/2026-10-28-debug-lines-to-the-proxy.md`).

2. **The end note carries the session's video numbers**: pictures shown, a
   second and skipped, decode ms a picture, the decoder hint. Then every
   session on every device reports its decoder's cost with no press at all,
   to a proxy with no flag, within the note's 300 bytes. **Built 2026-11-02**
   (the maintainer's yes): `endNote`'s video part for a session that showed
   a picture, read at its end from the numbers Statistics reads, the end's
   text alone shortened to keep the note within `NOTE_BYTES`
   (`docs/design/2026-10-21-end-reports.md`).

Reading them is `journalctl -u remo-proxy -o cat | grep -E 'browser (debug
line|note)'` on testhost. Cost: a few hours;
tests in node for the lines, the wiring guard for the button, the proxy's
grammar test unchanged. This is the "upload button".

### M2. The harness drives the device's own browser (kind A, B, E)

Chrome on Android, Windows, macOS and Linux all speak the DevTools protocol
the harness already uses; it launches its own Chrome today and talks over
`--remote-debugging-pipe`, and `browser_repro.py`'s `WsCdp` already attaches
over a WebSocket to a Chrome on a debugging port on loopback (a Mac's
headed runs), in the standard library, no package. An **attach** mode
(`--cdp PORT`, the port brought to loopback by `adb forward` or an SSH
tunnel) runs everything the harness does, the decoder hooks, the workloads through the page, `remoStatistics`,
screenshots, against a browser on a real device, with that device's decoders,
GPU, ratio and screen. Per device:

- **The phone**: `adb` on testhost (`android-tools`, not installed), the
  phone paired once for wireless debugging (Android 11+; it unpairs at a
  network change, USB is the alternative), then `adb forward tcp:9222
  localabstract:chrome_devtools_remote` and the harness attaches. Chrome's
  real screen is `adb exec-out screencap -p`, CPU and thermal state
  `dumpsys`. The hardware-decoder question becomes one command: the page with
  `?decoder=prefer-hardware` against the same page without it, decode ms,
  skipped pictures and key to picture side by side.
  **The override is built** (2026-10-30, the maintainer's yes): `?decoder=prefer-hardware|no-preference|prefer-software`, read by
  `decoderHint` in `store.mjs` into the page's one `H264_ACCELERATION`,
  `prefer-software` without it or with a value that is not a hint, which
  Logs says; Statistics' Decoder hint row and the stream's first lines name
  what was asked, never what ran (WebCodecs 7.9). Until the harness attaches
  to the phone, the comparison is two addresses, a press of Stream each, and
  the journal.
  **The attach is built for the phone** (2026-11-02): `perf_session.py --cdp
  PORT --adb SERIAL [--battery]`. Android's Chrome opens no tab for the
  protocol ("Could not create a Tab", Chrome 155), so the run has it open one
  through an intent and finds it by a token in its address; it closes that
  tab alone. It must be the app in front, or Android freezes it and its
  DevTools socket goes silent. Its first use answered the decoder default
  (`docs/design/2026-10-30-decoder-setting.md`, Open).
- **A Mac**: reached over SSH;
  it launches Chrome with `--remote-debugging-port` and tunnels the port.
  Safari speaks WebDriver, not this protocol: its checks use M1.
- **Windows**: Chrome started with `--remote-debugging-port=9222` on the
  box and the port tunnelled to testhost, or the harness run on the box. Open
  question 1: which machine.

What it cannot answer is C and D: its input is still made inside the
browser.

### M3. Real input by injection at the OS (kind C)

The checks of kind C need events that enter where a keyboard's or a finger's
do. Each platform has an injector that does, and the harness can drive it
beside the browser:

- **Android**: `adb shell input tap|swipe|keyevent|text` enter through the
  system's input pipeline and reach Chrome as real touches and keys: taps,
  long presses (a swipe of no distance and 600 ms), one-finger drags of the
  bar, the back gesture. Two fingers (a pinch, the two-finger tap) need more
  than `input` gives: `sendevent` on the touch device, to be checked on the
  phone. The phone's keyboard is an IME; `input text` enters as key events,
  not as the IME's composition, so the soft keyboard's difference reading
  stays a person's or needs an IME-level injector.
- **Windows**: a script on the box using `SendInput`, from Python's
  `ctypes` or PowerShell: AltGr as the right Alt's scancode, the reserved
  keys in full screen, the mouse's buttons 4 and 5. To verify first: whether
  an injected AltGr carries Windows' own left Ctrl as the key does, since
  `altGrGate` exists for that Ctrl.
- **macOS**: `CGEvent` through Python's Quartz, which needs Accessibility
  granted to the process the SSH session starts (an earlier try found that
  synthetic mouse moves did not reach an unfocused window there); Cmd+Tab
  and Keyboard Lock are its checks.

Each check of kind C then becomes a script step with an assertion off the
pixels, the page's numbers or the journal. The cost is a setup per platform
and a script per check; the gain is that the AltGr, full-screen, gesture and
bar-drag checks, which today take a person on each device after each change
to them, run from testhost.

## What stays a person's

The browser's own prompts and the password manager (D), the feel (F), a new
look judged as a whole (B without a rule), Use all screens on two physical
screens, and a first run on a device the harness has not driven. These are
few, change rarely, and each should be named in its design's "Desk checks"
as a person's, so that the rest is known to be a machine's.

## Plan, by value for cost

1. **M1 now**: the Statistics Send button (built 2026-10-30) and the end
   note's video numbers (open question 4). A press on the phone, or none,
   in place of a screenshot.
2. **M2 for the phone**: `perf_session.py --cdp` and `adb` on testhost. The
   first use is the hardware-decoder comparison on the phone; the same run on
   each later change of the video path.
3. **M2 for a Mac**, over SSH, for VideoToolbox and Retina; **Windows**
   once open question 1 is answered.
4. **M3 for Android** first (the gestures and the bar's drag, through `adb
   shell input`), then Windows for AltGr and the reserved keys.
5. A nightly run on testhost of `make check`, the headless loop and the wasm
   crate's browser tests, so a regression shows the next morning, not at the
   next desk check (a systemd timer; no GitHub minutes).

## Open questions

1. Which Windows machine, and does the harness run on it or reach its
   Chrome over a tunnel? Until one is set up, Windows stays M1.
2. Does the phone keep its wireless-debugging pairing between sessions, or
   is USB the dependable way? Partly answered 2026-11-02: USB
   first, with a cable that carries data (the first one failed to
   enumerate), then `adb tcpip 5555` over it for runs unplugged, which a
   battery measurement needs; `adb usb` after. Pairing was not tried.
3. Decided 2026-10-30: Statistics streams at its own control, item 1b,
   not under Logs' switch. Open instead: whether the proxy's bound should
   become a rate (a line a second after the first 200) for a longer stream.
   Answered 2026-11-02: no, the bound stays 200 a session (the maintainer).
4. May the end note carry the video numbers, given every page sends it?
   Nothing in them names the user, the address or the server's content.
   Answered 2026-11-02: yes, built (M1, 2).
