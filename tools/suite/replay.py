#!/usr/bin/env python3
"""The test suite's replay: a recorded session played back to the page as it
ships and to FreeRDP's whole client, and the two pictures compared at every
hold (docs/design/2026-11-17-the-test-suite.md, 2 to 5).

    python3 tools/suite/replay.py run RECORDING... [--speed N|max] [--bound LUMA,CHROMA]
    python3 tools/suite/replay.py lag RECORDING... [--budget-ms N] [--delay-ms N]
    python3 tools/suite/replay.py cost RECORDING... [--cpu-slowdown N] [--server-suite aes-256-gcm]
    python3 tools/suite/replay.py oracle RECORDING...
    python3 tools/suite/replay.py view RECORDING [--port 9300]

`run` plays each recording to headless Chrome through a proxy of its own,
reads the canvas each time the replay stands still, and holds it to FreeRDP's
picture of the same bytes: equal where no H.264 picture has come, within
the bound where one has. FreeRDP's pictures are made once and kept beside the
recording (`NAME.oracle/`); `oracle` makes them again. What a run saw goes
under `recordings/runs/`: both pictures, a third marking each pixel that
failed, the page's console and a report. Exit status 0 when every hold of
every recording passes.

`lag` plays each recording through at its recorded pace and times the page:
a scene's page draws a clock, a strip of cells that counts its frames
(tools/suite/stage/, remo-live's examples/support/clock.rs); the replay
server says the moment each message that moved the clock went out, the
page's canvas is asked the strip at every animation frame, and how long the
page took to show each count is the time between the two. It is the page's
own share of a picture's delay, on loopback: the proxy, the TLS, core's
decoding, the browser's and the drawing. A recording whose scene drew no
clock (`NAME.scene.json` says where it is) has nothing to time.

`cost` plays each recording through at its recorded pace and says what the
page spent on it: its main thread sampled meanwhile (DevTools' Profiler),
and second by second the time it was busy and the pictures Statistics
counts shown, then what was still to show when the server's last bytes had
gone (the replay server's `played`). It times no picture, so it reads any
recording, H.264 included, where `lag` reads only the pictures core
decodes. With `--cpu-slowdown N` Chrome runs the page N times slower
(DevTools' CPU throttling), a slower computer. The benchmark behind a
change to what a picture costs the page
(docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md, 4).

The replay server's TLS takes the browser's first suite, ChaCha20-Poly1305,
as gnome-remote-desktop does, unless `--server-suite` (`run`, `lag`, `cost`,
`motion`) names AES-256-GCM alone, under TLS 1.3 (`aes-256-gcm`) as Windows
Server 2025 and Windows 11 take it whatever the browser offers, or under TLS
1.2 (`aes-256-gcm-tls12`) as Windows 10, Server 2016 and 2019 do: the
session's bytes are the recording's either way, and what decrypts them in
the page is what differs
(docs/design/2026-11-20-records-decrypted-by-the-browser.md).

`view` plays one without stopping, behind a proxy on loopback, for a person's
own browser: remo itself as the viewer of a recording.

Everything it writes is the remote screen, and goes under `recordings/`,
which git ignores. It needs `make proxy` done, podman for FreeRDP, and Google
Chrome.

The pure parts are doctested (`make test_tools`):

    >>> said('hold 0 3 rest 1234')
    ('hold', {'play': 0, 'index': 3, 'kind': 'rest', 'millis': 1234})
    >>> said('hold-at 0 2 moving 2500 77 h264')
    ('hold-at', {'play': 0, 'index': 2, 'kind': 'moving', 'millis': 2500, 'pdus': 77, 'h264': True})
    >>> said('recording server=w11 scene=rest width=1280 height=800 audio=0')[1]['width']
    '1280'
    >>> said('ended 0 85 the client left at a hold')
    ('ended', {'play': 0, 'sent': 85, 'why': 'the client left at a hold'})
    >>> said('ended 0 85 -')[1]['why'] is None
    True
    >>> said('played 1 24427')
    ('played', {'play': 1, 'sent': 24427})
    >>> said('listening 127.0.0.1:3390')
    ('listening', {'address': '127.0.0.1:3390'})
    >>> said('warning play 0: core stopped')[0]
    'warning'
    >>> said('clock-at 0 81 7 1520')
    ('clock-at', {'play': 0, 'pdu': 81, 'count': 7, 'millis': 1520})
    >>> said('clock 0 81 7 1700000000123456')
    ('clock', {'play': 0, 'pdu': 81, 'count': 7, 'micros': 1700000000123456})

What the page took for each count: three went out at 1000, 1050 and 1100 ms,
the page showed the first at 1012 and, having skipped the second, the third
at 1108; the second was on screen, as something no older than itself, from
1108 too. A count the page never showed has no time:

    >>> lags([(1, 1000.0), (2, 1050.0), (3, 1100.0)], [(1012, 1), (1108, 3)])
    [12.0, 58.0, 8.0]
    >>> lags([(1, 1000.0), (2, 1050.0)], [(1012, 1)])
    [12.0, None]
    >>> lags([(7, 1000.0)], [(990, 7), (1004, 7)])   # a count seen before it was sent is another round's
    [4.0]
    >>> lags([(5, 1000.0), (6, 1040.0), (5, 1080.0)], [(1010, 5), (1050, 6), (1090, 5)])   # a count that comes again
    [10.0, 10.0, 10.0]
    >>> percentile([10, 20, 30, 40], 95), percentile([10], 95), percentile([], 95)
    (40, 10, None)
    >>> clock_of([{'what': 'begun', 'clock': {'x': 150, 'y': 46, 'cell': 8, 'bits': 16}}])
    '150,46,8,16'
    >>> clock_of([{'what': 'begun'}]) is None
    True

What `cost` reads of Statistics, and how it splits a profile into seconds:

    >>> shown_count([{'title': 'Video', 'rows': [{'key': 'Pictures', 'value': '490 shown, 28 a second, 3 skipped'}]}])
    490
    >>> shown_count([{'title': 'Video', 'rows': [{'key': 'Pictures', 'value': '—'}]}]), shown_count([])
    (None, None)
    >>> nodes = [{'id': 1, 'callFrame': {'functionName': 'onBitmap'}}, {'id': 2, 'callFrame': {'functionName': '(idle)'}},
    ...          {'id': 3, 'callFrame': {'functionName': '(program)'}}]
    >>> busy_by_second({'nodes': nodes, 'samples': [1, 2, 3, 1, 2], 'timeDeltas': [400000, 500000, 50000, 600000, 100000]})
    [450.0, 600.0]
"""

import argparse
import base64
import hashlib
import json
import os
import queue
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import zlib

sys.path.insert(
    0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
)
# tools/browser_repro.py, found through the path above
import browser_repro as br
import harness_log

ROOT = os.path.abspath(
    os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
)
# The certificate the replay server presents: what a client pins.
PIN = os.path.join(ROOT, "remo-live", "tests", "fixtures", "server_cert.pem")
ORACLE_IMAGE = "localhost/remo-suite-oracle"
# The bound a picture with H.264 in it is held to, in levels of luma and of
# chroma outside what the reference's neighbours span: the design's section 5.
DEFAULT_BOUND = (3, 3)
# A picture at rest is read once the canvas has been the same this many
# times in a row, this far apart.
STABLE_READS = 4
STABLE_EVERY_S = 0.06
# How long a hold may take to settle: the design's section 6.
SETTLE_BUDGET_MS = 500
# What the page may take to show a picture, 95 times in 100: the design's
# section 6, the page's share of a key or a click to its picture.
LAG_BUDGET_MS = 100
SETTLE_GIVE_UP_S = 8
# How long the replay server is given to run a recording through core before it
# listens: a release build takes 0.9 s for xrdp's 8 MB of a scrolled page,
# where a debug build took 28.
PLAN_WITHIN_S = 120


def said(line):
    """One line of the replay server's standard output as (word, fields)."""
    word, _, rest = line.strip().partition(" ")
    parts = rest.split()
    if word == "recording":
        return word, dict(part.split("=", 1) for part in parts if "=" in part)
    if word == "play":
        fields = dict(part.split("=", 1) for part in parts[1:])
        return word, {
            "play": int(parts[0]),
            **{k: int(v) for k, v in fields.items()},
        }
    if word == "hold-at":
        return word, {
            "play": int(parts[0]),
            "index": int(parts[1]),
            "kind": parts[2],
            "millis": int(parts[3]),
            "pdus": int(parts[4]),
            "h264": parts[5] == "h264",
        }
    if word == "hold":
        return word, {
            "play": int(parts[0]),
            "index": int(parts[1]),
            "kind": parts[2],
            "millis": int(parts[3]),
        }
    if word == "played":
        return word, {"play": int(parts[0]), "sent": int(parts[1])}
    if word == "ended":
        why = rest.split(" ", 2)[2] if len(parts) > 2 else "-"
        return word, {
            "play": int(parts[0]),
            "sent": int(parts[1]),
            "why": None if why == "-" else why,
        }
    if word == "clock-at":
        return word, {
            "play": int(parts[0]),
            "pdu": int(parts[1]),
            "count": int(parts[2]),
            "millis": int(parts[3]),
        }
    if word == "clock":
        return word, {
            "play": int(parts[0]),
            "pdu": int(parts[1]),
            "count": int(parts[2]),
            "micros": int(parts[3]),
        }
    if word == "listening":
        return word, {"address": parts[0]}
    if word == "accepted":
        return word, {"play": int(parts[0]), "peer": parts[1]}
    return word, {"text": rest}


def png(width, height, rgb):
    """A PNG of `rgb`, three bytes a pixel, every row unfiltered: small enough
    code to hold here, and read back by `unpng` without a library.

    >>> picture = bytes(range(24))
    >>> unpng(png(4, 2, picture))
    (4, 2, b'\\x00\\x01\\x02\\x03\\x04\\x05\\x06\\x07\\x08\\t\\n\\x0b\\x0c\\r\\x0e\\x0f\\x10\\x11\\x12\\x13\\x14\\x15\\x16\\x17')
    >>> png(4, 2, picture)[:8]
    b'\\x89PNG\\r\\n\\x1a\\n'
    """

    def chunk(kind, body):
        return (
            struct.pack(">I", len(body))
            + kind
            + body
            + struct.pack(">I", zlib.crc32(kind + body))
        )

    stride = width * 3
    rows = b"".join(
        b"\x00" + rgb[y * stride : (y + 1) * stride] for y in range(height)
    )
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(rows, 6))
        + chunk(b"IEND", b"")
    )


def unpng(data):
    """(width, height, rgb) of a PNG that `png` wrote; no other is read."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG")
    at, width, height, packed = 8, 0, 0, b""
    while at < len(data):
        length, kind = struct.unpack(">I4s", data[at : at + 8])
        body = data[at + 8 : at + 8 + length]
        if kind == b"IHDR":
            width, height, depth, colour = struct.unpack(">IIBB", body[:10])
            if (depth, colour) != (8, 2):
                raise ValueError("a PNG this tool did not write")
        elif kind == b"IDAT":
            packed += body
        at += 12 + length
    rows = zlib.decompress(packed)
    stride = width * 3 + 1
    if len(rows) != stride * height or any(
        rows[y * stride] for y in range(height)
    ):
        raise ValueError("a PNG this tool did not write")
    return (
        width,
        height,
        b"".join(
            rows[y * stride + 1 : (y + 1) * stride] for y in range(height)
        ),
    )


def rgb_of(four, blue_first=False):
    """Three bytes a pixel from four: a canvas's (red first) or FreeRDP's
    (blue first), the fourth byte left out.

    >>> rgb_of(bytes([1, 2, 3, 255, 4, 5, 6, 0]))
    b'\\x01\\x02\\x03\\x04\\x05\\x06'
    >>> rgb_of(bytes([1, 2, 3, 255, 4, 5, 6, 0]), blue_first=True)
    b'\\x03\\x02\\x01\\x06\\x05\\x04'
    """
    out = bytearray(len(four) // 4 * 3)
    first, last = (2, 0) if blue_first else (0, 2)
    out[0::3] = four[first::4]
    out[1::3] = four[1::4]
    out[2::3] = four[last::4]
    return bytes(out)


def rgba_of(rgb):
    """Four bytes a pixel from three, the fourth 255, as the comparison reads.

    >>> rgba_of(b'\\x01\\x02\\x03')
    b'\\x01\\x02\\x03\\xff'
    """
    out = bytearray(b"\xff") * (len(rgb) // 3 * 4)
    out[0::4] = rgb[0::3]
    out[1::4] = rgb[1::3]
    out[2::4] = rgb[2::3]
    return bytes(out)


def marked(width, height, ours, marks):
    """`ours`, three bytes a pixel, dimmed, with each pixel that failed red
    and each that differs within the bound yellow: the third picture of a
    failure.

    >>> marked(3, 1, bytes([100] * 9), bytes([0, 1, 2]))
    b'222\\xff\\xd0\\x00\\xff\\x00\\x00'
    """
    out = bytearray(b // 2 for b in ours)
    for i in range(width * height):
        mark = marks[i]
        if mark == 2:
            out[i * 3 : i * 3 + 3] = b"\xff\x00\x00"
        elif mark == 1:
            out[i * 3 : i * 3 + 3] = b"\xff\xd0\x00"
    return bytes(out)


def side_by_side(width, height, pictures):
    """Pictures of one size, three bytes a pixel, in a row with a gap of
    eight grey pixels between them: (width, rgb).

    >>> side_by_side(1, 1, [b'abc', b'def'])[0]
    10
    """
    gap = b"\x40\x40\x40" * 8
    stride = width * 3
    rows = []
    for y in range(height):
        rows.append(
            gap.join(p[y * stride : (y + 1) * stride] for p in pictures)
        )
    return width * len(pictures) + 8 * (len(pictures) - 1), b"".join(rows)


def verdict_of(line):
    """The comparison program's one line as a dict.

    >>> verdict_of('differ=3 failed=0 differ_in=1,2,3,4 failed_in=- worst_luma=2 worst_chroma=0')
    {'differ': 3, 'failed': 0, 'differ_in': [1, 2, 3, 4], 'failed_in': None, 'worst_luma': 2, 'worst_chroma': 0}
    """
    out = {}
    for part in line.split():
        key, _, value = part.partition("=")
        if key.endswith("_in"):
            out[key] = (
                None if value == "-" else [int(n) for n in value.split(",")]
            )
        else:
            out[key] = int(value)
    return out


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def note(text):
    harness_log.logging.info(text)


class Replay:
    """The replay server (remo-live's `session_replay` example) on a recording,
    its standard output read a line at a time."""

    def __init__(
        self,
        recording,
        log_path,
        speed="1",
        holds=True,
        port=0,
        clock=None,
        every_ms=None,
    ):
        binary = os.path.join(
            ROOT, "target", "release", "examples", "session_replay"
        )
        argv = [
            binary,
            recording,
            "--listen",
            f"127.0.0.1:{port}",
            "--speed",
            str(speed),
            "--suite",
            SERVER_SUITE,
        ]
        if not holds:
            argv.append("--no-holds")
        if every_ms is not None:
            argv += ["--every-ms", str(every_ms)]
        if clock:
            argv += ["--clock", clock]
        # noqa: SIM115  # closed with the process
        self.log = open(log_path, "w", buffering=1)
        self.proc = subprocess.Popen(
            argv,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self.log,
            text=True,
            bufsize=1,
        )
        self.lines = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()
        self.meta, self.plays, self.holds, self.warnings, self.marks = (
            {},
            {},
            [],
            [],
            [],
        )
        while True:
            # Core's own run of the recording comes first, and is the longer
            # the more it decodes.
            word, fields = self.next(PLAN_WITHIN_S)
            if word == "recording":
                self.meta = fields
            elif word == "play":
                self.plays[fields["play"]] = fields
            elif word == "hold-at":
                self.holds.append(fields)
            elif word == "clock-at":
                self.marks.append(fields)
            elif word == "warning":
                self.warnings.append(fields["text"])
            elif word == "listening":
                self.address = fields["address"]
                break
        self.port = int(self.address.rsplit(":", 1)[1])

    def _read(self):
        for line in self.proc.stdout:
            self.log.write(line)
            self.lines.put(line)
        self.lines.put(None)

    def next(self, timeout):
        """The next thing the server said; raises if it says nothing in time
        or has ended."""
        try:
            line = self.lines.get(timeout=timeout)
        except queue.Empty:
            raise TimeoutError(
                f"the replay server said nothing for {timeout} s"
            ) from None
        if line is None:
            raise RuntimeError("the replay server ended (see its log)")
        return said(line)

    def last(self, fields):
        """Whether what the server said is of the recording's last
        connection: one before it ends with a redirect, which a client
        follows to the next."""
        return fields.get("play", 0) >= max(self.plays, default=0)

    def go(self):
        self.proc.stdin.write("go\n")
        self.proc.stdin.flush()

    def close(self):
        self.proc.terminate()
        try:
            self.proc.wait(5)
        except subprocess.TimeoutExpired:
            self.proc.kill()
        self.log.close()


def build():
    """The harness's programs, built once a run."""
    subprocess.run(
        [
            "cargo",
            "build",
            "-q",
            "--release",
            "-p",
            "remo-live",
            "--example",
            "session_replay",
            "--example",
            "picture_compare",
        ],
        cwd=ROOT,
        check=True,
    )


def oracle_dir(recording, every_ms=None):
    """Where FreeRDP's pictures of `recording` are kept: one folder for each spacing of its holds
    while it moves, the default's beside the recording as `NAME.oracle`.

    >>> oracle_dir('a/b.rcap'), oracle_dir('a/b.rcap', 0)
    ('a/b.rcap.oracle', 'a/b.rcap.oracle-every-0')
    """
    return (
        recording
        + ".oracle"
        + ("" if every_ms is None else f"-every-{every_ms}")
    )


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


_oracle_image = []


def oracle_image():
    """The image of FreeRDP's client, built once a run on tools/freerdp's FreeRDP: its id, which
    names the FreeRDP its pictures were made by."""
    if not _oracle_image:
        for name, where in (
            ("localhost/remo-freerdp", ("tools", "freerdp")),
            (ORACLE_IMAGE, ("tools", "suite", "oracle")),
        ):
            built = subprocess.run(
                [
                    "podman",
                    "build",
                    "-q",
                    "-t",
                    name,
                    os.path.join(ROOT, *where),
                ],
                check=True,
                stdout=subprocess.PIPE,
                text=True,
            )
        _oracle_image.append(built.stdout.split()[-1])
    return _oracle_image[0]


def oracle_current(recording, holds, every_ms=None):
    """Whether FreeRDP's pictures beside `recording` are of this recording,
    these holds and this FreeRDP."""
    try:
        with open(
            os.path.join(oracle_dir(recording, every_ms), "oracle.json")
        ) as f:
            kept = json.load(f)
    except (OSError, ValueError):
        return False
    return (
        kept.get("recording") == sha256(recording)
        and kept.get("holds") == holds
        and kept.get("oracle") == oracle_image()
    )


def make_oracle(recording, scratch, every_ms=None):
    """FreeRDP's desktop at each hold of `recording`, as PNGs beside it."""
    out = oracle_dir(recording, every_ms)
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out, mode=0o700)
    raw = os.path.join(scratch, "oracle-raw")
    os.makedirs(raw, exist_ok=True)
    os.chmod(raw, 0o777)  # the container's user writes here
    image = oracle_image()
    replay = Replay(
        recording,
        os.path.join(out, "replay.log"),
        speed="max",
        every_ms=every_ms,
    )
    size = f"{replay.meta.get('width', '1280')}x{replay.meta.get('height', '800')}"
    client_log = open(os.path.join(out, "freerdp.log"), "w")  # noqa: SIM115
    client = subprocess.Popen(
        [
            "podman",
            "run",
            "--rm",
            "-i",
            "--network",
            "host",
            "-v",
            f"{raw}:/out:Z",
            ORACLE_IMAGE,
            "/out",
            f"/v:127.0.0.1:{replay.port}",
            "/u:replay",
            "/p:replay",
            "/sec:tls",
            "/cert:ignore",
            f"/size:{size}",
            "/gfx:AVC444",
            "/log-level:WARN",
        ],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=client_log,
        text=True,
        bufsize=1,
    )
    answers = queue.Queue()

    def read():
        for line in client.stdout:
            client_log.write(line)
            answers.put(line.strip())
        answers.put(None)

    threading.Thread(target=read, daemon=True).start()

    def answer(want, timeout=60):
        while True:
            try:
                line = answers.get(timeout=timeout)
            except queue.Empty:
                raise TimeoutError(
                    f'FreeRDP did not say "{want}" in {timeout} s'
                ) from None
            if line is None:
                raise RuntimeError(
                    f'FreeRDP ended before "{want}" (see {client_log.name})'
                )
            if line.startswith(want):
                return line

    try:
        answer("connected")
        done = []
        while True:
            word, fields = replay.next(120)
            if word == "ended" and replay.last(fields):
                raise RuntimeError(
                    f"the replay ended before its last hold: {fields['why']}"
                )
            if word != "hold":
                continue
            name = f"hold-{fields['index']:04d}"
            client.stdin.write(f"dump {name}\n")
            client.stdin.flush()
            _, _, width, height = answer(f"dumped {name}").split()
            with open(
                os.path.join(raw, f"{name}-{width}x{height}.bgrx"), "rb"
            ) as f:
                picture = rgb_of(f.read(), blue_first=True)
            with open(os.path.join(out, name + ".png"), "wb") as f:
                f.write(png(int(width), int(height), picture))
            done.append(name)
            replay.go()
            if fields["kind"] == "end":
                break
        client.stdin.write("quit\n")
        client.stdin.flush()
    finally:
        try:
            client.wait(15)
        except subprocess.TimeoutExpired:
            client.kill()
        client_log.close()
        replay.close()
    with open(os.path.join(out, "oracle.json"), "w") as f:
        json.dump(
            {
                "recording": sha256(recording),
                "holds": replay.holds,
                "oracle": image,
                "pictures": done,
                "made": int(time.time()),
            },
            f,
            indent=1,
        )
    for name in os.listdir(out):
        os.chmod(os.path.join(out, name), 0o600)
    note(f"FreeRDP drew {len(done)} holds of {recording}")
    return replay.holds


# The canvas's pixels, read through the page's own hook wherever the picture
# is drawn (docs/design/2026-10-29-video-worker.md): a hash to see it settle
# by, then the pixels themselves.
HASH_JS = """
(async () => {
  const c = document.getElementById('rdp-canvas');
  const d = await window.remoPixels(0, 0, c.width, c.height);
  let h = 2166136261;
  for (let i = 0; i < d.length; i += 4) {
    h = Math.imul(h ^ (d[i] | (d[i + 1] << 8) | (d[i + 2] << 16)), 16777619);
  }
  return [c.width, c.height, h >>> 0];
})()
"""
PIXELS_JS = """
(async () => {
  const c = document.getElementById('rdp-canvas');
  const d = await window.remoPixels(0, 0, c.width, c.height);
  const u = new Uint8Array(d.buffer, d.byteOffset, d.byteLength);
  let s = '';
  for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode.apply(null, u.subarray(i, i + 0x8000));
  return [c.width, c.height, btoa(s)];
})()
"""


def settled(page):
    """Wait for the canvas to stand still; (seconds it took, whether it did)."""
    start = time.monotonic()
    last, same, since = None, 0, start
    while time.monotonic() - start < SETTLE_GIVE_UP_S:
        now = page.evaluate(HASH_JS, await_promise=True)
        if now == last:
            same += 1
            if same >= STABLE_READS - 1:
                return since - start, True
        else:
            last, same, since = now, 0, time.monotonic()
        time.sleep(STABLE_EVERY_S)
    return time.monotonic() - start, False


def run_one(recording, out, speed, bound, every_ms=None):
    """Replay `recording` to the page and hold each picture to FreeRDP's, the holds while it moves
    `every_ms` of recorded time apart (0: every frame), or one a second."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    scratch = tempfile.mkdtemp(prefix="remo-suite-")
    report = {"recording": recording, "holds": [], "passed": False}
    replay = proxy = cdp = None
    try:
        probe = Replay(
            recording,
            os.path.join(out, "replay-plan.log"),
            holds=False,
            every_ms=every_ms,
        )
        holds, meta, warnings = probe.holds, probe.meta, probe.warnings
        probe.close()
        report["meta"] = meta
        report["warnings"] = warnings
        for warning in warnings:
            note(f"{recording}: {warning}")
        if not oracle_current(recording, holds, every_ms):
            make_oracle(recording, scratch, every_ms)
        if meta.get("audio") == "1":
            raise RuntimeError(
                "a recording with sound has no FreeRDP picture to be held to (the design, 4)"
            )

        replay = Replay(
            recording,
            os.path.join(out, "replay.log"),
            speed=speed,
            every_ms=every_ms,
        )
        proxy_port = free_port()
        proxy_log = open(os.path.join(out, "proxy.log"), "w")  # noqa: SIM115
        proxy = subprocess.Popen(
            [
                os.path.join(ROOT, "target", "release", "remo-proxy"),
                "--listen",
                f"127.0.0.1:{proxy_port}",
                "--allow",
                f"127.0.0.1:{replay.port}",
                "--server-pin",
                PIN,
            ],
            stdout=proxy_log,
            stderr=proxy_log,
        )
        cdp, page = start_page(scratch, out, meta, replay.port, proxy_port)

        kept = oracle_dir(recording, every_ms)
        compare = os.path.join(
            ROOT, "target", "release", "examples", "picture_compare"
        )
        plan = {h["index"]: h for h in holds}
        while True:
            word, fields = replay.next(180)
            if word == "ended" and replay.last(fields):
                raise RuntimeError(
                    f"the replay ended before its last hold: {fields['why']}"
                )
            if word != "hold":
                continue
            index = fields["index"]
            name = f"hold-{index:04d}"
            took, still = settled(page)
            w, h, data = page.evaluate(PIXELS_JS, await_promise=True)
            ours = rgb_of(base64.b64decode(data))
            with open(os.path.join(out, name + ".ours.png"), "wb") as f:
                f.write(png(w, h, ours))
            with open(os.path.join(kept, name + ".png"), "rb") as f:
                rw, rh, reference = unpng(f.read())
            hold = {
                "index": index,
                "kind": fields["kind"],
                "millis": fields["millis"],
                "h264": plan[index]["h264"],
                "settled_ms": round(took * 1000),
                "still": still,
            }
            if (w, h) != (rw, rh):
                hold.update(
                    differ=None,
                    failed=None,
                    why=f"a canvas of {w}x{h} against a desktop of {rw}x{rh}",
                )
            else:
                a, b, m = (
                    os.path.join(scratch, n)
                    for n in ("ours.rgba", "reference.rgba", "marks")
                )
                with open(a, "wb") as f:
                    f.write(rgba_of(ours))
                with open(b, "wb") as f:
                    f.write(rgba_of(reference))
                argv = [compare, a, b, str(w), str(h), "--marks", m]
                if hold["h264"] and bound:
                    argv += ["--bound", f"{bound[0]},{bound[1]}"]
                done = subprocess.run(
                    argv, capture_output=True, text=True, check=False
                )
                if done.returncode not in (0, 1):
                    raise RuntimeError(
                        f"the comparison failed: {done.stderr.strip()}"
                    )
                hold.update(verdict_of(done.stdout.strip()))
                if hold["differ"]:
                    with open(m, "rb") as f:
                        marks = f.read()
                    wide, rows = side_by_side(
                        w, h, [reference, ours, marked(w, h, ours, marks)]
                    )
                    with open(
                        os.path.join(out, name + ".diff.png"), "wb"
                    ) as f:
                        f.write(png(wide, h, rows))
            hold["passed"] = hold.get("failed") == 0 and still
            report["holds"].append(hold)
            note(
                "{} {} at {} ms: {}".format(
                    name,
                    hold["kind"],
                    hold["millis"],
                    "equal"
                    if hold.get("differ") == 0
                    else hold.get("why")
                    or "{} pixels differ, {} fail{}".format(
                        hold["differ"],
                        hold["failed"],
                        "" if still else ", and the canvas never stood still",
                    ),
                )
            )
            replay.go()
            if fields["kind"] == "end":
                break
        report["passed"] = all(h["passed"] for h in report["holds"])
        report["slow_holds"] = [
            h["index"]
            for h in report["holds"]
            if h["settled_ms"] > SETTLE_BUDGET_MS
        ]
    # noqa: BLE001  # said in the report, and the run goes on to the next
    # recording
    except Exception as e:
        report["error"] = f"{type(e).__name__}: {e}"
        note(f"{recording}: {report['error']}")
    finally:
        if cdp:
            cdp.close()
        if proxy:
            proxy.terminate()
            proxy.wait(5)
        if replay:
            replay.close()
        shutil.rmtree(scratch, ignore_errors=True)
    with open(os.path.join(out, "report.json"), "w") as f:
        json.dump(report, f, indent=1)
    for dirpath, _, names in os.walk(out):
        for name in names:
            os.chmod(os.path.join(dirpath, name), 0o600)
    return report


def clock_of(scene):
    """Where a scene said its clock is, as `session_replay --clock` takes it,
    or None for a scene that drew none."""
    for event in scene:
        clock = event.get("clock") if event.get("what") == "begun" else None
        if clock:
            return "{x},{y},{cell},{bits}".format(**clock)
    return None


def lags(sent, shown):
    """How long the page took for each count: `sent` is (count, when its
    message went out) in order, `shown` (when, count) each time the page's
    clock changed, all in milliseconds of one clock. A count is on screen from
    the first moment after it went out that the page shows it or one sent
    after it; one the page never came to has None.

    The page's moments are `Date.now()`, whole milliseconds read down, and
    the server's are finer, so a count shown in the millisecond it went out
    reads as shown up to a millisecond before: that is allowed for, and its
    time is 0. Taken as not yet sent, such a count was put down to the next
    one shown, 1.6 s later across a pause of the recording's own (2026-11-18).

    >>> lags([(1, 100.0), (2, 150.0)], [(110, 1), (155, 2)])
    [10.0, 5.0]
    >>> lags([(1, 100.4), (2, 1700.0)], [(100, 1), (1705, 2)])
    [0.0, 5.0]
    >>> lags([(1, 100.0), (2, 150.0)], [(160, 2)])
    [60.0, 10.0]
    >>> lags([(1, 100.0)], [])
    [None]
    """
    out = [None] * len(sent)
    done = 0
    for when, count in shown:
        # The newest message with this count that had gone out by then.
        at = max(
            (
                i
                for i in range(done, len(sent))
                if sent[i][0] == count and sent[i][1] < when + 1
            ),
            default=None,
        )
        if at is None:
            continue
        for i in range(done, at + 1):
            out[i] = max(0.0, round(when - sent[i][1], 1))
        done = at + 1
    return out


def percentile(values, p):
    """The value at or below which `p` percent of `values` lie (nearest rank)."""
    if not values:
        return None
    ordered = sorted(values)
    return ordered[max(0, -(-len(ordered) * p // 100) - 1)]


# Asked of the page at every animation frame: the row through the middles of
# the clock's cells, read off the canvas wherever it is drawn, and the count
# it says, kept each time it changes with the moment (the wall clock, which
# the replay server's moments are in too).
CLOCK_JS = """
(() => {
  const strip = %s;
  const cells = strip.bits + 5;
  const seen = window.__remoClock = { samples: [], frames: 0, stop: false };
  const read = (d) => {
    const bits = [];
    for (let i = 0; i < cells; i++) {
      const at = (i * strip.cell + (strip.cell >> 1)) * 4;
      const luma = (d[at] + 2 * d[at + 1] + d[at + 2]) / 4;
      if (luma >= 160) bits.push(1); else if (luma <= 96) bits.push(0); else return null;
    }
    const n = bits.length;
    if (bits[0] !== 1 || bits[1] !== 0 || bits[n - 2] !== 0 || bits[n - 1] !== 1) return null;
    const count = bits.slice(2, n - 3);
    if (count.reduce((a, b) => a + b, 0) %% 2 !== bits[n - 3]) return null;
    return count.reduce((v, b) => v * 2 + b, 0);
  };
  let last = null;
  const tick = async () => {
    if (seen.stop) return;
    seen.frames++;
    try {
      const d = await window.remoPixels(strip.x, strip.y + (strip.cell >> 1), cells * strip.cell, 1);
      const count = read(d);
      if (count !== null && count !== last) { last = count; seen.samples.push([Date.now(), count]); }
    } catch (_) { /* no canvas yet */ }
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  return true;
})()
"""


def start_page(scratch, out, meta, replay_port, proxy_port):
    """Headless Chrome on the page a proxy at `proxy_port` serves, connected
    through it to the replay at `replay_port`: (cdp, page)."""
    width, height = int(meta.get("width", 1280)), int(meta.get("height", 800))
    argv = [
        "google-chrome",
        "--no-sandbox",
        "--no-first-run",
        "--remote-debugging-pipe",
        "--user-data-dir=" + os.path.join(scratch, "chrome-profile"),
        f"--window-size={width + 40},{height + 120}",
        "--disable-background-timer-throttling",
        "--disable-renderer-backgrounding",
        "--autoplay-policy=no-user-gesture-required",
        br.MUTE_AUDIO,
        "--headless=new",
        "about:blank",
    ]
    # noqa: SIM115
    cdp = br.Cdp(argv, open(os.path.join(out, "chrome.log"), "w"))
    page = br.Page(cdp, os.path.join(out, "console.log"))
    deadline = time.monotonic() + 10
    while True:
        try:
            page.navigate(f"http://localhost:{proxy_port}/?log=debug")
            break
        except (RuntimeError, TimeoutError):
            if time.monotonic() > deadline:
                cdp.close()
                raise
            time.sleep(0.2)
    ns = argparse.Namespace(
        user="replay",
        host="127.0.0.1",
        port=replay_port,
        domain="",
        display=None,
        width=width,
        height=height,
        expect_refusal=False,
        clipboard=None,
        clipboard_controls=None,
        clipboard_auto=False,
        audio=False,
    )
    if not br.connect(page, ns, "replay"):
        status = page.status()
        cdp.close()
        raise RuntimeError(f"the page did not connect to the replay: {status}")
    return cdp, page


def self_times(profile, most=25):
    """Where a CPU profile's time went, by the function a sample was in
    itself: (milliseconds, function, where), the most first, at most `most`
    of them, and the profile's whole time. `profile` is DevTools'
    Profiler.Profile: nodes, the node each sample was in, and the
    microseconds between samples.

    >>> nodes = [{'id': 1, 'callFrame': {'functionName': '(root)', 'url': '', 'lineNumber': -1}},
    ...          {'id': 2, 'callFrame': {'functionName': 'onBitmap', 'url': 'http://h/index.html', 'lineNumber': 9671}},
    ...          {'id': 3, 'callFrame': {'functionName': 'wasm-function[412]', 'url': 'wasm://wasm/1a2b', 'lineNumber': 0}},
    ...          {'id': 4, 'callFrame': {'functionName': 'wasm-function[412]', 'url': 'wasm://wasm/1a2b', 'lineNumber': 0}},
    ...          {'id': 5, 'callFrame': {'functionName': '(idle)', 'url': '', 'lineNumber': -1}}]
    >>> profile = {'nodes': nodes, 'samples': [2, 3, 4, 3, 5, 5], 'timeDeltas': [1000, 2000, 3000, 500, 4000, 1500]}
    >>> self_times(profile)
    ([(5.5, 'wasm-function[412]', 'wasm'), (1.0, 'onBitmap', 'index.html:9672')], 12.0, 5.5)
    >>> self_times(profile, most=1)[0]
    [(5.5, 'wasm-function[412]', 'wasm')]
    >>> self_times({'nodes': [], 'samples': [], 'timeDeltas': []})
    ([], 0.0, 0.0)
    """
    frames = {}
    for node in profile.get("nodes", []):
        frame = node.get("callFrame", {})
        url = frame.get("url", "")
        if url.startswith("wasm://"):
            where = "wasm"
        elif url:
            where = "{}:{}".format(
                url.rsplit("/", 1)[-1].split("?")[0],
                frame.get("lineNumber", -1) + 1,
            )
        else:
            where = ""
        frames[node["id"]] = (
            frame.get("functionName") or "(anonymous)",
            where,
        )
    took, whole, idle = {}, 0.0, 0.0
    for node, micros in zip(
        profile.get("samples", []), profile.get("timeDeltas", [])
    ):
        whole += micros / 1000
        name = frames.get(node, ("?", ""))
        if name[0] in ("(idle)", "(program)", "(root)"):
            idle += micros / 1000 if name[0] == "(idle)" else 0
            continue
        took[name] = took.get(name, 0.0) + micros / 1000
    top = sorted(
        ((round(ms, 1), name, where) for (name, where), ms in took.items()),
        reverse=True,
    )
    return top[:most], round(whole, 1), round(idle, 1)


def lag_one(recording, out, budget_ms, delay_ms=0, profile=False):
    """Replay `recording` through at its own pace and time the page's showing
    of each count of the scene's clock. With `delay_ms`, the server's bytes
    reach the proxy that much later (tools/netem_relay.py between the two):
    a path's delay, which the times then hold as well. With `profile`, the
    page's main thread is sampled meanwhile (DevTools' Profiler) and where
    its time went is written beside the report, the profile itself too, for
    DevTools to open: the thread the wasm decodes on."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    scratch = tempfile.mkdtemp(prefix="remo-suite-")
    report = {
        "recording": recording,
        "passed": False,
        "budget_ms": budget_ms,
        "delay_ms": delay_ms,
    }
    replay = proxy = cdp = relay = None
    try:
        scene_file = recording.removesuffix(".rcap") + ".scene.json"
        try:
            with open(scene_file) as f:
                clock = clock_of(json.load(f))
        except FileNotFoundError:
            clock = None
        if not clock:
            raise RuntimeError(
                "its scene drew no clock to time the page by (record it again)"
            )
        replay = Replay(
            recording,
            os.path.join(out, "replay.log"),
            holds=False,
            clock=clock,
        )
        report["meta"] = replay.meta
        if not replay.marks:
            raise RuntimeError(
                "core read no count of the clock off the recording"
            )
        target = replay.port
        if delay_ms:
            target = free_port()
            relay = subprocess.Popen(
                [
                    sys.executable,
                    os.path.join(ROOT, "tools", "netem_relay.py"),
                    "--listen",
                    f"127.0.0.1:{target}",
                    "--to",
                    f"127.0.0.1:{replay.port}",
                    "--delay-ms",
                    str(delay_ms),
                ],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            deadline = time.monotonic() + 5
            while True:
                try:
                    socket.create_connection(
                        ("127.0.0.1", target), timeout=0.2
                    ).close()
                    break
                except OSError:
                    if time.monotonic() > deadline:
                        raise RuntimeError(
                            "the delaying relay did not start"
                        ) from None
                    time.sleep(0.05)
            # The probe was a client of the replay's: it is over before the
            # page's begins.
            while replay.next(5)[0] != "ended":
                pass
        proxy_port = free_port()
        proxy_log = open(os.path.join(out, "proxy.log"), "w")  # noqa: SIM115
        proxy = subprocess.Popen(
            [
                os.path.join(ROOT, "target", "release", "remo-proxy"),
                "--listen",
                f"127.0.0.1:{proxy_port}",
                "--allow",
                f"127.0.0.1:{target}",
                "--server-pin",
                PIN,
            ],
            stdout=proxy_log,
            stderr=proxy_log,
        )
        cdp, page = start_page(scratch, out, replay.meta, target, proxy_port)
        x, y, cell, bits = (int(n) for n in clock.split(","))
        page.evaluate(
            CLOCK_JS % json.dumps({"x": x, "y": y, "cell": cell, "bits": bits})
        )
        if profile:
            page.call("Profiler.enable")
            page.call("Profiler.start")
        sent = []
        while True:
            word, fields = replay.next(120)
            if word == "clock":
                sent.append((fields["count"], fields["micros"] / 1000))
            elif word == "ended" and replay.last(fields):
                if fields["why"] and len(sent) < len(replay.marks):
                    raise RuntimeError(
                        f"the replay ended early: {fields['why']}"
                    )
                break
            if len(sent) == len(replay.marks):
                break
        # The last counts are given the time any picture is given to settle.
        time.sleep(SETTLE_BUDGET_MS / 1000)
        if profile:
            sampled = page.call("Profiler.stop", timeout=120)["profile"]
            with open(os.path.join(out, "page.cpuprofile"), "w") as f:
                json.dump(sampled, f)
            top, whole, idle = self_times(sampled)
            report["profile"] = {
                "whole_ms": whole,
                "idle_ms": idle,
                "self_ms": [
                    {"ms": ms, "function": name, "where": where}
                    for ms, name, where in top
                ],
            }
            note(
                f"the page's main thread over {whole:.0f} ms, {idle:.0f} of them idle:"
            )
            for ms, name, where in top:
                note(f"  {ms:9.1f} ms  {name}  {where}")
        seen = page.evaluate(
            "(window.__remoClock.stop = true, window.__remoClock)"
        )
        shown = [(when, count) for when, count in seen["samples"]]
        took = lags(sent, shown)
        timed = [t for t in took if t is not None]
        report.update(
            {
                "counts_sent": len(sent),
                "counts_shown": len(timed),
                "never_shown": len(took) - len(timed),
                "frames_sampled": seen["frames"],
                "p50_ms": percentile(timed, 50),
                "p95_ms": percentile(timed, 95),
                "max_ms": max(timed, default=None),
                "over_budget": sum(1 for t in timed if t > budget_ms),
            }
        )
        with open(os.path.join(out, "lag.json"), "w") as f:
            json.dump({"sent": sent, "shown": shown, "lags": took}, f)
        # The last count sent may be one the page had no frame left to show.
        report["passed"] = (
            bool(timed)
            and report["p95_ms"] <= budget_ms
            and report["never_shown"] <= 1
        )
    # noqa: BLE001  # said in the report, and the run goes on to the next
    # recording
    except Exception as e:
        report["error"] = f"{type(e).__name__}: {e}"
        note(f"{recording}: {report['error']}")
    finally:
        if cdp:
            cdp.close()
        if proxy:
            proxy.terminate()
            proxy.wait(5)
        if relay:
            relay.terminate()
            relay.wait(5)
        if replay:
            replay.close()
        shutil.rmtree(scratch, ignore_errors=True)
    with open(os.path.join(out, "lag-report.json"), "w") as f:
        json.dump(report, f, indent=1)
    for dirpath, _, names in os.walk(out):
        for name in names:
            os.chmod(os.path.join(dirpath, name), 0o600)
    return report


def shown_count(groups):
    """The pictures Statistics' Video section counts shown, as
    `window.remoStatistics()` gives the sections (store.mjs' picturesText:
    "N shown, R a second, M skipped"), or None before it counts any."""
    for group in groups or []:
        if group.get("title") != "Video":
            continue
        for row in group.get("rows", []):
            if row.get("key") == "Pictures":
                words = str(row.get("value", "")).split(" shown", 1)
                return (
                    int(words[0])
                    if len(words) == 2 and words[0].isdigit()
                    else None
                )
    return None


def busy_by_second(profile):
    """How many milliseconds of each second of a CPU profile the thread was
    busy: every sample but an idle one, each counted in the second it was
    taken (DevTools' Profiler.Profile: the node each sample was in and the
    microseconds since the sample before), the first second the profile's
    start."""
    idle = {
        node["id"]
        for node in profile.get("nodes", [])
        if node.get("callFrame", {}).get("functionName") == "(idle)"
    }
    seconds, at = [], 0
    for node, micros in zip(
        profile.get("samples", []), profile.get("timeDeltas", [])
    ):
        at += micros
        second = int(at // 1_000_000)
        while len(seconds) <= second:
            seconds.append(0.0)
        if node not in idle:
            seconds[second] += micros / 1000
    return [round(ms, 1) for ms in seconds]


# How long the page is watched after the server's last bytes: what it shows
# then is what it had still to show.
COST_TAIL_S = 5

# The cipher suite the replay server's TLS takes (`--server-suite`): the
# browser's first by default, as gnome-remote-desktop takes it.
SERVER_SUITES = ("client", "aes-256-gcm", "aes-256-gcm-tls12")
SERVER_SUITE = "client"


def cost_one(recording, out, slowdown=1):
    """Replay `recording` through at its own pace, the page's main thread
    sampled, with Chrome's CPU `slowdown` times slower, and say what the
    page spent: each second's busy time and pictures shown, and what it
    showed after the server's last bytes."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    scratch = tempfile.mkdtemp(prefix="remo-suite-")
    report = {"recording": recording, "cpu_slowdown": slowdown}
    replay = proxy = cdp = None
    try:
        replay = Replay(
            recording, os.path.join(out, "replay.log"), holds=False
        )
        report["meta"] = replay.meta
        proxy_port = free_port()
        # noqa: SIM115  # closed with the process
        proxy_log = open(os.path.join(out, "proxy.log"), "w")
        proxy = subprocess.Popen(
            [
                os.path.join(ROOT, "target", "release", "remo-proxy"),
                "--listen",
                f"127.0.0.1:{proxy_port}",
                "--allow",
                f"127.0.0.1:{replay.port}",
                "--server-pin",
                PIN,
            ],
            stdout=proxy_log,
            stderr=proxy_log,
        )
        cdp, page = start_page(
            scratch, out, replay.meta, replay.port, proxy_port
        )
        if slowdown != 1:
            page.call("Emulation.setCPUThrottlingRate", {"rate": slowdown})
        page.call("Profiler.enable")
        page.call("Profiler.start")
        shown, ended, began = [], None, time.monotonic()
        next_read = began
        while True:
            now = time.monotonic()
            if now >= next_read:
                shown.append(shown_count(page.evaluate(br.STATISTICS_JS)))
                next_read += 1
            if ended is not None:
                if now - ended >= COST_TAIL_S:
                    break
                time.sleep(max(0.0, next_read - time.monotonic()))
                continue
            try:
                word, fields = replay.next(
                    max(0.01, next_read - time.monotonic())
                )
            except TimeoutError:
                continue
            if word == "ended" and replay.last(fields):
                raise RuntimeError(
                    f"the replay ended early: {fields['why'] or 'the page left'}"
                )
            if word == "played" and replay.last(fields):
                ended = time.monotonic()
                report["shown_when_ended"] = shown_count(
                    page.evaluate(br.STATISTICS_JS)
                )
        sampled = page.call("Profiler.stop", timeout=120)["profile"]
        with open(os.path.join(out, "page.cpuprofile"), "w") as f:
            json.dump(sampled, f)
        busy = busy_by_second(sampled)
        counts = [n if n is not None else 0 for n in shown]
        per_second = [b - a for a, b in zip(counts, counts[1:])]
        report["seconds"] = [
            {"busy_ms": busy[i] if i < len(busy) else None, "shown": n}
            for i, n in enumerate(per_second)
        ]
        playing = [
            s
            for s in report["seconds"]
            if s["shown"] > 0 and s["busy_ms"] is not None
        ]
        report["pictures"] = counts[-1] - counts[0] if counts else 0
        report["playing_seconds"] = len(playing)
        report["busy_ms_a_picture"] = (
            round(
                sum(s["busy_ms"] for s in playing)
                / sum(s["shown"] for s in playing),
                1,
            )
            if playing
            else None
        )
        report["shown_a_second_median"] = percentile(
            sorted(s["shown"] for s in playing), 50
        )
        report["busy_ms_a_second_median"] = percentile(
            sorted(s["busy_ms"] for s in playing), 50
        )
        report["shown_after_end"] = (
            counts[-1] - report["shown_when_ended"]
            if report.get("shown_when_ended") is not None and counts
            else None
        )
        top, whole, idle = self_times(sampled)
        report["profile"] = {
            "whole_ms": whole,
            "idle_ms": idle,
            "self_ms": [
                {"ms": ms, "function": name, "where": where}
                for ms, name, where in top
            ],
        }
    # noqa: BLE001  # said in the report, and the run goes on to the next
    # recording
    except Exception as e:
        report["error"] = f"{type(e).__name__}: {e}"
        note(f"{recording}: {report['error']}")
    finally:
        if cdp:
            cdp.close()
        if proxy:
            proxy.terminate()
            proxy.wait(5)
        if replay:
            replay.close()
        shutil.rmtree(scratch, ignore_errors=True)
    with open(os.path.join(out, "cost-report.json"), "w") as f:
        json.dump(report, f, indent=1)
    for dirpath, _, names in os.walk(out):
        for name in names:
            os.chmod(os.path.join(dirpath, name), 0o600)
    return report


# Asked of the page at every animation frame while a recording plays at its
# pace: the whole canvas, read through the page's own hook wherever it is
# drawn, its alpha set (a canvas holds none where nothing was drawn), and its
# SHA-1 kept each time it changes with the moment. The first few pictures that
# are no frame of FreeRDP's are kept whole for the report.
MOTION_JS = """
(() => {
  const known = new Set(%s);
  const first = %s;
  const seen = window.__remoMotion = { shown: [], frames: 0, kept: [], stop: false };
  const hex = (b) => Array.from(new Uint8Array(b), (x) => x.toString(16).padStart(2, '0')).join('');
  let last = null, begun = false;
  const tick = async () => {
    if (seen.stop) return;
    seen.frames++;
    try {
      const c = document.getElementById('rdp-canvas');
      const d = await window.remoPixels(0, 0, c.width, c.height);
      const u = new Uint32Array(d.buffer, d.byteOffset, d.byteLength >> 2);
      for (let i = 0; i < u.length; i++) u[i] |= 0xFF000000;
      const digest = hex(await crypto.subtle.digest('SHA-1', d));
      if (digest !== last) {
        last = digest;
        seen.shown.push([Date.now(), digest]);
        begun = begun || digest === first;
        if (begun && !known.has(digest) && seen.kept.length < %d) {
          seen.kept.push({ when: Date.now(), width: c.width, height: c.height, data: d.slice() });
        }
      }
    } catch (_) { /* no canvas yet */ }
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  return true;
})()
"""
MOTION_KEPT = 3
# A picture up longer than this is one a 60 Hz display has shown.
REFRESH_MS = 1000 / 60


class SkipRecording(Exception):
    """A recording the check does not apply to, said in its report."""


def rgba_digest(rgb):
    """The SHA-1 the page's motion reading gives a canvas of these pixels,
    three bytes each: four bytes a pixel, the fourth 255.

    >>> rgba_digest(bytes([1, 2, 3])) == hashlib.sha1(bytes([1, 2, 3, 255])).hexdigest()
    True
    """
    n = len(rgb) // 3
    rgba = bytearray(n * 4)
    rgba[0::4] = rgb[0::3]
    rgba[1::4] = rgb[1::3]
    rgba[2::4] = rgb[2::3]
    rgba[3::4] = b"\xff" * n
    return hashlib.sha1(rgba).hexdigest()


def frame_digests(kept, forget=0):
    """FreeRDP's pictures at each frame's end, from the folder `kept`, as
    {digest: [frame, ...]}, a picture two frames had naming both, and the last
    frame. With `forget`, every `forget`th frame but the first and the last is
    left out, as if FreeRDP had never shown it: a fault the check has to see."""
    frames, last = {}, -1
    for name in sorted(os.listdir(kept)):
        if not (name.startswith("hold-") and name.endswith(".png")):
            continue
        with open(os.path.join(kept, name), "rb") as f:
            _, _, rgb = unpng(f.read())
        index = int(name[5:-4])
        last = max(last, index)
        frames.setdefault(rgba_digest(rgb), []).append(index)
    if forget:
        frames = {
            d: [k for k in ks if k in (0, last) or k % forget != forget - 1]
            for d, ks in frames.items()
        }
        frames = {d: ks for d, ks in frames.items() if ks}
    return frames, last


def judge_motion(shown, frames, last):
    """What the page showed while the recording played, held to FreeRDP's
    frames: `shown` is (moment in ms, digest) each time the page's picture
    changed, `frames` {digest: [frame, ...]} and `last` the last frame. Read
    from the first picture that is the scene's first frame (or, if the page
    never showed that one, any frame): each picture that is no frame is a
    frame shown in part, with how long it was up; one that is only a frame
    older than one shown before it went back; and the page has to come to
    the last frame.

    >>> frames = {'a': [0], 'b': [1], 'c': [2], 'e': [3]}
    >>> j = judge_motion([(0, 'x'), (10, 'a'), (20, 'b'), (30, 'h'), (47, 'c'), (60, 'e')], frames, 3)
    >>> j['pictures'], j['partial'], j['back'], j['reached_end']
    (5, [(30, 17)], [], True)
    >>> judge_motion([(0, 'a'), (10, 'c'), (20, 'b'), (30, 'e')], frames, 3)['back']
    [(20, 1)]
    >>> judge_motion([(0, 'a'), (10, 'b')], frames, 3)['reached_end']
    False
    >>> judge_motion([(0, 'x')], frames, 3)['pictures']
    0

    A picture that two frames had stands for the earliest of them not
    before the frame shown last:

    >>> judge_motion([(0, 'a'), (10, 'b'), (20, 'a')], {'a': [0, 2], 'b': [1]}, 2)['back']
    []
    """
    start = next(
        (i for i, (_, d) in enumerate(shown) if 0 in frames.get(d, ())), None
    )
    if start is None:
        start = next(
            (i for i, (_, d) in enumerate(shown) if d in frames), None
        )
    out = {
        "pictures": 0,
        "partial": [],
        "back": [],
        "reached_end": False,
        "frames_seen": 0,
    }
    if start is None:
        return out
    at, seen = -1, set()
    for i in range(start, len(shown)):
        when, digest = shown[i]
        up = shown[i + 1][0] - when if i + 1 < len(shown) else None
        indices = frames.get(digest)
        if indices is None:
            out["partial"].append((when, up))
            continue
        later = [k for k in indices if k >= at]
        if not later:
            out["back"].append((when, max(indices)))
            continue
        at = min(later)
        seen.add(at)
    out["pictures"] = len(shown) - start
    out["frames_seen"] = len(seen)
    out["reached_end"] = last in frames.get(shown[-1][1], ())
    return out


def motion_one(recording, out, forget=0):
    """Replay `recording` at its own pace with no holds, read the page's
    whole canvas at every animation frame, and hold every picture it showed
    to FreeRDP's at each frame's end (the suite's design, 24)."""
    os.makedirs(out, mode=0o700, exist_ok=True)
    scratch = tempfile.mkdtemp(prefix="remo-suite-")
    report = {"recording": recording, "passed": False, "forget": forget}
    replay = proxy = cdp = None
    try:
        probe = Replay(
            recording,
            os.path.join(out, "replay-plan.log"),
            holds=False,
            every_ms=0,
        )
        holds, meta = probe.holds, probe.meta
        probe.close()
        report["meta"] = meta
        if any(h["h264"] for h in holds):
            report["skipped"] = (
                "it has H.264, which two correct clients draw alike only within a bound"
            )
            raise SkipRecording
        if meta.get("audio") == "1":
            raise RuntimeError(
                "a recording with sound has no FreeRDP picture to be held to (the design, 4)"
            )
        if not oracle_current(recording, holds, 0):
            make_oracle(recording, scratch, 0)
        frames, last = frame_digests(oracle_dir(recording, 0), forget)
        report["frames"] = last + 1
        replay = Replay(
            recording, os.path.join(out, "replay.log"), holds=False
        )
        proxy_port = free_port()
        proxy_log = open(os.path.join(out, "proxy.log"), "w")  # noqa: SIM115
        proxy = subprocess.Popen(
            [
                os.path.join(ROOT, "target", "release", "remo-proxy"),
                "--listen",
                f"127.0.0.1:{proxy_port}",
                "--allow",
                f"127.0.0.1:{replay.port}",
                "--server-pin",
                PIN,
            ],
            stdout=proxy_log,
            stderr=proxy_log,
        )
        cdp, page = start_page(scratch, out, meta, replay.port, proxy_port)
        first = next((d for d, ks in frames.items() if 0 in ks), None)
        page.evaluate(
            MOTION_JS
            % (json.dumps(list(frames)), json.dumps(first), MOTION_KEPT)
        )
        # With no holds the server says nothing until the client goes, so the
        # page is watched for the last frame from when it was taken on the last
        # connection, for the recording's length and as long again (a login
        # comes first, and a slow page is a finding), and then for the time any
        # picture is given to settle.
        last_play = max(replay.plays, default=0)
        while True:
            word, fields = replay.next(180)
            if word == "accepted" and fields["play"] >= last_play:
                break
        ends = json.dumps([d for d, ks in frames.items() if last in ks])
        give_up = (
            time.monotonic() + 2 * max(h["millis"] for h in holds) / 1000 + 10
        )
        while time.monotonic() < give_up:
            if page.evaluate(
                f"(() => {{ const s = window.__remoMotion.shown; "
                f"return s.length > 0 && {ends}.includes(s[s.length - 1][1]); }})()"
            ):
                break
            time.sleep(0.5)
        time.sleep(SETTLE_BUDGET_MS / 1000)
        seen = page.evaluate(
            "(() => { const m = window.__remoMotion; m.stop = true; "
            "return { shown: m.shown, frames: m.frames, kept: m.kept.length }; })()"
        )
        shown = [(when, digest) for when, digest in seen["shown"]]
        judged = judge_motion(shown, frames, last)
        ups = [up for _, up in judged["partial"] if up is not None]
        report.update(
            {
                "animation_frames": seen["frames"],
                "pictures": judged["pictures"],
                "frames_seen": judged["frames_seen"],
                "partial": len(judged["partial"]),
                "partial_over_a_refresh": sum(
                    1 for up in ups if up > REFRESH_MS
                ),
                "partial_longest_ms": max(ups, default=None),
                "back": len(judged["back"]),
                "reached_end": judged["reached_end"],
            }
        )
        for i in range(seen["kept"]):
            when, w, h, data = page.evaluate(
                f'(() => {{ const k = window.__remoMotion.kept[{i}]; const u = k.data; let s = ""; '
                "for (let j = 0; j < u.length; j += 0x8000) s += String.fromCharCode.apply(null, u.subarray(j, j + 0x8000)); "
                "return [k.when, k.width, k.height, btoa(s)]; })()",
                timeout=120,
            )
            with open(os.path.join(out, f"not-a-frame-{when}.png"), "wb") as f:
                f.write(png(w, h, rgb_of(base64.b64decode(data))))
        with open(os.path.join(out, "motion.json"), "w") as f:
            json.dump(
                {
                    "shown": shown,
                    "partial": judged["partial"],
                    "back": judged["back"],
                },
                f,
            )
        report["passed"] = (
            judged["pictures"] > 0
            and not judged["partial"]
            and not judged["back"]
            and judged["reached_end"]
        )
    except SkipRecording:
        pass
    # noqa: BLE001  # said in the report, and the run goes on to the next
    # recording
    except Exception as e:
        report["error"] = f"{type(e).__name__}: {e}"
        note(f"{recording}: {report['error']}")
    finally:
        if cdp:
            cdp.close()
        if proxy:
            proxy.terminate()
            proxy.wait(5)
        if replay:
            replay.close()
        shutil.rmtree(scratch, ignore_errors=True)
    with open(os.path.join(out, "motion-report.json"), "w") as f:
        json.dump(report, f, indent=1)
    for dirpath, _, names in os.walk(out):
        for name in names:
            os.chmod(os.path.join(dirpath, name), 0o600)
    return report


def view(recording, port):
    build()
    replay = Replay(recording, os.devnull, holds=False)
    proxy = subprocess.Popen(
        [
            os.path.join(ROOT, "target", "release", "remo-proxy"),
            "--listen",
            f"127.0.0.1:{port}",
            "--allow",
            f"127.0.0.1:{replay.port}",
            "--server-pin",
            PIN,
        ]
    )
    sound = "on" if replay.meta.get("audio") == "1" else "off"
    print(f"\n{recording}: {replay.meta}")
    print(
        f"Open http://localhost:{port}/ (from another machine: ssh -L {port}:localhost:{port} <this host>),"
    )
    print(
        f"Connect to replay@127.0.0.1:{replay.port} with any password, Play remote audio {sound}."
    )
    print("Each connection plays the recording from its start. Ctrl-C ends.\n")
    try:
        while True:
            word, fields = replay.next(3600 * 24)
            print(word, fields)
    except (KeyboardInterrupt, RuntimeError, TimeoutError):
        pass
    finally:
        proxy.terminate()
        replay.close()


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="what", required=True)
    run = sub.add_parser(
        "run",
        help="replay recordings to the page and hold its pictures to FreeRDP's",
    )
    run.add_argument("recordings", nargs="+")
    run.add_argument(
        "--server-suite",
        choices=SERVER_SUITES,
        default="client",
        help="the replay server's cipher suite: the browser's first (client), or AES-256-GCM alone "
        "as a Windows server takes it, under TLS 1.3 or 1.2",
    )
    run.add_argument(
        "--out",
        help="where the run is written (recordings/runs/<time> by default)",
    )
    run.add_argument(
        "--speed", default="1", help="the recorded pace times this, or max (1)"
    )
    run.add_argument(
        "--every-ms",
        type=int,
        default=None,
        metavar="MS",
        help="hold the picture this much recorded time apart while it moves, 0 for every frame, "
        "FreeRDP's pictures kept for each spacing (one a second unless given)",
    )
    run.add_argument(
        "--bound",
        default="{},{}".format(*DEFAULT_BOUND),
        help="LUMA,CHROMA a picture with H.264 may differ by, or none (%(default)s)",
    )
    lg = sub.add_parser(
        "lag",
        help="replay recordings at their own pace and time the page by the scene's clock",
    )
    lg.add_argument("recordings", nargs="+")
    lg.add_argument(
        "--server-suite",
        choices=SERVER_SUITES,
        default="client",
        help="the replay server's cipher suite: the browser's first (client), or AES-256-GCM alone "
        "as a Windows server takes it, under TLS 1.3 or 1.2",
    )
    lg.add_argument(
        "--out",
        help="where the run is written (recordings/runs/<time> by default)",
    )
    lg.add_argument(
        "--budget-ms",
        type=float,
        default=LAG_BUDGET_MS,
        help="what 95 in 100 counts may take to show (%(default)s)",
    )
    lg.add_argument(
        "--profile",
        action="store_true",
        help="sample the page's main thread meanwhile and say where its time went "
        "(page.cpuprofile beside the report opens in DevTools)",
    )
    lg.add_argument(
        "--delay-ms",
        type=float,
        default=0,
        help="delay the server's bytes this long on their way to the proxy, as a path would",
    )
    co = sub.add_parser(
        "cost",
        help="replay recordings at their own pace and say what the page's main thread "
        "spent a second and a picture",
    )
    co.add_argument("recordings", nargs="+")
    co.add_argument(
        "--server-suite",
        choices=SERVER_SUITES,
        default="client",
        help="the replay server's cipher suite: the browser's first (client), or AES-256-GCM alone "
        "as a Windows server takes it, under TLS 1.3 or 1.2",
    )
    co.add_argument(
        "--out",
        help="where the run is written (recordings/runs/<time> by default)",
    )
    co.add_argument(
        "--cpu-slowdown",
        type=float,
        default=1,
        metavar="N",
        help="run the page N times slower, as DevTools' CPU throttling does: a slower computer (1)",
    )
    mo = sub.add_parser(
        "motion",
        help="replay recordings at their own pace and hold every picture the page "
        "shows to FreeRDP's pictures at each frame's end",
    )
    mo.add_argument("recordings", nargs="+")
    mo.add_argument(
        "--server-suite",
        choices=SERVER_SUITES,
        default="client",
        help="the replay server's cipher suite: the browser's first (client), or AES-256-GCM alone "
        "as a Windows server takes it, under TLS 1.3 or 1.2",
    )
    mo.add_argument(
        "--out",
        help="where the run is written (recordings/runs/<time> by default)",
    )
    mo.add_argument(
        "--forget",
        type=int,
        default=0,
        metavar="N",
        help="leave every Nth of FreeRDP's frames out, as if it had never shown it: the check has to "
        "fail",
    )
    ora = sub.add_parser(
        "oracle", help="make FreeRDP's pictures of recordings again"
    )
    ora.add_argument("recordings", nargs="+")
    ora.add_argument(
        "--every-ms",
        type=int,
        default=None,
        metavar="MS",
        help="the holds this much recorded time apart while it moves, as run --every-ms has them",
    )
    vw = sub.add_parser(
        "view", help="play a recording for a person's own browser"
    )
    vw.add_argument("recording")
    vw.add_argument("--port", type=int, default=9300)
    ap.add_argument("--verbose", action="store_true")
    args = ap.parse_args()
    global SERVER_SUITE
    SERVER_SUITE = getattr(args, "server_suite", None) or "client"
    harness_log.setup(verbose=args.verbose)
    if args.what == "view":
        view(args.recording, args.port)
        return 0
    build()
    if args.what == "oracle":
        for recording in args.recordings:
            scratch = tempfile.mkdtemp(prefix="remo-suite-")
            try:
                make_oracle(recording, scratch, args.every_ms)
            finally:
                shutil.rmtree(scratch, ignore_errors=True)
        return 0
    out = args.out or os.path.join(
        ROOT, "recordings", "runs", time.strftime("%Y%m%d-%H%M%S")
    )
    if args.what == "lag":
        failed = 0
        for recording in args.recordings:
            name = os.path.relpath(
                os.path.abspath(recording), os.path.join(ROOT, "recordings")
            ).replace(os.sep, "-")
            report = lag_one(
                recording,
                os.path.join(out, name.removesuffix(".rcap")),
                args.budget_ms,
                args.delay_ms,
                args.profile,
            )
            failed += not report["passed"]
            print(
                "{}  {}: {}".format(
                    "pass" if report["passed"] else "FAIL",
                    recording,
                    report.get("error")
                    or "{} counts, shown after {} ms at the median, {} at 95 in 100, {} at most; "
                    "{} over {} ms, {} never shown".format(
                        report["counts_sent"],
                        report["p50_ms"],
                        report["p95_ms"],
                        report["max_ms"],
                        report["over_budget"],
                        report["budget_ms"],
                        report["never_shown"],
                    ),
                )
            )
        print(
            f"{len(args.recordings) - failed} of {len(args.recordings)} recordings within the budget; the run is in {out}"
        )
        return 1 if failed else 0
    if args.what == "cost":
        failed = 0
        for recording in args.recordings:
            name = os.path.relpath(
                os.path.abspath(recording), os.path.join(ROOT, "recordings")
            ).replace(os.sep, "-")
            report = cost_one(
                recording,
                os.path.join(out, name.removesuffix(".rcap")),
                args.cpu_slowdown,
            )
            failed += "error" in report
            if "error" in report:
                print(f"FAIL  {recording}: {report['error']}")
                continue
            print(
                "{}: {} pictures shown, {} a second at the median of the {} seconds that showed any; "
                "the main thread busy {} ms a second there, {} ms a picture; {} shown after the last bytes".format(
                    recording,
                    report["pictures"],
                    report["shown_a_second_median"],
                    report["playing_seconds"],
                    report["busy_ms_a_second_median"],
                    report["busy_ms_a_picture"],
                    report["shown_after_end"],
                )
            )
            print(
                "  each second, busy ms / shown: "
                + " ".join(
                    f"{s['busy_ms']:.0f}/{s['shown']}"
                    if s["busy_ms"] is not None
                    else f"-/{s['shown']}"
                    for s in report["seconds"]
                )
            )
        print(f"the run is in {out}")
        return 1 if failed else 0
    if args.what == "motion":
        failed = checked = 0
        for recording in args.recordings:
            name = os.path.relpath(
                os.path.abspath(recording), os.path.join(ROOT, "recordings")
            ).replace(os.sep, "-")
            report = motion_one(
                recording,
                os.path.join(out, name.removesuffix(".rcap")),
                args.forget,
            )
            if report.get("skipped"):
                print(f"skip  {recording}: {report['skipped']}")
                continue
            checked += 1
            failed += not report["passed"]
            print(
                "{}  {}: {}".format(
                    "pass" if report["passed"] else "FAIL",
                    recording,
                    report.get("error")
                    or "{} pictures shown from the first frame, {} of {} frames among them; "
                    "{} no frame's end ({} up longer than a display refresh, the longest {} ms), {} an older frame "
                    "again, {}".format(
                        report["pictures"],
                        report["frames_seen"],
                        report["frames"],
                        report["partial"],
                        report["partial_over_a_refresh"],
                        report["partial_longest_ms"],
                        report["back"],
                        "the last frame reached"
                        if report["reached_end"]
                        else "the last frame never shown",
                    ),
                )
            )
        print(
            f"{checked - failed} of {checked} recordings showed only whole frames; the run is in {out}"
        )
        return 1 if failed or not checked else 0
    bound = (
        None
        if args.bound == "none"
        else tuple(int(n) for n in args.bound.split(","))
    )
    failed = 0
    for recording in args.recordings:
        name = os.path.relpath(
            os.path.abspath(recording), os.path.join(ROOT, "recordings")
        ).replace(os.sep, "-")
        report = run_one(
            recording,
            os.path.join(out, name.removesuffix(".rcap")),
            args.speed,
            bound,
            args.every_ms,
        )
        holds = report["holds"]
        bad = [h for h in holds if not h["passed"]]
        if report.get("error") or bad:
            failed += 1
        print(
            "{}  {}: {} holds, {} failed{}{}".format(
                "FAIL" if report.get("error") or bad else "pass",
                recording,
                len(holds),
                len(bad),
                ", slow to settle at "
                + ",".join(map(str, report["slow_holds"]))
                if report.get("slow_holds")
                else "",
                " (" + report["error"] + ")" if report.get("error") else "",
            )
        )
    print(
        f"{len(args.recordings) - failed} of {len(args.recordings)} recordings passed; the run is in {out}"
    )
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
