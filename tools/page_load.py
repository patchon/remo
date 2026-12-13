#!/usr/bin/env python3
"""What a visit to the page downloads, and when its card takes input.

    python3 tools/page_load.py --url before=http://127.0.0.1:9771/ \\
        --url after=http://127.0.0.1:9772/ [--runs 3] [--net none,fast4g,slow4g] [--cpu 4] [--out DIR]

The benchmark behind a change to what the page loads (RD-2 and P-17 of
docs/audit/2026-11-06-release-review/): it needs a running proxy for each
build compared, and connects to nothing through them.

Each run starts headless Chrome on a fresh profile, so nothing is cached,
and makes two visits: the first, and a revisit (about:blank, then the page
again, with the service worker the first visit registered in control). Of
each it records two things:

- What the visit put on the wire: every response the proxy sent, its head
  and its body as sent (brotli, as Chrome asks for it), counted by a relay
  on loopback between Chrome and the proxy, a request at a time. That sees
  what DevTools does not report with its bytes, the video worker's own
  script and the service worker's, and what tools/perf_session.py, which
  reads the window's resource entries, cannot see at all: the worker's
  second input.mjs, the favicon and sw.js.
- When the card takes input: the moment the page's module adds the card
  form's submit listener, which is when Connect does something, measured
  from the document's navigation start by a script Chrome runs before any of
  the page's; with first contentful paint and the load event beside it.

The builds named by --url are visited in turn within each run and network,
so that a change in the host's load falls on all of them alike. --net names
the networks, each Chrome's own throttling of the page
(Network.emulateNetworkConditions), which Chrome applies to the requests of
the video worker the page starts too: none (loopback as it is); fast4g,
70 ms and 9 Mbit/s down, 3 up; slow4g, Lighthouse's slow 4G, 150 ms and
1.6 Mbit/s down, 750 kbit/s up. --cpu slows the page's CPU as a phone's.

The bytes of a build do not move between runs, so a difference in them is a
result at once; the times do, and a difference within their runs' spread is
none (CLAUDE.md, "No performance change without a before/after
benchmark"). The summary gives each time's median and range over the runs;
--out keeps every run as JSON.
"""

import argparse
import asyncio
import json
import logging
import os
import shutil
import statistics
import sys
import tempfile
import threading
import time
import urllib.parse

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import browser_repro as br  # beside this file, found through the path above
import harness_log

log = logging.getLogger(__name__)

NETWORKS = {
    "none": None,
    "fast4g": {
        "offline": False,
        "latency": 70,
        "downloadThroughput": 9_000_000 / 8,
        "uploadThroughput": 3_000_000 / 8,
    },
    "slow4g": {
        "offline": False,
        "latency": 150,
        "downloadThroughput": 1_600_000 / 8,
        "uploadThroughput": 750_000 / 8,
    },
}

# Before any of the page's scripts: the moment the card form gets its submit
# listener, which the page adds once its module has wired the card.
MARKS = r"""
(() => {
  if (window.top !== window) return;
  const marks = window.__pageLoad = {};
  const add = EventTarget.prototype.addEventListener;
  EventTarget.prototype.addEventListener = function (type, listener, options) {
    if (type === 'submit' && this && this.id === 'loginForm' && marks.wired === undefined) {
      marks.wired = performance.now();
    }
    return add.call(this, type, listener, options);
  };
})();
"""

COLLECT = r"""
JSON.stringify({
  wired: window.__pageLoad && window.__pageLoad.wired,
  fcp: (performance.getEntriesByName('first-contentful-paint')[0] || {}).startTime,
  load: (performance.getEntriesByType('navigation')[0] || {}).loadEventEnd,
  controlled: Boolean(navigator.serviceWorker && navigator.serviceWorker.controller),
})
"""


def response_length(head):
    """A response head's Content-Length, or None where it has none.

    >>> response_length(b'HTTP/1.1 200 OK\\r\\ncontent-type: text/html\\r\\nContent-Length: 42')
    42
    >>> response_length(b'HTTP/1.1 101 Switching Protocols\\r\\nupgrade: websocket') is None
    True
    """
    for line in head.split(b"\r\n")[1:]:
        name, _, value = line.partition(b":")
        if name.strip().lower() == b"content-length":
            return int(value.strip())
    return None


def request_path(head):
    """A request head's path, its query left out.

    >>> request_path(b'GET /pkg/rdp_wasm.js?x=1 HTTP/1.1\\r\\nhost: 127.0.0.1')
    '/pkg/rdp_wasm.js'
    """
    target = head.split(b"\r\n", 1)[0].split(b" ")[1].decode("latin-1")
    return urllib.parse.urlsplit(target).path


class Relay:
    """A relay on loopback in front of the proxy at `host:port` that counts
    what each response put on the wire, its head and its body, under the
    phase the probe set when the request came."""

    def __init__(self, host, port):
        self.target = (host, port)
        self.phase = None
        self.responses = []  # (phase, path, bytes)
        self.in_flight = 0  # requests whose response has not ended
        self.lock = threading.Lock()
        self.loop = asyncio.new_event_loop()
        ready = threading.Event()
        threading.Thread(target=self._run, args=(ready,), daemon=True).start()
        ready.wait()

    def _run(self, ready):
        asyncio.set_event_loop(self.loop)
        self.server = self.loop.run_until_complete(
            asyncio.start_server(self._handle, "127.0.0.1", 0)
        )
        self.port = self.server.sockets[0].getsockname()[1]
        ready.set()
        self.loop.run_forever()

    def taken(self, phase):
        """The responses counted under `phase`: [(path, bytes)]."""
        with self.lock:
            return [(path, n) for p, path, n in self.responses if p == phase]

    async def _handle(self, reader, writer):
        try:
            up_reader, up_writer = await asyncio.open_connection(*self.target)
        except OSError as e:
            log.warning("relay: cannot reach %s:%d: %s", *self.target, e)
            writer.close()
            return
        asked = asyncio.Queue()
        await asyncio.gather(
            self._requests(reader, up_writer, asked),
            self._responses(up_reader, writer, asked),
        )

    async def _requests(self, reader, writer, asked):
        buf = b""
        try:
            while data := await reader.read(65536):
                writer.write(data)
                await writer.drain()
                buf += data
                while b"\r\n\r\n" in buf:
                    head, buf = buf.split(b"\r\n\r\n", 1)
                    self.in_flight += 1
                    asked.put_nowait((self.phase, request_path(head)))
        except (ConnectionError, asyncio.CancelledError):
            pass
        finally:
            writer.close()

    async def _responses(self, reader, writer, asked):
        buf = b""
        current = None  # [phase, path, bytes so far, body bytes still to come]
        try:
            while data := await reader.read(65536):
                writer.write(data)
                await writer.drain()
                buf += data
                while True:
                    if current is None:
                        if b"\r\n\r\n" not in buf:
                            break
                        head, buf = buf.split(b"\r\n\r\n", 1)
                        length = response_length(head)
                        phase, path = (
                            asked.get_nowait()
                            if not asked.empty()
                            else (self.phase, "?")
                        )
                        if length is None:
                            # A response without a length (an upgrade): what
                            # follows is not counted as the page's.
                            with self.lock:
                                self.responses.append(
                                    (phase, path, len(head) + 4)
                                )
                            self.in_flight -= 1
                            buf = b""
                            break
                        current = [phase, path, len(head) + 4, length]
                    take = min(current[3], len(buf))
                    current[2] += take
                    current[3] -= take
                    buf = buf[take:]
                    if current[3]:
                        break
                    with self.lock:
                        self.responses.append(tuple(current[:3]))
                    self.in_flight -= 1
                    current = None
        except (ConnectionError, asyncio.CancelledError):
            pass
        finally:
            writer.close()


class Browser:
    """Headless Chrome on a fresh profile and its one page, throttled as
    --net and --cpu say."""

    def __init__(self, chrome, net, cpu=1):
        self.profile = tempfile.mkdtemp(prefix="remo-page-load-")
        # noqa: SIM115
        self.chrome_log = open(os.path.join(self.profile, "chrome.log"), "w")
        argv = [
            chrome,
            "--headless=new",
            "--no-first-run",
            "--no-default-browser-check",
            "--remote-debugging-pipe",
            "--user-data-dir=" + os.path.join(self.profile, "chrome"),
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-sync",
            "--window-size=1320,920",
            "about:blank",
        ]
        self.cdp = br.Cdp(argv, self.chrome_log)
        self.net = NETWORKS[net]
        threading.Thread(target=self._pump, daemon=True).start()
        target = self.cdp.call("Target.createTarget", {"url": "about:blank"})[
            "targetId"
        ]
        self.session = self.cdp.call(
            "Target.attachToTarget", {"targetId": target, "flatten": True}
        )["sessionId"]
        for domain in ("Page", "Runtime", "Network"):
            self.call(domain + ".enable")
        self.call("Page.addScriptToEvaluateOnNewDocument", {"source": MARKS})
        if self.net:
            self.call("Network.emulateNetworkConditions", self.net)
        if cpu != 1:
            self.call("Emulation.setCPUThrottlingRate", {"rate": cpu})
        self.call(
            "Target.setAutoAttach",
            {
                "autoAttach": True,
                "waitForDebuggerOnStart": True,
                "flatten": True,
            },
        )

    def call(self, method, params=None, session=None, timeout=60):
        return self.cdp.call(method, params, session or self.session, timeout)

    def _pump(self):
        # Each worker the page starts waits for the debugger, as the page asked
        # (Target.setAutoAttach), and is let go from a thread of its own: a
        # service worker answers nothing while it waits, so a call into one
        # here would hold every later attachment, the video worker's among
        # them. Nothing is set on a worker: Chrome throttles a dedicated
        # worker's requests as its page's (its own session answers "Not
        # supported"; the worker's input.mjs took 628 ms at slow4g against
        # 6 ms unthrottled, 2026-11-07), and a service worker fetches
        # nothing at a visit, its script fetched before it runs.
        while (message := self.cdp.events.get()) is not None:
            if message.get("method") != "Target.attachedToTarget":
                continue
            if message["params"]["targetInfo"]["type"] != "page":
                threading.Thread(
                    target=self._release,
                    args=(message["params"]["sessionId"],),
                    daemon=True,
                ).start()

    def _release(self, session):
        try:
            self.cdp.call(
                "Runtime.runIfWaitingForDebugger", {}, session, timeout=10
            )
        except (RuntimeError, TimeoutError) as e:
            log.warning("a worker was not let go: %s", e)

    def evaluate(self, expression):
        result = self.call(
            "Runtime.evaluate",
            {"expression": expression, "returnByValue": True},
            timeout=30,
        )
        return result.get("result", {}).get("value")

    def visit(self, url, relay, phase, settle):
        """Load `url`, wait for the card to take input and the network to be
        quiet for `settle` seconds, and return what the visit took."""
        self.call("Page.navigate", {"url": "about:blank"})
        time.sleep(0.3)
        relay.phase = phase
        self.call("Page.navigate", {"url": url})
        deadline = time.monotonic() + 120
        marks = {}
        while time.monotonic() < deadline:
            try:
                marks = json.loads(self.evaluate(COLLECT) or "{}")
            except (RuntimeError, TimeoutError, ValueError):
                marks = {}
            if marks.get("wired") is not None and marks.get("load"):
                break
            time.sleep(0.05)
        else:
            raise RuntimeError(
                f"{url}: the card took no input within two minutes"
            )
        # Then until nothing is on its way and nothing new came for a while:
        # the workers' fetches go on after the card is wired.
        quiet_since, count = time.monotonic(), len(relay.taken(phase))
        while (
            time.monotonic() - quiet_since < settle
            and time.monotonic() < deadline
        ):
            time.sleep(0.1)
            now = len(relay.taken(phase))
            if now != count or relay.in_flight:
                quiet_since, count = time.monotonic(), now
        marks = json.loads(self.evaluate(COLLECT) or "{}")
        responses = relay.taken(phase)
        return {
            "bytes": sum(n for _, n in responses),
            "requests": len(responses),
            "responses": responses,
            **marks,
        }

    def close(self):
        self.cdp.close()
        self.chrome_log.close()
        shutil.rmtree(self.profile, ignore_errors=True)


def summary(results, builds, nets):
    """The lines that sum the runs up: per network and build, each visit's
    bytes (the same in every run, or each run's) and the times' medians and
    ranges in milliseconds.

    >>> rows = [{'build': 'a', 'net': 'none', 'visit': 'first', 'bytes': 900, 'requests': 11,
    ...          'wired': w, 'fcp': 50.0, 'load': 120.0} for w in (100.0, 110.0, 130.0)]
    >>> print('\\n'.join(summary(rows, ['a'], ['none'])))
    none     a        first    900 bytes in 11 responses; card takes input 110 ms (100..130), FCP 50 ms, load 120 ms
    """
    lines = []
    for net in nets:
        for build in builds:
            for visit in ("first", "revisit"):
                runs = [
                    r
                    for r in results
                    if (r["build"], r["net"], r["visit"])
                    == (build, net, visit)
                ]
                if not runs:
                    continue
                sizes = sorted({r["bytes"] for r in runs})
                size = (
                    str(sizes[0])
                    if len(sizes) == 1
                    else "/".join(str(r["bytes"]) for r in runs)
                )
                counts = sorted({r["requests"] for r in runs})
                count = (
                    str(counts[0])
                    if len(counts) == 1
                    else "/".join(str(r["requests"]) for r in runs)
                )

                def ms(key, runs=runs):
                    values = [r[key] for r in runs if r.get(key) is not None]
                    if not values:
                        return "-"
                    median = statistics.median(values)
                    if len(values) == 1:
                        return f"{median:.0f} ms"
                    return f"{median:.0f} ms ({min(values):.0f}..{max(values):.0f})"

                lines.append(
                    f"{net:<8} {build:<8} {visit:<8} {size} bytes in {count} responses; "
                    f"card takes input {ms('wired')}, FCP {ms('fcp').split(' (')[0]}, "
                    f"load {ms('load').split(' (')[0]}"
                )
    return lines


def build_url(word):
    """A --url's name and address: `name=URL`, or the URL alone, named by
    its port.

    >>> build_url('before=http://127.0.0.1:9771/')
    ('before', 'http://127.0.0.1:9771/')
    >>> build_url('http://127.0.0.1:9772/')
    ('9772', 'http://127.0.0.1:9772/')
    """
    name, sep, url = word.partition("=")
    if not sep or "://" in name:
        url = word
        name = str(urllib.parse.urlsplit(url).port)
    return name, url


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument(
        "--url",
        action="append",
        required=True,
        metavar="[NAME=]URL",
        help="a running proxy of a build to visit; give it once a build",
    )
    ap.add_argument(
        "--runs",
        type=int,
        default=3,
        help="fresh profiles a build and network (3)",
    )
    ap.add_argument(
        "--net",
        default="none,fast4g,slow4g",
        help="networks, of: " + ", ".join(NETWORKS),
    )
    ap.add_argument(
        "--cpu",
        type=float,
        default=1,
        help="the page's CPU slowed this many times (Chrome's CPU throttling), 4 for a phone",
    )
    ap.add_argument(
        "--settle",
        type=float,
        default=1.5,
        help="seconds with no response that end a visit, once the card takes input",
    )
    ap.add_argument("--chrome", default="google-chrome")
    ap.add_argument("--out", help="a directory for every run as JSON")
    ap.add_argument("-v", "--verbose", action="store_true")
    args = ap.parse_args()
    harness_log.setup(args.verbose)
    nets = args.net.split(",")
    for net in nets:
        if net not in NETWORKS:
            ap.error(f"unknown network {net}")
    builds = [build_url(word) for word in args.url]
    relays = {}
    for name, url in builds:
        parts = urllib.parse.urlsplit(url)
        relay = Relay(parts.hostname, parts.port or 80)
        relays[name] = (
            relay,
            parts._replace(netloc=f"127.0.0.1:{relay.port}").geturl(),
        )
    results = []
    for run in range(args.runs):
        for net in nets:
            for name, _ in builds:
                relay, url = relays[name]
                browser = Browser(args.chrome, net, args.cpu)
                try:
                    for visit in ("first", "revisit"):
                        row = browser.visit(
                            url, relay, (run, net, name, visit), args.settle
                        )
                        row.update(build=name, net=net, visit=visit, run=run)
                        results.append(row)
                        log.info(
                            "run %d %s %s %s: %d bytes in %d responses, card takes input at %.0f ms",
                            run + 1,
                            net,
                            name,
                            visit,
                            row["bytes"],
                            row["requests"],
                            row["wired"],
                        )
                finally:
                    browser.close()
    if args.out:
        os.makedirs(args.out, exist_ok=True)
        with open(os.path.join(args.out, "page_load.json"), "w") as f:
            json.dump(results, f, indent=1)
    names = [name for name, _ in builds]
    print("\n".join(summary(results, names, nets)))
    for name in names:
        for visit in ("first", "revisit"):
            row = next(
                r for r in results if (r["build"], r["visit"]) == (name, visit)
            )
            print(
                f"{name} {visit}: "
                + ", ".join(f"{path} {n}" for path, n in row["responses"])
            )


if __name__ == "__main__":
    main()
