#!/usr/bin/env python3
"""Record a scene of the test suite's stage on a real server
(docs/design/2026-11-17-the-test-suite.md, 3 and 7).

    RDP_HOST=... RDP_PORT=3389 RDP_USER=... RDP_PASSWORD=... RDP_SERVER_PIN=... \\
    python3 tools/suite/record.py --out recordings/SERVER/SCENE.rcap --scene scroll-video \\
        --server SERVER --stage-listen ADDRESS:PORT \\
        --start 'COMMAND that shows {url} full screen in the guest' [--stop 'COMMAND']

It serves the stage (tools/suite/stage/) on `--stage-listen`, an address the
guest reaches; logs in with remo-live's `session_record` and the `RDP_*`
variables, as `make live_login` does; runs `--start` once the session is
ready, which has to open `{url}` in the guest's own browser, in the session
just logged in to; waits for the scene to say it is over; ends the recording;
and runs `--stop`, which puts the guest back. How a browser is started in a
guest is the caller's to know: over ssh, or through a guest agent.

A recording made for the picture names no sound channel, so that FreeRDP's
client can be played the same bytes. It holds everything the server sent and
goes under recordings/, which git ignores. What the scene said it did is
written beside it (`.scene.json`).

The video a scene plays is made once with ffmpeg (recordings/stage/).

    >>> stage_url('192.168.1.1:9310', 'scroll-video')
    'http://192.168.1.1:9310/?scene=scroll-video'
    >>> media_path('/media/natural.webm').endswith('recordings/stage/natural.webm')
    True
    >>> media_path('/media/../../etc/passwd') is None
    True
    >>> media_path('/media/') is None
    True
"""

import argparse
import http.server
import json
import os
import queue
import shlex
import subprocess
import sys
import threading
import time

sys.path.insert(
    0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
)
import harness_log

ROOT = os.path.abspath(
    os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
)
STAGE = os.path.join(ROOT, "tools", "suite", "stage")
MEDIA = os.path.join(ROOT, "recordings", "stage")
# The video a scene plays: Windows codes a region as H.264 only where it looks
# like a moving photograph, which a test card does not and this does (seen
# 2026-11-17 on Windows Server 2025).
VIDEO = [
    "ffmpeg",
    "-loglevel",
    "error",
    "-y",
    "-f",
    "lavfi",
    "-i",
    "mandelbrot=size=960x540:rate=30",
    "-t",
    "20",
    "-c:v",
    "libvpx-vp9",
    "-b:v",
    "1500k",
    "-an",
]


def note(text):
    harness_log.logging.info(text)


def stage_url(listen, scene):
    return f"http://{listen}/?scene={scene}"


def media_path(path):
    """The file a request for `path` under /media/ names, or None for
    anything but a plain name there."""
    name = path[len("/media/") :]
    if (
        not path.startswith("/media/")
        or not name
        or "/" in name
        or name.startswith(".")
    ):
        return None
    return os.path.join(MEDIA, name)


def make_media():
    """The scene's video, made once."""
    video = os.path.join(MEDIA, "natural.webm")
    if not os.path.exists(video):
        os.makedirs(MEDIA, mode=0o700, exist_ok=True)
        note("making the stage's video with ffmpeg")
        subprocess.run(VIDEO + [video + ".part.webm"], check=True)
        os.replace(video + ".part.webm", video)


def serve_stage(listen, heard):
    """Serve the stage on `listen` in a thread; what a scene says goes to the
    queue `heard`."""

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def send(self, status, body=b"", kind="text/plain"):
            self.send_response(status)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):  # noqa: N802  # the handler's name
            path = self.path.split("?", 1)[0]
            if path == "/":
                with open(os.path.join(STAGE, "index.html"), "rb") as f:
                    self.send(200, f.read(), "text/html; charset=utf-8")
                return
            name = media_path(path)
            if name and os.path.exists(name):
                with open(name, "rb") as f:
                    self.send(200, f.read(), "video/webm")
                return
            self.send(404)

        def do_POST(self):  # noqa: N802
            body = self.rfile.read(
                int(self.headers.get("Content-Length") or 0)
            )
            if self.path == "/said":
                try:
                    said = json.loads(body)
                except ValueError:
                    said = None
                if isinstance(said, dict):
                    # When the harness heard it, in ms on Date.now()'s clock,
                    # which the page's own times are on: what a scene did is
                    # timed against what a client showed of it.
                    said["heard_ms"] = time.time() * 1000
                    heard.put(said)
            self.send(204)

    host, port = listen.rsplit(":", 1)
    server = http.server.ThreadingHTTPServer((host, int(port)), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument(
        "--out",
        required=True,
        help="the recording to write, under recordings/",
    )
    ap.add_argument("--scene", default="scroll-video")
    ap.add_argument(
        "--server", default="", help="what the recording is of, for its meta"
    )
    ap.add_argument(
        "--stage-listen",
        required=True,
        metavar="ADDRESS:PORT",
        help="where the stage is served: an address of this machine the guest reaches",
    )
    ap.add_argument(
        "--start",
        required=True,
        help="a command that shows {url} full screen in the guest's browser",
    )
    ap.add_argument(
        "--stop",
        help="a command that puts the guest back, run when the recording is over",
    )
    ap.add_argument(
        "--seconds",
        type=int,
        default=90,
        help="the longest a scene is waited for (%(default)s)",
    )
    ap.add_argument("--verbose", action="store_true")
    args = ap.parse_args()
    harness_log.setup(verbose=args.verbose)

    make_media()
    # A release build: the recorder is a client, and one that decodes slowly is
    # sent a slower session than the one a person's browser gets.
    subprocess.run(
        [
            "cargo",
            "build",
            "-q",
            "--release",
            "-p",
            "remo-live",
            "--example",
            "session_record",
        ],
        cwd=ROOT,
        check=True,
    )
    heard = queue.Queue()
    stage = serve_stage(args.stage_listen, heard)
    env = dict(
        os.environ,
        SESSION_RECORD_OUT=args.out,
        SESSION_RECORD_SECONDS=str(args.seconds + 30),
        SESSION_RECORD_SERVER=args.server,
        SESSION_RECORD_SCENE=args.scene,
    )
    env.setdefault("RUST_LOG", "warn")
    recorder = subprocess.Popen(
        [
            os.path.join(
                ROOT, "target", "release", "examples", "session_record"
            )
        ],
        env=env,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
        bufsize=1,
    )
    said, status = [], 1
    try:
        line = recorder.stdout.readline().strip()
        if line != "ready":
            raise RuntimeError(
                f"the recorder did not log in: it said {line!r}"
            )
        note("the session is ready; starting the scene")
        subprocess.run(
            args.start.replace(
                "{url}", shlex.quote(stage_url(args.stage_listen, args.scene))
            ),
            shell=True,
            check=True,
        )
        deadline = time.monotonic() + args.seconds
        over = False
        while not over and time.monotonic() < deadline:
            try:
                event = heard.get(timeout=1)
            except queue.Empty:
                continue
            said.append(event)
            note(
                "the scene: {} at {} ms{}".format(
                    event.get("what"),
                    event.get("ms"),
                    " (" + event["name"] + ")" if "name" in event else "",
                )
            )
            over = event.get("what") in ("done", "unknown")
        if not over:
            note(
                f"the scene did not say it was over within {args.seconds} s"
                if said
                else "the scene never began: the guest did not open the stage"
            )
        # The last picture stands for a moment before the recording ends.
        time.sleep(2)
        recorder.stdin.write("stop\n")
        recorder.stdin.flush()
        rest = recorder.stdout.read().strip()
        recorder.wait(30)
        note(rest or "the recorder said nothing")
        if (
            over
            and recorder.returncode == 0
            and said[-1].get("what") == "done"
        ):
            status = 0
    # noqa: BLE001  # said, and the guest is still put back
    except Exception as e:
        note(f"{type(e).__name__}: {e}")
    finally:
        if recorder.poll() is None:
            recorder.terminate()
        if args.stop:
            subprocess.run(args.stop, shell=True, check=False)
        stage.shutdown()
    if os.path.exists(args.out):
        with open(os.path.splitext(args.out)[0] + ".scene.json", "w") as f:
            json.dump(said, f, indent=1)
        os.chmod(f.name, 0o600)
    return status


if __name__ == "__main__":
    sys.exit(main())
