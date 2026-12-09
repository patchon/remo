# Measuring performance

This page shows you how to measure remo where `make check` cannot: a live
session's cost in the browser, the same on a phone, what a visit to the page
downloads, and why a picture looks soft on one computer.

Changes on a hot path also need a criterion benchmark run before and after
them, as the [development guide](../development.md#benchmarks) describes.
The other testing guides are listed in the [testing index](readme.md).

## A live session: `tools/perf_session.py`

`perf_session.py` measures the page's main thread, the decoders, the
WebAssembly pipeline and the network during a live session, for each
workload and desktop size. It builds on `browser_repro.py`'s classes, and
needs the [test server](test-server.md) with a test account.

1. It signs the test account in at the login screen, typing the password
   through the page's Keys popover so that no character is lost to the
   keyboard layout.
2. It opens a terminal through the overview's search and maximizes it with
   Alt+F10.
3. It runs its workloads, the scroll bounded by `timeout`, since a Ctrl+C
   under the flood is sometimes late.
4. It signs out at the end. A run that stops short leaves the account's
   session behind, and the next run attaches to it as it was left.

```bash
# Load the credentials
$ > set -a; . ./.env; set +a

# Measure a session at the default size, with the terminal maximized
$ > python3 tools/perf_session.py --url http://localhost:9000/ --user "$RDP_USER" \
                                  --out /tmp/perf --maximize

# The same at 4K, with the desktop following the window
$ > python3 tools/perf_session.py --url http://localhost:9000/ --user "$RDP_USER" \
                                  --out /tmp/perf-4k --maximize                  \
                                  --width 3840 --height 2160 --display "Fit to browser window"

# Add 50 ms of delay between the proxy and the server, then measure through port 3390
$ > python3 tools/netem_relay.py --listen 127.0.0.1:3390 --to 127.0.0.1:3389 --delay-ms 50
```

Through the delay, run `perf_session.py` with `--port 3390 --wait-scale 2`.

Each window of a run reports:

- frames decoded and painted, and the time to decode and show them;
- the time from a key to the wire, and to its decoded picture;
- what every WebSocket message cost the main thread;
- long tasks and animation frames;
- the CPU of each kind of Chrome process, the heaps, and a CPU profile.

### Things to know

- Headless Chrome draws with its software renderer, SwiftShader, unless told
  to use the computer's GPU, and in software every drawing cost is a
  different number: a frame's `drawImage` takes 4 ms at 1280 × 800 and
  28 ms at 4K, against 1.4 and 6 on a GPU. The harness's default
  `--chrome-flags` are `--use-angle=gl-egl --ignore-gpu-blocklist`, which use
  the computer's GPU. Check that its log says `2d_canvas` and
  `gpu_compositing` are enabled before you trust a number.
- The harness's decoder hooks go into the page and the video worker alike. A
  worker's WebCodecs interfaces only appear once its script has run, so the
  harness installs them again before the first picture.
- Pixels and screenshots come through `window.remoPixels` and
  `window.remoScreenshot`, whichever thread draws.
- A key typed by its scancode comes out as whatever the session's keyboard
  layout puts there: on a Swedish layout, `-` comes out as `+`. So the
  harness types commands with symbols through the Keys popover, and presses
  Enter as a key.
- A bounded `yes` is no scroll workload: its identical rows stop changing the
  picture once the screen is full. `seq` is.

### A device's numbers without a screenshot

Statistics in the session window can send its numbers to the proxy's log:

- **Send to the server's log**, the icon at the end of its Network heading,
  sends the pane once, as a line for each section.
- **Stream to the server's log**, beside it, sends the pane once and then a
  `stats:` line of the numbers that move every 5 seconds, for about 16
  minutes, until the proxy's 200 lines for a session are used up. The last
  line says so.

The proxy only logs them when it runs with `--log-browser-debug`:

```bash
# Read the page's lines from a proxy run as a systemd service
$ > journalctl -u remo-proxy -o cat | grep 'browser debug line'
```

### A hardware decoder against the software one

Open the page with `?decoder=prefer-hardware` (or `no-preference`), or choose
Hardware under Display's decoder setting, connect, run the same workload as
without it, press Stream, and compare the `stats:` lines: decode time,
skipped pictures, and pictures a second. The `Decoder hint` row says which
run a series of lines is from. It names what was asked for, since WebCodecs
need not honour it. A decoder that takes the configuration and shows
nothing, as macOS's VideoToolbox did, appears as pictures received and none
shown.

## On a phone

The same run works in a phone's own Chrome, with its decoders, GPU and
battery:

- `--cdp` attaches to a Chrome that is already running, and closes only the
  tab the run opened.
- `--adb` has Android's Chrome open that tab, through an intent.
- `--battery` reads the phone's battery current and voltage twice a second
  into every window.

```bash
# The phone, with USB debugging on and this computer allowed
$ > adb devices -l

# Debug over the network instead, so the phone can be unplugged and run on its battery
$ > adb -s <serial> tcpip 5555 && adb connect <phone-address>:5555
$ > W=<phone-address>:5555

# Reach the phone's Chrome on port 9222
$ > adb -s $W forward tcp:9222 localabstract:chrome_devtools_remote

# The phone's localhost:9000 goes to a development proxy on this computer's port 9124
$ > adb -s $W reverse tcp:9000 tcp:9124

# Load the credentials, and measure
$ > set -a; . ./.env; set +a
$ > python3 tools/perf_session.py --cdp 9222 --adb $W --battery                     \
                                  --url "http://localhost:9000/?decoder=prefer-hardware" \
                                  --user "$RDP_USER" --display "1920 × 1080" --idle 10   \
                                  --hover-rounds 0 --scroll 30 --maximize --out /tmp/phone

# Afterwards, turn debugging over the network off again
$ > adb -s $W usb
```

### Things to know

- Chrome must be the app in front, or Android freezes it and its DevTools
  connection stops answering. Bring it to the front with
  `adb shell am start -n com.android.chrome/com.google.android.apps.chrome.Main`.
- The screen must stay on, since a screen timeout of a minute ends the run.
  Note `settings get system screen_off_timeout` and the brightness, set them
  for the runs (a fixed brightness keeps battery runs comparable), and put
  them back afterwards.
- A battery number is only valid unplugged: on a USB cable the phone charges
  at about 0.3 A, which the harness reads as positive current, and it says so
  at the start. A window's `battery` is the mean of its samples, negative
  while draining. Compare runs taken in turn, and treat a difference within
  their own spread as no result.
- The page goes through `adb reverse` to a proxy on loopback, so its origin
  is `http://localhost:9000`, which is secure for WebCodecs, with no gateway
  sign-in. Give the development proxy the deployment's `--server-pin`, so the
  redirected sign-in goes straight through.

## What the page loads: `tools/page_load.py`

`page_load.py` measures what a visit to the page downloads, and how soon its
card takes input. It is the benchmark behind any change to what the page
loads, and needs no server and no account: just a proxy for each build you
compare, on loopback, with nothing connected through them.

```bash
# Compare two builds, three runs each, on an unthrottled, a fast 4G and a slow 4G network
$ > python3 tools/page_load.py --url before=http://127.0.0.1:9771/ \
                               --url after=http://127.0.0.1:9772/  \
                               --runs 3 --net none,fast4g,slow4g --out /tmp/load
```

- Each run is a fresh headless Chrome profile and two visits: the first, and
  a revisit with the service worker in control.
- The bytes are what a relay on loopback counted of every response, the
  workers' and the service worker's fetches included.
- The time runs from the start of navigation until the card's form can be
  submitted, with the first contentful paint and the load event beside it.
- The builds take turns within each run. A difference in bytes is a result
  at once; a difference in time within the runs' spread is none.

Its docstring describes the rest.

## Sharpness: a screenshot from the client

A picture that looks soft on one client and sharp on another is found from
that client's own pixels, since neither the server nor a headless browser
sees how that client's browser draws or its display shows the picture.
`tools/sharpness.py` writes a page with a test pattern, and compares a
screenshot of it with the pattern:

1. On the server, as the user whose session the client shows, write the
   pattern:

   ```bash
   $ > python3 tools/sharpness.py page ~/Downloads/sharpness.html
   ```

2. In that session, open `file:///home/<user>/Downloads/sharpness.html` in a
   browser. It draws one pattern pixel per device pixel, whatever the zoom.
3. On the client, with the pointer off the pattern and three seconds for the
   picture to settle, take a PNG screenshot with both magenta squares in it
   (Win+Shift+S on Windows). A JPEG's own compression spoils the comparison.
4. Compare the screenshot with the pattern:

   ```bash
   $ > python3 tools/sharpness.py analyse ~/Downloads/sharpness.html shot.png
   ```

It tells apart a scale other than 1, resampling both ways or one way only,
colour at half resolution, compression, and a colour error. Its docstring
says what each tile of the pattern isolates, and `--self-test` checks the
analyser on each cause, simulated.

It has found two causes so far, both described in
[What the server does](test-server.md#what-the-server-does): Chrome on
Windows resampling every picture sideways, since fixed, and the server
sending colour at half resolution.
