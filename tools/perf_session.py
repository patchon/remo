#!/usr/bin/env python3
"""Measure a browser session end to end, on top of tools/browser_repro.py.

Drives headless Chrome against a running proxy and a gnome-remote-desktop
box, signs the test account in at the greeter and runs workloads (idle,
pointer hover, a scrolling terminal, typing), recording for each: the frames
decoded and painted and their pacing, decode and present latency, the wasm
pipeline's main-thread cost per websocket message, input-to-wire and
input-to-picture latency, long tasks, Chrome's renderer and GPU CPU, JS and
wasm heap sizes, and a CPU profile. Nothing it writes holds a password or
anything typed: the test credential comes from RDP_TEST_PASSWORD and goes to
the page's Keys popover alone.

    set -a; . ./.env; set +a
    python3 tools/perf_session.py --url http://localhost:9000/ --user "$RDP_USER" --out DIR

The pixels and screenshots it reads come through the page's own hooks,
window.remoPixels and window.remoScreenshot, so they are read
wherever the picture is drawn (docs/design/2026-10-29-video-worker.md).
Headless Chrome rasterizes with SwiftShader unless told to use the host's
GPU; the default --chrome-flags takes the GPU, since every present cost
measured here is a different number in software.
"""

import argparse
import base64
import json
import os
import shlex
import subprocess
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import browser_repro as br  # beside this file, found through the path above
import harness_log

INIT_HOOK = r"""
(() => {
  const R = { ws: { msgs: [], sends: [], msgBytes: 0, msgCount: 0, sendBytes: 0, sendCount: 0, handlerMs: 0, taskMs: 0 },
              input: [], longtasks: [], loaf: [], wasmMem: null };
  window.__rec = R;
  const cap = 200000;
  const push = (arr, item) => { if (arr.length < cap) arr.push(item); };
  R.wasmInit = null; R.events = [];
  const wrapInst = (p) => { const t0 = performance.now(); return p.then((r) => { const inst = r.instance || r; try { const mem = inst.exports.memory; if (mem) R.wasmMem = mem; } catch (_) {} R.wasmInit = { start: t0, ms: performance.now() - t0 }; return r; }); };
  try { new PerformanceObserver((l) => { for (const e of l.getEntries()) push(R.events, { n: e.name, t: e.startTime, d: e.duration, p: e.processingEnd - e.processingStart, id: e.interactionId || 0,
        tgt: e.target && e.target.id ? e.target.id : (e.target && e.target.tagName) || '' }); }).observe({ type: 'event', durationThreshold: 16, buffered: true }); } catch (_) {}
  const oIS = WebAssembly.instantiateStreaming.bind(WebAssembly);
  WebAssembly.instantiateStreaming = (s, i) => wrapInst(oIS(s, i));
  const oI = WebAssembly.instantiate.bind(WebAssembly);
  WebAssembly.instantiate = (s, i) => wrapInst(oI(s, i));
  try { new PerformanceObserver((l) => { for (const e of l.getEntries()) push(R.longtasks, { t: e.startTime, d: e.duration }); }).observe({ type: 'longtask', buffered: true }); } catch (_) {}
  try { new PerformanceObserver((l) => { for (const e of l.getEntries()) push(R.loaf, { t: e.startTime, d: e.duration, b: e.blockingDuration,
        s: (e.scripts || []).map((s) => ({ n: s.invoker || s.sourceFunctionName || '', d: Math.round(s.duration) })).slice(0, 4) }); }).observe({ type: 'long-animation-frame', buffered: true }); } catch (_) {}
  const desc = Object.getOwnPropertyDescriptor(WebSocket.prototype, 'onmessage');
  Object.defineProperty(WebSocket.prototype, 'onmessage', {
    configurable: true,
    get() { return desc.get.call(this); },
    set(fn) {
      desc.set.call(this, fn ? (e) => {
        const n = e.data instanceof ArrayBuffer ? e.data.byteLength : 0;
        const t0 = performance.now();
        R.ws.msgCount++; R.ws.msgBytes += n;
        const item = { t: t0, n, d: 0, dm: 0 };
        push(R.ws.msgs, item);
        try { return fn.call(this, e); }
        finally {
          const t1 = performance.now(); item.d = t1 - t0; R.ws.handlerMs += item.d;
          // The wasm task runs in a microtask the handler queued; one queued
          // after it runs once the task has parked again.
          queueMicrotask(() => { const t2 = performance.now(); item.dm = t2 - t0; R.ws.taskMs += t2 - t1; });
        }
      } : fn);
    },
  });
  const oSend = WebSocket.prototype.send;
  WebSocket.prototype.send = function (d) {
    const n = d instanceof ArrayBuffer ? d.byteLength : (d && d.byteLength) || (typeof d === 'string' ? d.length : 0);
    R.ws.sendCount++; R.ws.sendBytes += n;
    push(R.ws.sends, { t: performance.now(), n });
    return oSend.call(this, d);
  };
  for (const type of ['keydown', 'keyup', 'pointermove', 'pointerdown', 'pointerup', 'wheel'])
    document.addEventListener(type, (e) => push(R.input, { t: performance.now(), ts: e.timeStamp, type, code: e.code || e.button }), true);
})();
"""

# Watches a patch of the canvas for a change and records when it changed,
# against the pointermove or keydown that came after the watch began.
PATCH_WATCH_JS = r"""
(async () => {
  const X = %d, Y = %d, R = %d;
  const grab = () => window.remoPixels(Math.max(0, X - R), Math.max(0, Y - R), 2 * R, 2 * R);
  const before = await grab();
  const W = { started: performance.now(), done: false, changedAt: null, inputIndex: window.__rec.input.length };
  window.__watch = W;
  const tick = async () => {
    const a = await grab(); let n = 0;
    for (let i = 0; i < a.length; i += 4) if (Math.abs(a[i] - before[i]) > 16 || Math.abs(a[i + 1] - before[i + 1]) > 16 || Math.abs(a[i + 2] - before[i + 2]) > 16) n++;
    if (n > 20) { W.changedAt = performance.now(); W.done = true; return; }
    if (performance.now() - W.started > 3000) { W.done = true; return; }
    setTimeout(tick, 1);
  };
  tick();
})()
"""

# The decoder hooks, for the page and for the video worker alike (whichever
# decodes): every decode() with the queue depth, every output, every
# drawImage of a VideoFrame, each stamped in epoch milliseconds so the two
# globals' records lie on one clock.
PERF_HOOK = r"""
(() => {
  // Re-runnable: a worker attached before its script ran has no
  // VideoDecoder yet, so the decoder is wrapped at whichever run first
  // finds it, the draw at the first.
  const G = typeof window !== 'undefined' ? window : self;
  const P = G.__perf || (G.__perf = { decodes: [], outputs: [], draws: [], marks: [], wrapped: {} });
  const now = () => performance.timeOrigin + performance.now();
  G.__perfMark = (label) => P.marks.push({ t: now(), ev: label });
  const Orig = G.VideoDecoder;
  if (Orig && !P.wrapped.decoder) {
    P.wrapped.decoder = true;
    const dec = Orig.prototype.decode;
    Orig.prototype.decode = function (chunk) {
      P.decodes.push({ t: now(), ts: chunk.timestamp, type: chunk.type, bytes: chunk.byteLength, q: this.decodeQueueSize });
      return dec.call(this, chunk);
    };
    const conf = Orig.prototype.configure;
    Orig.prototype.configure = function (c) { P.marks.push({ t: now(), ev: 'configure ' + c.codec }); return conf.call(this, c); };
    const Wrapped = function (init) {
      const orig = init.output;
      const d = new Orig(Object.assign({}, init, {
        output(frame) {
          const vr = frame.visibleRect || {};
          const o = { t: now(), ts: frame.timestamp, w: frame.displayWidth, h: frame.displayHeight, vw: vr.width, vh: vr.height, q: d.decodeQueueSize, od: 0 };
          P.outputs.push(o);
          // The page's own handling of the picture, its square-pixel frame included.
          try { orig(frame); } finally { o.od = now() - o.t; }
        },
      }));
      return d;
    };
    Wrapped.isConfigSupported = Orig.isConfigSupported.bind(Orig);
    G.VideoDecoder = Wrapped;
  }
  if (!P.wrapped.draw) {
    P.wrapped.draw = true;
    for (const C of [G.CanvasRenderingContext2D, G.OffscreenCanvasRenderingContext2D]) {
      if (!C) continue;
      const draw = C.prototype.drawImage;
      C.prototype.drawImage = function (img) {
        const VF = G.VideoFrame;
        if (!(VF && img instanceof VF)) return draw.apply(this, arguments);
        const t = now();
        try { return draw.apply(this, arguments); } finally { P.draws.push({ t, d: now() - t, dw: arguments[3], dh: arguments[4] }); }
      };
    }
  }
  return JSON.stringify(P.wrapped);
})()
"""
WORKER_PERF_HOOK = PERF_HOOK

PERF_COUNTS_JS = "(() => { const G = typeof window !== 'undefined' ? window : self; const P = G.__perf; return P ? { decodes: P.decodes.length, outputs: P.outputs.length, draws: P.draws.length } : { decodes: 0, outputs: 0, draws: 0 }; })()"

SNAPSHOT_JS = r"""
(() => ({
  now: performance.now(),
  perf: window.__perf ? { decodes: __perf.decodes.length, outputs: __perf.outputs.length, draws: __perf.draws.length } : { decodes: 0, outputs: 0, draws: 0 },
  ws: { msgCount: __rec.ws.msgCount, msgBytes: __rec.ws.msgBytes, sendCount: __rec.ws.sendCount, sendBytes: __rec.ws.sendBytes,
        handlerMs: __rec.ws.handlerMs, taskMs: __rec.ws.taskMs, msgs: __rec.ws.msgs.length, sends: __rec.ws.sends.length },
  input: __rec.input.length, longtasks: __rec.longtasks.length, loaf: __rec.loaf.length, events: __rec.events.length, wasmInit: __rec.wasmInit,
  wasmBytes: __rec.wasmMem ? __rec.wasmMem.buffer.byteLength : null,
  jsHeap: performance.memory ? performance.memory.usedJSHeapSize : null,
  domNodes: document.getElementsByTagName('*').length,
  logNodes: (() => { const d = document.getElementById('detailsScroll'); return d ? d.getElementsByTagName('*').length : null; })(),
  stats: (() => { try { return window.remoStatistics ? JSON.stringify(window.remoStatistics()) : null; } catch (e) { return String(e); } })(),
}))()
"""


def pct(xs, p):
    if not xs:
        return None
    xs = sorted(xs)
    return xs[min(len(xs) - 1, round((len(xs) - 1) * p))]


def dist(xs, unit="ms"):
    if not xs:
        return "n/a"
    return (
        f"n={len(xs)} min {min(xs):.1f} p50 {pct(xs, 0.5):.1f} p90 {pct(xs, 0.9):.1f} "
        f"p99 {pct(xs, 0.99):.1f} max {max(xs):.1f} {unit}"
    )


def looks_like_terminal(dark, bright, total):
    """Whether a pixel sample of the maximized top-left is a terminal prompt.

    A maximized terminal's body is mostly dark with a little bright prompt
    text. The GNOME overview is dark there too but carries no text at the top
    left (its search is centred), and any ordinary window is light. So the
    rule is a high dark fraction with a small, non-zero bright fraction; it is
    what tells a ready terminal from the overview the scroll command must
    never be typed into (todo.md, the 2026-10-30 focus flake).

    >>> looks_like_terminal(900, 40, 1000)   # dark body, a little prompt text
    True
    >>> looks_like_terminal(950, 2, 1000)    # dark, no text: the overview
    False
    >>> looks_like_terminal(300, 200, 1000)  # light: an ordinary window
    False
    >>> looks_like_terminal(900, 500, 1000)  # too much bright for a prompt row
    False
    >>> looks_like_terminal(0, 0, 0)         # nothing sampled
    False
    """
    if total <= 0:
        return False
    return dark / total > 0.6 and 0.01 < bright / total < 0.4


def battery_sample(line):
    """One line of the phone's battery sampler, `current voltage status`, as
    (microamps, microvolts, status), or None for a line that is not one.

    >>> battery_sample('-412000 4210000 Discharging')
    (-412000, 4210000, 'Discharging')
    >>> battery_sample('302343 4324296 Charging')
    (302343, 4324296, 'Charging')
    >>> battery_sample('cat: /sys/class/power_supply/battery/current_now: Permission denied') is None
    True
    >>> battery_sample('') is None
    True
    """
    parts = line.split()
    if len(parts) != 3:
        return None
    try:
        return int(parts[0]), int(parts[1]), parts[2]
    except ValueError:
        return None


def battery_summary(samples, t0, t1):
    """The phone's battery over the window [t0, t1], from (t, microamps,
    microvolts, status) samples: how many fell in it, their mean current in
    mA and mean power in mW, and the statuses seen. Android's sysfs
    current_now counts into the battery as positive on the test phone (it read
    +302 mA while charging, 2026-11-02), so a drain is negative; a window
    that saw "Charging" measured the charger, not the drain.

    >>> s = [(0.0, -400000, 4200000, 'Discharging'), (0.5, -600000, 4200000, 'Discharging'),
    ...      (9.0, -1, 1, 'Discharging')]
    >>> battery_summary(s, 0.0, 1.0)
    {'samples': 2, 'current_ma': -500.0, 'power_mw': -2100.0, 'statuses': ['Discharging']}
    >>> battery_summary(s, 5.0, 6.0)
    {'samples': 0}
    """
    inside = [x for x in samples if t0 <= x[0] <= t1]
    if not inside:
        return {"samples": 0}
    n = len(inside)
    return {
        "samples": n,
        "current_ma": round(sum(x[1] for x in inside) / n / 1000, 1),
        "power_mw": round(sum(x[1] * x[2] for x in inside) / n / 1e9, 1),
        "statuses": sorted({x[3] for x in inside}),
    }


BATTERY = "/sys/class/power_supply/battery/"


def marked_url(url, token):
    """`url` with a `run` parameter naming this run, so the tab it opens
    can be told from every other by its address alone.

    >>> marked_url('http://localhost:9000/', 'ab12')
    'http://localhost:9000/?run=ab12'
    >>> marked_url('http://localhost:9000/?decoder=prefer-software', 'ab12')
    'http://localhost:9000/?decoder=prefer-software&run=ab12'
    """
    return url + ("&" if "?" in url else "?") + "run=" + token


def open_tab_by_intent(cdp, serial, url, seconds=20):
    """Have the phone's Chrome open `url` in a tab of its own through an
    Android intent, and return that tab's target id. Android's Chrome opens
    no tab for the protocol ("Could not create a Tab", Chrome 155), so the
    tab is found among the browser's targets by the token in its address;
    no other target is attached to, kept or written anywhere."""
    marked = marked_url(url, os.urandom(6).hex())
    subprocess.run(
        [
            "adb",
            "-s",
            serial,
            "shell",
            "am start -a android.intent.action.VIEW -d "
            + shlex.quote(marked)
            + " com.android.chrome",
        ],
        check=True,
        capture_output=True,
    )
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        for t in cdp.call("Target.getTargets")["targetInfos"]:
            if t.get("type") == "page" and t.get("url", "").startswith(marked):
                return t["targetId"]
        time.sleep(0.5)
    raise SystemExit("the phone opened no tab at " + url)


class BatterySampler:
    """The phone's battery current, voltage and status every half second,
    read over adb by one shell loop on the phone for the whole run, each
    line stamped with this host's monotonic clock as it arrives."""

    def __init__(self, serial):
        loop = (
            "while true; do echo $(cat {b}current_now) $(cat {b}voltage_now) $(cat {b}status);"
            " sleep 0.5; done"
        ).format(b=BATTERY)
        self.samples = []
        self.proc = subprocess.Popen(
            ["adb", "-s", serial, "shell", loop],
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.proc.stdout:
            sample = battery_sample(line)
            if sample is not None:
                self.samples.append((time.monotonic(), *sample))

    def status(self):
        return self.samples[-1][3] if self.samples else None

    def stop(self):
        self.proc.terminate()
        try:
            self.proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def time_gaps(ts):
    """The gaps between successive times.

    >>> time_gaps([10.0, 12.5, 30.0])
    [2.5, 17.5]
    >>> time_gaps([4.0])
    []
    """
    return [b - a for a, b in zip(ts, ts[1:])]


def gap_buckets(gs):
    """How many gaps fall under 1 ms (released together), under 4, under
    8.3 (inside one refresh at 120 Hz) and at or over that.

    >>> gap_buckets([0.1, 0.5, 2.0, 6.0, 9.0, 40.0])
    {'<1': 2, '1-4': 1, '4-8.3': 1, '>=8.3': 2}
    """
    out = {"<1": 0, "1-4": 0, "4-8.3": 0, ">=8.3": 0}
    for g in gs:
        out[
            "<1"
            if g < 1
            else "1-4"
            if g < 4
            else "4-8.3"
            if g < 8.3
            else ">=8.3"
        ] += 1
    return out


def per_draw(outputs, draws):
    """How many decoded pictures each paint had to choose from: the outputs
    since the paint before it, up to its own time. One means every picture
    was painted; more means the presenter painted the newest and skipped the
    rest.

    >>> per_draw([1.0, 2.0, 20.0, 40.0, 41.0, 42.0], [5.0, 25.0, 45.0])
    [2, 1, 3]
    """
    counts, i = [], 0
    for d in draws:
        n = 0
        while i < len(outputs) and outputs[i] <= d:
            n, i = n + 1, i + 1
        counts.append(n)
    return counts


def descendants(root):
    kids = {}
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            with open(f"/proc/{pid}/stat") as f:
                s = f.read()
        except OSError:
            continue
        ppid = int(s[s.rindex(")") + 2 :].split()[1])
        kids.setdefault(ppid, []).append(int(pid))
    out, todo = [], [root]
    while todo:
        p = todo.pop()
        out.append(p)
        todo.extend(kids.get(p, []))
    return out


def proc_type(pid):
    try:
        with open(f"/proc/{pid}/cmdline", "rb") as f:
            raw = f.read()
    except OSError:
        return None
    # Chrome rewrites a child's argv in place, so its cmdline is one
    # space-separated string rather than NUL-separated arguments.
    parts = raw.replace(b"\0", b" ").split()
    if not parts or b"chrome" not in parts[0]:
        return None
    for c in parts:
        if c.startswith(b"--type="):
            return c[7:].decode()
    return "browser"


def cpu_ticks(pid):
    try:
        with open(f"/proc/{pid}/stat") as f:
            s = f.read()
    except OSError:
        return 0
    fields = s[s.rindex(")") + 2 :].split()
    return int(fields[11]) + int(fields[12])


def cpu_sample(root, extra=()):
    by = {}
    for pid in descendants(root):
        t = proc_type(pid)
        if t:
            by.setdefault(t, {})[pid] = cpu_ticks(pid)
    for name, pid in extra:
        by.setdefault(name, {})[pid] = cpu_ticks(pid)
    return by


def cpu_delta(a, b, seconds):
    hz = os.sysconf("SC_CLK_TCK")
    out = {}
    for typ, pids in b.items():
        ticks = sum(v - a.get(typ, {}).get(pid, 0) for pid, v in pids.items())
        out[typ] = ticks / hz / seconds * 100  # percent of one core
    return out


class PerfPage(br.Page):
    """The harness's page, with every event of the session seen by `on_event`
    before the console handling, which is how a worker's attach is heard."""

    on_event = None

    def _pump(self):
        while True:
            msg = self.cdp.events.get()
            if msg is None:
                return
            if self.on_event:
                try:
                    self.on_event(msg)
                except Exception as e:  # noqa: BLE001
                    self.console.write(
                        f"{self.stamp()} harness: event handler failed: {e}\n"
                    )
            method = msg.get("method")
            p = msg.get("params", {})
            line = None
            if method == "Runtime.consoleAPICalled":
                line = "console.{} {}".format(
                    p["type"],
                    " ".join(br.remote_value(a) for a in p.get("args", [])),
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
            if line is not None:
                self.console.write(f"{self.stamp()} {line}\n")


class Run:
    def __init__(self, args):
        self.args = args
        self.out = args.out
        os.makedirs(self.out, exist_ok=True)
        self.attached = bool(args.cdp)
        if self.attached:
            # A browser already running, a phone's Chrome brought to
            # loopback by `adb forward`: the run opens a tab of its own,
            # closes it at the end and leaves the browser and its other
            # tabs alone.
            self.cdp = br.WsCdp(args.cdp)
        else:
            self.launch(args)
        target = (
            open_tab_by_intent(self.cdp, args.adb, args.url)
            if self.attached and args.adb
            else None
        )
        self.page = PerfPage(
            self.cdp, os.path.join(self.out, "console.log"), target
        )
        if self.attached:
            self.cdp.call(
                "Target.activateTarget", {"targetId": self.page.target}
            )
        self.setup(args)

    def launch(self, args):
        profile = os.path.abspath(os.path.join(self.out, "chrome-profile"))
        argv = [
            "google-chrome",
            "--no-sandbox",
            "--no-first-run",
            "--remote-debugging-pipe",
            "--user-data-dir=" + profile,
            f"--window-size={args.width + 40},{args.height + 120}",
            "--disable-background-timer-throttling",
            "--disable-renderer-backgrounding",
            "--autoplay-policy=no-user-gesture-required",
            br.MUTE_AUDIO,
        ]
        if not args.headed:
            argv.append("--headless=new")
        argv += args.chrome_flags.split()
        argv.append("about:blank")
        # Chrome's own output for the whole run; handed to the child, closed
        # with the process.
        self.cdp = br.Cdp(
            argv, open(os.path.join(self.out, "chrome.log"), "w")
        )  # noqa: SIM115

    def setup(self, args):
        self.page.call(
            "Page.addScriptToEvaluateOnNewDocument", {"source": INIT_HOOK}
        )
        # The video worker, where the page has one, decodes and draws: it
        # is attached as it starts and given the same decoder hooks, and its
        # records are read beside the page's (`__perf` in either global).
        self.workers = {}
        self.page.on_event = self.on_target_event
        self.page.call(
            "Target.setAutoAttach",
            {
                "autoAttach": True,
                "waitForDebuggerOnStart": True,
                "flatten": True,
            },
        )
        try:
            gpu = self.cdp.call("SystemInfo.getInfo", timeout=10)["gpu"]
        except (KeyError, RuntimeError, TimeoutError):
            gpu = {}
        self.gpu = {
            "renderer": gpu.get("auxAttributes", {}).get("glRenderer"),
            "features": {
                k: v
                for k, v in gpu.get("featureStatus", {}).items()
                if k
                in ("2d_canvas", "gpu_compositing", "video_decode", "webgl")
            },
        }
        self.page.call("Performance.enable")
        self.page.call("Profiler.enable")
        self.page.call("Profiler.setSamplingInterval", {"interval": 500})
        self.results = {
            "windows": {},
            "env": {
                "args": {k: v for k, v in vars(args).items()},
                "gpu": self.gpu,
            },
        }
        self.note(f"gpu: {json.dumps(self.gpu)}")
        self.extra_pids = [("proxy", args.proxy_pid)] if args.proxy_pid else []
        self.battery = None
        if args.battery:
            self.battery = BatterySampler(args.adb)
            time.sleep(2)
            status = self.battery.status()
            self.note(f"battery: {status}")
            self.results["env"]["battery_status_at_start"] = status
            if status != "Discharging":
                self.note(
                    "battery: not discharging, so its current is not the drain (unplug the phone)"
                )

    def note(self, line):
        """One line of what the run did, at INFO (the page's logger)."""
        self.page.note(line)

    def on_target_event(self, msg):
        if msg.get("method") != "Target.attachedToTarget":
            return
        p = msg["params"]
        if p.get("targetInfo", {}).get("type") != "worker":
            return
        session = p["sessionId"]
        self.workers[session] = p["targetInfo"].get("url", "")
        self.note(
            "worker attached: {}".format(self.workers[session].split("/")[-1])
        )
        try:
            self.cdp.call("Runtime.enable", {}, session)
            self.cdp.call(
                "Runtime.evaluate", {"expression": WORKER_PERF_HOOK}, session
            )
            self.cdp.call("Runtime.runIfWaitingForDebugger", {}, session)
        except Exception as e:  # noqa: BLE001
            self.note(f"worker attach failed: {e}")

    def hook_workers(self):
        """The decoder hook in every worker, again: WebCodecs' interfaces are
        installed in a worker's global only once its script runs, after the
        attach, so the wrap of VideoDecoder has to wait for them. True once a
        worker's decoder is wrapped (or there is no worker)."""
        wrapped = not self.workers
        for session in list(self.workers):
            try:
                r = self.cdp.call(
                    "Runtime.evaluate",
                    {"expression": PERF_HOOK, "returnByValue": True},
                    session,
                )
                if '"decoder":true' in str(r.get("result", {}).get("value")):
                    wrapped = True
            except Exception as e:  # noqa: BLE001
                self.note(f"perf hook in the worker failed: {e}")
        return wrapped

    def worker_eval(self, js):
        """`js` in the video worker's global, or None where there is none."""
        for session in list(self.workers):
            try:
                r = self.cdp.call(
                    "Runtime.evaluate",
                    {
                        "expression": js,
                        "returnByValue": True,
                        "awaitPromise": True,
                    },
                    session,
                )
                if "exceptionDetails" in r:
                    continue
                return r["result"].get("value")
            except (OSError, RuntimeError, TimeoutError, KeyError):
                # The worker went, or the call failed: no number from it.
                continue
        return None

    def pause(self, seconds):
        time.sleep(seconds * self.args.wait_scale)

    def ev(self, js, **kw):
        return self.page.evaluate(js, **kw)

    def css(self, x, y):
        rect = self.page.canvas_rect()
        size = self.page.canvas_size()
        return (
            rect["x"] + x * rect["w"] / size["w"],
            rect["y"] + y * rect["h"] / size["h"],
        )

    def mouse(self, kind, x, y, button="none", buttons=0):
        cx, cy = self.css(x, y)
        self.page.call(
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

    def click(self, x, y):
        self.mouse("mouseMoved", x, y)
        time.sleep(0.05)
        self.mouse("mousePressed", x, y, "left", 1)
        time.sleep(0.05)
        self.mouse("mouseReleased", x, y, "left", 0)

    def key(self, code, modifiers=0):
        br.press_key(self.page, code) if not modifiers else None
        if modifiers:
            key, vk = br.KEY_CODES.get(code, (code[3].lower(), ord(code[3])))
            br.key_event(self.page, "keyDown", code, key, vk, None, modifiers)
            br.key_event(self.page, "keyUp", code, key, vk, None, modifiers)

    def type_text(self, text, gap=0.03):
        for ch in text:
            if ch == " ":
                br.press_key(self.page, "Space")
            elif ch == "\n":
                br.press_key(self.page, "Enter")
            elif ch == "-":
                br.key_event(self.page, "keyDown", "Minus", "-", 189, "-")
                br.key_event(self.page, "keyUp", "Minus", "-", 189)
            elif ch.isdigit():
                br.press_key(self.page, "Digit" + ch)
            elif ch.isalpha() and ch.isascii():
                if ch.isupper():
                    # Shift's flag on every event while it is down, as
                    # browser_repro's type_text gives it: the page lets go of
                    # a modifier an event says is up.
                    br.key_event(
                        self.page,
                        "keyDown",
                        "ShiftLeft",
                        "Shift",
                        16,
                        modifiers=8,
                    )
                    br.key_event(
                        self.page, "keyDown", "Key" + ch, ch, ord(ch), ch, 8
                    )
                    br.key_event(
                        self.page,
                        "keyUp",
                        "Key" + ch,
                        ch,
                        ord(ch),
                        modifiers=8,
                    )
                    br.key_event(self.page, "keyUp", "ShiftLeft", "Shift", 16)
                else:
                    br.press_key(self.page, "Key" + ch.upper())
            else:
                raise ValueError(f"cannot type {ch!r}")
            time.sleep(gap)

    def ctrl_c(self):
        br.key_event(self.page, "keyDown", "ControlLeft", "Control", 17)
        br.key_event(self.page, "keyDown", "KeyC", "c", 67, None, 2)
        br.key_event(self.page, "keyUp", "KeyC", "c", 67, None, 2)
        br.key_event(self.page, "keyUp", "ControlLeft", "Control", 17)

    def fresh_prompt(self):
        # Whatever a previous run left on the command line is discarded.
        self.ctrl_c()
        self.pause(0.3)
        self.type_text("clear\n")
        self.pause(0.7)

    def type_unicode(self, text):
        # The page's Keys popover types any character as a Unicode key event.
        self.ev(
            f"document.getElementById('keysText').value = {json.dumps(text)}; document.getElementById('keysType').click();"
        )

    def shot(self, name):
        data = self.ev("window.remoScreenshot()", await_promise=True)
        path = os.path.join(self.out, name + ".png")
        with open(path, "wb") as f:
            f.write(base64.b64decode(data.split(",", 1)[1]))
        self.note("shot " + path)

    def metrics(self):
        return {
            m["name"]: m["value"]
            for m in self.page.call("Performance.getMetrics")["metrics"]
        }

    def snapshot(self):
        snap = self.ev(SNAPSHOT_JS)
        snap["wperf"] = self.worker_eval(PERF_COUNTS_JS) or {
            "decodes": 0,
            "outputs": 0,
            "draws": 0,
        }
        return snap

    def perf_slices(self, a, b):
        """The decoder records made between snapshots `a` and `b`, from the
        page and the worker together, each list in time order."""
        merged = {"dec": [], "out": [], "draws": []}
        for where, key, ev in (
            ("page", "perf", self.ev),
            ("worker", "wperf", self.worker_eval),
        ):
            js = (
                # noqa: UP031  # JS, whose braces an f-string would need
                # doubled
                "(() => { const G = typeof window !== 'undefined' ? window : self; const P = G.__perf; if (!P) return null;"
                " return JSON.stringify({ dec: P.decodes.slice(%d, %d), out: P.outputs.slice(%d, %d), draws: P.draws.slice(%d, %d) }); })()"
                % (
                    a[key]["decodes"],
                    b[key]["decodes"],
                    a[key]["outputs"],
                    b[key]["outputs"],
                    a[key]["draws"],
                    b[key]["draws"],
                )
            )
            got = ev(js)
            if not got:
                continue
            part = json.loads(got)
            for k, rows in merged.items():
                rows.extend(part[k])
        for rows in merged.values():
            rows.sort(key=lambda r: r["t"])
        return merged

    # ── one measured window ──────────────────────────────────────────────
    def window(self, name, body, profile=True):
        """Run `body` as the workload `name`, measuring around it."""
        self.note(f"window {name} begins")
        s0 = self.snapshot()
        m0 = self.metrics()
        # Chrome's processes are this host's only when the run started it.
        chrome = getattr(self.cdp, "proc", None)
        c0 = cpu_sample(chrome.pid, self.extra_pids) if chrome else {}
        if chrome and not self.results["env"].get("processes"):
            self.results["env"]["processes"] = {
                k: sorted(v) for k, v in c0.items()
            }
            self.note(
                "processes: {}".format(
                    json.dumps(self.results["env"]["processes"])
                )
            )
        if profile:
            self.page.call("Profiler.start")
        t0 = time.monotonic()
        extra = body() or {}
        seconds = time.monotonic() - t0
        prof = self.page.call("Profiler.stop")["profile"] if profile else None
        c1 = cpu_sample(chrome.pid, self.extra_pids) if chrome else {}
        m1 = self.metrics()
        s1 = self.snapshot()
        w = self.summarise(
            name,
            s0,
            s1,
            m0,
            m1,
            cpu_delta(c0, c1, seconds) if chrome else {},
            seconds,
            prof,
        )
        if self.battery:
            w["battery"] = battery_summary(
                self.battery.samples, t0, t0 + seconds
            )
        w.update(extra)
        self.results["windows"][name] = w
        self.note(
            "window {}: {}".format(
                name,
                json.dumps({k: v for k, v in w.items() if k != "profile_top"}),
            )
        )
        for line in w.get("profile_top", [])[:12]:
            self.note(f"    {line}")
        return w

    def summarise(self, name, s0, s1, m0, m1, cpu, seconds, prof):
        perf = self.perf_slices(s0, s1)
        dec, out, draws = perf["dec"], perf["out"], perf["draws"]
        page = json.loads(
            self.ev(
                # noqa: UP031  # JS, whose braces an f-string would need
                # doubled
                "JSON.stringify({ msgs: __rec.ws.msgs.slice(%d, %d), sends: __rec.ws.sends.slice(%d, %d), lt: __rec.longtasks.slice(%d, %d),"
                " loaf: __rec.loaf.slice(%d, %d), events: __rec.events.slice(%d, %d) })"
                % (
                    s0["ws"]["msgs"],
                    s1["ws"]["msgs"],
                    s0["ws"]["sends"],
                    s1["ws"]["sends"],
                    s0["longtasks"],
                    s1["longtasks"],
                    s0["loaf"],
                    s1["loaf"],
                    s0["events"],
                    s1["events"],
                )
            )
        )
        msgs = page["msgs"]
        # Decoder times are epoch milliseconds; the page's own records are on
        # its performance.now(), the origin of which is `self.origin`.
        for m in msgs:
            m["abs"] = m["t"] + self.origin
        out_t = {o["ts"]: o["t"] for o in out}
        decode_lat = [out_t[d["ts"]] - d["t"] for d in dec if d["ts"] in out_t]
        present_lat, di = [], 0
        for o in out:
            while di < len(draws) and draws[di]["t"] < o["t"]:
                di += 1
            if di < len(draws):
                present_lat.append(draws[di]["t"] - o["t"])
        pipe, mi = [], 0
        for d in dec:
            while mi < len(msgs) and msgs[mi]["abs"] <= d["t"]:
                mi += 1
            if mi > 0:
                pipe.append(d["t"] - msgs[mi - 1]["abs"])
        gaps = [
            draws[i]["t"] - draws[i - 1]["t"] for i in range(1, len(draws))
        ]
        d = {
            "dec": len(dec),
            "out": len(out),
            "draws": len(draws),
            "qmax": max([x["q"] for x in dec] + [0]),
            "decodeLat": decode_lat,
            "presentLat": present_lat,
            "pipe": pipe,
            "gaps": gaps,
            "msgD": [m.get("dm") or m.get("d") or 0 for m in msgs],
            "msgN": [m["n"] for m in msgs],
            "msgCount": len(msgs),
            "sendCount": len(page["sends"]),
            "lt": [e["d"] for e in page["lt"]],
            "loaf": [e["d"] for e in page["loaf"]],
            "loafBlocking": [e["b"] for e in page["loaf"]],
            "loafScripts": [
                e["s"] for e in sorted(page["loaf"], key=lambda e: -e["d"])[:5]
            ],
            "events": [
                [e["n"], e["tgt"], round(e["d"]), round(e["p"] * 10) / 10]
                for e in page["events"]
            ],
        }
        w = {
            "seconds": round(seconds, 1),
            "frames": {
                "submitted": d["dec"],
                "decoded": d["out"],
                "painted": d["draws"],
                "fps_painted": round(d["draws"] / seconds, 1),
                "queue_max": d["qmax"],
            },
            "decode_ms": dist(d["decodeLat"]),
            "output_to_draw_ms": dist(d["presentLat"]),
            "decode_gap_ms": dist(time_gaps([x["t"] for x in dec])),
            "output_gap_ms": dist(time_gaps([o["t"] for o in out])),
            "outputs_per_draw": dist(
                per_draw([o["t"] for o in out], [x["t"] for x in draws]),
                "pictures",
            ),
            "decode_gap_buckets": gap_buckets(
                time_gaps([x["t"] for x in dec])
            ),
            "output_gap_buckets": gap_buckets(
                time_gaps([o["t"] for o in out])
            ),
            "output_handling_ms": dist([o.get("od", 0) for o in out]),
            "draw_call_ms": dist([x.get("d", 0) for x in draws]),
            "last_msg_to_decode_ms": dist(d["pipe"]),
            "draw_gap_ms": dist(d["gaps"]),
            "ws": {
                "messages": d["msgCount"],
                "bytes_in": s1["ws"]["msgBytes"] - s0["ws"]["msgBytes"],
                "sends": d["sendCount"],
                "bytes_out": s1["ws"]["sendBytes"] - s0["ws"]["sendBytes"],
                "msg_bytes": dist(d["msgN"], "B"),
                "msg_main_thread_ms": dist(d["msgD"]),
                "handler_ms_total": round(
                    s1["ws"]["handlerMs"] - s0["ws"]["handlerMs"], 1
                ),
                "task_ms_total": round(
                    s1["ws"]["taskMs"] - s0["ws"]["taskMs"], 1
                ),
            },
            "longtasks": {"count": len(d["lt"]), "ms": dist(d["lt"])},
            "loaf": {
                "count": len(d["loaf"]),
                "ms": dist(d["loaf"]),
                "blocking_ms": dist(d["loafBlocking"]),
                "top_scripts": d["loafScripts"],
            },
            "ui_events_over_16ms": d["events"][:40],
            "cpu_percent_of_a_core": {k: round(v, 1) for k, v in cpu.items()},
            "main_thread": {
                k: round((m1.get(k, 0) - m0.get(k, 0)) * 1000, 1)
                for k in (
                    "TaskDuration",
                    "ScriptDuration",
                    "LayoutDuration",
                    "RecalcStyleDuration",
                    "V8CompileDuration",
                )
            },
            "memory": {
                "js_heap_mb": round((s1["jsHeap"] or 0) / 1e6, 1),
                "wasm_mb": round((s1["wasmBytes"] or 0) / 1e6, 1),
                "dom_elements": s1.get("domNodes"),
                "log_elements": s1.get("logNodes"),
                "js_heap_total_mb_cdp": round(
                    m1.get("JSHeapTotalSize", 0) / 1e6, 1
                ),
                "dom_nodes": m1.get("Nodes"),
                "listeners": m1.get("JSEventListeners"),
            },
        }
        if prof:
            path = os.path.join(self.out, name + ".cpuprofile")
            with open(path, "w") as f:
                json.dump(prof, f)
            w["profile_top"] = profile_top(prof)
        return w

    # ── the session ──────────────────────────────────────────────────────
    def connect(self):
        self.page.navigate(self.args.url)
        self.note("loaded " + self.args.url)
        nav = self.ev(
            "JSON.stringify(performance.getEntriesByType('navigation')[0] || {})"
        )
        res = self.ev(
            "JSON.stringify(performance.getEntriesByType('resource').map(r => ({n: r.name.split('/').pop(), t: Math.round(r.responseEnd - r.startTime), b: r.transferSize, e: r.encodedBodySize, d: r.decodedBodySize})))"
        )
        self.results["env"]["navigation"] = json.loads(nav)
        self.results["env"]["resources"] = json.loads(res)
        self.note(f"resources: {res}")
        self.page.note(f"perf hook in the page: {self.ev(PERF_HOOK)}")
        self.origin = self.ev("performance.timeOrigin")
        ns = argparse.Namespace(
            user=self.args.user,
            host=self.args.host,
            port=self.args.port,
            domain="",
            display=self.args.display,
            width=self.args.width,
            height=self.args.height,
            expect_refusal=False,
            clipboard=None,
            clipboard_controls=None,
            clipboard_auto=False,
        )
        t = time.monotonic()
        ok = br.connect(self.page, ns, os.environ["RDP_PASSWORD"])
        self.results["env"]["connect_s"] = round(time.monotonic() - t, 2)
        self.results["env"]["wasm_init"] = self.ev("__rec.wasmInit")
        self.note(
            "wasm init: {}".format(
                json.dumps(self.results["env"]["wasm_init"])
            )
        )
        if not ok:
            raise SystemExit("connect failed")
        # The worker's decoder hook, before its first decoder: its interfaces
        # come after the attach, and the first picture is seconds away.
        hooked = self.hook_workers()
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            if not hooked:
                hooked = self.hook_workers()
            counts = self.snapshot()
            if counts["perf"]["draws"] > 0 or counts["wperf"]["draws"] > 0:
                break
            time.sleep(0.1)
        self.note(
            "decoder hook in the worker: %s"
            % ("wrapped" if hooked else "not wrapped")
        )
        self.results["env"]["first_paint_s"] = round(time.monotonic() - t, 2)
        self.note(
            "first picture {:.2f} s after Connect".format(
                self.results["env"]["first_paint_s"]
            )
        )
        time.sleep(1.5)

    def sign_in(self):
        # The greeter lists the test account; its password goes through the
        # page's Keys popover, which types any character.
        self.shot("greeter")
        size = self.page.canvas_size()
        # A click on the empty top of the greeter focuses the canvas; the
        # list has its first account focused, so Down then Enter picks the
        # second, the test account, whatever the resolution.
        self.click(size["w"] // 2, size["h"] // 10)
        self.pause(0.5)
        br.press_key(self.page, "ArrowDown")
        self.pause(0.5)
        br.press_key(self.page, "Enter")
        self.pause(2.5)
        self.shot("password-prompt")
        pw = os.environ.get("RDP_TEST_PASSWORD", "")
        if not pw:
            raise SystemExit("no RDP_TEST_PASSWORD")
        self.ev(
            f"document.getElementById('keysText').value = {json.dumps(pw)}; document.getElementById('keysType').click();"
        )
        self.pause(0.5)
        br.press_key(self.page, "Enter")
        self.note("signed in (waiting for the desktop)")
        self.pause(12)
        self.shot("desktop")

    def terminal_present(self):
        # A maximized terminal shows its prompt at the top left: bright text
        # over a dark background (the overview is dark there with no text, any
        # other window is light). The JS counts the pixels;
        # `looks_like_terminal` classifies, so the thresholds live in one place
        # a doctest holds.
        s = self.ev(
            "(async () => { const d = await window.remoPixels(0, 60, 400, 70); let dark = 0, bright = 0;"
            " for (let i = 0; i < d.length; i += 4) { const m = Math.max(d[i], d[i + 1], d[i + 2]); if (m < 60) dark++; else if (m > 150) bright++; }"
            " return { dark, bright, n: d.length / 4 }; })()",
            await_promise=True,
        )
        return looks_like_terminal(s["dark"], s["bright"], s["n"])

    def wait_for_terminal(self, seconds):
        # Poll for the prompt rather than trust a fixed wait: a cold session's
        # first launch of ptyxis is late (measured 2026-10-29), which is why
        # the 1280x800 runs, taken first and cold, saw no terminal while the
        # 4K runs after them, warm, did (todo.md).
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if self.terminal_present():
                return True
            time.sleep(0.5)
        return False

    def require_terminal(self, what):
        # The terminal must have the focus before a workload types into it: a
        # lost focus (the overview open) would send the keys to the Activities
        # search and measure it (the 2026-10-30 flake typed the scroll command
        # into the search). Dismiss the overview once, then fail the run rather
        # than measure the wrong thing.
        if self.terminal_present():
            return
        self.note(
            f"{what}: the terminal has lost the focus, dismissing the overview"
        )
        br.press_key(self.page, "Escape")
        self.pause(1.5)
        if self.terminal_present():
            return
        self.shot(f"no-terminal-{what}")
        raise SystemExit(f"{what}: the terminal did not have the focus")

    def open_terminal(self):
        # The overview's search (Super, then the name): its first result is
        # the terminal, once the search has finished, which a fresh session
        # takes a few seconds over (the run dialog launched nothing for
        # `ptyxis`, measured 2026-10-29). Alt+F10 toggles maximization
        # without a Super chord, since Super alone opens the overview; the
        # prompt must then show at the top left before the workloads go on.
        #
        # A click on the desktop first, so the first Super reaches a focused
        # canvas: after the idle window's quiet the very first key was
        # swallowed and attempt 1 opened no overview, costing a retry every
        # run.
        size = self.page.canvas_size()
        self.click(size["w"] // 2, size["h"] // 2)
        self.pause(0.5)
        for attempt in range(5):
            br.key_event(self.page, "keyDown", "MetaLeft", "Meta", 91)
            br.key_event(self.page, "keyUp", "MetaLeft", "Meta", 91)
            self.pause(1.5)
            self.type_text("terminal")
            # Let the search populate before Enter: a cold session's first
            # search for ptyxis is slow, and Enter on an empty result closes
            # the overview with nothing launched, which is what the 1280x800
            # runs hit (they run first, cold).
            self.pause(7)
            br.press_key(self.page, "Enter")
            self.pause(3)
            if self.args.maximize:
                br.key_event(self.page, "keyDown", "AltLeft", "Alt", 18)
                br.key_event(self.page, "keyDown", "F10", "F10", 121, None, 1)
                br.key_event(self.page, "keyUp", "F10", "F10", 121, None, 1)
                br.key_event(self.page, "keyUp", "AltLeft", "Alt", 18)
                self.pause(2)
            # Poll for the prompt: a late launch arrives within a few seconds,
            # and a later attempt is warm, so the loop clears the cold start
            # the old fixed waits lost.
            if self.wait_for_terminal(12):
                self.fresh_prompt()
                if self.terminal_present():
                    break
            self.note(
                f"no terminal prompt at the top left after attempt {attempt + 1}"
            )
            self.shot(f"no-terminal-{attempt + 1}")
            br.press_key(self.page, "Escape")
            self.pause(1.5)
        else:
            raise SystemExit("the terminal did not open")
        self.shot("terminal")

    def hover_latency(self, spots, rounds):
        samples = []
        for i in range(rounds):
            x, y = spots[i % len(spots)]
            self.ev(PATCH_WATCH_JS % (x, y, 24), await_promise=True)
            self.mouse("mouseMoved", x, y)
            t = time.monotonic()
            while time.monotonic() - t < 3.5:
                w = self.ev("window.__watch")
                if w["done"]:
                    break
                time.sleep(0.01)
            moves = self.ev(
                f'__rec.input.slice({w["inputIndex"]}).filter(e => e.type === "pointermove").map(e => e.t)'
            )
            if w["changedAt"] and moves:
                samples.append(w["changedAt"] - moves[0])
            else:
                samples.append(-1)
            time.sleep(0.8)
        return samples

    def typing_latency(self, text, gap):
        self.require_terminal("typing")
        start = self.ev("({i: __rec.input.length, s: __rec.ws.sends.length})")
        before = self.snapshot()
        for ch in text:
            self.type_text(ch, gap=0)
            time.sleep(gap)
        time.sleep(1.0)
        self.ctrl_c()
        after = self.snapshot()
        outs = [o["t"] for o in self.perf_slices(before, after)["out"]]
        page = json.loads(
            self.ev(
                # noqa: UP031  # JS, whose braces an f-string would need
                # doubled
                "JSON.stringify({ keys: __rec.input.slice(%d).filter((e) => e.type === 'keydown' && e.code !== 'ControlLeft' && e.code !== 'KeyC').map((e) => e.t),"
                " sends: __rec.ws.sends.slice(%d).map((s) => s.t) })"
                % (start["i"], start["s"])
            )
        )
        to_wire, to_picture = [], []
        for k in page["keys"]:
            s_ = next((t for t in page["sends"] if t >= k), None)
            if s_ is not None:
                to_wire.append(s_ - k)
            k_abs = k + self.origin
            o = next((t for t in outs if t >= k_abs), None)
            if o is not None:
                to_picture.append(o - k_abs)
        return {
            "keys": len(page["keys"]),
            "key_to_wire_ms": dist(to_wire),
            "key_to_decoded_picture_ms": dist(to_picture),
        }

    def run(self):
        a = self.args
        self.connect()
        self.window("greeter_idle", lambda: time.sleep(a.idle))
        if a.greeter_only:
            return
        self.sign_in()
        self.window("idle", lambda: time.sleep(a.idle))
        self.open_terminal()
        if a.hover_rounds:
            # The terminal's close and menu buttons light up under the pointer.
            size = self.page.canvas_size()
            if a.maximize:
                # Maximized, Ptyxis's close and menu buttons sit at the top
                # right of the screen.
                spots = [(size["w"] - 23, 55), (size["w"] - 63, 55)]
            else:
                # Opened centred, 730x540 at 1280x800: the same buttons at the
                # window's top right.
                cx, cy = size["w"] // 2, size["h"] // 2
                spots = [(cx + 342, cy - 229), (cx + 302, cy - 229)]
            self.window(
                "hover",
                lambda: {
                    "hover_ms": self.hover_latency(spots, a.hover_rounds)
                },
                profile=False,
            )
        self.window("scroll", self.scroll_workload)
        self.window(
            "typing",
            lambda: self.typing_latency(
                "the quick brown fox jumps over the lazy dog 0123456789 " * 2,
                0.12,
            ),
        )
        self.sign_out()

    def scroll_workload(self):
        # Bounded by `timeout`, so the scroll ends with its window whatever
        # the terminal makes of a Ctrl+C under the flood (at 4K it took
        # none of four, 2026-10-30).
        self.require_terminal("scroll")
        self.type_text(
            f"timeout {max(1, int(self.args.scroll) - 1)} seq 1 1000000000\n"
        )
        if self.args.ui_under_load:
            self.ui_cycles(self.args.scroll)
        else:
            time.sleep(self.args.scroll / 2)
            self.shot("scrolling")
            time.sleep(self.args.scroll / 2)
        self.stop_scroll()
        self.fresh_prompt()

    def stop_scroll(self):
        # Ctrl+C until the pictures stop coming: under the flood the first
        # one is sometimes late to take, and a scroll still running would
        # count as the typing's pictures.
        for _ in range(4):
            self.ctrl_c()
            time.sleep(1.5)
            a = self.snapshot()
            time.sleep(1.0)
            b = self.snapshot()
            if (
                b["perf"]["decodes"]
                + b["wperf"]["decodes"]
                - a["perf"]["decodes"]
                - a["wperf"]["decodes"]
                <= 3
            ):
                return
            self.note("the scroll goes on after Ctrl+C, sent again")
        self.note("the scroll did not stop")

    def ui_cycles(self, seconds):
        # Click the bar's Settings button (opens the session window), then
        # again (closes it), while the scroll runs.
        end = time.monotonic() + seconds
        cycles = 0
        while time.monotonic() < end:
            for _ in range(2):
                r = self.ev(
                    "(() => { const b = document.getElementById('settingsBtn'); if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2, w: r.width }; })()"
                )
                if not r or not r["w"]:
                    self.note("settings button not visible")
                    time.sleep(0.5)
                    continue
                self.page.call(
                    "Input.dispatchMouseEvent",
                    {"type": "mouseMoved", "x": r["x"], "y": r["y"]},
                )
                self.page.call(
                    "Input.dispatchMouseEvent",
                    {
                        "type": "mousePressed",
                        "x": r["x"],
                        "y": r["y"],
                        "button": "left",
                        "buttons": 1,
                        "clickCount": 1,
                    },
                )
                self.page.call(
                    "Input.dispatchMouseEvent",
                    {
                        "type": "mouseReleased",
                        "x": r["x"],
                        "y": r["y"],
                        "button": "left",
                        "buttons": 0,
                        "clickCount": 1,
                    },
                )
                time.sleep(0.7)
            cycles += 1
            if cycles == 3:
                self.shot("scrolling")
        # The window must be closed and the desktop focused again before the
        # keys that follow, or they go to the page's own controls.
        if self.ev(
            "(() => { const w = document.getElementById('sessionWin'); return !!w && !w.hidden && w.offsetParent !== null; })()"
        ):
            br.press_key(self.page, "Escape")
            time.sleep(0.5)
        self.ev("document.getElementById('rdp-canvas').focus()")
        return {"ui_cycles": cycles}

    def sign_out(self):
        self.fresh_prompt()
        self.type_unicode("gnome-session-quit --logout --no-prompt")
        time.sleep(0.5)
        br.press_key(self.page, "Enter")
        time.sleep(6)
        self.shot("after-logout")

    def finish(self):
        with open(os.path.join(self.out, "results.json"), "w") as f:
            json.dump(self.results, f, indent=1)
        self.note(
            "results in {}".format(os.path.join(self.out, "results.json"))
        )
        if self.battery:
            self.battery.stop()
        if self.attached:
            # Its own tab alone; the person's browser stays open.
            try:
                self.cdp.call(
                    "Target.closeTarget",
                    {"targetId": self.page.target},
                    timeout=10,
                )
            except (RuntimeError, TimeoutError) as e:
                self.note(f"the run's tab did not close: {e}")
            self.cdp.close(browser=False)
        else:
            self.cdp.close()


def profile_top(prof, n=25):
    nodes = {nd["id"]: nd for nd in prof["nodes"]}
    self_us = {}
    for sid, dt in zip(prof["samples"], prof["timeDeltas"]):
        self_us[sid] = self_us.get(sid, 0) + dt
    total = sum(self_us.values()) or 1
    by_fn = {}
    for sid, us in self_us.items():
        cf = nodes[sid]["callFrame"]
        url = cf.get("url", "")
        name = cf.get("functionName") or "(anonymous)"
        where = url.split("/")[-1]
        if where:
            where += f":{cf.get('lineNumber', -1) + 1}"
        key = f"{name} {where}"
        by_fn[key] = by_fn.get(key, 0) + us
    rows = sorted(by_fn.items(), key=lambda kv: -kv[1])[:n]
    return [
        f"{us * 100 / total:5.1f}% {us / 1000:7.1f} ms  {k}" for k, us in rows
    ]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--url", default="http://localhost:9000/")
    ap.add_argument("--user", required=True)
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--port", default=3389, type=int)
    ap.add_argument("--width", default=1280, type=int)
    ap.add_argument("--height", default=800, type=int)
    ap.add_argument("--display", default=None)
    ap.add_argument("--out", required=True)
    ap.add_argument("--idle", default=15, type=float)
    ap.add_argument("--scroll", default=15, type=float)
    ap.add_argument("--hover-rounds", default=8, type=int)
    ap.add_argument("--greeter-only", action="store_true")
    ap.add_argument("--headed", action="store_true")
    ap.add_argument(
        "--proxy-pid",
        type=int,
        default=0,
        help='sample this process as "proxy"',
    )
    ap.add_argument(
        "--chrome-flags",
        default="--use-angle=gl-egl --ignore-gpu-blocklist",
        help="extra Chrome flags; the default takes the host GPU in headless Chrome (SwiftShader otherwise)",
    )
    ap.add_argument(
        "--ui-under-load",
        action="store_true",
        help="open and close the session window during the scroll",
    )
    ap.add_argument(
        "--wait-scale",
        type=float,
        default=1.0,
        help="multiply the waits between steps (2 on a slow link)",
    )
    ap.add_argument(
        "--maximize",
        action="store_true",
        help="maximize the terminal before the scroll (Alt+F10)",
    )
    ap.add_argument(
        "--cdp",
        type=int,
        default=0,
        metavar="PORT",
        help="attach to a Chrome already running with its DevTools on 127.0.0.1:PORT (a phone's, through"
        " `adb forward tcp:PORT localabstract:chrome_devtools_remote`): the run opens and closes a tab"
        " of its own and leaves the browser open",
    )
    ap.add_argument(
        "--adb",
        default=None,
        metavar="SERIAL",
        help="the phone, as adb names it: with --cdp its Chrome is asked to open the run's tab by an"
        " intent, since it opens none for the protocol",
    )
    ap.add_argument(
        "--battery",
        action="store_true",
        help="with --adb, sample the phone's battery current and voltage every half second and"
        " report each window's mean; unplugged, or the charger is what it measures",
    )
    ap.add_argument(
        "-v",
        "--verbose",
        action="store_true",
        help="say every DevTools call, wait and page load at DEBUG, on stdout as in the console log",
    )
    args = ap.parse_args()
    if args.battery and not args.adb:
        ap.error("--battery reads the phone --adb names")
    harness_log.setup(args.verbose)
    run = Run(args)
    try:
        run.run()
    finally:
        run.finish()


if __name__ == "__main__":
    main()
