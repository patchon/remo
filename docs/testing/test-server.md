# The test server

This page describes the RDP server remo is developed and checked against,
GNOME Remote Desktop in system mode, and how to check a change against it:
with a scripted sign-in, and with the browser checks that `make check`
cannot run.

The other testing guides are listed in the [testing index](readme.md), and
`make check` itself is described in the [development guide](../development.md).

## What the server does

The test server is GNOME Remote Desktop's Remote Login, its system mode: TLS,
Network Level Authentication with CredSSP and NTLM, and the picture as H.264
over the graphics pipeline. Each of the points below took a round of
debugging to understand.

### It hands every new connection over

- About 2.5 s after the first session is ready, the server sends a Server
  Redirection PDU (MS-RDPBCGR 2.2.13.1): the system daemon hands the client
  over to the daemon of the session it is going to.
- Its flags are `0x0001c016`: 24 bytes of load-balancing information, a
  one-time 16-character user name, a 34-byte UTF-16 password, a redirection
  GUID, the target's certificate, and no target address. So the client
  connects again to the same host and port, with the routing token in its
  X.224 Connection Request.
- A client that ignores the redirect sees a black screen, and is closed after
  about 60 s.
- The handover is why a first screen takes about 3.6 s, and why a scripted
  check should wait about 8 s, not 3, before judging it.

### It measures the network first

It runs network auto-detection on the MCS message channel before licensing
(`remo-core/src/protocol/autodetect.rs`).

### Its picture is H.264 in a padded surface

- The video is H.264 High profile 4.2 (`avc1.64082A`), a full frame each
  time, drawn into a surface padded to a multiple of 64 that is not shown
  (id 1), and copied to the shown surface (id 0) with SurfaceToSurface. Every
  copy measured is a copy to the same place.
- The stream's parameter set gives its pixels a shape that is not square: a
  1280-wide surface decodes with a `displayWidth` of 1331. Draw at the
  frame's `visibleRect`, never at its display size, or the picture and the
  pointer drift apart by about 50 px at the right edge.
- The shape is the visible picture's against the padded surface's:
  (visible width × padded height) / (visible height × padded width), so
  832/800 for 1280 × 800, and 1.0031 for 2486 × 1398.
- Drawing at the visible size is not enough in Chrome on Windows, which
  resampled each picture through its display size and blurred every vertical
  edge. The page draws each frame remade with square pixels.

### It sends colour at half resolution

The server sends AVC420 alone, so colour reaches the page at half resolution,
whatever the page does. It accepts AVC444 in its capabilities, but its NVIDIA
path only encodes AVC420 (`grd_hwaccel_nvidia_avc420_encode_bgrx_frame`), and
AVC444's two views come from its Vulkan path, which a server encoding with
NVIDIA does not take. So combining AVC444's second view in the page would
change nothing here.

### It plays sound on its own speaker

Agreeing on sound makes the server turn on the computer's default output, so
a test server whose default output is a real speaker plays to it.

### What it offers, and what it ignores

- On dynamic channels it offers `Microsoft::Windows::RDS::Graphics`,
  `Microsoft::Windows::RDS::DisplayControl`, `Microsoft::Windows::RDS::Input`,
  `Microsoft::Windows::RDS::Telemetry`, `AUDIO_PLAYBACK_DVC` and
  `RDCamera_Device_Enumerator`.
- It offers display control without a `CS_MONITOR` block, and takes a new
  layout in about 100 ms (`MaxNumMonitors=16`, an area of up to 2^30 square
  pixels).
- Its input capability's `inputFlags` are `0x013D`, so input goes fast-path.
- Its NTLM CHALLENGE flags are `0x60888235`, with no
  `NTLMSSP_NEGOTIATE_VERSION`.
- It ignores the graphics pipeline's `queueDepth`
  ([acknowledge an RDPGFX frame when it has been decoded](../design/2026-09-23-frame-acks.md)).

## Credentials

- The system credential, set with
  `sudo grdctl --system rdp set-credentials <user> <password>`, belongs to
  GNOME Remote Desktop, not to an account on the computer. A name with no
  account behind it signs in, and follows the redirect.
- It only reaches the login screen. Signing in to a desktop there takes a
  real account, so make a test account with no sudo rather than use your
  own.
- The server only reads a changed credential after
  `sudo systemctl restart gnome-remote-desktop.service`.

Keep the credentials in a file called `.env` at the repository's root, which
git ignores:

```bash
# .env: the system credential, and the test account's
RDP_USER=<the system credential's user name>
RDP_PASSWORD=<its password>
RDP_TEST_USER=<the test account>
RDP_TEST_PASSWORD=<its password>
```

```bash
# Keep the file readable by you alone
$ > chmod 600 .env

# Load the credentials into the shell, before a check
$ > set -a; . ./.env; set +a
```

## Pointing the clients at it

For a server on the same computer:

```bash
# A self-signed certificate for the proxy's HTTPS, into remo-proxy/certs/
$ > make cert

# Build the proxy, and install it into ~/.cargo/bin
$ > make install

# Serve HTTPS on port 9000, allowing the server on this computer, trusted by its pin
$ > ~/.cargo/bin/remo-proxy --listen 0.0.0.0:9000                \
                            --allow-cidr 127.0.0.1/32:3389       \
                            --server-pin 'sha256//AbC...='       \
                            --tls-cert remo-proxy/certs/cert.pem \
                            --tls-key remo-proxy/certs/key.pem
```

- `--allow` only reaches public addresses, so the computer itself needs
  `--allow-cidr`.
- The proxy fails closed: started with only `--listen`, it runs and refuses
  every connection, which is intended.
- The server's certificate is self-signed, marked as a certificate authority
  and has no `subjectAltName`, so no check against certificate authorities
  accepts it (`CaUsedAsEndEntity`). Both clients trust it by its pin: the
  browser through the proxy's `--server-pin`, and the live checks through
  `RDP_SERVER_PIN`.
- The pin is in the error a client gives when it refuses the server without
  one: in the page's Logs (the Details button in the box under the card), or
  in the live check's failure. The installation guide shows how to
  [read it from the certificate](../install.md#get-the-servers-pin).
- To fetch the certificate without root on the server, send an X.224
  Connection Request asking for TLS, and read the certificate from the
  handshake. The server presents the same key in both sessions of its
  handover.
- `--insecure-server-tls` works too, but is not needed. It tells the browser
  to check the handshake signature alone, and the page warns of it in its
  Logs.

## A scripted sign-in

`make check` proves the sign-in against core's scripted server, which checks
the message integrity code the way the server's own library does, but only a
real server says whether a sign-in works. `make live_login` runs one: an
ignored test (`remo-live/tests/live_login.rs`) that signs in, follows the
redirect, signs in again, and waits for the first thing the session draws.

```bash
# Load the credentials
$ > set -a; . ./.env; set +a

# Sign in to the server on this computer
$ > RDP_HOST=127.0.0.1 RDP_PORT=3389 RDP_SERVER_PIN='sha256//AbC...=' make live_login
```

- It takes about 4 s against GNOME Remote Desktop. Run it after anything
  that touches the connection sequence.
- With `RUST_LOG=debug` it traces the whole sign-in and the first screen,
  with no display needed.
- `LIVE_LOGIN_STAY_SECS` keeps the session that many seconds after its first
  picture, and fails if the server ends it meanwhile.

A Windows Remote Desktop Session Host asks the client for a licence
([the design](../design/2026-12-28-remote-desktop-licensing.md)), and two more
variables are for one:

| Variable | What it is |
|---|---|
| `RDP_LICENSE_DEVICE` | The hardware ID to ask with, 32 hexadecimal digits. Use the same one each time: the licence server gives each new ID a licence of its own. Without it the sign-in ends when the server asks. |
| `RDP_LICENSE_FILE` | Where to keep the licence the server issues, and to read it from the next time. Without it none is kept. |

The page's own check is in
[checking Remote Desktop licences](licences.md).

### When a sign-in fails, read the server's side

```bash
# Why the server refused a sign-in
$ > sudo journalctl -u gnome-remote-desktop.service
```

The client only ever sees `0xc000006d`, which the server returns both for a
wrong credential and for a message it found altered. Starting from the
client's log means doubting the password when the cause may be a message's
layout; the server's journal says which it was.

## Checking a browser change

`make check` cannot see the page, so check a change to `static/` against the
live server. On the computer that runs the server, everything can stay on
loopback, since `http://localhost` is a secure origin and WebCodecs works
there without a certificate:

```bash
# Rebuild the proxy, with the changed page built into it
$ > make proxy

# Stop a proxy that is already running
$ > pgrep -x remo-proxy | xargs -r kill

# Start the new one in the background, logging to /tmp/proxy.log
$ > (setsid nohup ./target/release/remo-proxy --listen 127.0.0.1:9000         \
                                              --allow-cidr 127.0.0.1/32:3389  \
                                              --insecure-server-tls >/tmp/proxy.log 2>&1 &)

# Load the credentials
$ > set -a; . ./.env; set +a

# Sign in with the headless harness, and wait 8 s for the first screen
$ > python3 tools/browser_repro.py --url "http://localhost:9000/?log=debug"      \
                                   --host 127.0.0.1 --port 3389 --user "$RDP_USER" \
                                   --out /tmp/shots wait:8 status
```

> [!WARNING]
> Stop the proxy with `pgrep -x`, never with `pkill -f`, whose pattern also
> matches the shell running it.

### The harness

#### It needs Google Chrome

Fedora's Chromium will not do: only Chrome has H.264 in WebCodecs. Headless
Chrome decodes in software, so a bug in a hardware decoder needs real
hardware. One such bug, a decoder that accepts every chunk and shows nothing,
with no error, is why the page asks for software decoding by default.

#### The page's form is its interface

It fills fields by their element ids, drives `window.toggleConnect()` and
reads `#status`, so those must stay as they are. It picks a Display choice by
its option's value, and stops without connecting where the page has that
choice switched off.

#### Its rules and its copies of the page's strings are tested

`python3 -m doctest tools/browser_repro.py` checks them, and `make check`
runs it (`make test_tools`). The harness itself needs Chrome and the server,
so a change to the card or to the clipboard's words is still checked here,
with a headless run.

#### Its log goes beside the page's

What it did goes out at INFO, and with `--verbose` every DevTools call, wait
and page load at DEBUG, each line as `<seconds> harness: <text>`, on standard
output and in `OUT/console.log` beside the page's lines. `perf_session.py`
and `netem_relay.py` take `--verbose` too.

#### It can be scripted

Its `Cdp` and `Page` classes can be imported to script anything else, such as
`page.evaluate(...)` or `Page.call("Page.captureScreenshot", …)`, with no new
dependency. `--capture DIR` saves the H.264 stream and each frame's size, for
`ffprobe`.

### Things to watch for

#### The page is built into the binary

Restarting a running proxy after editing `static/` serves the old page:
`make proxy` has to rebuild it, and an old proxy still holding the port makes
the new one exit without a word. Check what is served:

```bash
# Count the lines of the served page that hold something you just added
$ > curl -s http://localhost:9000/ | grep -c '<something new>'
```

#### Measure off the pixels

Scan a screenshot with Pillow rather than looking at the layout or the
interface:

- A desktop that is merely larger and one that is properly scaled look
  alike, and differ by exactly 2 in their elements' size.
- Two evenly spaced boxes can look uneven because of the text's leading.
- `formatBytes` shows one decimal, so a change of 50 KiB is invisible inside
  "1.1 MiB".

#### High-DPI can be tested headless

`Emulation.setDeviceMetricsOverride` with `deviceScaleFactor: 2` gives the
page a `devicePixelRatio` of 2, and behaves exactly as a real Retina display
does. The harness's `--device-scale-factor` sets it. Try 1.1 too, a ratio at
which rounding the wrong way shows.

#### The size a session asks for

The size is core's, rounded to the nearest device pixel, with the page's own
rules on top ([one monitor and "two monitors in this window" onto core's geometry](../design/2026-10-02-page-geometry-onto-core.md)). With
`?log=debug` the console shows it twice: `[client] login asks for WxH at
desktop scale N%` at the sign-in (only when there is a scale, so not at a
ratio of 1), and `[client] requesting a WxH desktop …` for every resize after
it. Check W and H against the rule, not against the canvas's box:

1. The page hands the wasm's `desktop_pixels` the size in CSS pixels (the
   stage, `innerWidth` by `innerHeight`, for Fit; the choice's own numbers
   for a fixed size) and `devicePixelRatio` as the number it reads.
2. Core takes the ratio as the nearest fraction with a denominator up to
   1000, and rounds each side to the nearest device pixel.
3. The page holds each side to between 640 × 480 and 8192 × 8192, and rounds
   it down to an even number.

So 1280 × 800 at a ratio of 1.1 asks for 1408 × 880, a Fit stage of 1265 CSS
pixels at 1.1 is 1391.5 device pixels and asks for 1392, and at a ratio of 1
every size is its CSS size. A Fit canvas can then be up to half a device
pixel wider than the stage.

#### The canvas's box

`#rdp-canvas`'s `style.width` is `canvas.width` divided by the ratio the
desktop on it was asked at, as core's `window_extent` computes it, and never
rounded: 1126 pixels at 1.1 are `1023.6363636363636px`, and 1408 are
`1280px`. At a ratio of 1 the style is empty, and the canvas shows at its own
size.

- Check `getBoundingClientRect().width * devicePixelRatio` against
  `canvas.width`, and the same for the heights: they are equal to within
  1/64 of a CSS pixel at every ratio, which means one desktop pixel per
  device pixel.
- A window resize with Fit stretches the canvas to the stage until the server
  answers.
- A stage that asks for the desktop already there sends no request, and the
  canvas is back at its own size once the 300 ms wait has passed.
- A request no resize answers, such as at the server's login screen, which
  opens no display control, puts the canvas back when its five seconds have
  passed.

#### Pressing Connect twice

The Connect button stays enabled while an attempt signs in, and an attempt
the page has moved on from keeps delivering until its socket closes. Every
attempt goes through `connectAttempts` (`static/input.mjs`), which drops the
callbacks of an attempt a newer one, or a Disconnect, has replaced. To check
it:

1. With `?log=debug`, choose `1024 × 768` and press Connect, then choose
   `1280 × 800` and press Connect again before the first says Connected.
2. A second press by hand comes too late: a sign-in on loopback answers in
   about 200 ms, and a press after that disconnects instead. Make both
   presses from inside the page, the second in a `setTimeout` of a few tens
   of milliseconds, and record the status it saw: it has to read
   `Connecting…`, or the check checked nothing.
3. The session must come up at the second size in Statistics and in the
   canvas's pixels, the console must show no line from the page reading
   `desktop resized to` the first size, and the picture must keep changing
   for a minute with Statistics' pictures rising.

Those sizes are what the session asks for at a ratio of 1, or with
**Use full resolution** off. With it on, a Display choice is the size the
desktop looks like, so at a ratio of 2 the page asks for 2048 × 1536 and
2560 × 1600. Use the numbers for the case you are in: at 2 the plain ones
never appear, so a check against them passes whatever happens.

A first attempt that fails after the second is up is not set up by this
check; `input.test.mjs` covers it with a fake `connect()`.

#### Two monitors in this window

Pick it with the harness's `--display "Two monitors in this window"` and
`?log=debug`. `--width` and `--height` size Chrome's window (their values
plus 40 by 120), so they decide the stage and both halves of it: a `--width`
under about 1240 is a stage under 1280 CSS pixels, where at a ratio of 1 each
half is raised to 640 and the canvas is wider than the window from the start.

Each half is the stage's device width halved and rounded down to even, within
640 and 8192, with Fit's height for the stage, the left one the primary at
(0, 0) and the right one beside it. Check:

- The sign-in asks for two monitors. The wasm logs `[wasm] desktop resized to WxH,
  2 monitors`, W twice a half, and `onResize` is given two parts,
  `{x: 0, y: 0}` and `{x: W/2, y: 0}`. After the server's redirect
  (`Redirects 1` in Statistics) the same line and parts come again, so the
  layout survived the redirect. The status line stays empty.
- Both surfaces decode, and are drawn in their halves. After the redirect,
  `H.264 decoder for surface N configured as avc1.…` appears for two
  different N, Statistics' Video section has a row for each surface, every
  pixel of both halves is painted, and a screenshot shows the login screen's
  dialog on the left half.
- On the session bar, Desktop size shows `Two monitors in this window` and
  cannot be changed, and the density switch is off with the same reason.
  Narrow the window: no resize is asked for, the canvas keeps its size, and
  the stage scrolls to both outer edges.
- At `deviceScaleFactor: 2`, each half is half the stage's device width,
  both monitors carry a 200% scale, and the canvas shows at about the stage's
  CSS size.

What this check cannot show:

- The second stream's acknowledgements. The server paces each monitor by
  its own, and at the login screen only the primary's picture changes, so a
  lost acknowledgement on the other freezes nothing visible.
  `input.test.mjs`'s fake decoders cover them, and a desktop where both
  monitors change shows them live.
- The seam between the halves. Where the server pads a surface's width, the left surface's
  extra columns could land on the right monitor, and only the clip to each
  monitor keeps them off. The clip is core's `picture_clip`, and its tests in
  `remo-core/src/display/monitors.rs` hold it.
- The pointer on the right half. Nothing at the login screen reacts to
  it. The pointer is core's, through `OneCanvas.pointer`, so it maps the
  right half as it maps the left.

#### A frozen tab is not a hidden one

`Page.setWebLifecycleState` with `frozen` makes Chrome close the page's
WebSocket, so the session ends, which is the browser's doing. A hidden tab is
another tab in front: `Target.createTarget` and `Target.activateTarget`, then
check that `document.visibilityState` reads `hidden`.

#### Reading the page's state

The page keeps its state to itself, so what a callback such as `onResize` was
given is read with a logpoint: `Debugger.setBreakpointByUrl` on its first
statement, with a `condition` of `console.log(...), false`, which logs and
never pauses. Set it before `Page.navigate`, so the sign-in's calls are seen
too.
