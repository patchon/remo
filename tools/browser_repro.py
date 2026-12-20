#!/usr/bin/env python3
"""Drive the browser client in headless Chrome and record what it shows.

The page is loaded from a running remo-proxy, the connection form is filled
from the command line and the ACTIONs are replayed against the canvas while
every console line is written to OUT/console.log. Chrome is driven over the
DevTools protocol on --remote-debugging-pipe, so no extra Python packages are
needed; Google Chrome (not Fedora's chromium) is required for H.264.

    RDP_PASSWORD=... tools/browser_repro.py --user user \\
        wait:2 shot:idle move:640,400 watch:2000 click:640,400 wait:1 shot:after

Actions (canvas pixel coordinates):
  wait:S            sleep S seconds
  shot:NAME         save the canvas as OUT/NAME.png
  pageshot:NAME     save the whole page as OUT/NAME.png: the loading view,
                    the session bar, the card (a Connect that fails
                    leaves OUT/failed.png the same way)
  move:X,Y          move the pointer to X,Y
  down:X,Y[,B]      press button B (left, right, middle; default left) at X,Y
  up:X,Y[,B]        release it
  click:X,Y[,B]     press and release
  key:CODE          press and release a key by DOM code (Enter, Escape, KeyA)
  type:TEXT         type letters, digits and spaces as key events
  watch:MS          sample the canvas every ~16 ms for MS ms and print, per
                    sample, the elapsed ms, the share of black pixels and the
                    bounding box of the black area (catches a flicker)
  latency:X,Y       move the pointer onto (X,Y) and time how long until the
                    pixels there change: the input -> visible-change latency
  status            print the page's status line
  longtasks         print every task of 50 ms or more the page's main thread
                    has run since it loaded (Long Tasks API): when each began
                    and how long it held the thread, and their sum
  stats             print the session window's Statistics, a line a section
                    (counts and sizes, as the page shows them)
  size:CHOICE       pick CHOICE in the session window's Desktop size list,
                    as a press on its row does ('size:1920 \u00d7 1080')
  sizes             print that list: each choice, the one running marked,
                    and the line under a choice asked for or kept
  cursor:NAME       print the cursor the page shows over the desktop and
                    save its images, the remote pointer's own pixels, as
                    OUT/NAME-0.png (and NAME-1.png, the server's own size)
  bar               print the bar's sound and clipboard markers: each one's
                    name, and whether it is marked as flowing
  password          type the run's password into the remote desktop, for a
                    server that takes none at the login and shows its own
                    sign-in screen (xrdp); never printed
  drop:PATH[,X,Y]   drop the local file PATH on the desktop at X,Y (its
                    middle without them), as a drag from a file manager
                    ends: the page offers it to the remote clipboard and
                    pastes it there (needs --clipboard); a PATH with a
                    comma cannot be named

With --perf DIR the whole decode pipeline is timed (decode->present latency,
queue depth, black frames, first paint) and a PERF SUMMARY is printed. Run it on
a Mac with --headed so Chrome uses the VideoToolbox hardware decoder, which is
where the lag and the black rectangles actually happen:

    scp TESTHOST:<checkout>/tools/browser_repro.py /tmp/rdp_repro.py
    RDP_PASSWORD=... python3 /tmp/rdp_repro.py --user testuser --headed \\
        --url 'https://TESTHOST_IP:9000/?log=debug' --out /tmp/rdpperf --perf /tmp/rdpperf \\
        wait:6 latency:640,300 wait:1 latency:640,400 watch:4000

With --expect-refusal the run checks that the page refuses "Use all screens"
instead of connecting, which is what it must do in headless Chrome (one screen):
the option must be switched off with a reason in its text, and the run exits 0
once #status reads "Use all screens: " and that reason, non-zero on Connected,
on any other ending, and without pressing Connect when the option is on.

    RDP_PASSWORD=... tools/browser_repro.py --user user \\
        --display 'Use all screens' --expect-refusal

With --clipboard DIRECTION the card shares the clipboard that way before
Connect (--clipboard-controls and --clipboard-auto set the rest of its
settings). Without --clipboard-controls the page first loads a connection
saved as one from before that setting, with no clipboardControls, which the
card then reads as strip, the default (the profile's two keys are put back
once the page has read them). Once Connected the run checks the clipboard's list in
docs/design/2026-09-28-clipboard.md ("Desk checks", "Automated, headless on
testhost"): that connect() was given the card's settings, read back from the
session bar and the session window's Statistics; and, given --clipboard-field X,Y (canvas
pixels of a text field on the remote: the greeter's "Not listed?" at the login
screen), that a marker put on this browser's clipboard is pasted into the
field through the page's paste event, copied back with the copy chord and read
back from this browser's clipboard equal, then the same with a marker of
control characters, read back as the connection's mode leaves it. --mac makes
the page run as on macOS (navigator.platform MacIntel), so the chords are
Cmd+V and Cmd+C, which the page sends as Ctrl+V and Ctrl+C. The markers are
made for the run and nothing prints them: a check says equal, or how many
characters came back and which controls are missing. At the greeter nothing
is ever submitted.

    RDP_PASSWORD=... tools/browser_repro.py --user "$RDP_USER" \\
        --url 'http://localhost:9101/?log=debug' --host 127.0.0.1 \\
        --clipboard both --clipboard-field 640,470 wait:8

The harness's own lines go through `logging` (`harness_log.py`): what it did
at INFO, and with --verbose every DevTools call, wait and page load at DEBUG,
each `<seconds> harness: <text>` on stdout and in OUT/console.log beside the
page's lines.

The rules that need no browser, and the harness's copies of the page's strings
for Use all screens and the clipboard, are tested by `python3 -m doctest
tools/browser_repro.py`, which `make check` runs as `make test_tools` (since
2026-10-29); run it by hand after changing this file or those strings.
"""

import argparse
import base64
import contextlib
import json
import logging
import os
import queue
import re
import shutil
import socket
import struct
import subprocess
import sys
import threading
import time
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harness_log  # beside this file, found through the path above

log = logging.getLogger(__name__)

CONNECT_TIMEOUT = 60

# Every browser a tool starts is started with this (the maintainer's ask of
# 2026-11-24: a sound check's tone came out of the speakers of the computer the
# checks run on). No check listens to the speakers: the sound is read off what
# the page hands the browser (the hook on AudioBufferSourceNode.start, the
# page's own counts). Chrome's --mute-audio keeps the page's audio running and
# sends the device silence, measured that day off the stream's own monitor:
# peak 0 with it, the tone without.
MUTE_AUDIO = "--mute-audio"


class Cdp:
    """Minimal DevTools protocol client over Chrome's --remote-debugging-pipe."""

    def __init__(self, argv, stderr):
        to_chrome_r, to_chrome_w = os.pipe()
        from_chrome_r, from_chrome_w = os.pipe()
        # Chrome reads fd 3 and writes fd 4; let the shell do the renumbering.
        shell = f'exec "$@" 3<&{to_chrome_r} 4>&{from_chrome_w}'
        self.proc = subprocess.Popen(
            ["bash", "-c", shell, "bash", *argv],
            pass_fds=(to_chrome_r, from_chrome_w),
            stdin=subprocess.DEVNULL,
            stdout=stderr,
            stderr=stderr,
        )
        os.close(to_chrome_r)
        os.close(from_chrome_w)
        self.out = os.fdopen(to_chrome_w, "wb", buffering=0)
        self.inp = os.fdopen(from_chrome_r, "rb", buffering=0)
        self.next_id = 1
        self.pending = {}
        self.events = queue.Queue()
        self.lock = threading.Lock()
        threading.Thread(target=self._reader, daemon=True).start()

    def _reader(self):
        buf = b""
        while True:
            chunk = self.inp.read(1 << 16)
            if not chunk:
                self.events.put(None)
                return
            buf += chunk
            while b"\0" in buf:
                raw, buf = buf.split(b"\0", 1)
                msg = json.loads(raw)
                if "id" in msg:
                    with self.lock:
                        slot = self.pending.pop(msg["id"], None)
                    if slot:
                        slot[1] = msg
                        slot[0].set()
                else:
                    self.events.put(msg)

    def call(self, method, params=None, session=None, timeout=60):
        with self.lock:
            mid = self.next_id
            self.next_id += 1
            slot = [threading.Event(), None]
            self.pending[mid] = slot
        msg = {"id": mid, "method": method, "params": params or {}}
        if session:
            msg["sessionId"] = session
        # The method alone: the parameters carry what the page is told, a
        # password among them.
        log.debug("cdp %s", method)
        self.out.write(json.dumps(msg).encode() + b"\0")
        if not slot[0].wait(timeout):
            raise TimeoutError(method)
        resp = slot[1]
        if "error" in resp:
            raise RuntimeError("{}: {}".format(method, resp["error"]))
        return resp.get("result", {})

    def close(self):
        # Chrome may be gone already: a refused call, a closed pipe or no
        # answer in time are all the same end here.
        with contextlib.suppress(OSError, RuntimeError, TimeoutError):
            self.call("Browser.close", timeout=5)
        try:
            self.proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def devtools_active_port(path):
    """The port Chrome wrote on the first line of its profile's
    DevToolsActivePort, for --remote-debugging-port=0; raises until it has."""
    with open(path) as f:
        port = int(f.readline().strip())
    if not 0 < port < 65536:
        raise ValueError(f"DevToolsActivePort names port {port}")
    return port


class WsCdp:
    """DevTools client over a WebSocket, for attaching to a Chrome started with
    --remote-debugging-port. Used for headed runs (a Mac needs a visible window
    in the GUI session to use the VideoToolbox hardware decoder), where the
    fd-inherited pipe transport cannot reach the browser. Same interface as Cdp."""

    def __init__(self, port, proc=None):
        self.proc = proc
        info = json.loads(
            urllib.request.urlopen(
                f"http://127.0.0.1:{port}/json/version", timeout=5
            ).read()
        )
        ws_url = info[
            "webSocketDebuggerUrl"
        ]  # ws://127.0.0.1:PORT/devtools/browser/<id>
        rest = ws_url[len("ws://") :]
        hostport, _, path = rest.partition("/")
        host, _, p = hostport.partition(":")
        self.sock = socket.create_connection(
            (host, int(p or port)), timeout=10
        )
        self._rbuf = b""
        key = base64.b64encode(os.urandom(16)).decode()
        self.sock.sendall(
            (
                f"GET /{path} HTTP/1.1\r\nHost: {host}:{p or port}\r\nUpgrade: websocket\r\n"
                f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
            ).encode()
        )
        self._recv_until(b"\r\n\r\n")  # skip the 101 response headers
        # The connect's timeout must not outlive the handshake: left on the
        # socket, the reader thread died at the first ten quiet seconds (a
        # phone's Chrome at an idle login screen sends nothing), and every
        # call after it timed out. Each call keeps its own deadline.
        self.sock.settimeout(None)
        self.next_id = 1
        self.pending = {}
        self.events = queue.Queue()
        self.lock = threading.Lock()
        self.send_lock = threading.Lock()
        threading.Thread(target=self._reader, daemon=True).start()

    def _recv_until(self, marker):
        while marker not in self._rbuf:
            chunk = self.sock.recv(4096)
            if not chunk:
                break
            self._rbuf += chunk
        i = self._rbuf.index(marker) + len(marker)
        self._rbuf = self._rbuf[i:]

    def _recv_exact(self, n):
        while len(self._rbuf) < n:
            chunk = self.sock.recv(65536)
            if not chunk:
                return None
            self._rbuf += chunk
        out, self._rbuf = self._rbuf[:n], self._rbuf[n:]
        return out

    def _ws_send(self, opcode, data):
        n = len(data)
        header = bytearray([0x80 | opcode])
        if n < 126:
            header.append(0x80 | n)
        elif n < 65536:
            header.append(0x80 | 126)
            header += struct.pack(">H", n)
        else:
            header.append(0x80 | 127)
            header += struct.pack(">Q", n)
        mask = os.urandom(4)
        header += mask
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(data))
        with self.send_lock:
            self.sock.sendall(bytes(header) + masked)

    def _reader(self):
        frame = b""
        try:
            while True:
                h = self._recv_exact(2)
                if not h:
                    break
                fin = h[0] & 0x80
                opcode = h[0] & 0x0F
                length = h[1] & 0x7F
                if length == 126:
                    length = struct.unpack(">H", self._recv_exact(2))[0]
                elif length == 127:
                    length = struct.unpack(">Q", self._recv_exact(8))[0]
                payload = self._recv_exact(length) if length else b""
                if payload is None:
                    break
                if opcode == 0x8:  # close
                    break
                if opcode == 0x9:  # ping -> pong
                    self._ws_send(0xA, payload)
                    continue
                if opcode in (0x1, 0x0):  # text or continuation
                    frame += payload
                    if fin:
                        msg = json.loads(frame)
                        frame = b""
                        if "id" in msg:
                            with self.lock:
                                slot = self.pending.pop(msg["id"], None)
                            if slot:
                                slot[1] = msg
                                slot[0].set()
                        else:
                            self.events.put(msg)
        finally:
            self.events.put(None)

    def call(self, method, params=None, session=None, timeout=60):
        with self.lock:
            mid = self.next_id
            self.next_id += 1
            slot = [threading.Event(), None]
            self.pending[mid] = slot
        msg = {"id": mid, "method": method, "params": params or {}}
        if session:
            msg["sessionId"] = session
        log.debug("cdp %s", method)
        self._ws_send(0x1, json.dumps(msg).encode())
        if not slot[0].wait(timeout):
            raise TimeoutError(method)
        resp = slot[1]
        if "error" in resp:
            raise RuntimeError("{}: {}".format(method, resp["error"]))
        return resp.get("result", {})

    def close(self, browser=True):
        """Close the connection, and the browser with it unless `browser` is
        False: a browser the harness attached to and did not start, a
        phone's Chrome, is a person's, and stays open."""
        if browser:
            with contextlib.suppress(OSError, RuntimeError, TimeoutError):
                self.call("Browser.close", timeout=5)
        with contextlib.suppress(OSError):
            self.sock.close()
        if self.proc:
            with contextlib.suppress(subprocess.TimeoutExpired):
                self.proc.wait(timeout=5)


def remote_value(obj):
    if "value" in obj:
        v = obj["value"]
        return v if isinstance(v, str) else json.dumps(v)
    return obj.get("description", obj.get("type", "?"))


def device_metrics(scale):
    """Emulation.setDeviceMetricsOverride's parameters for
    --device-scale-factor: the window's own size (a width and height of 0
    leave them alone) at `scale` device pixels per CSS px, which the page
    reads as devicePixelRatio, so a headless run can show the page a High-DPI
    display or a zoom without one at the desk.

    >>> device_metrics(1.25)
    {'width': 0, 'height': 0, 'deviceScaleFactor': 1.25, 'mobile': False}
    >>> device_metrics(2)['deviceScaleFactor']
    2.0
    >>> device_metrics(0)
    Traceback (most recent call last):
    ...
    ValueError: --device-scale-factor must be above 0, not 0
    """
    scale = float(scale)
    if not scale > 0:
        raise ValueError(
            f"--device-scale-factor must be above 0, not {scale:g}"
        )
    return {
        "width": 0,
        "height": 0,
        "deviceScaleFactor": scale,
        "mobile": False,
    }


class Page:
    def __init__(self, cdp, console_path, target=None):
        self.cdp = cdp
        # Held for the page's life and closed with the process: every line of
        # the run goes into it, the page's own and the harness's.
        self.console = open(console_path, "w", buffering=1)  # noqa: SIM115
        harness_log.add_console(self.console)
        self.loaded = threading.Event()
        # A tab of its own, attached to alone: attached to a browser a person
        # uses (a phone's Chrome over adb), the harness touches no other tab.
        # `target` is one the caller opened, where the browser opens none
        # for the protocol (Android's Chrome: "Could not create a Tab").
        self.target = (
            target
            or cdp.call("Target.createTarget", {"url": "about:blank"})[
                "targetId"
            ]
        )
        self.session = cdp.call(
            "Target.attachToTarget", {"targetId": self.target, "flatten": True}
        )["sessionId"]
        threading.Thread(target=self._pump, daemon=True).start()
        for domain in ("Runtime", "Log", "Page"):
            self.call(domain + ".enable")

    def call(self, method, params=None, timeout=60):
        return self.cdp.call(method, params, self.session, timeout)

    def stamp(self):
        """The run's clock, as the harness lines carry it (`harness_log.stamp`)."""
        return harness_log.stamp()

    def note(self, line):
        """One line of what the harness did, at INFO: on stdout and in the console log."""
        log.info("%s", line)

    def _pump(self):
        while True:
            msg = self.cdp.events.get()
            if msg is None:
                return
            method = msg.get("method")
            p = msg.get("params", {})
            line = None
            if method == "Runtime.consoleAPICalled":
                line = "console.{} {}".format(
                    p["type"],
                    " ".join(remote_value(a) for a in p.get("args", [])),
                )
            elif method == "Runtime.exceptionThrown":
                d = p["exceptionDetails"]
                line = "exception {} {}".format(
                    d.get("text", ""),
                    d.get("exception", {}).get("description", ""),
                )
            elif method == "Log.entryAdded":
                e = p["entry"]
                line = "log.{} {}".format(e["level"], e["text"])
            elif method == "Page.loadEventFired":
                self.loaded.set()
                log.debug("event Page.loadEventFired")
            if line is not None:
                self.console.write(f"{self.stamp()} {line}\n")

    def evaluate(
        self, expression, await_promise=False, timeout=60, user_gesture=False
    ):
        params = {
            "expression": expression,
            "returnByValue": True,
            "awaitPromise": await_promise,
        }
        if user_gesture:
            # As if a click came first: the page's own clipboard calls need
            # transient activation, and so do the harness's.
            params["userGesture"] = True
        r = self.call("Runtime.evaluate", params, timeout=timeout)
        if "exceptionDetails" in r:
            d = r["exceptionDetails"]
            raise RuntimeError(
                "page: {} {}".format(
                    d.get("text", ""),
                    d.get("exception", {}).get("description", ""),
                )
            )
        return r["result"].get("value")

    def navigate(self, url):
        log.debug("navigate %s", url)
        self.loaded.clear()
        self.call("Page.navigate", {"url": url})
        if not self.loaded.wait(30):
            raise TimeoutError("page load")

    def status(self):
        return self.evaluate("document.getElementById('status').textContent")

    def canvas_rect(self):
        return self.evaluate(
            "(r => ({x: r.x, y: r.y, w: r.width, h: r.height}))"
            "(document.getElementById('rdp-canvas').getBoundingClientRect())"
        )

    def canvas_size(self):
        return self.evaluate(
            "(c => ({w: c.width, h: c.height}))(document.getElementById('rdp-canvas'))"
        )


# Injected before Connect so the very first frame is captured. Wraps the two
# VideoDecoder methods the page uses: `configure` (records the codec string and
# declared size) and `decode` (records each chunk's type, size and first 160
# bytes, enough to read the NAL unit types and parse the SPS offline). The full
# Annex B bytes are kept so the stream can be written out and run through
# ffprobe.
CAPTURE_HOOK = r"""
(() => {
  if (window.__cap) return 'already';
  const cap = { configs: [], frames: [], errors: [], stream: [] };
  window.__cap = cap;
  const origConfigure = VideoDecoder.prototype.configure;
  VideoDecoder.prototype.configure = function(cfg) {
    cap.configs.push({ codec: cfg.codec, w: cfg.codedWidth, h: cfg.codedHeight,
                       hasDescription: !!cfg.description, t: Math.round(performance.now()) });
    return origConfigure.call(this, cfg);
  };
  const origDecode = VideoDecoder.prototype.decode;
  VideoDecoder.prototype.decode = function(chunk) {
    try {
      const buf = new Uint8Array(chunk.byteLength);
      chunk.copyTo(buf);
      cap.frames.push({ type: chunk.type, ts: chunk.timestamp, len: chunk.byteLength,
                        head: Array.from(buf.subarray(0, 160)) });
      cap.stream.push(Array.from(buf));
    } catch (e) { cap.errors.push('copyTo: ' + e); }
    return origDecode.call(this, chunk);
  };
  return 'installed';
})()
"""


def inject_capture(page):
    result = page.evaluate(CAPTURE_HOOK)
    page.note(f"capture hook: {result}")


def dump_capture(page, out_dir):
    os.makedirs(out_dir, exist_ok=True)
    meta = page.evaluate(
        "JSON.stringify({configs: window.__cap.configs, errors: window.__cap.errors, "
        "frames: window.__cap.frames, count: window.__cap.stream.length})"
    )
    with open(os.path.join(out_dir, "frames.json"), "w") as f:
        f.write(meta)
    parsed = json.loads(meta)
    n = parsed["count"]
    # Pull the raw stream out in slices to avoid one giant returnByValue.
    raw = bytearray()
    i = 0
    while i < n:
        b64 = page.evaluate(
            # noqa: UP031  # JS, whose braces an f-string would need doubled
            "(() => { const s = window.__cap.stream.slice(%d, %d);"
            " let bytes = []; for (const f of s) bytes = bytes.concat(f);"
            " const u = new Uint8Array(bytes); let bin = '';"
            " for (let k = 0; k < u.length; k++) bin += String.fromCharCode(u[k]);"
            " return btoa(bin); })()" % (i, i + 20)
        )
        raw.extend(base64.b64decode(b64))
        i += 20
    with open(os.path.join(out_dir, "stream.h264"), "wb") as f:
        f.write(raw)
    _ = struct
    types = {}
    for fr in parsed["frames"]:
        types[fr["type"]] = types.get(fr["type"], 0) + 1
    page.note(
        f"capture: {len(parsed['frames'])} frames ({types}), {len(raw)} bytes, "
        f"configs={parsed['configs']} errors={len(parsed['errors'])} -> {out_dir}"
    )


# Injected before Connect. Instruments the decode pipeline so the lag can be
# measured instead of guessed: every decode() records the queue depth, every
# decoded frame records its decode->present latency and whether it came out
# black (a 32x32 sample), and every drawImage of a VideoFrame is timestamped.
# Runs the same on software (headless testhost) and hardware (a Mac) decoders,
# so the numbers can be compared between the two.
PERF_HOOK = r"""
(() => {
  if (window.__perf) return 'already';
  const P = { t0: performance.now(), decodes: [], outputs: [], draws: [], bitmaps: [], marks: [] };
  window.__perf = P;
  const now = () => Math.round((performance.now() - P.t0) * 10) / 10;
  window.__perfMark = (label) => P.marks.push({ t: now(), ev: label });
  const probe = document.createElement('canvas'); probe.width = 32; probe.height = 32;
  const pctx = probe.getContext('2d', { willReadFrequently: true });
  let inProbe = false;
  const blackness = (frame) => {
    inProbe = true;
    try {
      pctx.drawImage(frame, 0, 0, 32, 32);
      const d = pctx.getImageData(0, 0, 32, 32).data;
      let black = 0;
      for (let i = 0; i < d.length; i += 4)
        if (d[i] < 10 && d[i + 1] < 10 && d[i + 2] < 10) black++;
      return Math.round(black / 10.24) / 100;
    } catch (e) { return -1; } finally { inProbe = false; }
  };
  const Orig = window.VideoDecoder;
  if (Orig) {
    const dec = Orig.prototype.decode;
    Orig.prototype.decode = function (chunk) {
      P.decodes.push({ t: now(), ts: chunk.timestamp, type: chunk.type,
                       bytes: chunk.byteLength, q: this.decodeQueueSize });
      return dec.call(this, chunk);
    };
    const conf = Orig.prototype.configure;
    Orig.prototype.configure = function (c) {
      P.marks.push({ t: now(), ev: 'configure ' + c.codec }); return conf.call(this, c);
    };
    const Wrapped = function (init) {
      const orig = init.output;
      const d = new Orig(Object.assign({}, init, {
        output(frame) {
          const vr = frame.visibleRect || {};
          P.outputs.push({ t: now(), ts: frame.timestamp, w: frame.displayWidth,
                           h: frame.displayHeight, cw: frame.codedWidth, ch: frame.codedHeight,
                           vw: vr.width, vh: vr.height, q: d.decodeQueueSize, black: blackness(frame) });
          orig(frame);
        }
      }));
      return d;
    };
    Wrapped.isConfigSupported = Orig.isConfigSupported.bind(Orig);
    window.VideoDecoder = Wrapped;
  }
  const draw = CanvasRenderingContext2D.prototype.drawImage;
  const VF = window.VideoFrame;
  CanvasRenderingContext2D.prototype.drawImage = function (img) {
    if (VF && img instanceof VF && !inProbe)
      P.draws.push({ t: now(), dw: arguments[3], dh: arguments[4] });
    return draw.apply(this, arguments);
  };
  // The page draws server bitmaps (incl. surface-to-surface copies) with
  // putImageData; a mostly-black one over live content is the flicker.
  const pid = CanvasRenderingContext2D.prototype.putImageData;
  CanvasRenderingContext2D.prototype.putImageData = function (img) {
    try {
      const d = img.data; let black = 0; const total = d.length / 4;
      for (let i = 0; i < d.length; i += 4)
        if (d[i] < 10 && d[i + 1] < 10 && d[i + 2] < 10) black++;
      P.bitmaps.push({ t: now(), w: img.width, h: img.height, black: Math.round(black / total * 100) / 100 });
    } catch (e) { /* ignore */ }
    return pid.apply(this, arguments);
  };
  return 'installed';
})()
"""


def inject_perf(page):
    page.note(f"perf hook: {page.evaluate(PERF_HOOK)}")


def perf_mark(page, label):
    page.evaluate(
        f"window.__perfMark && window.__perfMark({json.dumps(label)})"
    )


def _stat(xs):
    if not xs:
        return "n/a"
    xs = sorted(xs)

    def pick(f):
        return xs[min(len(xs) - 1, int(len(xs) * f))]

    return f"min {xs[0]:.0f}  median {pick(0.5):.0f}  p90 {pick(0.9):.0f}  max {xs[-1]:.0f} ms"


def dump_perf(page, out_dir):
    os.makedirs(out_dir, exist_ok=True)
    data = json.loads(
        page.evaluate(
            "window.__perf ? JSON.stringify({decodes: __perf.decodes, outputs: __perf.outputs,"
            " draws: __perf.draws, bitmaps: __perf.bitmaps, marks: __perf.marks}) : 'null'"
        )
    )
    if not data:
        page.note("perf: no data (hook not installed?)")
        return
    with open(os.path.join(out_dir, "perf.json"), "w") as f:
        json.dump(data, f)
    dec, out, draws, marks = (
        data["decodes"],
        data["outputs"],
        data["draws"],
        data["marks"],
    )
    out_t = {o["ts"]: o["t"] for o in out}
    lat = [out_t[d["ts"]] - d["t"] for d in dec if d["ts"] in out_t]
    gaps = [out[i + 1]["t"] - out[i]["t"] for i in range(len(out) - 1)]
    black = [o for o in out if o.get("black", 0) >= 0.5]
    lines = ["marks:"]
    for m in marks:
        lines.append("    {:8.1f} ms  {}".format(m["t"], m["ev"]))
    lines += [
        f"frames: {len(dec)} submitted, {len(out)} decoded, {len(draws)} painted",
        "first paint: %s ms after page load"
        % (("{:.0f}".format(draws[0]["t"])) if draws else "never"),
        f"decode -> present latency: {_stat(lat)}",
        f"decode queue depth: max {max([d['q'] for d in dec] + [0])}  (climbing = the decoder is the bottleneck -> lag grows)",
        f"gap between presented frames: {_stat(gaps)}",
        f"black frames from the decoder: {len(black)} of {len(out)} (>=50% black; hardware-decode corruption)",
        f"server bitmaps drawn: {len(data.get('bitmaps', []))}, of which mostly black: {len([b for b in data.get('bitmaps', []) if b.get('black', 0) >= 0.5])} (surface-to-surface flicker)",
    ]
    summary = "\n".join(lines)
    with open(os.path.join(out_dir, "perf.txt"), "w") as f:
        f.write(summary + "\n")
    page.note("PERF SUMMARY\n" + summary)


# Reads the Display control for pick_display: what is chosen now and each
# option's value, text and whether it is disabled. Reading it whole and
# deciding in Python keeps the rule where `python3 -m doctest` can test it
# without a browser.
DISPLAY_CONTROL_JS = r"""
(() => {
  const s = document.getElementById('display');
  if (!s) return null;
  return {
    value: s.value,
    options: Array.from(s.options).map(o => ({
      value: o.value, text: o.textContent, disabled: o.disabled, title: o.title,
    })),
  };
})()
"""


def pick_display(control, want):
    """The Display choice to select for `want`, as `(value, note, off)`:
    `value` is what to set the control to, or None to leave it as it is,
    `note` says which for the log, and `off` is None unless the page has
    that option switched off, and then the reason its text gives in
    parentheses after the choice (allScreensChoice in static/store.mjs),
    or its whole text where it gives none. `control` is
    DISPLAY_CONTROL_JS's answer.

    >>> def option(value, text=None, disabled=False, title=''):
    ...     return {'value': value, 'text': text or value, 'disabled': disabled, 'title': title}
    >>> control = {'value': '1280 × 800', 'options': [
    ...     option('1024 × 768'), option('1280 × 800'), option('Two monitors in this window'),
    ...     option('Use all screens', 'Use all screens (needs a second screen)', True,
    ...            'this page cannot use all screens here: needs a second screen')]}
    >>> pick_display(control, 'Two monitors in this window')
    ('Two monitors in this window', 'Two monitors in this window', None)

    A choice is its option's value, which the page keeps whatever the
    option reads. The text of an option that is off carries the reason
    (allScreensChoice in static/store.mjs), so the text is no name for it;
    the note gives it, and the title, for the log:

    >>> value, note, off = pick_display(control, 'Use all screens')
    >>> value, off
    ('Use all screens', 'needs a second screen')
    >>> print(note)
    Use all screens, off on the page: Use all screens (needs a second screen) -- this page cannot use all screens here: needs a second screen
    >>> pick_display(control, 'Use all screens (needs a second screen)')
    (None, 'kept 1280 × 800', None)

    An option that is off without a reason in its text gives its text:

    >>> pick_display({'value': '1280 × 800', 'options': [option('1600 × 900', disabled=True)]},
    ...              '1600 × 900')[2]
    '1600 × 900'

    A choice the page does not offer leaves the one it had, and says so:

    >>> pick_display(control, '1600 × 900')
    (None, 'kept 1280 × 800', None)
    >>> pick_display(None, '1280 × 800')
    (None, 'no display control on the page', None)
    """
    if not control:
        return None, "no display control on the page", None
    for option in control.get("options", []):
        if option.get("value") != want:
            continue
        if not option.get("disabled"):
            return want, want, None
        text = option.get("text") or ""
        note = f"{want}, off on the page: {text}"
        if option.get("title"):
            note += " -- {}".format(option["title"])
        lead = want + " ("
        reason = (
            text[len(lead) : -1]
            if text.startswith(lead) and text.endswith(")")
            else text
        )
        return want, note, reason
    return None, "kept {}".format(control.get("value")), None


# The Display choice that puts a session on every screen, and how every
# message it writes to #status starts (ALL_SCREENS in static/store.mjs,
# ALL_SCREENS_PREFIX in static/input.mjs; item 5 of
# docs/design/2026-09-25-browser-multi-monitor.md, "The flow").
ALL_SCREENS = "Use all screens"
ALL_SCREENS_PREFIX = ALL_SCREENS + ": "


def connect_outcome(status, refusal=None):
    """What #status says about a Connect the harness pressed: True when
    the run got what it came for, False when it cannot, None while the
    attempt is still going. A run comes for a session, or, given
    `refusal`, for the page refusing Use all screens for that reason.

    >>> connect_outcome('Connected')
    True
    >>> connect_outcome('Connection failed: login refused'), connect_outcome('Disconnected')
    (False, False)
    >>> connect_outcome('Connecting…') is None, connect_outcome('') is None
    (True, True)

    Every message Use all screens writes to #status starts with
    ALL_SCREENS_PREFIX, and each ends that press of Connect without a
    session: a refusal, or the permission prompt, after which the flow
    stops and asks for Connect again. What it says once its windows are
    open goes to the session bar, not #status (item 5, "The flow"). A
    press from the harness has no user activation, since Runtime.evaluate
    gives none without its userGesture, so one of those messages is how
    the attempt ends. Where the tab stays an ordinary window, the default
    on macOS, Connect's own step is window.open, which a popup blocker
    refuses without activation (HTML 7.3.1.7, the rules for choosing a
    navigable; item 6, docs/design/2026-09-28-use-all-screens-window.md,
    "Connect in the window mode"):

    >>> connect_outcome('Use all screens: the browser blocked the second window')
    False

    Where the tab goes fullscreen too, the default elsewhere, its
    requestFullscreen comes first and is refused (item 5, "Failures before
    the session is live"):

    >>> connect_outcome('Use all screens: the browser refused fullscreen: TypeError')
    False

    Given `refusal`, the page refusing for that reason is the success, and
    a session, or an attempt that ended any other way, is the failure:

    >>> connect_outcome('Use all screens: needs a second screen', 'needs a second screen')
    True
    >>> (connect_outcome('Connected', 'needs a second screen'),
    ...  connect_outcome('Connection failed: x', 'needs a second screen'))
    (False, False)
    >>> connect_outcome('Connecting…', 'needs a second screen') is None
    True

    The prefix alone is not that refusal. A page that offered the choice
    ends a pressed Connect with a message of its own, the prompt's, the
    blocked window's or the refused fullscreen's, and none says why it
    cannot run:

    >>> connect_outcome('Use all screens: the browser blocked the second window',
    ...                 'needs a second screen')
    False
    >>> connect_outcome('Use all screens: the browser refused fullscreen: TypeError',
    ...                 'needs a second screen')
    False
    >>> connect_outcome("Use all screens: allow window management in the browser's prompt",
    ...                 'needs a second screen')
    False
    >>> connect_outcome('Use all screens: needs a second screening', 'needs a second screen')
    False

    Advice may follow the reason after a semicolon, as the reset does after
    a denied grant (withResetAdvice in static/input.mjs):

    >>> connect_outcome("Use all screens: blocked in this site's settings; to allow it, reset it",
    ...                 "blocked in this site's settings")
    True
    """
    if status.startswith(ALL_SCREENS_PREFIX):
        if refusal is None:
            return False
        said = status[len(ALL_SCREENS_PREFIX) :]
        return said == refusal or said.startswith(refusal + "; ")
    if status == "Connected":
        return refusal is None
    if status.startswith(("Connection failed", "Disconnected")):
        return False
    return None


def card_target(user, host, port):
    """The card's Connect to for a connection, as the page writes one
    (connectionAddress in static/store.mjs), so that its input event finds a
    saved entry for the same server: the default port left out, an IPv6
    address in brackets.

    >>> card_target('testuser', 'testhost', 3389)
    'testuser@testhost'
    >>> card_target('testuser', 'testhost', 3390)
    'testuser@testhost:3390'
    >>> card_target('', '127.0.0.1', 3389)
    '127.0.0.1'
    >>> card_target('u', 'fe80::1', 3389), card_target('u', 'fe80::1', 3390)
    ('u@[fe80::1]', 'u@[fe80::1]:3390')
    """
    address = f"[{host}]" if ":" in host else host
    return (
        (user + "@" if user else "")
        + address
        + ("" if port == DEFAULT_RDP_PORT else f":{port}")
    )


# DEFAULT_PORT in static/store.mjs: the port connectionAddress leaves out.
DEFAULT_RDP_PORT = 3389

# Typed as a person types it: the value, then the field's input event, which
# chooses the saved entry it names or none, as the page does for typing
# (`targetEl`'s input listener). Without it the page keeps the entry it
# remembered chosen, and the clipboard settings set next are saved there.
TYPE_TARGET_JS = (
    "((value) => { const field = document.getElementById('target');"
    " field.value = value; field.dispatchEvent(new Event('input')); })(%s)"
)


def connect(page, args, password):
    # Wait for the page before touching the form. The module restores what the
    # browser remembers (remo.prefs, the last-used connection) as part of
    # its startup, so fields written before that finishes are overwritten by
    # it -- on a fresh profile, with empty ones, and the connect then stops at
    # "Enter a host to connect to". window.toggleConnect is assigned after the
    # module's `await init()`, so it is the signal that startup is done; it is
    # also what has to exist before the click below.
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if page.evaluate("typeof window.toggleConnect === 'function'"):
            break
        time.sleep(0.1)
    else:
        page.note("page never became ready (toggleConnect undefined)")
        return False

    # The card's one Connect to field (user@host:port, since 2026-10-19's
    # one-field card), then the fields read as they stand at Connect.
    page.evaluate(
        TYPE_TARGET_JS
        % json.dumps(card_target(args.user, args.host, args.port))
    )
    fields = {
        "domain": args.domain,
        "pass": password,
    }
    for key, value in fields.items():
        page.evaluate(
            f"document.getElementById({json.dumps(key)}).value = {json.dumps(value)}"
        )
    # The clipboard's settings, over whatever the connection the page
    # remembered says: shared the way --clipboard asks, or off.
    if getattr(args, "clipboard", None) is not None:
        share = args.clipboard != "off"
        limit = getattr(args, "clipboard_limit", None)
        page.evaluate(
            CARD_CLIPBOARD_JS
            % (
                json.dumps(share),
                json.dumps(args.clipboard if share else "both"),
                json.dumps(args.clipboard_controls),
                json.dumps(bool(args.clipboard_auto)),
                json.dumps(None if limit is None else str(limit)),
            )
        )
    # Play remote audio, the card's switch, for a session with sound.
    if getattr(args, "audio", False):
        page.evaluate(
            "(() => { const el = document.getElementById('audio'); el.checked = true; "
            "el.dispatchEvent(new Event('change')); })()"
        )
    # The desktop size is a select of fixed choices, so --width/--height pick
    # an option rather than typing a number; a pair the page does not offer
    # leaves the default in place and says so. --display names any choice by
    # its option's value, which is the choice's own name however the option
    # reads, the ones that are not a size included ("Fit to browser window",
    # "Two monitors in this window", "Use all screens"), and wins over the
    # pair: the pair's default, 1280 x 800, is itself a choice, so it would
    # otherwise replace whatever was meant.
    want = args.display or f"{args.width} \u00d7 {args.height}"
    expect_refusal = getattr(args, "expect_refusal", False)
    value, picked, off = pick_display(page.evaluate(DISPLAY_CONTROL_JS), want)
    page.note(f"display: {picked}")
    if off is not None and not expect_refusal:
        # The page switches a choice off where it cannot run (Use all
        # screens in a browser or on a desk without what it needs), and its
        # Connect would refuse it; nothing reaches the proxy either way.
        page.note(f"not connecting: the page has {want} switched off")
        return False
    if value is None and expect_refusal:
        # The page's default instead would be a session, not a refusal.
        page.note(
            f"not connecting: --expect-refusal needs the page to offer {want}"
        )
        return False
    if off is None and expect_refusal:
        # The check is that the page tells, before Connect, that the choice
        # cannot run here, and that Connect refuses it for that reason. Where
        # it offers the choice there is no reason to hold Connect to, and
        # the harness's press would end at a step that needs a person: the
        # permission prompt, on a profile without the grant (the harness
        # keeps its profile under --out, so a grant outlives a run), and
        # once granted the second window's open where the tab stays a
        # window, the default on macOS, or the tab's fullscreen where it
        # goes fullscreen too, the default elsewhere (connect_outcome).
        page.note(
            f"not connecting: --expect-refusal needs the page to have {want} switched off,"
            " and it offers it"
        )
        return False
    if value is not None:
        # The select's value setter takes a disabled option too (HTML, the
        # select element's value IDL attribute), which --expect-refusal needs.
        page.evaluate(
            f"document.getElementById('display').value = {json.dumps(value)}"
        )
    page.evaluate("window.toggleConnect()")
    page.note("connect pressed")
    last = None
    deadline = time.monotonic() + CONNECT_TIMEOUT
    while time.monotonic() < deadline:
        status = page.status()
        if status != last:
            page.note(f"status: {status}")
            last = status
        outcome = connect_outcome(status, off if expect_refusal else None)
        if outcome is not None:
            if expect_refusal and outcome:
                page.note("as expected: #status gives the option's reason")
            elif expect_refusal:
                page.note(
                    f'not as expected: #status does not give the option\'s reason, "{off}"'
                )
            return outcome
        time.sleep(0.2)
    if expect_refusal:
        page.note(
            f'timed out waiting for #status to read "{ALL_SCREENS_PREFIX}{off}"'
        )
    else:
        page.note("timed out waiting for Connected")
    return False


# connect() against a page that is only a script, so what the harness presses
# is checked without Chrome: `python3 -m doctest tools/browser_repro.py`.
# `page_strings` holds the harness's copies of the page's strings to the
# page's own, which the scripted page cannot: static/store.mjs and
# static/input.mjs, read from this checkout.
__test__ = {
    "page_strings": r"""
>>> import pathlib, re
>>> static = pathlib.Path(__file__).resolve().parent.parent / 'static'
>>> def const(name, file):
...     text = (static / file).read_text(encoding='utf-8')
...     return re.search(r"export const %s = '([^']*)';" % name, text).group(1)
>>> const('ALL_SCREENS', 'store.mjs') == ALL_SCREENS
True
>>> const('ALL_SCREENS_PREFIX', 'input.mjs') == ALL_SCREENS_PREFIX
True

The clipboard's: Statistics' words for each direction (DIRECTION_NAMES in
store.mjs), the bar's marker for each (clipboardMarkerText in input.mjs),
and the spellings the card's selects take. The marker's words name no mode
and no control characters: kept control characters are its icon's warning
colour alone (clipboardMarkerIcon's warn, which the page sets as
data-keep), and automatic mode is Statistics' Mode alone.

>>> store = (static / 'store.mjs').read_text(encoding='utf-8')
>>> names = dict(re.findall(r"\[CLIPBOARD_(BOTH|TO_REMOTE|TO_LOCAL), '([^']*)'\]", store))
>>> {k.lower().replace('_', '-'): v for k, v in names.items()} == DIRECTION_WORDS
True
>>> page_input = (static / 'input.mjs').read_text(encoding='utf-8')
>>> marker_text = re.search(r"export function clipboardMarkerText\([^)]*\) \{(.*?)\n\}", page_input, re.S).group(1)
>>> sorted(re.findall(r"return '([^']*)';", marker_text)) == sorted(
...     list(DIRECTION_MARKERS.values()) + [NO_CLIPBOARD_MARKER, CLIPBOARD_NOT_STARTED_MARKER])
True
>>> page = (static / 'index.html').read_text(encoding='utf-8')
>>> 'clipboardMarkerEl.dataset.keep = String(icon.warn);' in page
True

The card's one field, Connect to, which the page reads at Connect and whose
input event chooses the saved entry it names:

>>> "<input id=\"target\"" in page or 'id="target"' in page
True
>>> "targetEl.addEventListener('input'" in page and 'parseTarget(targetEl.value)' in page
True
>>> spelled = dict(re.findall(r"export const (CLIPBOARD_BOTH|CLIPBOARD_TO_REMOTE|CLIPBOARD_TO_LOCAL|CONTROLS_[A-Z_]+) = '([^']*)';", page_input))
>>> sorted(spelled.values()) == sorted(CLIPBOARD_DIRECTIONS[1:] + CLIPBOARD_CONTROLS)
True
""",
    "connect": r"""
>>> import types
>>> class ScriptedPage:
...     def __init__(self, control, statuses=()):
...         self.control, self.statuses, self.pressed, self.typed = control, list(statuses), False, []
...     def evaluate(self, js, **_):
...         if js == DISPLAY_CONTROL_JS:
...             return self.control
...         typing = TYPE_TARGET_JS.split('%s')[0]
...         if js.startswith(typing):
...             self.typed.append(json.loads(js[len(typing):-1]))
...         if js == 'window.toggleConnect()':
...             self.pressed = True
...         elif js.startswith("document.getElementById('display').value = "):
...             print('chose ' + js.split(' = ', 1)[1])
...         return True
...     def status(self):
...         return self.statuses.pop(0) if len(self.statuses) > 1 else self.statuses[0]
...     def note(self, line):
...         print(line)
>>> def run(display, **flags):
...     return types.SimpleNamespace(host='h', port=3389, domain='', user='u', width=1280,
...                                  height=800, display=display, **flags)
>>> def control(*options):
...     return {'value': '1280 × 800', 'options': [
...         {'value': v, 'text': t, 'disabled': off, 'title': ''} for v, t, off in options]}

A choice the page offers is chosen by its value, and Connect is pressed:

>>> page = ScriptedPage(control(('Two monitors in this window', 'Two monitors in this window', False)),
...                     ['Connecting…', 'Connected'])
>>> connect(page, run('Two monitors in this window'), 'pw')
display: Two monitors in this window
chose "Two monitors in this window"
connect pressed
status: Connecting…
status: Connected
True

The card's one Connect to field is typed as the page writes a connection
(card_target), the field's input event choosing a saved entry for it:

>>> page.typed
['u@h']

One it has switched off ends the run before Connect:

>>> page = ScriptedPage(control(('Use all screens', 'Use all screens (needs a second screen)', True)),
...                     ['Connected'])
>>> connect(page, run('Use all screens'), 'pw')
display: Use all screens, off on the page: Use all screens (needs a second screen)
not connecting: the page has Use all screens switched off
False
>>> page.pressed
False

With --expect-refusal a switched-off choice is chosen all the same and
Connect pressed, and the page refusing it for the reason the option gave
is the run's success:

>>> off = ('Use all screens', 'Use all screens (needs a second screen)', True)
>>> page = ScriptedPage(control(off), ['Connecting…', 'Use all screens: needs a second screen'])
>>> connect(page, run('Use all screens', expect_refusal=True), 'pw')
display: Use all screens, off on the page: Use all screens (needs a second screen)
chose "Use all screens"
connect pressed
status: Connecting…
status: Use all screens: needs a second screen
as expected: #status gives the option's reason
True

A refusal for another reason is a failure, as is a session:

>>> page = ScriptedPage(control(off), ['Connecting…',
...                     "Use all screens: allow window management in the browser's prompt"])
>>> connect(page, run('Use all screens', expect_refusal=True), 'pw')
display: Use all screens, off on the page: Use all screens (needs a second screen)
chose "Use all screens"
connect pressed
status: Connecting…
status: Use all screens: allow window management in the browser's prompt
not as expected: #status does not give the option's reason, "needs a second screen"
False
>>> page = ScriptedPage(control(off), ['Connecting…', 'Connected'])
>>> connect(page, run('Use all screens', expect_refusal=True), 'pw')
display: Use all screens, off on the page: Use all screens (needs a second screen)
chose "Use all screens"
connect pressed
status: Connecting…
status: Connected
not as expected: #status does not give the option's reason, "needs a second screen"
False

A page that offers the choice is not pressed. Its Connect would try the
windows, and a press from the harness would end at the permission prompt
on a profile without the grant, and with it at the popup blocker, or in
the fullscreen choice at a refusal of the tab's fullscreen, each of which
needs a person: a message with the prefix that says nothing about whether
the page can tell it cannot run here.

>>> page = ScriptedPage(control(('Use all screens', 'Use all screens', False)),
...                     ['Connecting…', 'Use all screens: the browser refused fullscreen: TypeError'])
>>> connect(page, run('Use all screens', expect_refusal=True), 'pw')
display: Use all screens
not connecting: --expect-refusal needs the page to have Use all screens switched off, and it offers it
False
>>> page.pressed
False

And a page that does not offer the choice is not pressed at all, since
its Connect would open a session of another kind:

>>> page = ScriptedPage(control(('1280 × 800', '1280 × 800', False)), ['Connected'])
>>> connect(page, run('Use all screens', expect_refusal=True), 'pw')
display: kept 1280 × 800
not connecting: --expect-refusal needs the page to offer Use all screens
False
>>> page.pressed
False
""",
}


BUTTONS = {"left": 1, "right": 2, "middle": 4}

KEY_CODES = {
    "Enter": ("Enter", 13),
    "Escape": ("Escape", 27),
    "Tab": ("Tab", 9),
    "Backspace": ("Backspace", 8),
    "Space": (" ", 32),
    "ArrowUp": ("ArrowUp", 38),
    "ArrowDown": ("ArrowDown", 40),
    "ArrowLeft": ("ArrowLeft", 37),
    "ArrowRight": ("ArrowRight", 39),
}


def key_event(
    page, kind, code, key, vk, text=None, modifiers=0, commands=None
):
    params = {
        "type": kind,
        "code": code,
        "key": key,
        "windowsVirtualKeyCode": vk,
        "nativeVirtualKeyCode": vk,
    }
    if text is not None and kind == "keyDown":
        params["text"] = text
    if modifiers:
        params["modifiers"] = modifiers
    if commands:
        params["commands"] = commands
    page.call("Input.dispatchKeyEvent", params)


def press_key(page, code):
    if code in KEY_CODES:
        key, vk = KEY_CODES[code]
    elif code.startswith("Key") and len(code) == 4:
        key, vk = code[3].lower(), ord(code[3])
    elif code.startswith("Digit") and len(code) == 6:
        key, vk = code[5], ord(code[5])
    else:
        raise ValueError(f"unsupported key code {code}")
    key_event(page, "keyDown", code, key, vk, key if len(key) == 1 else None)
    key_event(page, "keyUp", code, key, vk)


def type_text(page, text):
    for ch in text:
        if ch == " ":
            press_key(page, "Space")
        elif ch.isdigit():
            press_key(page, "Digit" + ch)
        elif ch.isalpha() and ch.isascii():
            if ch.isupper():
                # Every event made while Shift is down says so (its
                # `modifiers`, Shift's 8), as a keyboard's do: the page lets
                # go of a modifier an event says is up (docs/design/
                # 2026-12-18-a-modifier-the-browser-never-let-go.md), and
                # without the flag it let go of Shift before each capital, so
                # a sign-in typed its password in lower case (2026-12-20).
                key_event(
                    page, "keyDown", "ShiftLeft", "Shift", 16, modifiers=8
                )
                key_event(page, "keyDown", "Key" + ch, ch, ord(ch), ch, 8)
                key_event(page, "keyUp", "Key" + ch, ch, ord(ch), modifiers=8)
                key_event(page, "keyUp", "ShiftLeft", "Shift", 16)
            else:
                press_key(page, "Key" + ch.upper())
        else:
            raise ValueError(f"cannot type {ch!r}")
        time.sleep(0.03)


# The canvas's pixels are read through the page's own hook, remoPixels,
# which answers wherever the picture is drawn: the video worker that owns
# the canvas's surface leaves it no context to read (docs/design/
# 2026-10-29-video-worker.md).
WATCH_JS = """
(async () => {
  const c = document.getElementById('rdp-canvas');
  const out = [];
  const t0 = performance.now();
  while (true) {
    const d = await window.remoPixels(0, 0, c.width, c.height);
    let black = 0, minx = c.width, miny = c.height, maxx = -1, maxy = -1;
    for (let y = 0; y < c.height; y += 2) {
      for (let x = 0; x < c.width; x += 2) {
        const i = (y * c.width + x) * 4;
        if (d[i] < 8 && d[i + 1] < 8 && d[i + 2] < 8) {
          black++;
          if (x < minx) minx = x; if (x > maxx) maxx = x;
          if (y < miny) miny = y; if (y > maxy) maxy = y;
        }
      }
    }
    const total = Math.ceil(c.width / 2) * Math.ceil(c.height / 2);
    out.push([Math.round(performance.now() - t0), +(black / total).toFixed(4),
              maxx < 0 ? null : [minx, miny, maxx - minx + 2, maxy - miny + 2]]);
    if (performance.now() - t0 >= %d) return out;
    await new Promise((r) => setTimeout(r, 16));
  }
})()
"""


# Every long task since the page loaded: the Long Tasks API reports a task of
# 50 ms or more, and `buffered` hands over the ones from before the observer
# was made, so the action can be given at any point of a run.
LONG_TASKS_JS = """
new Promise((resolve) => {
  const found = [];
  const observer = new PerformanceObserver((list) => {
    for (const e of list.getEntries()) found.push([Math.round(e.startTime), Math.round(e.duration)]);
  });
  observer.observe({ type: 'longtask', buffered: true });
  setTimeout(() => { observer.disconnect(); resolve(found); }, 100);
})
"""


def long_task_lines(tasks):
    """The page's long tasks as lines: each one's start and length in ms, then
    how many there were, their sum and the longest.

    >>> long_task_lines([[1200, 85], [1300, 51]])
    ['long task at 1200 ms: 85 ms', 'long task at 1300 ms: 51 ms', 'long tasks: 2, 136 ms in all, the longest 85 ms']
    >>> long_task_lines([])
    ['long tasks: none of 50 ms or more']
    """
    if not tasks:
        return ["long tasks: none of 50 ms or more"]
    lines = [
        f"long task at {start} ms: {length} ms" for start, length in tasks
    ]
    lengths = [length for _, length in tasks]
    lines.append(
        f"long tasks: {len(tasks)}, {sum(lengths)} ms in all, the longest {max(lengths)} ms"
    )
    return lines


# The session window's Statistics as data: window.remoStatistics(), the
# sections the pane draws (docs/design/2026-10-29-one-log.md, step 3).
STATISTICS_JS = "typeof window.remoStatistics === 'function' ? window.remoStatistics() : []"


def statistics_lines(groups):
    """Statistics as lines, one a section: its title, then each row.

    >>> statistics_lines([{'title': 'Video', 'rows': [{'key': 'Codec', 'value': 'AVC420'},
    ...                                               {'key': 'Pictures shown', 'value': '12'}]}])
    ['stats Video: Codec=AVC420; Pictures shown=12']
    >>> statistics_lines([])
    ['stats: the page gave none']
    """
    if not groups:
        return ["stats: the page gave none"]
    return [
        "stats {}: {}".format(
            g.get("title"),
            "; ".join(
                "{}={}".format(r.get("key"), r.get("value"))
                for r in g.get("rows", [])
            ),
        )
        for g in groups
    ]


# The session window's Desktop size list as it is drawn: each choice shown,
# whether it is the one checked (the size running), and the note at its row's
# end, as its whole sentence, with the note's kind
# (docs/design/2026-11-16-what-a-server-has-started.md, 2). A choice's row is
# a label; the More space row under Fit's is not one
# (docs/design/2026-12-14-more-space-on-a-computer.md, 9).
SIZES_JS = """
Array.from(document.querySelectorAll('#sizeChoices > label.prow')).filter((row) => !row.hidden).map((row) => {
  const radio = row.querySelector('input[type="radio"]');
  const note = row.querySelector('.rownote');
  const shown = note && !note.hidden;
  return { value: radio.value, checked: radio.checked, line: shown ? note.title : '',
           kind: shown && note.dataset.kind ? note.dataset.kind : '' };
})
"""


def pick_size_js(choice):
    """The script that picks `choice` in the Desktop size list as a press on
    its radio does, answering whether the list has it.

    >>> 'r.value === "1280 x 800"' in pick_size_js('1280 x 800')
    True
    """
    return (
        "(() => { const radio = Array.from(document.querySelectorAll('#sizeChoices input[type=\"radio\"]'))"
        ".find((r) => r.value === "
        + json.dumps(choice)
        + "); if (!radio || radio.disabled) return false;"
        " radio.click(); return true; })()"
    )


def size_lines(rows):
    """The Desktop size list as lines: a choice a line, the one checked
    marked, with the note at its row's end and that note's kind.

    >>> size_lines([{'value': '1280 x 800', 'checked': True, 'line': '', 'kind': ''},
    ...             {'value': '1920 x 1080', 'checked': False,
    ...              'line': 'The remote desktop kept its size', 'kind': 'kept'}])
    ['size * 1280 x 800', 'size   1920 x 1080: The remote desktop kept its size (kept)']
    >>> size_lines([])
    ['size: the page shows no list']
    """
    if not rows:
        return ["size: the page shows no list"]
    return [
        "size {} {}{}".format(
            "*" if r.get("checked") else " ",
            r.get("value"),
            ": {} ({})".format(r.get("line"), r.get("kind"))
            if r.get("line")
            else "",
        )
        for r in rows
    ]


# The bar's two markers as a screen reader has them: each one's name, and
# whether it is marked as flowing
# (docs/design/2026-10-22-one-grammar-markers.md).
BAR_JS = """
['audioMarker', 'clipboardMarker'].map((id) => {
  const el = document.getElementById(id);
  return el ? { id, label: el.getAttribute('aria-label') || '', live: el.dataset.live || '', hidden: el.hidden } : null;
}).filter(Boolean)
"""


def bar_lines(markers):
    """The bar's markers as lines: the name, whether it flows, whether it is
    on the bar.

    >>> bar_lines([{'id': 'clipboardMarker', 'label': 'Clipboard not started', 'live': 'false', 'hidden': True}])
    ['bar clipboardMarker: Clipboard not started (live false, off the bar)']
    >>> bar_lines([{'id': 'audioMarker', 'label': 'Audio on', 'live': 'true', 'hidden': False}])
    ['bar audioMarker: Audio on (live true, on the bar)']
    """
    return [
        "bar {}: {} (live {}, {} the bar)".format(
            m.get("id"),
            m.get("label"),
            m.get("live"),
            "off" if m.get("hidden") else "on",
        )
        for m in markers
    ]


# The cursor the page shows over the desktop: the canvas's CSS cursor, whose
# images are the remote pointer's own pixels as data URLs (the plain one
# and, on a high-resolution screen, the server's own beside it).
CURSOR_JS = "getComputedStyle(document.getElementById('rdp-canvas')).cursor"


def cursor_images(css):
    """The images a CSS cursor value names as data URLs, in order, each as
    `(media type, base64 text)`; none for a keyword cursor.

    >>> cursor_images('url("data:image/png;base64,AAAA") 3 4, default')
    [('image/png', 'AAAA')]
    >>> cursor_images('image-set(url("data:image/png;base64,AAAA") 1x, url("data:image/png;base64,BBBB") 2x) 3 4, default')
    [('image/png', 'AAAA'), ('image/png', 'BBBB')]
    >>> cursor_images('default')
    []
    """
    return re.findall(
        r'url\("?data:([a-z/+.-]+);base64,([A-Za-z0-9+/=]+)"?\)', css or ""
    )


def cursor_words(css):
    """A CSS cursor value with its data URLs cut to their length, for a log line.

    >>> cursor_words('url("data:image/png;base64,AAAA") 3 4, default')
    'url(<image/png, 4 base64 characters>) 3 4, default'
    """
    return re.sub(
        r'url\("?data:([a-z/+.-]+);base64,([A-Za-z0-9+/=]+)"?\)',
        lambda m: "url(<{}, {} base64 characters>)".format(
            m.group(1), len(m.group(2))
        ),
        css or "",
    )


def save_page(page, path):
    """The whole page as a PNG at `path`: the card or the loading view, the session bar."""
    data = page.call("Page.captureScreenshot", {"format": "png"})["data"]
    with open(path, "wb") as f:
        f.write(base64.b64decode(data))
    page.note(f"saved {path}")


def run_actions(page, args, actions, password=""):
    rect = page.canvas_rect()
    size = page.canvas_size()
    page.note(
        f"canvas {size['w']}x{size['h']} at ({rect['x']:.0f},{rect['y']:.0f}) "
        f"css {rect['w']:.0f}x{rect['h']:.0f}"
    )

    def css(x, y):
        # Read at every action, not once: the page lays itself out again
        # when the session starts (the connect card goes, the session bar
        # comes), and a rect taken before that aims every click off target.
        rect = page.canvas_rect()
        size = page.canvas_size()
        return (
            rect["x"] + x * rect["w"] / size["w"],
            rect["y"] + y * rect["h"] / size["h"],
        )

    def mouse(kind, x, y, button="none", buttons=0):
        cx, cy = css(x, y)
        page.call(
            "Input.dispatchMouseEvent",
            {
                "type": kind,
                "x": cx,
                "y": cy,
                "button": button,
                "buttons": buttons,
                "clickCount": 1 if kind != "mouseMoved" else 0,
            },
        )

    for action in actions:
        name, _, arg = action.partition(":")
        parts = arg.split(",") if arg else []
        page.note(f"action {action}")
        if name == "wait":
            log.debug("wait %ss", parts[0])
            time.sleep(float(parts[0]))
        elif name == "status":
            page.note(f"status: {page.status()}")
        elif name == "longtasks":
            for line in long_task_lines(
                page.evaluate(LONG_TASKS_JS, await_promise=True)
            ):
                page.note(line)
        elif name == "stats":
            for line in statistics_lines(page.evaluate(STATISTICS_JS)):
                page.note(line)
        elif name == "size":
            picked = page.evaluate(pick_size_js(arg))
            page.note(
                f"picked {arg}"
                if picked
                else f"no Desktop size named {arg} to pick"
            )
        elif name == "cursor":
            value = page.evaluate(CURSOR_JS)
            page.note(f"cursor: {cursor_words(value)}")
            for i, (_, data) in enumerate(cursor_images(value)):
                path = os.path.join(args.out, f"{parts[0]}-{i}.png")
                with open(path, "wb") as f:
                    f.write(base64.b64decode(data))
                page.note(f"saved {path}")
        elif name == "sizes":
            for line in size_lines(page.evaluate(SIZES_JS)):
                page.note(line)
        elif name == "bar":
            for line in bar_lines(page.evaluate(BAR_JS)):
                page.note(line)
        elif name == "password":
            # The one text of the run that is never said: its length alone.
            try:
                type_text(page, password)
            except ValueError:
                raise ValueError(
                    "the password has a character type_text cannot type"
                ) from None
            page.note(f"typed the password, {len(password)} characters")
        elif name == "drop":
            # A drag's three events, as Chrome makes them for files dragged
            # in from outside: the page's drop handler gets real File objects.
            size = page.canvas_size()
            x, y = (
                (int(parts[1]), int(parts[2]))
                if len(parts) > 2
                else (size["w"] // 2, size["h"] // 2)
            )
            cx, cy = css(x, y)
            data = {
                "items": [],
                "files": [os.path.abspath(parts[0])],
                "dragOperationsMask": 1,
            }
            for kind in ("dragEnter", "dragOver", "drop"):
                page.call(
                    "Input.dispatchDragEvent",
                    {"type": kind, "x": cx, "y": cy, "data": data},
                )
                time.sleep(0.1)
            page.note(
                f"dropped a file of {os.path.getsize(parts[0])} bytes at {x},{y}"
            )
        elif name == "shot":
            data = page.evaluate("window.remoScreenshot()", await_promise=True)
            path = os.path.join(args.out, parts[0] + ".png")
            with open(path, "wb") as f:
                f.write(base64.b64decode(data.split(",", 1)[1]))
            page.note(f"saved {path}")
        elif name == "pageshot":
            save_page(page, os.path.join(args.out, parts[0] + ".png"))
        elif name in ("move", "down", "up", "click"):
            x, y = int(parts[0]), int(parts[1])
            button = parts[2] if len(parts) > 2 else "left"
            mask = BUTTONS[button]
            if name == "move":
                mouse("mouseMoved", x, y)
            if name in ("down", "click"):
                mouse("mousePressed", x, y, button, mask)
            if name == "click":
                time.sleep(0.05)
            if name in ("up", "click"):
                mouse("mouseReleased", x, y, button, 0)
        elif name == "key":
            press_key(page, parts[0])
        elif name == "type":
            type_text(page, arg)
        elif name == "watch":
            ms = int(parts[0])
            samples = page.evaluate(
                WATCH_JS % ms, await_promise=True, timeout=ms / 1000 + 30
            )
            for t, share, box in samples:
                page.note(f"watch t={int(t)}ms black={share:.4f} box={box}")
        elif name == "latency":
            # Measure input -> visible-change latency: sample a patch around
            # (x,y), move the pointer onto it, then poll until the patch
            # changes.
            x, y = int(parts[0]), int(parts[1])
            page.evaluate(
                # noqa: UP031  # JS, whose braces an f-string would need
                # doubled
                "(async () => { const R = 24;"
                " const before = await window.remoPixels(Math.max(0,%d-R), Math.max(0,%d-R), 2*R, 2*R);"
                " window.__lat = { X: %d, Y: %d, R, before, t0: performance.now() }; })()"
                % (x, y, x, y),
                await_promise=True,
            )
            mouse("mouseMoved", x, y)
            ms = page.evaluate(
                "(async () => { const L = window.__lat;"
                " const grab = () => window.remoPixels(Math.max(0,L.X-L.R), Math.max(0,L.Y-L.R), 2*L.R, 2*L.R);"
                " for (let tries = 0; tries < 500; tries++) { const a = await grab(); let n = 0;"
                " for (let i = 0; i < a.length; i += 4) if (Math.abs(a[i]-L.before[i]) > 16) n++;"
                " if (n > 20) return Math.round(performance.now()-L.t0);"
                " await new Promise((r) => setTimeout(r, 8)); } return -1; })()",
                await_promise=True,
                timeout=10,
            )
            change = f"{int(ms)} ms" if ms >= 0 else "no change within 4s"
            page.note(
                f"latency: pointer to ({x},{y}) -> visible change in {change}"
            )
        else:
            raise ValueError(f"unknown action {action}")


# ── The clipboard ────────────────────────────────────────────────────────────
# docs/design/2026-09-28-clipboard.md, "Desk checks", "Automated, headless
# on testhost". Every text the run puts on a clipboard is a marker made for
# it, and none is ever printed: a check says equal, or sizes and what is
# missing.

# The Share clipboard setting's directions, and the words the page shows for
# each: Statistics' Direction row (DIRECTION_NAMES in static/store.mjs) and
# the session bar's marker (clipboardMarkerText in static/input.mjs), which
# page_strings holds to the page's. The marker names no mode and no control
# characters: kept control characters are its icon's warning colour
# (data-keep), and automatic mode is Statistics' Mode alone.
CLIPBOARD_DIRECTIONS = ("off", "both", "to-remote", "to-local")
CLIPBOARD_CONTROLS = ("strip", "strip-bidi", "keep")
DIRECTION_WORDS = {
    "both": "both ways",
    "to-remote": "only to the remote desktop",
    "to-local": "only from the remote desktop",
}
DIRECTION_MARKERS = {
    "both": "Clipboard ⇄",
    "to-remote": "Clipboard →",
    "to-local": "Clipboard ←",
}
NO_CLIPBOARD_MARKER = "No clipboard"
# With the channel, until the server starts its clipboard (its first Monitor
# Ready): at xrdp's own sign-in window, for as long as it shows.
CLIPBOARD_NOT_STARTED_MARKER = "Clipboard not started"

# The card's clipboard settings, set as a user would and each change event
# fired, so the page shows and hides what it would. `limit` is Largest
# text, in MiB as the page's control holds it ("2", "8" or "32"), or null to
# leave it as the connection has it.
CARD_CLIPBOARD_JS = r"""
((share, direction, controls, auto, limit) => {
  const set = (id, prop, value) => {
    const el = document.getElementById(id);
    if (!el) return false;
    el[prop] = value;
    el.dispatchEvent(new Event('change'));
    return true;
  };
  return set('shareClipboard', 'checked', share) && set('clipboardDirection', 'value', direction)
    && (controls === null || set('clipboardControls', 'value', controls))
    && (limit === null || set('clipboardLimit', 'value', limit))
    && set('clipboardAuto', 'checked', auto);
})(%s, %s, %s, %s, %s)
"""

# A saved connection written as one from before the control-character
# setting, with no clipboardControls (the design's check 5: connect() is to
# be given 'strip' for it), and made the one the page comes back to. The
# page's own store.mjs writes it, so the harness keeps no copy of the stored
# format, and the field is taken out of what it wrote. Answers what the two
# keys held before, for RESTORE_STORAGE_JS.
SEED_ENTRY_JS = r"""
(async (entry) => {
  const base = document.baseURI;
  const store = await import(new URL('store.mjs', base).href);
  const { macPlatform } = await import(new URL('input.mjs', base).href);
  const mac = macPlatform(navigator.platform);
  const before = [store.CONNECTIONS_KEY, store.PREFS_KEY].map((key) => [key, localStorage.getItem(key)]);
  const saved = JSON.parse(store.serialiseConnections({ items: [entry] }));
  for (const item of saved.items) delete item.clipboardControls;
  localStorage.setItem(store.CONNECTIONS_KEY, JSON.stringify(saved));
  const prefs = store.parsePrefs(localStorage.getItem(store.PREFS_KEY), mac);
  localStorage.setItem(store.PREFS_KEY, store.serialisePrefs({ ...prefs, lastUsed: entry.id }, mac));
  return before;
})(%s)
"""

# The two keys put back as SEED_ENTRY_JS found them.
RESTORE_STORAGE_JS = r"""
((before) => {
  for (const [key, value] of before) {
    if (value === null) localStorage.removeItem(key); else localStorage.setItem(key, value);
  }
  return true;
})(%s)
"""

# The card as the page filled it at startup: the connection it chose (the
# pressed row of its Saved list, '' for none), and its control-character
# mode.
CARD_ENTRY_JS = r"""
(() => ({
  saved: (document.querySelector('#savedList [aria-pressed="true"]') || { dataset: { id: '' } }).dataset.id,
  controls: document.getElementById('clipboardControls').value,
}))()
"""


def saved_entry(args):
    """The connection SEED_ENTRY_JS saves for a run: the card's fields and
    the clipboard as --clipboard asks, with no password, which an entry never
    holds, and no clipboardControls, which it takes out.

    >>> import argparse
    >>> e = saved_entry(argparse.Namespace(host='127.0.0.1', port=3389, user='gdm', domain='',
    ...                                    clipboard='both', clipboard_auto=False))
    >>> sorted(e), e['clipboard'], e['clipboardDirection']
    (['clipboard', 'clipboardAuto', 'clipboardDirection', 'domain', 'host', 'id', 'name', 'port', 'user'], True, 'both')
    >>> saved_entry(argparse.Namespace(host='h', port=1, user='u', domain='', clipboard='off',
    ...                                clipboard_auto=True))['clipboard']
    False
    """
    share = args.clipboard != "off"
    return {
        "id": 1,
        "name": "browser_repro",
        "host": args.host,
        "port": args.port,
        "user": args.user,
        "domain": args.domain,
        "clipboard": share,
        "clipboardDirection": args.clipboard if share else "both",
        "clipboardAuto": bool(args.clipboard_auto),
    }


def seed_saved_entry(page, args, url):
    """Load `url` with a connection saved without clipboardControls as the
    page's last used, as a browser that saved it before the field would, and
    put the profile's two keys back once the page has read them: the profile
    lasts between runs, and a later one must not start from this entry.
    True when the card shows the entry, its mode read as strip."""
    before = page.evaluate(
        SEED_ENTRY_JS % json.dumps(saved_entry(args)), await_promise=True
    )
    page.navigate(url)
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if page.evaluate("typeof window.toggleConnect === 'function'"):
            break
        time.sleep(0.1)
    card = page.evaluate(CARD_ENTRY_JS)
    page.evaluate(RESTORE_STORAGE_JS % json.dumps(before))
    shown = card == {"saved": "1", "controls": "strip"}
    page.note(
        "card: %s"
        % (
            "the saved entry, which has no clipboardControls, reads strip"
            if shown
            else f"not the saved entry as expected: {json.dumps(card)}"
        )
    )
    return shown


# What the page says of the clipboard: the session bar's marker by its name
# (its aria-label, which the page sets to clipboardMarkerText; its text
# content holds the markup's line breaks too), and each
# section of the session window's Statistics as a map of its rows, from
# window.remoStatistics(), the same sections as data
# (docs/design/2026-10-29-one-log.md, step 3).
CLIPBOARD_STATE_JS = r"""
(() => {
  const marker = document.getElementById('clipboardMarker');
  const out = { marker: marker ? marker.getAttribute('aria-label') : null, keep: marker ? marker.dataset.keep === 'true' : null, groups: {} };
  const groups = typeof window.remoStatistics === 'function' ? window.remoStatistics() : [];
  for (const g of groups) {
    out.groups[g.title] = {};
    for (const r of g.rows) out.groups[g.title][r.key] = r.value;
  }
  return out;
})()
"""


def clipboard_marker(token):
    """The run's marker for the round trip: its token first, so no other
    text can be taken for it, then letters beyond ASCII and an emoji, since
    each crosses as UTF-16 (spike A pasted both into the greeter).

    >>> m = clipboard_marker('abcdef')
    >>> m.startswith('abcdef'), '\\u00e5' in m, '\\U0001f980' in m, '\\n' in m
    (True, True, True, False)
    """
    return token + "rt round trip åäö \U0001f980"


# The control characters of the control marker, which the page offers whole
# and core cleans under the connection's mode: ESC (the start of `ESC [201~`,
# which ends a bracketed paste), U+0003, the C1 control U+009B, DEL, TAB, and
# the bidi override and isolate U+202E and U+2067.
# noqa: PLE2502  # the controls under test
CONTROL_SPECIALS = ("\x1b", "\x03", "\x9b", "\x7f", "\t", "‮", "⁧")


def control_marker(token):
    """live_clipboard's control marker (remo-live/tests/live_clipboard.rs):
    numbered printable parts with each of CONTROL_SPECIALS between them.

    >>> m = control_marker('abcdef')
    >>> [c in m for c in CONTROL_SPECIALS]
    [True, True, True, True, True, True, True]
    >>> '[201~' in m
    True
    """
    return (
        token + "cc part1 \x1b[201~ part2 \x03 part3 \x9b part4 \x7f part5 \t "
        "part6 ‮ part7 ⁧ part8"
    )  # noqa: PLE2502  # the controls under test


def cleaned(text, mode):
    """`text` as core hands it on under `mode`, written out from the
    design's ranges rather than by core's function: `strip` removes the C0
    controls but TAB and LF, DEL and the C1 controls; `strip-bidi` the
    embeddings, overrides and isolates as well; `keep` nothing.

    >>> m = control_marker('t')
    >>> [c in cleaned(m, 'strip') for c in CONTROL_SPECIALS]
    [False, False, False, False, True, True, True]
    >>> [c in cleaned(m, 'strip-bidi') for c in CONTROL_SPECIALS]
    [False, False, False, False, True, False, False]
    >>> cleaned(m, 'keep') == m
    True
    >>> cleaned('a\\nb\\u200e', 'strip-bidi')
    'a\\nb\\u200e'
    """

    def control(c):
        u = ord(c)
        return (u <= 0x1F and c not in "\t\n") or 0x7F <= u <= 0x9F

    def bidi(c):
        u = ord(c)
        return 0x202A <= u <= 0x202E or 0x2066 <= u <= 0x2069

    if mode == "keep":
        return text
    return "".join(
        c
        for c in text
        if not control(c) and not (mode == "strip-bidi" and bidi(c))
    )


def compare_controls(got, want):
    """`(ok, note)`: whether `got` is `want`, or `want` without some of
    CONTROL_SPECIALS that the field on the remote did not keep on the paste,
    which the note then names, since whether it keeps each is not measured.
    Never a character of either text.

    >>> compare_controls('ab', 'ab')
    (True, 'equal')
    >>> compare_controls('a b', 'a\\tb')
    (False, '3 characters where 3 were expected; missing U+0009')
    >>> compare_controls('a\\tc', 'a\\tb')
    (False, '3 characters where 3 were expected; missing none of the controls')
    >>> compare_controls('ab', 'a\\tb')
    (True, 'equal once U+0009 is taken out, which the field did not keep on the paste: that case moves to the desk')
    >>> compare_controls('a', 'a\\tb\\u202e')
    (False, '1 characters where 4 were expected; missing U+0009, U+202E')
    """
    if got == want:
        return True, "equal"
    dropped = [c for c in CONTROL_SPECIALS if c in want and c not in got]
    rest = "".join(c for c in want if c not in dropped)
    names = ", ".join(f"U+{ord(c):04X}" for c in dropped)
    if dropped and got == rest:
        return True, (
            "equal once {} {} taken out, which the field did not keep on the paste:"
            " that case moves to the desk".format(
                names, "is" if len(dropped) == 1 else "are"
            )
        )
    return False, (
        f"{len(got)} characters where {len(want)} were expected; "
        f"missing {names or 'none of the controls'}"
    )


def clipboard_state_ok(state, direction, controls, auto=False):
    """`(ok, note)`: whether the page says it shares the clipboard as
    `direction` with control characters `controls`, in automatic mode or
    not, the card's settings: the bar's marker, its words and whether its
    icon is in the warning colour, and Statistics' Clipboard section, which
    exists only in a session that shares it. `state` is CLIPBOARD_STATE_JS's
    answer.

    >>> rows = {'Mode': 'keys', 'Direction': 'both ways', 'Control characters': 'strip'}
    >>> clipboard_state_ok({'marker': 'Clipboard \\u21c4', 'keep': False, 'groups': {'Clipboard': rows}}, 'both', 'strip')
    (True, "the bar reads 'Clipboard ⇄', Statistics 'keys', 'both ways' and 'strip'")

    Kept control characters with text coming here are the icon's warning
    colour, never its words:

    >>> keep = {'Mode': 'keys', 'Direction': 'only from the remote desktop', 'Control characters': 'keep'}
    >>> clipboard_state_ok({'marker': 'Clipboard \\u2190', 'keep': True, 'groups': {'Clipboard': keep}}, 'to-local', 'keep')
    (True, "the bar reads 'Clipboard ←' in the warning colour, Statistics 'keys', 'only from the remote desktop' and 'keep'")
    >>> clipboard_state_ok({'marker': 'Clipboard \\u21c4', 'keep': False, 'groups': {'Clipboard': rows}}, 'both', 'keep')
    (False, "the bar's icon is not in the warning colour; Statistics' control characters are 'strip'")
    >>> out = {'Mode': 'keys', 'Direction': 'only to the remote desktop', 'Control characters': 'keep'}
    >>> clipboard_state_ok({'marker': 'Clipboard \\u2192', 'keep': False, 'groups': {'Clipboard': out}}, 'to-remote', 'keep')[0]
    True
    >>> clipboard_state_ok({'marker': 'No clipboard', 'keep': False, 'groups': {}}, 'both', 'strip')
    (False, "the bar reads 'No clipboard' where 'Clipboard ⇄' was expected; Statistics has no Clipboard section")

    A server that has not started its clipboard is named as the page names it:

    >>> clipboard_state_ok({'marker': CLIPBOARD_NOT_STARTED_MARKER, 'keep': False, 'groups': {'Clipboard': rows}}, 'both', 'strip')
    (False, "the bar reads 'Clipboard not started' where 'Clipboard ⇄' was expected")

    Automatic mode is Statistics' alone, the marker naming no mode:

    >>> auto = dict(rows, Mode='automatic (Chrome)')
    >>> clipboard_state_ok({'marker': 'Clipboard \\u21c4', 'keep': False, 'groups': {'Clipboard': auto}}, 'both', 'strip', auto=True)[0]
    True
    >>> clipboard_state_ok({'marker': 'Clipboard \\u21c4', 'keep': False, 'groups': {'Clipboard': rows}}, 'both', 'strip', auto=True)
    (False, "Statistics' mode is 'keys'")
    """
    marker = DIRECTION_MARKERS[direction]
    # clipboardMarkerIcon's warn: control characters kept while text comes
    # here.
    warn = controls == "keep" and direction != "to-remote"
    rows = (state or {}).get("groups", {}).get("Clipboard")
    said = (state or {}).get("marker")
    wrong = []
    if said != marker:
        wrong.append(f"the bar reads {said!r} where {marker!r} was expected")
    if (state or {}).get("keep") is not warn:
        wrong.append(
            "the bar's icon is %s the warning colour"
            % ("not in" if warn else "in")
        )
    if rows is None:
        wrong.append("Statistics has no Clipboard section")
    else:
        mode = "automatic (Chrome)" if auto else "keys"
        if rows.get("Mode") != mode:
            wrong.append("Statistics' mode is {!r}".format(rows.get("Mode")))
        if rows.get("Direction") != DIRECTION_WORDS[direction]:
            wrong.append(
                "Statistics' direction is {!r}".format(rows.get("Direction"))
            )
        if rows.get("Control characters") != controls:
            wrong.append(
                "Statistics' control characters are {!r}".format(
                    rows.get("Control characters")
                )
            )
    if wrong:
        return False, "; ".join(wrong)
    return True, "the bar reads {!r}{}, Statistics {!r}, {!r} and {!r}".format(
        said,
        " in the warning colour" if warn else "",
        rows["Mode"],
        rows["Direction"],
        rows["Control characters"],
    )


def offers_sent(state):
    """How many offers Statistics counts as sent, or None where it shows
    none (its `Offers` row, `N sent, ...`).

    >>> offers_sent({'groups': {'Clipboard': {'Offers': '2 sent, 0 already there, 1 refused'}}})
    2
    >>> offers_sent({'groups': {}}) is None
    True
    """
    row = ((state or {}).get("groups", {}).get("Clipboard") or {}).get(
        "Offers", ""
    )
    head = row.split(" ", 1)[0]
    return int(head) if head.isdigit() else None


def chord_events(mods, code, commands=None):
    """The Input.dispatchKeyEvent parameters of a chord: each modifier down,
    the key down and up with the modifiers' bits (and `commands`, the
    editing commands Chrome runs for the key, such as ["paste"]), then the
    modifiers up. `mods` names Control, Meta, Shift or Alt.

    >>> for e in chord_events(['Meta'], 'KeyV', ['paste']): print(e['type'], e['code'], e.get('modifiers', 0), e.get('commands'))
    rawKeyDown MetaLeft 4 None
    keyDown KeyV 4 ['paste']
    keyUp KeyV 4 None
    keyUp MetaLeft 0 None
    """
    bits = {"Alt": 1, "Control": 2, "Meta": 4, "Shift": 8}
    keys = {
        "Control": ("ControlLeft", 17),
        "Meta": ("MetaLeft", 91),
        "Shift": ("ShiftLeft", 16),
        "Alt": ("AltLeft", 18),
    }
    out = []
    held = 0
    for m in mods:
        held |= bits[m]
        out.append(
            {
                "type": "rawKeyDown",
                "code": keys[m][0],
                "key": m,
                "windowsVirtualKeyCode": keys[m][1],
                "modifiers": held,
            }
        )
    letter = code[3]
    down = {
        "type": "keyDown",
        "code": code,
        "key": letter.lower(),
        "windowsVirtualKeyCode": ord(letter),
        "modifiers": held,
    }
    if commands:
        down["commands"] = commands
    out.append(down)
    out.append(
        {
            "type": "keyUp",
            "code": code,
            "key": letter.lower(),
            "windowsVirtualKeyCode": ord(letter),
            "modifiers": held,
        }
    )
    for m in reversed(mods):
        held &= ~bits[m]
        out.append(
            {
                "type": "keyUp",
                "code": keys[m][0],
                "key": m,
                "windowsVirtualKeyCode": keys[m][1],
                "modifiers": held,
            }
        )
    return out


def clipboard_counts(page):
    """What the page counted, for a check that failed: Statistics'
    Clipboard rows but its modes, which are counts and sizes only, and the
    session bar's status line, which names outcomes only."""
    state = page.evaluate(CLIPBOARD_STATE_JS) or {}
    rows = (state.get("groups") or {}).get("Clipboard") or {}
    counts = ", ".join(
        f"{k} {v}"
        for k, v in rows.items()
        if k not in ("Mode", "Direction", "Control characters")
    )
    status = page.evaluate(
        "document.getElementById('sessionStatus').textContent"
    )
    return "Statistics: {}; the status line: {!r}".format(
        counts or "no Clipboard section", status
    )


def press_chord(page, mods, code, commands=None):
    for params in chord_events(mods, code, commands):
        page.call("Input.dispatchKeyEvent", params)


def canvas_click(page, x, y):
    """A left click on the canvas at pixel (x, y), with the pointer moved
    onto it first: the greeter's "Not listed?" took no press that came with
    no move before it, and took a 50 ms click after two moves (measured on
    testhost, 2026-09-29)."""
    rect = page.canvas_rect()
    size = page.canvas_size()
    cx, cy = (
        rect["x"] + x * rect["w"] / size["w"],
        rect["y"] + y * rect["h"] / size["h"],
    )
    for kind, dx, buttons, pause in (
        ("mouseMoved", -10, 0, 0.3),
        ("mouseMoved", 0, 0, 0.3),
        ("mousePressed", 0, 1, 0.05),
        ("mouseReleased", 0, 0, 0.1),
    ):
        event = {"type": kind, "x": cx + dx, "y": cy, "buttons": buttons}
        if kind != "mouseMoved":
            event.update({"button": "left", "clickCount": 1})
        page.call("Input.dispatchMouseEvent", event)
        time.sleep(pause)


def local_clipboard(page, text=None):
    """This browser's clipboard: written with `text`, or read. Through the
    page's own navigator.clipboard, with the permissions the run granted and
    a gesture, so nothing asks; what it reads stays in this process."""
    if text is not None:
        return page.evaluate(
            f"navigator.clipboard.writeText({json.dumps(text)}).then(() => true)",
            await_promise=True,
            user_gesture=True,
        )
    return page.evaluate(
        "navigator.clipboard.readText()", await_promise=True, user_gesture=True
    )


def offer_went(page, before):
    """Whether Statistics counts more offers sent than `before` within 3 s:
    it is drawn every 500 ms."""
    deadline = time.monotonic() + 3
    while time.monotonic() < deadline:
        now = offers_sent(page.evaluate(CLIPBOARD_STATE_JS))
        if now is not None and before is not None and now > before:
            return True
        time.sleep(0.25)
    return False


def clipboard_round(page, args, text, auto=False):
    """One round trip of `text` through the field: put on this browser's
    clipboard, pasted into the field with the paste chord (Cmd+V with --mac,
    Ctrl+V otherwise), the field's text then selected and copied with the
    copy chord, and this browser's clipboard read back. The key-driven route
    gives the chord Chrome's paste command, which fires the paste event that
    offers the text; with `auto` the write itself offers it, by Chrome's
    clipboardchange, before any key, and the chord goes with no paste event,
    its keys let go at the page's deadline, so the remote pastes the offer.
    Returns `(offered, back)`: whether an offer went, and the text read
    back, or None."""
    mod = "Meta" if args.mac else "Control"
    before = offers_sent(page.evaluate(CLIPBOARD_STATE_JS))
    local_clipboard(page, text)
    offered = offer_went(page, before) if auto else False
    press_chord(page, ["Control"], "KeyA")
    press_chord(page, [mod], "KeyV", None if auto else ["paste"])
    if not auto:
        offered = offer_went(page, before)
    time.sleep(1)
    # Something else on this browser's clipboard first, so what is read back
    # can only be the copy's.
    local_clipboard(page, text[:6] + " cleared")
    press_chord(page, ["Control"], "KeyA")
    press_chord(page, [mod], "KeyC")
    time.sleep(2)
    back = local_clipboard(page)
    return offered, back


def clipboard_checks(page, args, token):
    """The clipboard's list, after Connected; True when nothing failed. Each
    check says passed, FAILED or skipped, and why, never with a marker."""
    results = []

    def report(check, outcome, note):
        results.append(outcome)
        page.note(
            "clipboard check {}: {}: {}".format(
                check,
                {True: "passed", False: "FAILED", None: "skipped"}[outcome],
                note,
            )
        )

    controls = args.clipboard_controls or "strip"
    time.sleep(1)
    ok, note = clipboard_state_ok(
        page.evaluate(CLIPBOARD_STATE_JS),
        args.clipboard,
        controls,
        args.clipboard_auto,
    )
    report("1 connect() was given the card's settings", ok, note)
    if not args.clipboard_field:
        report(
            "2 to 5, the round trips",
            None,
            "no --clipboard-field, no field on the remote to paste into",
        )
        return all(r is not False for r in results)
    if args.clipboard != "both":
        report(
            "2 to 5, the round trips",
            None,
            f"they need text to cross both ways, and the run shares it {args.clipboard}",
        )
        return all(r is not False for r in results)
    x, y = (int(v) for v in args.clipboard_field.split(","))
    canvas_click(page, x, y)
    time.sleep(2)
    chords = (
        "Cmd+V and Cmd+C, sent as Ctrl+V and Ctrl+C"
        if args.mac
        else "Ctrl+V and Ctrl+C"
    )

    def round_trip(check, text, auto):
        offered, back = clipboard_round(page, args, text, auto)
        if not offered:
            return False, back
        same = back == text
        came = "no text" if back is None else len(back)
        report(
            check,
            same,
            "equal"
            if same
            else f"{came} characters back where {len(text)} were offered; {clipboard_counts(page)}",
        )
        return True, back

    if args.clipboard_auto:
        offered, _ = round_trip(
            "2 automatic mode: a marker written here is offered with no key, pasted and "
            f"copied back ({chords})",
            clipboard_marker(token) + " auto",
            True,
        )
        if not offered:
            report(
                "2 automatic mode",
                False,
                "a marker written to this browser's clipboard was not offered: "
                "no clipboardchange came, or its read was refused; "
                + clipboard_counts(page),
            )
    else:
        report(
            "2 automatic mode",
            None,
            "the run's card has it off (--clipboard-auto)",
        )
    offered, _ = round_trip(
        f"3 the paste command's paste event offers a marker, pasted and copied back ({chords})",
        clipboard_marker(token),
        False,
    )
    if not offered:
        report(
            "3 the paste command",
            None,
            "no offer: this Chrome fired no paste event for it, and the key-driven "
            "route is a Mac's to check",
        )
    else:
        want = cleaned(control_marker(token), controls)
        _, back = clipboard_round(page, args, control_marker(token))
        ok, note = compare_controls(back or "", want)
        report(
            f"5 the control marker under {controls}",
            ok,
            note if ok else note + "; " + clipboard_counts(page),
        )
    # Nothing is left in the field at the greeter.
    press_chord(page, ["Control"], "KeyA")
    key_event(page, "keyDown", "Delete", "Delete", 46)
    key_event(page, "keyUp", "Delete", "Delete", 46)
    return all(r is not False for r in results)


def main():
    ap = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    ap.add_argument(
        "--url",
        default="https://127.0.0.1:9000/?log=debug",
        help="page URL on the proxy",
    )
    ap.add_argument("--host", default="localhost")
    ap.add_argument("--port", default=3389, type=int)
    ap.add_argument("--domain", default="")
    ap.add_argument("--user", required=True)
    ap.add_argument("--width", default=1280, type=int)
    ap.add_argument("--height", default=800, type=int)
    ap.add_argument(
        "--display",
        default=None,
        help="the Display choice to pick, by its option's value, which is the choice's name "
        "however the option reads, e.g. 'Two monitors in this window'; wins over "
        "--width/--height for the choice, which still size the window. A choice the "
        "page has switched off ends the run without connecting",
    )
    ap.add_argument(
        "--expect-refusal",
        action="store_true",
        help="check that the page refuses the --display choice, which must be 'Use all "
        "screens': the page must have the option switched off, with a reason in its "
        "text; press Connect all the same, exit 0 once #status reads 'Use all "
        "screens: ' and that reason, and non-zero on Connected or any other ending; "
        "runs no actions",
    )
    ap.add_argument(
        "--out",
        default="repro-out",
        help="directory for console.log and screenshots",
    )
    ap.add_argument(
        "--chrome",
        default=None,
        help="Chrome binary (auto-detected per platform if unset)",
    )
    ap.add_argument(
        "--password-stdin",
        action="store_true",
        help="read the password from stdin instead of RDP_PASSWORD",
    )
    ap.add_argument(
        "--capture",
        metavar="DIR",
        help="record the H.264 stream WebCodecs receives into DIR (frames.json + stream.h264)",
    )
    ap.add_argument(
        "--perf",
        metavar="DIR",
        help="measure decode latency, queue depth, black frames and paint timing into DIR (perf.txt + perf.json)",
    )
    ap.add_argument(
        "--headed",
        action="store_true",
        help="run a visible Chrome window instead of headless (a Mac needs this to use the VideoToolbox hardware decoder)",
    )
    ap.add_argument(
        "--gui",
        action="store_true",
        help="macOS: launch a real Chrome window in the logged-in GUI session via `open` and drive it over a debug port (the only way to get VideoToolbox hardware decode)",
    )
    ap.add_argument(
        "--debug-port",
        type=int,
        default=0,
        help="remote debugging port for --gui; 0 (the default) lets Chrome pick a free one, read back from the profile's DevToolsActivePort, so no other local process can count on a known port while the password is in the page",
    )
    ap.add_argument(
        "--software-decode",
        action="store_true",
        help="force software H.264 decode (--disable-gpu); default lets Chrome use the hardware decoder",
    )
    ap.add_argument(
        "--audio",
        action="store_true",
        help="turn the card's Play remote audio on, for a session with sound",
    )
    ap.add_argument(
        "--clipboard",
        choices=CLIPBOARD_DIRECTIONS,
        help="share the clipboard this way from the card, and once Connected and the actions run, "
        "check the clipboard's list; 'off' checks nothing but a session without it",
    )
    ap.add_argument(
        "--clipboard-controls",
        choices=CLIPBOARD_CONTROLS,
        help="the card's Control characters for --clipboard (the page's default, strip, if unset)",
    )
    ap.add_argument(
        "--clipboard-auto",
        action="store_true",
        help="tick the card's Automatic (Chrome) for --clipboard",
    )
    ap.add_argument(
        "--clipboard-field",
        metavar="X,Y",
        help="canvas pixels of a text field on the remote to paste into and copy back from, clicked "
        'once: the greeter\'s "Not listed?" at the login screen. Nothing is ever submitted',
    )
    ap.add_argument(
        "--mac",
        action="store_true",
        help="run the page as on macOS (navigator.platform MacIntel): Cmd+V and Cmd+C are the chords",
    )
    ap.add_argument(
        "-v",
        "--verbose",
        action="store_true",
        help="say every DevTools call, wait and page load at DEBUG, on stdout as in the console log",
    )
    ap.add_argument(
        "--device-scale-factor",
        type=float,
        default=None,
        metavar="RATIO",
        help="show the page this devicePixelRatio (Emulation.setDeviceMetricsOverride), "
        "e.g. 1.1 for a 110%% zoom or 2 for a Retina display",
    )
    ap.add_argument("actions", nargs="*")
    args = ap.parse_args()
    harness_log.setup(args.verbose)
    if args.expect_refusal and args.display != ALL_SCREENS:
        ap.error(
            f"--expect-refusal checks that the page refuses --display '{ALL_SCREENS}'; give that"
        )
    if args.expect_refusal and args.actions:
        ap.error(
            "--expect-refusal runs no actions: a refusal leaves no session to run them in"
        )
    if args.expect_refusal and args.clipboard:
        ap.error("--expect-refusal leaves no session for --clipboard to check")
    if (
        args.clipboard_controls or args.clipboard_auto or args.clipboard_field
    ) and not args.clipboard:
        ap.error(
            "--clipboard-controls, --clipboard-auto and --clipboard-field set and check --clipboard; give it"
        )
    if (
        args.clipboard_field
        and len(
            [v for v in args.clipboard_field.split(",") if v.strip().isdigit()]
        )
        != 2
    ):
        ap.error("--clipboard-field is X,Y in canvas pixels")
    if args.device_scale_factor is not None:
        try:
            device_metrics(args.device_scale_factor)
        except ValueError as e:
            ap.error(str(e))

    if args.gui and args.chrome:
        # --gui launches "Google Chrome" through `open`, which takes no binary.
        ap.error(
            "--chrome does nothing with --gui, which opens Google Chrome by name"
        )
    if not args.chrome:
        for cand in (
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Google Chrome Beta.app/Contents/MacOS/Google Chrome Beta",
        ):
            if os.path.exists(cand) or shutil.which(cand):
                args.chrome = cand
                if cand == "chromium":
                    # Fedora's chromium has no H.264, so the page shows no
                    # video; say so rather than leave the run to look broken.
                    log.warning(
                        "no Google Chrome found, using chromium, which has no H.264 on Fedora"
                    )
                break
        args.chrome = args.chrome or "google-chrome"

    password = (
        sys.stdin.readline().rstrip("\n")
        if args.password_stdin
        else os.environ.get("RDP_PASSWORD", "")
    )
    if not password:
        sys.exit("no password: set RDP_PASSWORD or pass --password-stdin")

    os.makedirs(args.out, exist_ok=True)
    # Chrome's own output for the whole run; handed to the child, closed
    # with the process.
    # noqa: SIM115
    chrome_log = open(os.path.join(args.out, "chrome.log"), "w")
    profile = os.path.abspath(os.path.join(args.out, "chrome-profile"))
    if args.gui:
        # macOS: `open` launches Chrome in the logged-in aqua session (a real
        # window with GPU/VideoToolbox), and we attach over the debug port.
        active = os.path.join(profile, "DevToolsActivePort")
        try:
            os.remove(active)  # a stale one names an old port
        except FileNotFoundError:
            pass
        common = [
            f"--remote-debugging-port={args.debug_port}",
            "--user-data-dir=" + profile,
            "--ignore-certificate-errors",
            "--no-first-run",
            "--autoplay-policy=no-user-gesture-required",
            MUTE_AUDIO,
            f"--window-size={args.width + 40},{args.height + 120}",
        ]
        if args.software_decode:
            common.append("--disable-gpu")
        subprocess.run(
            ["open", "-na", "Google Chrome", "--args"]
            + common
            + ["about:blank"],
            check=True,
        )
        deadline = time.monotonic() + 25
        cdp = None
        port = args.debug_port
        while time.monotonic() < deadline:
            try:
                port = port or devtools_active_port(active)
                cdp = WsCdp(port)
                break
            except (OSError, ValueError, KeyError):
                # No port file yet, a port it names that nothing answers on, or
                # an answer without the socket URL: Chrome is still coming up.
                time.sleep(0.3)
        if cdp is None:
            sys.exit(
                "could not attach to Chrome on debug port %s"
                % (port or "(none written)")
            )
    else:
        argv = [
            args.chrome,
            "--no-sandbox",
            "--no-first-run",
            "--remote-debugging-pipe",
            "--user-data-dir=" + profile,
            # accept the proxy's self-signed HTTPS cert
            "--ignore-certificate-errors",
            f"--window-size={args.width + 40},{args.height + 120}",
            "--disable-background-timer-throttling",
            "--disable-renderer-backgrounding",
            "--autoplay-policy=no-user-gesture-required",
            MUTE_AUDIO,
        ]
        if not args.headed:
            argv.append("--headless=new")
        if args.software_decode:
            argv.append("--disable-gpu")  # force the software H.264 decoder
        argv.append("about:blank")
        cdp = Cdp(argv, chrome_log)
    ok = False
    try:
        page = Page(cdp, os.path.join(args.out, "console.log"))
        url = args.url
        token = "".join(chr(97 + b % 26) for b in os.urandom(6))
        if args.clipboard:
            # The harness reads and writes this browser's clipboard with the
            # permissions granted as Allow would give them, in a page that
            # counts as focused, as a headless one does not.
            head, _, _ = url.partition("?")
            origin = "/".join(head.split("/")[:3])
            cdp.call(
                "Browser.grantPermissions",
                {
                    "permissions": [
                        "clipboardReadWrite",
                        "clipboardSanitizedWrite",
                    ],
                    "origin": origin,
                },
            )
            page.call("Emulation.setFocusEmulationEnabled", {"enabled": True})
        if args.mac:
            ua = cdp.call("Browser.getVersion")["userAgent"]
            page.call(
                "Emulation.setUserAgentOverride",
                {"userAgent": ua, "platform": "MacIntel"},
            )
        if args.device_scale_factor is not None:
            page.call(
                "Emulation.setDeviceMetricsOverride",
                device_metrics(args.device_scale_factor),
            )
        page.navigate(url)
        page.note(f"loaded {url}")
        if args.device_scale_factor is not None:
            dpr = page.evaluate("devicePixelRatio")
            page.note(f"devicePixelRatio {dpr}")
            # Chrome holds the factor as a float32: 1.1 reads back as
            # 1.100000023841858.
            if (
                not isinstance(dpr, (int, float))
                or abs(dpr - args.device_scale_factor) > 1e-6
            ):
                sys.exit(
                    f"the page reads devicePixelRatio {dpr}, not --device-scale-factor {args.device_scale_factor}"
                )
        seeded = True
        if args.clipboard and args.clipboard_controls is None:
            seeded = seed_saved_entry(page, args, url)
        if args.capture:
            inject_capture(page)
        if args.perf:
            inject_perf(page)
        if args.perf:
            perf_mark(page, "connect pressed")
        ok = seeded and connect(page, args, password)
        if not ok and not args.expect_refusal:
            # What the card says of a Connect that failed, as a person sees it:
            # the box under the card, whose words the status line alone does
            # not give.
            try:
                save_page(page, os.path.join(args.out, "failed.png"))
            # noqa: BLE001  # the picture's failure is said, not fatal
            except Exception as e:
                page.note(f"no picture of the failed page: {e}")
        if ok and not args.expect_refusal:
            if args.perf:
                perf_mark(page, "status Connected")
            run_actions(page, args, args.actions, password)
            if args.clipboard and args.clipboard != "off":
                ok = clipboard_checks(page, args, token)
            page.note(f"final status: {page.status()}")
        if args.capture:
            try:
                dump_capture(page, args.capture)
            # noqa: BLE001  # a dump's failure is said, not fatal
            except Exception as e:
                page.note(f"capture dump failed: {e}")
        if args.perf:
            try:
                dump_perf(page, args.perf)
            # noqa: BLE001  # a dump's failure is said, not fatal
            except Exception as e:
                page.note(f"perf dump failed: {e}")
    finally:
        cdp.close()
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
