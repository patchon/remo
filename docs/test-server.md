# Testing against gnome-remote-desktop

The server this tree is developed and measured against is gnome-remote-desktop
(grd) in **system** mode: TLS + NLA/CredSSP with NTLM, graphics as H.264 over
RDPGFX. This page is what that server demands, what it offers, how to point
both clients at it, and the traps the verification loop has already sprung.
Each item cost a debugging round before it was understood.

## What the server does

- **Connect-time network auto-detect** on the MCS message channel before
  licensing (`remo-core/src/protocol/autodetect.rs`).
- **A Server Redirection PDU** (MS-RDPBCGR 2.2.13.1), about 2.5 s after the
  first session is ready: the system daemon hands the client to the per-user
  daemon. Flags `0x0001c016`: 24 bytes of load-balance info, a one-time 16-char
  username, a 34-byte UTF-16 password, a redirection GUID, the target
  certificate and **no target address**, so the reconnect goes to the same
  host:port with the routing token in the X.224 Connection Request. A client
  that ignores it sees a black screen and is closed after about 60 s. The
  handover is why a first screen takes ~3.6 s, and why a scripted run should
  wait ~8 s, not 3, before judging it.
- **H.264 High profile 4.2** (`avc1.64082A`), a full frame each time, rendered
  into a 64-aligned **unmapped** surface (id 1) and copied to the mapped output
  surface (id 0) with SurfaceToSurface. Every copy measured is an identity
  translation.
- The SPS carries a **non-1:1 sample aspect ratio**: a 1280-wide surface decodes
  with `displayWidth` 1331. Draw at the frame's `visibleRect`, never its display
  size, or the picture and the pointer disagree by ~50 px at the right edge.
  The ratio is the visible picture's shape against the 64-aligned surface's,
  (visible width × aligned height) / (visible height × aligned width): 832/800
  for 1280×800, (2486 × 1408) / (1398 × 2496) = 1.0031 for 2486×1398. Drawing
  at the visible size is not enough on Windows: Chrome there resampled each
  picture through its display size, so a 1 px vertical line kept 8% of its
  contrast while a horizontal one kept 100% (2026-10-21, a screenshot of the
  sharpness pattern taken in Chrome on Windows at 100%; the stripes fit a stretch by 1.0030
  and back to within one grey level). The page now draws frames re-made with
  square pixels, which the maintainer confirmed sharp from Windows the same day.
- **grd sends AVC420 only, so colour reaches the page at half resolution**
  whatever the page does. It accepts AVC444 in CapsAdvertise, but a spike of
  2026-10-21 that recorded every Wire-To-Surface command of a login showing
  the sharpness pattern for 25 s found 74 of 74 with codec 0x000B, AVC420
  (MS-RDPEGFX 2.2.4.4), and no Wire-To-Surface-2. grd's NVIDIA path encodes
  AVC420 alone (`grd_hwaccel_nvidia_avc420_encode_bgrx_frame`), and the two views of AVC444 are built on its
  Vulkan path (`view_creator_avc`), which testhost's grd does not take. So
  combining AVC444's auxiliary view in the page (MS-RDPEGFX 3.3.8.3.3) would
  change nothing here; 1 px colour detail is lost at the server. A server
  that does send AVC444 is the moment to revisit it.
- **Negotiating audio makes grd activate the host's default sink**, so a test
  box whose default output is a real speaker will play to it.

What it offers on drdynvc (2026-09-21): `Microsoft::Windows::RDS::Graphics`,
`Microsoft::Windows::RDS::DisplayControl`, `Microsoft::Windows::RDS::Input`,
`Microsoft::Windows::RDS::Telemetry`, `AUDIO_PLAYBACK_DVC`,
`RDCamera_Device_Enumerator`. DisplayControl is offered without a `CS_MONITOR`
GCC block and honours a layout in about 100 ms (`MaxNumMonitors=16`, area up
to 2^30 square pixels). Input capability `inputFlags=0x013D`, so input goes
fast-path. NTLM CHALLENGE flags `0x60888235`, with no `NTLMSSP_NEGOTIATE_VERSION`.

What it ignores: RDPGFX `queueDepth` (measured 2026-09-22; `docs/design/2026-09-23-frame-acks.md`).

## Credentials

The system credential, set with
`grdctl --system rdp set-credentials <user> <password>`, is grd's own and not
an OS account: on 2026-09-23 a name with no user behind it logged in and
followed the redirect. It only reaches the login screen; logging in to a
desktop there takes an OS account, so make a throwaway one with no sudo
rather than use your own. grd reloads a changed credential only after
`systemctl restart gnome-remote-desktop.service`. Keep the credential in
`.env` at the repo root (gitignored; `chmod 600`) and load it with
`set -a; . ./.env; set +a`.

## Pointing the clients at it

The proxy fails closed since the 2026-09 audit: it binds loopback, refuses
every target until an allowlist names one, checks `Origin`, and has the
browser verify the server's certificate. Since 2026-10-10 the browser does
grd's TLS itself, over the websocket, by the policy the proxy's flags make
and its first message carries (`docs/design/2026-10-09-browser-tls.md`); the
proxy relays the records unread. Started with only `--listen` it runs and
refuses every connection, which is intended. For a grd on the same host:

```sh
make install
~/.cargo/bin/remo-proxy \
    --listen 0.0.0.0:9000 \
    --allow-cidr 127.0.0.1/32:3389 \
    --server-pin sha256//<grd's pin> \
    --tls-cert remo-proxy/certs/cert.pem --tls-key remo-proxy/certs/key.pem
```

`--allow` reaches only public addresses, so loopback needs `--allow-cidr`.
grd's own certificate is self-signed, CA:TRUE and has no subjectAltName, so no
CA check accepts it: both clients refuse it as an end entity
(`CaUsedAsEndEntity`, webpki in `remo-tls`), by name and by address alike.
Both clients trust it by its key with `--server-pin`
(`docs/design/2026-09-23-server-pinning.md`): the browser by the proxy's flag
of that name, which the proxy's policy frame carries to it, and the live checks
by `RDP_SERVER_PIN`. The pin is in the error given when the server is refused
without one: the page's Logs for the browser (the Details button of the box under
the card; the proxy's log has no TLS line since the browser took the TLS over), the
live check's panic message, or, from the certificate, in the flag's own form,
`openssl x509 -in grd.pem -pubkey -noout | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | base64 | sed 's|^|sha256//|'`.
To fetch the certificate without root on the server, send an X.224 Connection
Request asking for TLS and read the peer certificate from the handshake. grd on
testhost presents the same key in both sessions of its redirect handover.
`--insecure-server-tls` still works, and is no longer needed; on the proxy it
tells the browser to check no certificate, only the handshake signature, and
the page warns of it in Logs, and in the console under `?log=`, as the proxy
does in its log.

A protocol probe needs no display: `make live_login` with `RUST_LOG=debug`
traces the whole login and the first screen (below).

## A login against the server, scripted

`make check` proves NLA against core's scripted server, which checks the MIC the way
grd's winpr does, but only the real server says whether a login works. `make
live_login` runs one: `remo-live/tests/live_login.rs`, an ignored test that logs in
with the harness's native connection code (`remo-live`, which was the desktop
client's), follows grd's redirect, logs in again and waits for the first thing the
session draws. It reads the `RDP_*` variables (`LiveConfig`), the certificate policy
included:

```sh
set -a; . ./.env; set +a
RDP_HOST=127.0.0.1 RDP_PORT=3389 RDP_SERVER_PIN=sha256//<grd's pin> make live_login
```

About 4 s against grd. Run it after anything that touches the connection sequence;
with the NLMP-MIC regression put back it fails at the first login, as the real thing did.

## When a login fails, read the server's side

`sudo journalctl -u gnome-remote-desktop.service` says why authentication
failed. The client only ever sees `0xc000006d`, which grd returns for a bad
credential *and* for an altered message, so starting from the client log means
doubting the password when the cause may be the AUTHENTICATE layout. That is
how the NLMP-MIC regression was found
(`docs/audit/2026-09-21-nla-mic-regression.md`).

## Verifying a browser change

`make check` cannot see the page, so a change to `static/` is checked against
the live server. All on loopback (`http://localhost` is a secure origin, so
WebCodecs works without a certificate):

```sh
make proxy                      # copies static/ into assets AND relinks the binary
pgrep -x remo-proxy | xargs -r kill        # never `pkill -f`: the pattern
                                              # matches the shell running it
(setsid nohup ./target/release/remo-proxy --listen 127.0.0.1:9000 \
    --allow-cidr 127.0.0.1/32:3389 --insecure-server-tls >/tmp/proxy.log 2>&1 &)
set -a; . ./.env; set +a
python3 tools/browser_repro.py --url "http://localhost:9000/?log=debug" \
    --host 127.0.0.1 --port 3389 --user "$RDP_USER" --out /tmp/shots wait:8 status
```

- **The page is embedded in the binary.** Restarting a running proxy after
  editing `static/` serves the old page; `make proxy` has to relink, and an old
  process still holding the port makes the new one exit silently. Check with
  `curl -s http://localhost:9000/ | grep -c <something new>`.
- **The form fields are the harness's API.** It fills by element id, drives
  `window.toggleConnect()` and reads `#status`, so those stay as they are. It
  picks a Display choice by its option's value, which the page sets to the
  choice however the option reads, and stops without connecting when the page
  has that option switched off. Its rules that need no browser are checked by
  `python3 -m doctest tools/browser_repro.py`, and so are its copies of the
  page's strings (C's `ALL_SCREENS` and `ALL_SCREENS_PREFIX`, the clipboard's
  words, the card's Connect to field), which it reads from the checkout and
  holds to the page's. `make check` runs them (`make test_tools`, since
  2026-10-29: they had drifted unseen while nothing ran them). It cannot run
  the harness itself, which needs Chrome and the server, so a change to the
  card or the clipboard's words is still checked here with a headless run.
- **The harness's own lines go through `logging`** (`tools/harness_log.py`,
  since 2026-10-31, D-10): what it did at INFO, and with `--verbose` every
  DevTools call, wait and page load at DEBUG, each `<seconds> harness: <text>`
  on stdout and in `OUT/console.log` beside the page's lines, so one file
  holds the run. `perf_session.py` and `netem_relay.py` take `--verbose` too.
- **The harness needs Google Chrome**, not Fedora's chromium: only Chrome has
  H.264 in WebCodecs. Headless Chrome decodes in **software**, so it cannot
  reproduce a hardware-decoder bug; those need real hardware. The VideoToolbox
  one (accepts every chunk, outputs zero frames, no error) is why the page asks
  for `prefer-software`.
- **High-DPI is testable headless.** `Emulation.setDeviceMetricsOverride` with
  `deviceScaleFactor: 2` gives the page `devicePixelRatio === 2`, and it
  behaved exactly as a real Retina display did when both were compared. The
  harness's `--device-scale-factor` sets it; give it 1.1 too, a ratio at
  which the old and the new rounding differ.
- **The size a session asks for is core's, rounded to the nearest device
  pixel**, with the page's policy on top
  (`docs/design/2026-10-02-page-geometry-onto-core.md`, D1, R2 to R5). With
  `?log=debug` the console shows it twice: `[client] login asks for WxH at
  desktop scale N%` at login (only when there is a scale, so not at a ratio
  of 1) and `[client] requesting a WxH desktop …` for every resize after.
  Check W and H against the rule, not against the canvas's CSS box: the
  page hands the wasm's `desktop_pixels` the size in CSS px (the stage,
  `innerWidth` by `innerHeight`, for Fit; the choice's own numbers for a
  fixed one) and `devicePixelRatio` as the float it reads, never as a whole
  percent; core takes the ratio as the nearest fraction with a denominator up
  to 1000 and rounds each side to the nearest device pixel; and the page then
  holds each side to 640 x 480 .. 8192 x 8192 and rounds it down to even.
  So 1280 x 800 at 1.1 asks for 1408 x 880, a 1265 CSS px Fit stage at 1.1 is
  1391.5 device pixels, 1392 in core and 1392 asked (the old page asked
  1390), and at 1 every size is its CSS size, as it always was. A Fit canvas
  can then be up to half a device pixel wider than the stage; whether that
  scrolls is the desk check's question, not this loop's.
- **The canvas's box is core's CSS size for its store, with its fraction**
  (R6 and R15 of the same design). `#rdp-canvas`'s `style.width` is
  `canvas.width` over the ratio the desktop now on it was asked at, as core's
  `window_extent` computes it through the wasm's `OneCanvas.desktop_shown`, and
  never rounded: 1126 pixels at 1.1 are `1023.6363636363636px`, 1408 are
  `1280px`. At a ratio of 1 the style is empty and the canvas shows at its own
  size. Check `getBoundingClientRect().width * devicePixelRatio` against
  `canvas.width` (and the heights): equal within a LayoutUnit, 1/64 CSS px, at
  every ratio, which is the picture shown one desktop pixel per device pixel.
  A window resize with Fit stretches the canvas to the stage until the server
  answers; a stage that asks for the desktop already there (one CSS px wider at
  1 or 1.1) sends no request, and the canvas is back at its own size once the
  300 ms debounce has run; a request no resize answers (at grd's greeter, which
  opens no display control, the wasm only warns and sends nothing) puts it back
  when the five seconds end, with `the server kept …`. A resize the server
  answers at the size the canvas already has but another ratio (density
  toggled at a size that keeps the pixels) restyles it too.
- **Measure off the pixels, not the layout boxes or the UI.** Scan a
  screenshot with Pillow. A merely larger desktop and a properly scaled one
  look alike and differ by exactly 2x in element size; two evenly spaced
  layout boxes can look uneven because of leading; and `formatBytes` shows one
  decimal, so a 50 KiB change is invisible inside "1.1 MiB".
- **Press Connect twice, with two sizes.** The button stays enabled while an
  attempt logs in, and the task of an attempt the page has moved on from goes
  on delivering until its socket closes; its login's first resize and H.264
  frame come out of the same poll that answers `connect()`. With
  `?log=debug`, choose `1024 × 768` and press Connect, then choose
  `1280 × 800` and press Connect again before the first says Connected (or,
  through the harness's `Page`, set both from one `page.evaluate` with a
  `toggleConnect()` after each). Those sizes are what the session asks for
  only at a `devicePixelRatio` of 1, or with **Use full resolution** off: a
  Display choice is an apparent size, so with the switch on the page asks for
  it times the ratio, which at 2 (a Retina display, or the harness's
  `deviceScaleFactor: 2`) is 2048 x 1536 for the first and 2560 x 1600 for the
  second. Use the numbers for the case you are in: at 2 the literal ones never
  appear, so a check against them passes whatever happens. The session must
  come up at the second size (1280 x 800, or 2560 x 1600 at 2) in Statistics
  and in the canvas's pixels, the console must show no line from the page
  reading `desktop resized to` the first size (`1024x768`, or `2048x1536` at
  2; the wasm's own `[wasm] desktop resized to …` line may appear,
  since the first task still runs), and the picture must keep changing for a
  minute with Statistics' pictures rising. Every connect attempt goes through
  `connectAttempts` (`static/input.mjs`), which drops each callback of an
  attempt a newer one or a Disconnect has superseded and lets only the
  current attempt's outcome reach the page. Without it the first attempt's resize and frames landed on
  the second session's canvas and decoders, and a first attempt that failed
  after the second was up cleared the live session's controller. That last
  case needs a first login that fails late, which this loop does not set up;
  `input.test.mjs` covers it with a fake `connect()`, and also fails if the
  page calls the wasm's `connect()` any other way.
- **A double Connect cannot be pressed by hand.** Against grd on loopback a login
  answers in about 200 ms, and a second press after that goes to
  `toggleConnect()` with a live session, so it disconnects instead of starting a
  second attempt. Make both presses from inside the page, the second in a
  `setTimeout` of a few tens of milliseconds, and record the status it saw: it has
  to read `Connecting…` or the check checked nothing.
- **Two monitors in this window.** Pick it with the harness's `--display "Two
  monitors in this window"` and `?log=debug`; `--width`/`--height` pick a
  fixed size, and their default, 1280 x 800, is itself a choice that replaces
  whatever was set before Connect. They still size Chrome's window (their values
  plus 40 by 120), so they decide the stage and with it both halves: a `--width`
  under about 1240 is a stage under 1280 CSS px, where at a ratio of 1 each half
  is raised to Fit's 640 floor and the canvas is wider than the window from the
  start. The layout is the stage (`innerWidth` by
  `innerHeight` CSS px, since the bar takes no room) in device pixels, core's as for Fit above, split at
  its centre: each half is that width halved and rounded down to even, under
  Fit's 640 floor and 8192 ceiling, its height Fit's for the stage, the left the
  primary at (0, 0) and the right against it. The stage goes to core whole, once,
  and is never halved in CSS px first (R5 of the page geometry design: at 250%
  a 1285 CSS px stage's halves are 1606, where halving first gave 1604). This is
  the check that marks step 3 of
  `docs/design/2026-09-25-browser-multi-monitor.md` done; what it looks at:
  - The login asks for two: the wasm logs `[wasm] desktop resized to WxH, 2
    monitors`, W twice a half, and `onResize` is given two parts, `{x: 0, y: 0}`
    and `{x: W/2, y: 0}`, a half each (read with the logpoint below). After grd's
    redirect (`Redirects 1` in Statistics) the same line and parts again, which is
    the layout surviving the redirect. The status line stays empty: `the server gave
    1 of 2 monitors` or `the server chose … for the 2 monitors` there is grd
    answering another layout than the one asked for.
  - Both surfaces decode and are drawn in their halves: after the redirect, `H.264
    decoder for surface N configured as avc1.…` for two different N, two rows a
    surface in Statistics' Video section, every pixel of both halves painted, and
    the greeter's dialog on the left one in a screenshot.
  - What this cannot show is the second stream's acknowledgements. grd paces each
    monitor by its own (one frame controller per surface), so a chunk of the
    second stream left unreported freezes that monitor alone while the primary's
    frames keep the sum rising and `queued` at 0 B. At the greeter only the
    primary's picture changes anyway, so the other's `last picture` ages whether
    its acknowledgements are lost or not. They are proven by the fake decoders in
    `input.test.mjs`, and live only in a desktop session where both monitors
    change.
  - No codec padding painted. The page's halves are the same height, so the rows a
    padded surface has below its monitor fall off the canvas and cannot fail here.
    What can is the seam: where grd rounds a surface's width up to 16 (its NVENC
    path), the left surface's extra columns would land on the right monitor's
    leftmost ones, and only the clip to each monitor keeps them off. What those
    columns hold at the greeter, and so whether a pixel check at the seam could
    tell them from the right monitor's background, has not been measured. The
    clip is core's `picture_clip`, which the wasm puts on each `onH264` object
    as `part` and `clip`; its tests in `remo-core/src/display/monitors.rs`
    keep a padded surface to its monitor beside a taller one and above another
    (`a_padded_surface_is_kept_to_its_monitor_beside_a_taller_one`,
    `a_padded_surface_is_kept_off_the_monitor_below_it`) and a picture to its
    part's share for any two monitors
    (`with_two_monitors_a_picture_keeps_its_parts_share`). `input.test.mjs`
    holds only that the page paints a picture to the clip it is given.
  - The bar: Size shows `Two monitors in this window` and is off, its title `this
    session has 2 monitors, which the Size control cannot change; a reconnect
    can`, and the density switch is off with the same text as its hint. Narrow the
    window: no `resizing to …`, the canvas keeps its size and the stage scrolls, to
    both outer edges; so does a window already narrower than the canvas at
    connect (see `--width` above). In Chrome the primary's left edge could not be
    reached while `#canvasWrapper` centred the canvas with `justify-content`
    (CSS Box Alignment 3 asks a scroll container to keep it reachable, which
    Chrome did not); measured with the canvas scrolled fully left,
    `getBoundingClientRect().left` against the wrapper's, 257.5 px out of reach
    before and 0 now.
  - Disconnect and connect with a fixed size: in that one-monitor session the bar's
    list shows the option greyed, reading `Two monitors in this window (needs a
    reconnect)`, and every other choice as before.
  - At `deviceScaleFactor: 2`, each half is half the stage's device width, both
    monitors carry a 200% scale, and the canvas is shown at about the stage's CSS
    size: the union is at most the stage times the ratio, rounded to the nearest
    device pixel, and each half's rounding down to even can only take from it.
  - Not seen at the greeter: the pointer over the right half landing on the right
    monitor, since nothing there reacts to it. The pointer is core's, through
    `OneCanvas.pointer` (`desktop_point` over one view, the whole canvas, which
    is the union; R7 of `docs/design/2026-10-02-page-geometry-onto-core.md`),
    so it maps the right half as it maps the left, with no seam of its own.
- **A frozen tab is not a hidden one.** `Page.setWebLifecycleState` `frozen` makes
  Chrome close the page's WebSocket (the proxy logs `browser side ended`, the page
  `code 1006`), so the session ends, which is the browser's doing. A hidden tab is
  another tab in front: `Target.createTarget` and `Target.activateTarget`, then
  check `document.visibilityState` reads `hidden`.
- **The page keeps its state to itself**, in module scope, so what a callback such
  as `onResize` was given is read with a logpoint: `Debugger.setBreakpointByUrl`
  on its first statement with a `condition` of `console.log(...), false`, which
  logs and never pauses. Set it before `Page.navigate` so the login's calls are
  seen too.
- `tools/browser_repro.py`'s `Cdp` and `Page` classes can be imported to script
  anything else (`page.evaluate(...)`, `Page.call("Page.captureScreenshot", …)`)
  without adding a dependency. `--capture DIR` dumps the H.264 stream and
  per-frame sizes for `ffprobe`.

### Measuring a session: `tools/perf_session.py`

What `make check` cannot see and the loop above does not time: the page's
main thread, the decoders, the wasm pipeline and the network during a live
session, by workload and desktop size (performance_worklog.md, 2026-10-29).
It builds on `browser_repro.py`'s classes, signs the test account in at the
greeter (`RDP_TEST_PASSWORD` from `.env`, typed through the page's Keys
popover so no character is lost to the layout; the greeter's list has the
first account focused, so Down and Enter pick the second), opens a
terminal through the overview's search (the run dialog launched nothing
for `ptyxis`), maximizes it with Alt+F10 (a Super chord opens the
overview), and runs its workloads with the scroll bounded by `timeout`,
since a Ctrl+C under the flood is sometimes late. Each window reports
frames decoded and painted, decode and present latency, a key to the wire
and to its decoded picture, every websocket message's main-thread cost,
long tasks and animation frames, CPU per Chrome process type, the heaps
and a CPU profile, and signs out at the end (a run that stops short leaves
the account's session, which the next run attaches to as it was left).

```sh
set -a; . ./.env; set +a
python3 tools/perf_session.py --url http://localhost:9000/ --user "$RDP_USER" --out /tmp/perf --maximize
python3 tools/perf_session.py ... --width 3840 --height 2160 --display "Fit to browser window"
python3 tools/netem_relay.py --listen 127.0.0.1:3390 --to 127.0.0.1:3389 --delay-ms 50   # then --port 3390 --wait-scale 2
```

- **Headless Chrome rasterizes with SwiftShader** unless told to use the
  host's GPU, and in software every present cost is another number (a
  frame's `drawImage` 4 ms at 1280x800 and 28 ms at 4K against 1.4 and 6).
  The harness's default `--chrome-flags` is `--use-angle=gl-egl
  --ignore-gpu-blocklist`, which uses testhost's GPU (`SystemInfo.getInfo`
  then says `2d_canvas` and `gpu_compositing` enabled); check that line of
  its log before trusting a number.
- The decoder hooks go into the page and the video worker alike
  (`docs/design/2026-10-29-video-worker.md`); a worker's WebCodecs
  interfaces appear only once its script has run, so the harness installs
  them again before the first picture. Pixels and screenshots come through
  `window.remoPixels` and `window.remoScreenshot`, as
  `browser_repro.py`'s own actions read them now.
- The session's keyboard layout is Swedish here: `-` typed by scancode is
  `+`, so a command with symbols goes through the Keys popover
  (`type_unicode`) and Enter is pressed as a key.
- A bounded `yes` is no scroll workload: its identical rows stop changing
  the picture once the screen is full; `seq` is.
- **A device's numbers without a screenshot**: Statistics' Send to the
  server's log (the icon at the end of its Network heading) sends the pane
  as lines, one a section, to the proxy's journal, and its Stream beside it
  the pane once and then every 5 s one `stats:` line of the numbers that
  move, for about 16 minutes before the proxy's 200 lines a session are
  used, when the last line says so; as Logs' Send sends the page's layout
  lines (`docs/design/2026-10-30-test-automation.md`, M1 and 1b).
  Read them on testhost with `journalctl -u remo-proxy -o cat | grep
  'browser debug line'` for the deployment, which runs with
  `--log-browser-debug`, or from the log of a dev proxy started with that
  flag; without it the proxy keeps them at `trace`.
- **A device's hardware decoder against the software one**: open the page
  with `?decoder=prefer-hardware` (or `no-preference`), or choose Hardware
  under Display's Decoding in the window, connect, run the same workload as
  without it, press Stream, and compare the journal's `stats:` lines: decode ms, skipped pictures, pictures a second. The
  snapshot's `Decoder hint` row says which run a series is; it names the
  request, since WebCodecs need not honour it. A decoder that takes the
  configuration and outputs nothing, as macOS VideoToolbox does, shows as
  pictures received and none shown.

### Measuring on the phone

The same run in a phone's own Chrome, with its decoders, GPU and battery
(`docs/design/2026-10-30-test-automation.md`, M2; first used 2026-11-02 for
the decoder default). `--cdp` attaches to a running Chrome and closes only
the tab the run opened; `--adb` has Android's Chrome open that tab through
an intent, since it opens none for the protocol; `--battery` reads the
phone's battery current and voltage twice a second into every window.

```sh
adb devices -l                                   # USB debugging on, the phone authorized
adb -s <serial> tcpip 5555 && adb connect <phone-address>:5555   # then unplug: on the cable it charges
W=<phone-address>:5555
adb -s $W forward tcp:9222 localabstract:chrome_devtools_remote
adb -s $W reverse tcp:9000 tcp:9124              # the phone's localhost:9000 is a dev proxy on 9124
set -a; . ./.env; set +a
python3 tools/perf_session.py --cdp 9222 --adb $W --battery --url "http://localhost:9000/?decoder=prefer-hardware" \
    --user "$RDP_USER" --display "1920 × 1080" --idle 10 --hover-rounds 0 --scroll 30 --maximize --out /tmp/phone
adb -s $W usb                                    # after: debugging off the network
```

- **Chrome must be the app in front**, or Android freezes it and its
  DevTools socket stops answering (`curl 127.0.0.1:9222/json/version` times
  out). Bring it forward with `adb shell am start -n
  com.android.chrome/com.google.android.apps.chrome.Main`.
- **The screen must stay on**: a phone's timeout of a minute ends the run.
  Save `settings get system screen_off_timeout` (and the brightness, which
  fixed at one level keeps the battery runs comparable), set them for the
  runs and put them back after.
- **A battery number is valid unplugged**: on a USB cable the phone
  charges at about 0.3 A, which the sampler reads as positive current and the
  harness says so at the start. A window's `battery` is the mean over its
  samples, negative while draining; compare runs alternated, and a
  difference inside their own spread is no result.
- The page goes through `adb reverse` to a proxy on loopback, so its origin
  is `http://localhost:9000`, secure for WebCodecs, with no gateway login.
  The dev proxy takes the deployment's `--server-pin`, so the redirected login
  keeps RDSTLS and the greeter asks nothing more.

### Measuring what the page loads: `tools/page_load.py`

`perf_session.py` measures a session; what a visit to the page downloads,
and how soon its card takes input, is `tools/page_load.py`'s, the benchmark
behind a change to what the page loads (RD-2 and P-17 of
`docs/audit/2026-11-06-release-review/`; its docstring says the rest). It
needs no server and no account: a proxy for each build compared, on
loopback, and nothing connected through them.

```sh
python3 tools/page_load.py --url before=http://127.0.0.1:9771/ \
    --url after=http://127.0.0.1:9772/ --runs 3 --net none,fast4g,slow4g --out /tmp/load
```

Each run is a fresh headless Chrome profile and two visits, the first and a
revisit with the service worker in control; the bytes are what a relay on
loopback counted of every response, the workers' and the service worker's
fetches included, and the time is from navigation start to the card form's
submit listener, with first contentful paint and the load event beside it.
The builds alternate within each run; a byte difference is a result at
once, a time difference within the runs' spread is none.

### Sharpness: a screenshot from the client

A picture that looks soft on one client and sharp on another is found from
that client's own pixels, since the server and the headless browser here see
neither its browser's drawing nor its display. `tools/sharpness.py` writes a
page with a test pattern and compares a screenshot of it with the pattern
(its docstring says what each tile isolates):

1. `python3 tools/sharpness.py page ~/Downloads/sharpness.html`, on the server,
   as the user whose session the client shows.
2. In that session, open `file:///home/<user>/Downloads/sharpness.html` in a
   browser. It draws one pattern pixel per device pixel whatever the zoom.
3. On the client, with the pointer off the pattern and three seconds left for
   the picture to settle, take a PNG screenshot with both magenta squares in it
   (Windows: Win+Shift+S). A JPEG's own compression spoils the comparison.
4. `python3 tools/sharpness.py analyse ~/Downloads/sharpness.html shot.png`.

What it tells apart: a scale other than 1, resampling both ways or one way
only with every edge in place, colour at half resolution, compression, and a
colour error. Two findings so far, in "What the server does" above: Chrome on
Windows resampled every picture horizontally (fixed), and grd sends colour at
half resolution (the server's). `--self-test` checks the analyser on each
cause, simulated.

## Use all screens

`Use all screens` (C, items 5 and 6 of
`docs/design/2026-09-25-browser-multi-monitor.md`) shows one remote monitor on
each of two screens, in Chrome and Edge: a companion window, fullscreen on the
other screen, and the session's tab on its own. How the tab shows is this
browser's choice, the switch `Full screen on both screens` under Use all screens
in the settings window's Display:

- **Off, an ordinary window**, the default on macOS (item 6,
  `docs/design/2026-09-28-use-all-screens-window.md`). The user maximises it
  (Option-click the green button; its plain click is macOS's own full screen, a
  Space of its own, which brings back the Cmd+Tab problem the mode is for), and
  the bar advises it until the window fills its screen. A window not wholly on
  one screen is refused at Connect.
- **On, fullscreen too**, the default everywhere else until a desk pass there:
  item 5, step for step.

The switch's hint names the platform's default, and the choice is stored in
`remo.prefs` as `allScreensTab` only when it is not that default, so a browser
that never chose follows its platform's. "macOS" is what the browser says it runs
on (`navigator.platform`), the same test that picks the macOS texts. The choice is
read at Connect and kept for the session; the switch is hidden where there is no
`getScreenDetails` (Firefox, Safari).

Headless Chrome has one screen, and the harness presses Connect with no click
behind it, so the loop above can check only that the page refuses C. The windows
are checked at a desk with two displays: item 5's two passes by hand, and item
6's window mode, with item 7's monitor following it, by a harness, below. What
each looks at is its design's "Checked at the desk"; this is how to run them.

### Headless, on the server

On the same build as the lists above:

```sh
python3 tools/browser_repro.py --url "http://localhost:9000/?log=debug" \
    --host 127.0.0.1 --port 3389 --user "$RDP_USER" --out /tmp/shots-c \
    --display "Use all screens" --expect-refusal; echo "exit $?"
```

- With one screen `screen.isExtended` is false, so the card offers the option
  switched off, as `Use all screens (needs a second screen)`, and Connect refuses
  it with `Use all screens: needs a second screen`. The harness holds the page to
  that pair: it needs the option switched off, takes the reason from the
  option's parentheses, and exits 0 once `#status` reads the prefix and that
  reason (advice may follow it after `; `). It exits non-zero on `Connected`, on
  any other ending, on a timeout, and, without pressing Connect, where the page
  offers the option: every message C writes starts with the prefix, and there a
  press from the harness would end at a step that needs a person, which says
  nothing about the page telling one screen apart. On a profile without the
  `window-management` grant that is the permission prompt (`Use all screens:
  allow window management in the browser's prompt`), since the page asks for the
  grant before it opens anything; the harness keeps Chrome's profile under
  `--out`, so a grant given once outlives the run. With the grant, it is the
  popup blocker in the window mode (`the browser blocked the second window`),
  where the companion opens on Connect's own click, or the tab's fullscreen
  refused for want of a click in the fullscreen choice. Read the reason it
  logged: another one the option and `#status` agree on also passes, and on
  testhost anything but `needs a second screen` is a finding. Headless Chrome on
  testhost reports `Linux x86_64`, so it runs the fullscreen choice by default;
  with one screen the refusal comes first in either mode.
- Nothing reaches the relay: for that run the proxy's log has the page's own
  `http "GET"` lines and no `http "GET" "/ws"`, no `websocket client … connected` and no
  `session opened`.
- Without `--expect-refusal` the same `--display` stops before Connect (`not
  connecting: the page has Use all screens switched off`) and exits 1. That guards
  the harness's other runs against a session of another kind; it is not a check
  of the page.

### At the desk

What every pass needs, and why:

- **Chrome on a Mac with two displays** (the full check adds Edge), against grd
  through a proxy built from the change under test. Item 5's numbers are for a laptop's
  built-in display at 2x and an external display
  at 1x to its right. Item 5's passes are the fullscreen choice, which on a Mac
  is not the default: turn on `Full screen on both screens` in the settings
  window's Display first.
- **A secure origin that keeps the grant.** The `window-management` permission is
  granted to an origin (scheme, host and port), so the HTTPS page and a tunnelled
  `http://localhost` are two grants, each asked for once. Prefer HTTPS, on the
  server:

  ```sh
  make serve_tls LISTEN=<the server's address> RDP_ALLOW_CIDR=127.0.0.1/32:3389 \
      PROXY_FLAGS="--server-pin sha256//<grd's pin>"
  ```

  It makes a self-signed certificate the first time (`make cert`), and first kills
  whatever listens on its port, 9000. Open `https://<address>:9000/?log=debug`
  and accept the certificate warning once. Whether Chrome keeps the grant on an
  origin reached through that warning is not verified; pass A reads it first. If
  a reload prompts again, tunnel instead: the proxy on the server on
  `127.0.0.1:9000` without `--tls-cert`, as in the loop above, then on a Mac
  `ssh -N -L 9000:127.0.0.1:9000 <server>` and `http://localhost:9000/?log=debug`
  (`127.0.0.1` on the far side, since the proxy listens on IPv4; 9000 and not
  8081, which SELinux keeps sshd from reaching on Fedora, `CLAUDE.md`).
- **A Chrome profile with no grant for that origin**, so the first-use prompt
  shows: a fresh one (`--user-data-dir`), or the permission reset under the
  site-information icon left of the address bar.
- **A user logged in to GNOME.** The system credential reaches only the greeter
  ("Credentials" above), where only the primary monitor's picture changes. Log
  in there with an OS account; grd hands the session to that user's with a
  second redirect, which the layout has to survive too. With a desktop on both
  monitors both streams change, which is the only way to see each one's
  acknowledgements live.
  **Log in as a user with no session already running on the server.** Otherwise
  GDM asks to log that session out, which loses whatever was open in it, a local
  desktop included. On 2026-09-28 doing so also closed the new remote session two
  seconds after it opened, leaving the greeter's display grey with the page still
  connected; Disconnect and a second Connect then logged in cleanly. The server's
  journal shows it as the two `gdm-password` sessions closing together. **A test
  account** makes this scriptable: an OS account with no sudo kept for it, whose
  credential is in the server's `.env` as `RDP_TEST_USER` and
  `RDP_TEST_PASSWORD` beside the system one, and never printed. Before logging
  in, check over SSH that it has no session running (`loginctl list-users`); if
  it has, stop and ask, rather than log it out. Log it out at the end through the
  session itself, with GNOME's log-out dialog (Ctrl+Alt+Delete), so the next run
  finds none.
- **A clock on the second display**: a terminal in the remote session, on the
  monitor the companion shows, running `watch -n1 date`. It is how the
  companion's stream is seen to move while the tab is hidden.
- **No DevTools in a pass by hand.** Attached, it lets the first click through
  to a window that is not key (`acceptsFirstMouse:`, Chromium's
  `render_widget_host_view_cocoa.mm`), which hides the three-click flow item 5
  is built around, and `tools/browser_repro.py` is DevTools. Item 6's harness
  (below) is DevTools too, so what depends on nothing being attached is left to
  its pass by hand. A pass reads the two displays and
  the Screens section of the session window's Statistics (`?debug=1`'s overlay until 2026-10-29), its rows in sentence case: `companion` (open or closed);
  `tab window` and `companion window` (fullscreen, visible, keys held); `tab
  hidden`; `layout sent` (the union and how many monitors) with a `monitor N`
  row each; a `part N` row for each of onResize's parts; and `view N`, the
  pictures and bitmaps each view drew, the tab's being view 0.

**Pass A**, after wave 3a (the windows and the pictures):

- **The grant.** First use: Connect shows Chrome's prompt and `#status` reads
  `Use all screens: allow window management in the browser's prompt`; after
  Allow, `Use all screens: found <one> and <other>; press Connect again`. Connect
  again: the tab goes fullscreen, the companion appears on the other display
  without taking the focus, and the bar's status line reads `click the window on
  <label>: once to bring it forward, then again to make it fullscreen`. The first
  click on the companion only brings it forward (its button then reads `click
  again to make this window fullscreen`), the second makes it fullscreen, and
  both read `connecting…` until the session is up. Esc is then locked in both:
  Chrome's notice about holding Esc may show, a permission prompt may not, and
  neither window leaves fullscreen. After a reload, Connect gives no prompt.
- **The layout.** On item 5's desk, with the bar: `layout sent` reads `7440 ×
  2338, 2 monitors`, `monitor 0` `0, 0, 3600 × 2172, primary, 200%` and `monitor
  1` `3600, -166, 3840 × 1600`; `part 0` reads `0, 166, 3600 × 2172` and `part 1`
  `3600, 0, 3840 × 1600`. The same after each of grd's redirects (`redirects` in
  the session group), with the bar's status line empty. With Match display
  density off the union is `5640 × 1600`, from monitors `0, 0, 1800 × 1086` and
  `1800, -83, 3840 × 1600` (so parts at `0, 83` and `1800, 0`, measured from the
  union's corner).
- **Pictures.** Each monitor on its own display at one desktop pixel per device
  pixel, text sharp on the laptop at 200%, GNOME's top bar on the laptop, and
  no padding rows below the laptop's monitor. `view 1`'s bitmaps rise, which is
  an `ImageData` of the tab's drawn into the companion's canvas, never tried in
  spike 2; if it stays at 0 all session grd sent that monitor no bitmap, and it
  is recorded as not exercised. The video group's `surface N` and `surface N
  last picture` rows count only pictures a view painted, and its drops only
  pictures overtaken before their refresh. So a surface at `0` frames and
  `none yet`, whatever its drops, has painted nothing, and the rows cannot say
  why: its decoder has had no keyframe yet or has failed, its view's window is
  closed, or its pictures land in no view's part or have nothing to paint.
  Only the console tells those last two apart, once at `debug` until that
  surface paints (`Use all screens: surface N's picture at X,Y is in no view's
  part, …`, or `… has nothing to paint, …` for a picture none of which lies
  on the desktop, a visible side of 0 among the causes), and either line is a
  finding. Which view draws a picture, and what of it, is not the page's to
  work out: each `onH264` object carries `part`, the index of the view whose
  monitor holds the picture's origin, or `null`, and `clip`, what of it to
  paint in desktop pixels, or `null` for nothing, which the wasm makes with
  core's `picture_clip` against the parts of the last `onResize`, the `part N`
  rows (R10 and R11 of `docs/design/2026-10-02-page-geometry-onto-core.md`).
  A `null` clip comes with a `null` part whichever part holds the origin,
  since `picture_clip` answers nothing at all for a picture with nothing to
  paint; the page tells the two lines apart by the clip. The view draws the
  picture to that clip less its part's corner, and the picture goes on that
  view's window's animation frames, so one with a `null` part, one with
  nothing to paint included, goes on the tab's. A bitmap is drawn into every
  view whose part it falls on, by the parts of the last `onResize`
  (`allScreensBitmap`); the Desk's `view_at` only names the view whose
  `bitmaps` row counts it, the one the Desk's parts put its corner in.
- **Placement.** With the tab on the second display, its monitor is the primary
  and the laptop's lands at a negative left; that works as it does with the tab
  on the laptop. With Chrome's default page zoom at 110%, Connect refuses with
  `Use all screens: set the page zoom to 100% …`, which also names the setting,
  since Cmd+0 resets to the default.
- **Six minutes with the tab stranded.** Cmd+Tab from the tab to another
  application; it can take a second try before the laptop's Space stays on it.
  The companion shows `the session's window on <label> is hidden: to bring it
  back, right-click Chrome in the Dock and choose "<tab title>"` without taking
  the focus, and the clock keeps ticking: the companion's stream is acknowledged
  from a hidden tab. After six minutes, back through the Dock (the tab's title is
  `<who> — remo`): `queued` reads 0 B, the laptop's monitor is current at once,
  and both surfaces' rows in the video group rise.
- **Endings.**
  - Cmd+W on the companion: the bar's status line reads `the window on <label>
    was closed; its monitor stays in this session until you disconnect`,
    `companion` reads `closed`, the tab's monitor stays live and `queued` stays
    at 0 B.
  - Disconnect: the companion closes, the tab leaves fullscreen and the card
    shows.
  - The proxy killed (`pgrep -x remo-proxy | xargs -r kill` on the server):
    the same.
  - The proxy killed with the tab stranded: the companion stays, shows the reason
    and the hint, and closes when the tab comes back.
  - The tab reloaded: record whether the companion closes. The tab closes it from
    its `pagehide`, and whether `close()` works there is the open question; if it
    does not, the companion keeps its last picture until it is closed by hand.
  - A file dragged onto the companion does nothing.
  - Fullscreen again, from each window: an Esc held about 2 s ends that window's
    fullscreen and covers its view with `click to return to fullscreen`. Record
    whether the other window stays fullscreen, then click (on macOS the first
    click may only bring it forward): the window is fullscreen again, and one
    that comes back at another size makes the status line read `the window on
    <label> came back at another size; reconnect to use it`. Back at its own
    size after that click, the view has the keys: a key typed next, with no
    click on the picture, reaches the remote (the tab's view reads its keys
    at its canvas, which the click on the note would otherwise leave
    blurred). A short Esc must
    leave both windows fullscreen, and here that is all it does: C's views get
    their key listeners in wave 3b, and pass B checks that it reaches the
    remote.

**Pass B**, after wave 3b (the input):

- **Pointer.** Over each view the remote pointer sits under the real one; a remote
  window dragged from the laptop onto the other display and back crosses with no
  vertical jump, and so does a drag that starts on the other display, in the
  companion, and crosses onto the laptop; no drag across the border ends early
  (a `lostpointercapture` mid-drag with the button still down now lets it go);
  after Cmd+W on the companion a drag in the tab stops at its edge; the first
  click on the window that is not key is swallowed, as expected; scrolling over
  the window that is not key scrolls what is under the pointer; the right and
  middle buttons; a chord in each view (left held, right pressed and let go, then
  left let go) leaves nothing held; the cursor's size on both displays, whether
  it shows over the window that is not key, and that it goes on both when the
  server hides it.
- **Keys.** Typing in each window after its click; typing in the tab after Cmd+W
  on the companion and after using the bar, which may need a click on the tab's
  view first, since its keys come off the view's canvas and nothing focuses it
  (after one, typing reaches the remote); Cmd+W on the companion closes it (the
  status line says so) and Command's release after it opens no Activities; Cmd+T
  in either view keeps both windows fullscreen and reaches the remote as Super+T;
  a Cmd+Tab away from either window sends no Super, so Activities does not open,
  while a lone Super tap does; Super-drag moves a GNOME window from either view;
  Cmd+C and Cmd+V leave nothing held (a terminal shows no repeated letter); Esc as
  the Keyboard Lock check found (item 5, "Two checks come first"); and, last,
  since it ends the session, Cmd+W in the tab closes the tab.

**Item 6, the window mode**, mostly scripted with nobody at the keyboard, then
briefly by hand. What it expects, and what each answer changes, is
`docs/design/2026-09-28-use-all-screens-window.md`, "Checked at the desk".

- **The window.** The tab maximised on its screen, which is what the layout's
  numbers assume: on the laptop its view is `(0, 170, 1800, 999)` CSS px below
  87 px of Chrome and the bar's 44, and `layout sent` reads `7440 × 2338, 2
  monitors` with `monitor 1` at `3600, -340`. Chrome has to have exactly those
  87 px: an infobar or a bookmarks bar moves `monitor 1` up and `part 0` down by
  two device px per CSS px, so a harness records `outerHeight - innerHeight` and
  `outerWidth - innerWidth` before every Connect and treats anything but 87 and 0
  as its own fault. Connect with the mouse: the page places the tab's viewport by
  the click's `screenX - clientX` and `screenY - clientY` and logs, at `debug`,
  `Use all screens: the tab's corner is 0,126, from a pointer sample`; a Connect
  by Enter with no click since gives the same corner `from the window's
  chrome`, and is refused in a window with something at its sides, such as a
  side panel. The companion takes the focus at the open (check 2), so
  one click on it makes it fullscreen, and Esc is locked in the companion alone:
  in the tab it is an ordinary key, since Keyboard Lock needs fullscreen.
- **The choice and the platform's default.** On a Mac the switch is off with
  nothing stored, and its hint says `off by default on macOS`; ticked, the next
  Connect is item 5's, and it stays ticked across a reload, a theme change and a
  Swap Alt/Meta change. Elsewhere it is on by default.
- **The stretch.** A window resized, moved or changed inside mid-session shows
  its monitor scaled into the new room with its proportions kept and black
  around it, until its monitor follows (item 7, below): the page logs `Use all
  screens: the tab's view is now 22,336, 1200 × 666, from the window's chrome`
  once the window settles, or at the next input after a move, which no event
  reports. A press on the black is cancelled so that the keys stay on the view,
  which only a real browser shows: a key after one has to reach the remote. A
  window moved off its screen, zoomed, too small, or one the Desk refuses takes
  the view away under a note that says what to do; a window whose frame has
  sides and no click since is placed again by a click on its note, whose
  `mousedown` is cancelled and which gives the view's canvas the focus, so a
  key after it has to reach the remote.
- **The monitor follows the window** (item 7,
  `docs/design/2026-09-29-use-all-screens-follow.md`, whose "Checked at the
  desk" is the list). A change of the window's size asks grd for the layout the
  new room needs once the window has stopped changing: the console logs, at
  `debug`, `Use all screens: asking for 2400 × 1910 at 0,0 and 3840 × 1600 at
  2400,-384` for spike 2's window, once per change however long the drag, and
  the bar says `resizing the monitor in this window to 2400 × 1910…` until the
  answer. Statistics' `Layout sent` and `Monitor N` rows are the layout asked
  for from that moment. The answer is the next resize: its `part N` rows, two
  new surfaces in the video group and no old one, the view's box filling its
  room with no black, and the bar's line cleared; the pictures after it are the
  new surfaces' first frames. A window moved without a change of size asks for
  nothing, and neither does anything while a button is held in either view.
  With no answer in five seconds the bar says `no answer for the monitor in
  this window; it stays 3600 × 1998` and the view stays stretched; a view
  shown at another size than its part once nothing is pending, as after an
  answer of another size, has the bar say `the monitor in this window is
  scaled to fit it: the server did not give it the window's size`. The
  companion's monitor follows nothing: with the screens changed mid-session the
  bar says `the screens changed; the monitor on <label> stays as it was
  measured until you reconnect`. The fullscreen choice asks for nothing.
- **Hidden windows.** Cmd+Tab can leave a screen on another application's own
  Space (check 1). A hidden companion is named in the bar with the Dock's window
  list as the way back, in both modes; a hidden tab is one line at the top of
  the companion's view in the window mode, ending `, or its tab, if another tab
  is in front`.
- **The harness** is kept outside the repository, as spike 3's is
  (`c_desk_auto.py`, with a small Swift tool, `desk`, for clicks and keys through the
  HID event tap), against a proxy on the server serving HTTPS on 9000 from a
  checkout of the change under test (ask first: `make serve_tls` kills whatever
  listens there). It starts its own Chrome with remote debugging on a loopback
  port, a fresh `--user-data-dir`, `--no-first-run` and
  `--no-default-browser-check`, and no certificate flag:
  `--ignore-certificate-errors-spki-list` is one of Chrome's bad flags, whose
  infobar would move every number above, so the certificate is accepted over the
  protocol (`Security.setIgnoreCertificateErrors`), or the run goes over the SSH
  tunnel. It grants `windowManagement` for the page's origin
  (`Browser.grantPermissions`), opens `?log=debug`, and checks first that
  the page is a secure context, reads the grant, and reads `navigator.platform`
  as macOS. It reads both credentials from the server's `.env` over SSH into its
  environment and never into its output or report, logs in at grd's greeter as
  the test account (above), and reads "Displays have separate Spaces" from
  `defaults read com.apple.spaces spans-displays`, not from `NSScreen`. With
  DevTools attached the first click on a window that is not key goes through, so
  it records the clicks it takes rather than judging them.
- **By hand, no DevTools**, logged in as the test account with `watch -n1 date` on
  the companion's monitor: the clock ticking for six minutes with the session's
  tab in the background after a Cmd+T; the remote pointer under the real one in
  a view stretched smaller and larger; a drag across the border with no vertical
  jump; Option-click and Window > Zoom each maximising without a Space; a
  bookmarks bar and a zoom mid-session; check 1's (a) and (b) with a physical
  Cmd+Tab; and Cmd+Q in the tab with Chrome's quit warning on.

**Then**, on the build with the change landed: both passes again, one pass of the grant, the
layout and the pictures in Edge, and on the server the headless lists: step 2's
one-monitor list, "Two monitors in this window", the harness's plain run exiting
0, and the refusal check above.

## The clipboard

Sharing the clipboard is off by default: per connection on the page (the
card's Share clipboard, its Direction, its Control characters and Automatic
(Chrome)), and in the live check by its `LIVE_CLIPBOARD_*` variables (the
desktop client and its `--clipboard` flag went on 2026-10-18). What each check
below proves, and the desk check's list that no script can
run, is `docs/design/2026-09-28-clipboard.md`, "Desk checks". Every check uses
markers made for the run and reads its result back through the clipboard,
never off the screen, and none prints a marker, since a text on a clipboard is
the user's whatever put it there (CLAUDE.md, "Clipboard contents are the
user's"). At the greeter nothing is ever submitted: no Enter or Tab after a
field has text.

### The page, headless, on the server

On the build and proxy of "Verifying a browser change":

```sh
set -a; . ./.env; set +a
python3 tools/browser_repro.py --url "http://localhost:9000/?log=debug" \
    --host 127.0.0.1 --port 3389 --user "$RDP_USER" --out /tmp/shots-clip \
    --clipboard both --clipboard-field 511,458 wait:8; echo "exit $?"
```

- **What it runs.** `--clipboard` sets the card before Connect, and once the
  actions are done the harness checks, each `passed`, `FAILED` or `skipped`
  with why: (1) the session bar's marker and Statistics' Clipboard section, which the
  harness reads from `window.remoStatistics()`, say what the card said;
  (2) with `--clipboard-auto`, a marker written to this browser's clipboard is
  offered with no key, by Chrome's `clipboardchange`; (3) the paste chord with
  Chrome's `paste` editing command fires the page's paste event, whose offer is
  pasted into the field; (5) the control marker of `live_clipboard` goes the
  same way. Each marker is then selected and copied back with the copy chord
  and read back from this browser's clipboard, which holds something else in
  between so that only the copy can pass. `--mac` makes the page run as on
  macOS (`navigator.platform` `MacIntel`), so the chords are Cmd+V and Cmd+C,
  which the page sends as Ctrl+V and Ctrl+C: check (4). `--clipboard-controls
  strip-bidi|keep` changes the mode check (5) is held to. Without it the page
  is first loaded with a connection saved as one from before that setting, with
  no `clipboardControls`, as its last used, so checks (1) and (5) hold a stored
  entry without the field to `strip`; the profile's two keys (`--out`'s
  `chrome-profile`) are put back once the page has read them. It exits 0 when
  nothing failed; a check it could not run is `skipped`, not a failure. The
  permissions are granted over the DevTools protocol as Allow would grant them
  (`Browser.grantPermissions`), and the page counts as focused.
- **The field.** `--clipboard-field` is canvas pixels of a text field on the
  remote, clicked once: at the greeter, the "Not listed?" button, whose click
  opens the username field with the focus in it. On a 1280 × 800 desktop it
  was at (511, 458) on 2026-09-29; a `shot:` action before the checks shows
  where it is on another, before anything has been pasted. The greeter took no
  press that came with no move before it, so the harness moves onto the point
  first. The field is emptied at the end.
- **Measured on testhost on 2026-09-29**, against a proxy built from the page's
  wave 4: every check passed at the greeter, key-driven and in automatic mode,
  as a Mac and not, under `strip`, `strip-bidi` and `keep`; headless Chrome
  fires the paste event for the `paste` command and `clipboardchange` for a
  write. The greeter's field kept every control of the marker, so under `keep`
  the text came back whole.
- **Where it stopped.** At `?log=debug` the console (`--out`'s `console.log`)
  has core's `[cliprdr]` lines, which name outcomes, formats and sizes and never
  a character of a text: `ready:` at each Monitor Ready, `Format List of 1
  format sent, offering N bytes` for an offer, `the server asked for format
  13` when grd fetched it, `server Format List of …` when the remote copied.
  An offer that went and no server Format List after the copy chord is the
  remote not copying: the field did not have the focus, or had no text. A
  failing check also names Statistics' counts and the status line.
- **What headless cannot show**, which is a Mac desk's: a real Cmd+V, whose
  paste event no DevTools command stands in for; a promise write resolved
  seconds after its keydown; a write refused for want of activation, since
  every DevTools key activates; and Use all screens, which headless
  Chrome refuses (one screen).
- **Before anything else**, the lists above still pass on the same build: the
  harness's plain run, and "Two monitors in this window".

### The clipboard against the server: `live_clipboard`

`remo-live/tests/live_clipboard.rs` is the design's `make live_clipboard`,
an ignored test beside `live_login` that drives `RdpSession` with the harness's
connection code, the clipboard on and its clock lent: the greeter,
then the test account's session, Text Editor and Ptyxis, then a log out. Run it
from the server's checkout, with `make live_clipboard`, or directly:

```sh
set -a; . ./.env; set +a
loginctl list-users            # the test account must not be listed
RDP_HOST=127.0.0.1 RDP_PORT=3389 RDP_SERVER_PIN=sha256//<grd's pin> \
LIVE_CLIPBOARD_NOT_LISTED=511,458 \
RUST_LOG=info cargo test -p remo-live --test live_clipboard -- --ignored --nocapture
```

- **Its variables.** Those for the system credential and the
  certificate, `RDP_HOST`, `RDP_PORT`, `RDP_USER`, `RDP_PASSWORD` and
  `RDP_SERVER_PIN`, as `make live_login` takes them; the clipboard's settings
  are the harness's own (both ways, control characters kept from the login,
  which check 11 needs). `RDP_TEST_USER` and
  `RDP_TEST_PASSWORD`, the OS account it logs in at the greeter, from `.env`;
  the password is typed from the variable and never printed.
  `LIVE_CLIPBOARD_NOT_LISTED=X,Y` is the greeter's "Not listed?" in desktop
  pixels on the desktop `RDP_WINDOW_SIZE` asks for (1280x800 unless it says
  otherwise), which no test can know: (511, 458) is where the page found it on
  a 1280 × 800 desktop. `LIVE_CLIPBOARD_NOT_LISTED_AGAIN=X,Y`
  is where it is at check 7's second greeter, when the account's first login
  added it to the greeter's list and moved the button, and is the first unless
  given. The harness decodes no video and takes no screenshots (its
  `LIVE_CLIPBOARD_SHOTS` went with the desktop client's decoder on
  2026-10-18): to find the button, log in with the browser client at the same
  desktop size and read the position off the page.
- **`--ignored`** is what runs it: `make check` compiles it and never runs it,
  since it needs the server and the test account, logs that account in and out
  and types into its session. `--nocapture` shows each check's line
  (`[live-clipboard] check …: passed`, `FAILED` or `skipped`, and why); the
  test fails if one failed.
- **A new session's first pointer move opens Activities.** GNOME's pointer
  starts at (0, 0), in the top-left hot corner, and the first move out of it,
  from any client, opens the overview (probes of 2026-10-01: nothing for 6 s,
  the desktop; one move, Activities; Esc and more moves, the desktop). A
  harness that drives keys makes that move itself right after the login and
  closes the overview with Esc, or the next keys it sends land in the
  overview's search; the macOS harness does (`settle_pointer`). `live_clipboard`
  sends no pointer at all, and its `open` presses Esc first, as GNOME also
  opens a new session in the overview.
- **A bare Super toggles the overview, and Esc backs out of it a level at a
  time.** From a search in the app grid (Super+A) it takes three Escs to close
  it: the search, the grid, then the overview. Two leave it open, and the next
  Super tap closes it, which reads as a tap that opened nothing (a Mac
  harness's bare Command tap check, 2026-10-01). Read the state rather than
  count keys: `OverviewActive` on `org.gnome.Shell` over the test account's
  session bus answers it (the macOS harness's `close_overview`). The overview's
  search can also lose the first character typed just after it opens, so a
  check of the search's text accepts it without that character.
- **A synthetic modifier needs the bit a keyboard sets.** A key event posted
  with `CGEventPost` and only the device-independent flag (`maskCommand`) has
  no side: on 2026-10-01 SDL, in the desktop client since removed, reported
  such a Command press as both GUI keys, left and right, a key no keyboard
  sends and one that sent that client's held Super tap early. Post each
  modifier with IOKit's device-dependent left bit as well (`NX_DEVICELCMDKEYMASK` 0x8, control 0x1,
  shift 0x2, option 0x20), as the macOS harness and its `desk` tool now do.
- **Before a run.** The test account has no session (`loginctl list-users`;
  the run refuses otherwise, and never logs one out). GNOME Software's update
  check is off for it: in spike A a polkit dialog it raised took the focus and a
  paste went into an administrator's password field. The harness types on the
  Swedish layout the account's session uses (`('xkb', 'se')`). Fewer than about
  fifty remote greeters are left (`loginctl list-users`, `gdm-greeter-N`):
  every remote sign-in leaves one behind, and past that GNOME Shell cannot
  start another greeter for want of an X display lock, so nothing logs in
  (docs/design/2026-10-21-rejoin-after-a-drop.md, "What the checks found").
- **Images: checks 13 and 12** (docs/design/2026-10-17-clipboard-images.md,
  "Desk checks"), in the terminal check 8 opened, after it. The harness asks
  for `clipboard_images` at every login (`login_options`), as the browser
  does. The
  fixture is `/usr/share/icons/hicolor/48x48/apps/fedora-logo-icon.png`
  (`fedora-logos`), on the server and read by the harness on the same host.
  13: the fixture's PNG is offered with pixels of its size, then
  `(wl-paste --list-types; wl-paste --type image/png | sha256sum) | wl-copy`
  is typed, and the text that copy brings back must list `image/png` and hold
  the fixture's SHA-256 (`sha256sum` here). 12: `wl-copy --type image/png <
  <fixture>` is typed, and the image delivered must be a PNG of the fixture's
  size and bytes. 13 goes first, so the image delivered is never the one last
  offered. The `|` is AltGr and the key left of Z on the Swedish layout.
- **What it skips, and says so.** Checks 8, 12 and 13 need `wl-copy` and
  `wl-paste`, Fedora's `wl-clipboard`, which a `dnf install` the maintainer
  approves puts on the server (it is there since 2026-10); 12 and 13 also the
  fixture. Check 9 reads the system journal, which needs its user in
  `systemd-journal` or `wheel`.
- **A run that stops after the login** (its connection lost, or a step it could
  not take) has no session left to type into and leaves the test account's
  running: log it out by hand, `loginctl terminate-user <account>`, before the
  next run.
- **Its log.** It installs the process's logger at `trace` whatever `RUST_LOG`
  says, behind `remo_log`'s cap on libraries, so that check 10 sees every
  record the binary's log would hold and finds no form of any marker in it;
  what reaches stderr still follows `RUST_LOG`.

### grd's side: the journal, and its debug output

- **At `warning`**, which `live_clipboard`'s check 9 reads: `journalctl -p
  warning --since <the run's start>` has no `[RDP.CLIPRDR]` line, no `Protocol
  violation`, `Possible protocol violation` (our answers and our OK in time),
  `Wrong message sequence: Received an unexpected format list response` or
  `Converting clipboard content failed`, and no `CheckEventHandle failed`. The
  same command after a run of the page's harness is how its run is held to it.
- **grd's two overlap complaints**, an overlapping client Format List and an
  overlapping Format Data Request (`grd-clipboard-rdp.c:1235` and `:1659`), are
  `g_debug`, and reach the journal only with GLib's debug output on, which is a
  desk option and not the gate. The system daemon
  (`gnome-remote-desktop.service`) sends nothing on the channel before its
  redirect (spike A); what serves the clipboard at the greeter and in the
  user's session is the daemon each session runs, `gnome-remote-desktop-daemon
  --handover`, from the user unit `gnome-remote-desktop-handover.service` (on
  testhost on 2026-09-29 the process list showed the system daemon and one
  `--handover` daemon in a logged-in user's session). So the drop-in goes on
  that user unit, for every user, and should take effect for the sessions
  started after it; that the greeter's picks it up has not been tried:

  ```sh
  sudo systemctl edit --global gnome-remote-desktop-handover.service
  #   [Service]
  #   Environment=G_MESSAGES_DEBUG=all
  ```

  Then `journalctl --since <the run's start> -o cat | grep -c 'RDP.CLIPRDR'`
  counts every clipboard line grd wrote, the two complaints among them.
  grd's own debug lines are not held to this tree's rule of never logging a
  clipboard's text, and what they print was not read: look at them before they
  go anywhere, and take the drop-in off after the run. `systemctl revert` is
  not the undo: its man page (systemd 262, testhost's) says it removes drop-ins
  below `/etc/systemd/system` and `/run/systemd/system`, and documents
  `--global` only for `enable`, `disable` and `edit`. `edit --global` writes the
  drop-in to the global user directory, and `/etc/systemd/user/` on testhost had
  no `gnome-remote-desktop-handover.service.d` on 2026-09-29, so the whole of
  it is the file `edit` wrote:

  ```sh
  sudo rm /etc/systemd/user/gnome-remote-desktop-handover.service.d/override.conf
  sudo rmdir /etc/systemd/user/gnome-remote-desktop-handover.service.d
  ```

  Like the edit, which reloads nothing for `--global` (systemctl(1), `edit`),
  it takes effect for the sessions started after it: log the sessions out and
  back in. All of it changes the server and is the maintainer's to run.

## USB devices: a test device made on this computer

The `usb` check (`tools/suite/live_usb.py`, run as `live.py usb`) needs a USB
device that does something known, and no hardware: `tools/usb_gadget.py` makes
one with the kernel's dummy controller (`dummy_hcd`, a USB host and a USB
device joined inside the machine), a configfs gadget and one FunctionFS
function it answers for itself. Its docstring says what the device is and what
it answers: vendor class 0xFF, VID 0x1209 PID 0x0001 (pid.codes' test PID),
a bulk echo of each byte XOR 0x5A, an interrupt counter, three vendor requests,
and Microsoft OS descriptors naming WinUSB. Python's standard library alone;
the kernel needs `dummy_hcd`, `libcomposite` and `usb_f_fs` (Fedora's has them
as modules, and FunctionFS in configfs).

```sh
sudo python3 tools/usb_gadget.py up       # build it, its node given to you (a udev rule in /run)
sudo python3 tools/usb_gadget.py serve    # connect it and answer, until Ctrl-C or SIGTERM
python3 tools/usb_gadget.py probe         # as yourself: every answer held to its rules
sudo python3 tools/usb_gadget.py down     # take it all away, modules `up` loaded included
```

- **`serve --alter echo|counter|control`** answers that part wrong; `probe`
  then fails by it, each part by its own fault. The `usb` check starts `serve`
  itself (`--gadget`, `sudo -n` by default) and passes `--alter-usb` on as
  `--alter`, so `up` is the one step done by hand.
- **The device node is the user's** who ran `up`, through a rule in
  `/run/udev/rules.d/70-remo-usb-gadget.rules` naming this device on the dummy
  controller alone; the kernel makes the node anew at every connection and the
  rule follows it there. `lsusb` shows `1209:0001 Generic pid.codes Test PID`
  at high speed; the controller gives the endpoints their own addresses (bulk
  OUT 0x02, bulk IN 0x81, interrupt IN 0x85), which a program reads from the
  descriptors and never assumes.
- **Chrome's WebUSB without the chooser**: a new profile whose
  `Default/Preferences` holds the grant Chrome writes itself once a device is
  chosen (`profile.content_settings.exceptions.usb_chooser_data`, the origin
  exactly, `"chosen-objects"` with name, vendor-id, product-id and
  serial-number; `live_usb.webusb_grant`). `navigator.usb.getDevices()` then
  lists the device, and opening it, a vendor request, the echo and the counter
  all ran in headless Chrome 160 (2026-12-04). A pattern of any port
  (`http://localhost:*`) was not honoured.

### On a Windows guest

- **RemoteFX USB redirection is off until the policy "Do not allow supported
  Plug and Play device redirection" is Disabled** (Computer Configuration,
  Administrative Templates, Windows Components, Remote Desktop Services, Remote
  Desktop Session Host, Device and Resource Redirection; the value
  `fDisablePNPRedir` = 0 under `HKLM\SOFTWARE\Policies\Microsoft\Windows
  NT\Terminal Services`), and Remote Desktop Services read it when they start:
  restart `TermService`, which drops every RDP connection there, or the guest.
  Measured 2026-12-04 with FreeRDP 3.33.1's own client: Windows 11 and Windows 10
  open no `URBDRC` channel without it, and both with it (and `PNPDR`); Windows
  Server 2025 and 2019 without the Remote Desktop Session Host role open none
  even with it.
- **The redirected device has the client's IDs and no others.** It hangs off
  the Remote Desktop USB Hub (`TS_USB_HUB_Enumerator`), its instance ID names
  the session (`USB\VID_1209&PID_0001&REV_0100\3&...&0&TSUSB-SESSION2-...`) and
  a new one is made at each redirection, and its hardware and compatible IDs
  are exactly the ADD_DEVICE message's (MS-RDPEUSB 2.2.4.2): the hub reads no
  Microsoft OS descriptor, so no `USB\MS_COMP_WINUSB` appears unless the client
  sends it, and with FreeRDP's IDs (`USB\Class_FF&...`) the device stays without
  a driver (problem code 28). A Windows client's PnP has that compatible ID for
  such a device, which is why a client should send it.
- **WinUSB by hand**, for measuring the rest where the client does not send it:
  `tools/suite/usb_guest.ps1 -InstallWinUsb` installs winusb.inf's "WinUsb
  Device" on the device as Device Manager's "Let me pick from a list" does, and
  says so; the check counts that as a fault unless told `--winusb-by-hand`.
- **The guest's program** (`tools/suite/usb_guest.ps1`) opens the device
  through WinUSB, by the device's own interface GUID or else through the
  interface every USB device has (`GUID_DEVINTERFACE_USB_DEVICE`, which the hub
  registers), and runs the echo, the counter and the vendor requests, saying
  lengths and SHA-256 alone. It ran as SYSTEM and as the session's own user
  alike on Windows 10, through FreeRDP's client, every answer right, and found
  `serve --alter echo` (2026-12-04).
- The guest agent's command line holds 32767 characters, less than the program
  base64-encoded twice: it goes into the guest gzipped, and runs from a file.
