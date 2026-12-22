"""Screenshots of remo for the readme: the page as it ships, in headless
Chrome at twice the pixels, in the light and the dark scheme.

    python3 docs/images/src/screenshots/make.py [--out DIR] [--phone]
        [--host NAME] [--sign-in STEPS] [--prepare COMMAND] [--sound COMMAND]

The card and its window need nothing but the proxy: the saved connections
they show are made up (EXAMPLES). The pictures of a session sign in to the
server RDP_HOST names, with RDP_PORT, RDP_USER, RDP_PASSWORD and
RDP_SERVER_PIN as the live checks read them (tools/suite/live.py), and show
the made-up name --host gives in its place: the proxy resolves that name to
a documentation address (RFC 5737's 192.0.2.10) through a hosts file of its
own, in user, network and mount namespaces (unshare) where that address is
a relay to RDP_HOST, so the card, the bar and the proxy's own lines in Logs
say the made-up name and an address that is nobody's. --sign-in
is a sign-in window's steps, as live.py's are. --prepare is a command run
once signed in and again before each scheme, `{scheme}` replaced by `light`
or `dark`, which sets the remote desktop up for the pictures; --sound a
command that starts sound there, for the sound and Monitor pictures, and
--type a line typed there once it is set up, Enter after it, and --drag
X1,Y1,X2,Y2 a press carried from one place to another (a window moved). With
--phone the page is a phone's, and the pictures are its card and a session.
--also NAME=KEY presses KEY on the remote desktop after each session picture
(Meta: the Super or Windows key), pictures it as NAME, and presses it again;
--prefix starts every picture's name, and --session-only leaves out the
card's, --desktop-only the session window's.

Nothing of a person's or a machine's may show: the remote desktop is the
caller's to make up, and every picture is looked at before it is committed.
No picture is saved whose page shows, as text in view, RDP_HOST, the pin's
key, the password or a word of SCREENSHOT_FORBID (commas between).
They go to recordings/screenshots/ unless --out says otherwise, since they
hold a remote screen, which git ignores there until they are chosen.

    python3 docs/images/src/screenshots/make.py publish RAW [--to DIR]

makes the pictures the readme and docs/screenshots.md show (PUBLISHED) from
the chosen pictures in RAW, named as the runs name them: 1760 pixels wide
for a 1440 x 900 window (twice the 880 GitHub shows at most), the card cut
round its card in the window's shape, a phone's card and session side by side, the corners
rounded, as WebP, into docs/images/screenshots/ unless --to says otherwise.
"""

import argparse
import asyncio
import base64
import io
import json
import os
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request

from PIL import Image, ImageChops, ImageDraw

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), *[".."] * 4))
sys.path.insert(0, os.path.join(ROOT, "tools"))
sys.path.insert(0, os.path.join(ROOT, "tools", "suite"))
import browser_repro as br  # noqa: E402  tools/browser_repro.py
import live  # noqa: E402  tools/suite/live.py: its sign-in steps

# The saved connections the card shows: names and targets made up, no
# machine's or person's. The first is the one a session signs in as.
HOUR_MS = 3_600_000
EXAMPLES = [
    ("Desk", "desk-01", 6, 3),
    ("Build server", "build-02", 2, 26),
    ("Media room", "media.example.net", 9, 70),
    ("Test laptop", "laptop-03", 13, 170),
    ("Windows VM", "win-04", 11, 400),
]
USER = "alice"

# The address the proxy dials and says, which is nobody's: RFC 5737's
# TEST-NET-1. Inside the proxy's own namespaces a relay there leads to the
# real server.
SHOWN_ADDRESS = "192.0.2.10"

# The page's own store writes the saved connections and this browser's
# settings, as an earlier visit would have left them.
SEED_JS = r"""
(async ([entries, prefs]) => {
  const base = document.baseURI;
  const store = await import(new URL('store.mjs', base).href);
  const { macPlatform } = await import(new URL('input.mjs', base).href);
  const mac = macPlatform(navigator.platform);
  localStorage.clear();
  localStorage.setItem(store.CONNECTIONS_KEY,
    store.serialiseConnections({ items: entries, next: entries.length + 1 }));
  const now = store.parsePrefs(null, mac);
  localStorage.setItem(store.PREFS_KEY, store.serialisePrefs({ ...now, ...prefs }, mac));
  return true;
})(%s)
"""

# Where an element is, in CSS pixels, and whether it shows.
RECT_JS = r"""
((selector) => {
  const el = document.querySelector(selector);
  if (!el || el.getClientRects().length === 0) return null;
  const r = el.getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
})(%s)
"""


# The text a person can read on the page now: each text node and field
# value with a box in the viewport, inside every box that clips it.
VISIBLE_TEXT_JS = r"""
(() => {
  const out = [];
  const vw = innerWidth, vh = innerHeight;
  const meets = (r, c) =>
    r.right > c.left && r.left < c.right && r.bottom > c.top && r.top < c.bottom;
  const shows = (el, r) => {
    for (let a = el; a && a !== document.documentElement; a = a.parentElement) {
      const s = getComputedStyle(a);
      if (s.display === 'none' || s.visibility === 'hidden') return false;
      if (s.overflowX !== 'visible' || s.overflowY !== 'visible') {
        if (!meets(r, a.getBoundingClientRect())) return false;
      }
    }
    return r.width > 0 && meets(r, { left: 0, top: 0, right: vw, bottom: vh });
  };
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    if (!n.textContent.trim() || !n.parentElement) continue;
    const range = document.createRange();
    range.selectNodeContents(n);
    if ([...range.getClientRects()].some((r) => shows(n.parentElement, r))) {
      out.push(n.textContent);
    }
  }
  for (const el of document.querySelectorAll('input, textarea')) {
    if (el.value && shows(el, el.getBoundingClientRect())) out.push(el.value);
  }
  return out.join('\n');
})()
"""


def forbidden_words():
    """What no picture's page may show as text: the real server's address,
    its key, the password, and what SCREENSHOT_FORBID adds.

    >>> os.environ.update(RDP_HOST='198.51.100.7', RDP_SERVER_PIN='sha256//k=',
    ...     RDP_PASSWORD='pw', SCREENSHOT_FORBID='lab,, w11 ')
    >>> forbidden_words()
    ['198.51.100.7', 'k=', 'pw', 'lab', 'w11']
    """
    words = [
        os.environ.get("RDP_HOST", ""),
        os.environ.get("RDP_SERVER_PIN", "").rpartition("//")[2],
        os.environ.get("RDP_PASSWORD", ""),
        *os.environ.get("SCREENSHOT_FORBID", "").split(","),
    ]
    return [w.strip() for w in words if w.strip()]


def endpoint(spec):
    """A relay's end: `unix:PATH` or `tcp:HOST:PORT`.

    >>> endpoint('unix:/tmp/a.sock'), endpoint('tcp:192.0.2.10:3389')
    (('unix', '/tmp/a.sock'), ('tcp', ('192.0.2.10', 3389)))
    """
    kind, _, rest = spec.partition(":")
    if kind == "unix":
        return ("unix", rest)
    host, _, port = rest.rpartition(":")
    return ("tcp", (host, int(port)))


async def pipe(reader, writer):
    try:
        while data := await reader.read(65536):
            writer.write(data)
            await writer.drain()
    except OSError:
        pass
    finally:
        writer.close()


async def relay(specs):
    """Each `LISTEN=TARGET` carried both ways, until the process that
    started this one is gone."""

    def opener(target):
        if target[0] == "unix":
            return lambda: asyncio.open_unix_connection(target[1])
        return lambda: asyncio.open_connection(*target[1])

    def handler(open_target):
        async def one(reader, writer):
            try:
                far_reader, far_writer = await open_target()
            except OSError:
                writer.close()
                return
            await asyncio.gather(
                pipe(reader, far_writer), pipe(far_reader, writer)
            )

        return one

    servers = []
    for spec in specs:
        listen, _, target = spec.partition("=")
        where, there = endpoint(listen), endpoint(target)
        one = handler(opener(there))
        if where[0] == "unix":
            servers.append(await asyncio.start_unix_server(one, where[1]))
        else:
            servers.append(await asyncio.start_server(one, *where[1]))
    parent = os.getppid()
    while os.getppid() == parent:
        await asyncio.sleep(1)


# What `publish` makes: each name, light and dark, from the runs' pictures
# of the same scheme. `desktop` is a whole window, `card` the card cut out
# in the window's shape, `phone` the phone's card and session side by side.
PUBLISHED = [
    ("gnome-desktop", "desktop", ["session"]),
    ("start-page", "card", ["card"]),
    ("windows-start", "desktop", ["w11-start"]),
    ("sound", "desktop", ["sound"]),
    ("phone", "phone", ["phone-card", "phone-session"]),
    ("settings", "desktop", ["settings"]),
    ("monitor", "desktop", ["monitor"]),
    ("logs", "desktop", ["logs"]),
    ("gnome-overview", "desktop", ["overview"]),
    ("windows-desktop", "desktop", ["w11-session"]),
]
# A window's pictures are taken at twice 1440 pixels and shown at 1760.
SHOWN_SCALE = 1760 / 2880
# Their corners' radius at 1760 pixels: 10 pixels where the readme shows
# two to a row, 20 on the screenshots page.
CORNER = 40


def rounded(image, radius, outline=False):
    """The image with its corners cut round, transparent outside them, and
    with `outline` a thin grey line round it, which a light picture needs
    to stand out from a white page and a dark one from a dark page."""
    edge = (0, 0, image.width - 1, image.height - 1)
    mask = Image.new("L", image.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle(edge, radius, fill=255)
    out = image.convert("RGBA")
    out.putalpha(mask)
    if outline:
        line = Image.new("RGBA", image.size, (0, 0, 0, 0))
        ImageDraw.Draw(line).rounded_rectangle(
            edge, radius, outline=(128, 128, 128, 110), width=3
        )
        out.alpha_composite(line)
    return out


def scaled(image, factor):
    size = (round(image.width * factor), round(image.height * factor))
    return image.resize(size, Image.LANCZOS)


def content_box(image, margin):
    """The box round what is not the page's own ground (its top left
    pixel), `margin` wider on each side and held to the image.

    >>> page = Image.new('RGB', (100, 80), (240, 240, 236))
    >>> page.paste((20, 20, 20), (30, 20, 60, 50))
    >>> content_box(page, 5)
    (25, 15, 65, 55)
    """
    ground = Image.new(
        "RGB", image.size, image.convert("RGB").getpixel((0, 0))
    )
    diff = ImageChops.difference(image.convert("RGB"), ground).convert("L")
    left, top, right, bottom = diff.point(lambda v: 255 * (v > 12)).getbbox()
    return (
        max(0, left - margin),
        max(0, top - margin),
        min(image.width, right + margin),
        min(image.height, bottom + margin),
    )


def union(a, b):
    return (min(a[0], b[0]), min(a[1], b[1]), max(a[2], b[2]), max(a[3], b[3]))


def window_shaped(box, size):
    """The box grown about its middle to the window's shape (`size`), so
    that a row of pictures is one height, and moved to lie inside it.

    >>> window_shaped((100, 100, 300, 260), (1600, 1000))
    (72, 100, 328, 260)
    >>> window_shaped((0, 0, 200, 400), (1600, 1000))
    (0, 0, 640, 400)
    """
    left, top, right, bottom = box
    width, height = right - left, bottom - top
    ratio = size[0] / size[1]
    if width / height < ratio:
        width = round(height * ratio)
    else:
        height = round(width / ratio)
    x = (left + right - width) // 2
    y = (top + bottom - height) // 2
    x = min(max(0, x), size[0] - width)
    y = min(max(0, y), size[1] - height)
    return (x, y, x + width, y + height)


def published(kind, pictures, box=None):
    """One published picture from the runs' `pictures` of one scheme."""
    if kind == "desktop":
        return rounded(scaled(pictures[0], SHOWN_SCALE), CORNER, outline=True)
    if kind == "card":
        return rounded(
            scaled(pictures[0].crop(box), SHOWN_SCALE), CORNER, outline=True
        )
    # Two phones' screens, each with its corners round, a gap between.
    gap = 80
    first, second = pictures
    both = Image.new(
        "RGBA", (first.width + gap + second.width, first.height), (0, 0, 0, 0)
    )
    both.alpha_composite(rounded(first, 90, outline=True), (0, 0))
    both.alpha_composite(
        rounded(second, 90, outline=True), (first.width + gap, 0)
    )
    return scaled(both, 1400 / both.height)


def private_terms():
    """The commit hook's own check, with the lists of private terms
    `git config hooks.privateTerms` names, or None where none is set or
    they refuse nothing: a compressed picture can hold a term's letters by
    chance, which the hook would refuse."""
    paths = subprocess.run(
        [
            "git",
            "-C",
            ROOT,
            "config",
            "--path",
            "--get-all",
            "hooks.privateTerms",
        ],
        capture_output=True,
        text=True,
        check=False,
    ).stdout.splitlines()
    if not paths:
        return None
    sys.path.insert(0, os.path.join(ROOT, ".githooks"))
    import private_terms as hook  # noqa: PLC0415  only where a list is set

    texts = []
    for path in paths:
        with open(path, encoding="utf-8") as f:
            texts.append(f.read())
    terms = hook.Terms.of(texts)
    if terms is None:
        return None
    return lambda data: bool(hook.hits(terms, data))


def save_webp(image, path, refused):
    """The picture as WebP at quality 92, or a step lower each time the
    hook's check (`refused`) would refuse its bytes."""
    for quality in range(92, 80, -1):
        out = io.BytesIO()
        image.save(out, "WEBP", quality=quality, method=6, alpha_quality=100)
        if refused is None or not refused(out.getvalue()):
            with open(path, "wb") as f:
                f.write(out.getvalue())
            return quality
    raise RuntimeError(f"{path}: every quality holds a private term")


def publish(raw, to):
    os.makedirs(to, exist_ok=True)
    refused = private_terms()
    for name, kind, sources in PUBLISHED:
        schemes = {
            which: [
                Image.open(os.path.join(raw, f"{src}-{which}.png"))
                for src in sources
            ]
            for which in ("light", "dark")
        }
        # One box for both schemes, so the two pictures are one size.
        box = None
        if kind == "card":
            box = window_shaped(
                union(
                    content_box(schemes["light"][0], 120),
                    content_box(schemes["dark"][0], 120),
                ),
                schemes["light"][0].size,
            )
        for which, pictures in schemes.items():
            image = published(kind, pictures, box)
            path = os.path.join(to, f"{name}-{which}.webp")
            quality = save_webp(image, path, refused)
            size = os.path.getsize(path)
            print(
                f"{name}-{which}: {image.width} x {image.height},"
                f" quality {quality}, {size} bytes"
            )


def entries(now_ms):
    """The made-up saved connections, each as the page stores one.

    >>> first = entries(10 * HOUR_MS)[0]
    >>> first['name'], first['user'], first['host'], first['usedAt']
    ('Desk', 'alice', 'desk-01', 25200000)
    """
    out = []
    for n, (name, host, colour, hours) in enumerate(EXAMPLES, start=1):
        out.append(
            {
                "id": n,
                "name": name,
                "host": host,
                "port": 3389,
                "user": USER,
                "colour": colour,
                "usedAt": now_ms - hours * HOUR_MS,
                "audio": True,
                "startMuted": False,
                "rememberSound": True,
                "volume": 80,
                "display": "Fit to browser window",
            }
        )
    return out


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def proxy(binary, scratch, name, address, port, pin, log):
    """The proxy, in namespaces of its own where `name` is SHOWN_ADDRESS
    (its /etc/hosts a file of ours) and a relay on that address leads to
    `address`; another relay brings the page's connections in. Both relays
    cross between the namespaces through sockets in `scratch`."""
    hosts = os.path.join(scratch, "hosts")
    with open(hosts, "w") as f:
        f.write(f"127.0.0.1 localhost\n{SHOWN_ADDRESS} {name}\n")
    page_sock = os.path.join(scratch, "page.sock")
    dial_sock = os.path.join(scratch, "dial.sock")
    listen = free_port()
    here = [sys.executable, os.path.abspath(__file__), "relay"]
    outside = subprocess.Popen(
        [
            *here,
            f"tcp:127.0.0.1:{listen}=unix:{page_sock}",
            f"unix:{dial_sock}=tcp:{address}:{port}",
        ],
        stdout=log,
        stderr=log,
    )
    inside = [
        *here,
        f"unix:{page_sock}=tcp:127.0.0.1:{listen}",
        f"tcp:{SHOWN_ADDRESS}:{port}=unix:{dial_sock}",
    ]
    argv = [
        binary,
        "--listen",
        f"127.0.0.1:{listen}",
        "--allow-cidr",
        f"{SHOWN_ADDRESS}/32:{port}",
        "--server-pin",
        pin,
    ]
    inner = (
        "ip link set lo up"
        f" && ip addr add {SHOWN_ADDRESS}/32 dev lo"
        f" && mount --bind {shlex.quote(hosts)} /etc/hosts"
        f" && {{ {shlex.join(inside)} & }}"
        f" && exec {shlex.join(argv)}"
    )
    proc = subprocess.Popen(
        [
            "unshare",
            "--user",
            "--map-root-user",
            "--net",
            "--mount",
            "sh",
            "-c",
            inner,
        ],
        stdout=log,
        stderr=log,
    )
    deadline = time.monotonic() + 10
    url = f"http://127.0.0.1:{listen}/proxy.json"
    while True:
        try:
            with urllib.request.urlopen(url, timeout=0.5) as answer:  # noqa: S310  loopback
                answer.read()
            return proc, outside, listen
        except OSError:
            if time.monotonic() > deadline or proc.poll() is not None:
                proc.terminate()
                outside.terminate()
                raise RuntimeError("the proxy did not start") from None
            time.sleep(0.1)


def click(page, selector, settle=0.8):
    """A press and release of the mouse on the element, as a person's."""
    at = page.evaluate(RECT_JS % json.dumps(selector))
    if at is None:
        raise RuntimeError(f"{selector} does not show")
    for kind in ("mouseMoved", "mousePressed", "mouseReleased"):
        page.call(
            "Input.dispatchMouseEvent",
            {
                "type": kind,
                "x": at["x"],
                "y": at["y"],
                "button": "none" if kind == "mouseMoved" else "left",
                "buttons": 1 if kind == "mousePressed" else 0,
                "clickCount": 0 if kind == "mouseMoved" else 1,
            },
        )
    time.sleep(settle)


def drag(page, spec):
    """A press at x1,y1 carried to x2,y2 and let go, in CSS pixels: a
    window's title bar moved on the remote desktop, as a person moves it."""
    x1, y1, x2, y2 = (float(v) for v in spec.split(","))
    move_to(page, x1, y1)
    time.sleep(0.3)
    page.call(
        "Input.dispatchMouseEvent",
        {
            "type": "mousePressed",
            "x": x1,
            "y": y1,
            "button": "left",
            "buttons": 1,
            "clickCount": 1,
        },
    )
    for k in range(1, 21):
        page.call(
            "Input.dispatchMouseEvent",
            {
                "type": "mouseMoved",
                "x": x1 + (x2 - x1) * k / 20,
                "y": y1 + (y2 - y1) * k / 20,
                "button": "left",
                "buttons": 1,
            },
        )
        time.sleep(0.03)
    page.call(
        "Input.dispatchMouseEvent",
        {
            "type": "mouseReleased",
            "x": x2,
            "y": y2,
            "button": "left",
            "buttons": 0,
            "clickCount": 1,
        },
    )
    time.sleep(0.8)


def move_to(page, x, y):
    """The mouse to a place where nothing shows a tooltip."""
    page.call(
        "Input.dispatchMouseEvent", {"type": "mouseMoved", "x": x, "y": y}
    )


def escape(page):
    """Esc, which closes the window open."""
    for kind in ("keyDown", "keyUp"):
        page.call(
            "Input.dispatchKeyEvent",
            {
                "type": kind,
                "key": "Escape",
                "code": "Escape",
                "windowsVirtualKeyCode": 27,
            },
        )
    time.sleep(1)


def scheme(page, which):
    page.call(
        "Emulation.setEmulatedMedia",
        {"features": [{"name": "prefers-color-scheme", "value": which}]},
    )
    time.sleep(0.6)


def tap(page, key):
    """A key pressed and let go on the remote desktop: Meta, or a key
    browser_repro knows. The desktop is given the focus first, which a
    window closed with Esc hands back to the button that opened it."""
    page.evaluate("document.getElementById('rdp-canvas').focus()")
    if key != "Meta":
        br.press_key(page, key)
        return
    br.key_event(page, "keyDown", "MetaLeft", "Meta", 91, modifiers=4)
    br.key_event(page, "keyUp", "MetaLeft", "Meta", 91)


def shoot(page, out, name):
    """The page as the browser shows it, saved as PNG with no text of its
    own (no tEXt, iTXt or eXIf: Pillow writes none unless asked), once no
    forbidden word shows on it."""
    seen = page.evaluate(VISIBLE_TEXT_JS)
    if any(word in seen for word in forbidden_words()):
        raise RuntimeError(f"{name}: the page shows a forbidden word")
    shot = page.call("Page.captureScreenshot", {"format": "png"})
    image = Image.open(io.BytesIO(base64.b64decode(shot["data"])))
    path = os.path.join(out, name + ".png")
    image.convert("RGB").save(path, optimize=True)
    os.chmod(path, 0o600)
    print(f"{name}: {image.width} x {image.height}", flush=True)


def run(command, which=None):
    if command:
        text = command.replace("{scheme}", which or "")
        subprocess.run(text, shell=True, check=True)


def sign_in(page, steps):
    """A server's own sign-in window: its steps typed through the page."""
    redirects = 0
    for kind, value in live.sign_in_steps(steps or ""):
        if kind == "redirect":
            redirects += 1
            deadline = time.monotonic() + 60
            while (
                live.redirects_of(page.evaluate(live.STATISTICS_JS))
                < redirects
            ):
                if time.monotonic() > deadline:
                    raise RuntimeError(f"redirect {redirects} did not come")
                time.sleep(0.1)
        elif kind == "wait":
            time.sleep(value)
        elif kind == "key":
            br.press_key(page, value)
        elif kind == "type-env":
            br.type_text(page, os.environ[value])


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument(
        "--out", default=os.path.join(ROOT, "recordings", "screenshots")
    )
    parser.add_argument(
        "--proxy",
        default=os.path.join(ROOT, "target", "release", "remo-proxy"),
    )
    parser.add_argument("--host", default=EXAMPLES[0][1])
    parser.add_argument("--sign-in", default="")
    parser.add_argument("--prepare", default="")
    parser.add_argument("--sound", default="")
    parser.add_argument("--type", action="append", default=[])
    parser.add_argument("--drag", action="append", default=[])
    parser.add_argument("--phone", action="store_true")
    parser.add_argument("--no-session", action="store_true")
    parser.add_argument("--session-only", action="store_true")
    parser.add_argument("--desktop-only", action="store_true")
    parser.add_argument("--prefix", default="")
    parser.add_argument("--also", action="append", default=[])
    args = parser.parse_args()
    os.makedirs(args.out, mode=0o700, exist_ok=True)
    scratch = tempfile.mkdtemp(prefix="remo-shots-")
    log = open(os.path.join(scratch, "proxy.log"), "w")  # noqa: SIM115
    session = not args.no_session
    address = os.environ["RDP_HOST"] if session else "192.0.2.1"
    port = int(os.environ.get("RDP_PORT") or 3389)
    pin = os.environ.get("RDP_SERVER_PIN") or "sha256//" + "A" * 43 + "="
    proc, outside, listen = proxy(
        args.proxy, scratch, args.host, address, port, pin, log
    )
    if args.phone:
        width, height, ratio = 412, 915, 2.625
    else:
        width, height, ratio = 1440, 900, 2
    cdp = br.Cdp(
        [
            "google-chrome",
            "--no-sandbox",
            "--no-first-run",
            "--remote-debugging-pipe",
            "--user-data-dir=" + os.path.join(scratch, "chrome"),
            f"--window-size={width},{height}",
            "--autoplay-policy=no-user-gesture-required",
            "--disable-background-timer-throttling",
            "--disable-renderer-backgrounding",
            br.MUTE_AUDIO,
            "--headless=new",
            "about:blank",
        ],
        open(os.path.join(scratch, "chrome.log"), "w"),  # noqa: SIM115
    )
    page = br.Page(cdp, os.path.join(scratch, "console.log"))
    prefix = args.prefix + ("phone-" if args.phone else "")
    try:
        page.call(
            "Emulation.setDeviceMetricsOverride",
            {
                "width": width,
                "height": height,
                "deviceScaleFactor": ratio,
                "mobile": args.phone,
            },
        )
        # One language whatever the machine's: times as 17:26:40.
        page.call("Emulation.setLocaleOverride", {"locale": "en-GB"})
        if args.phone:
            page.call(
                "Emulation.setTouchEmulationEnabled",
                {"enabled": True, "maxTouchPoints": 5},
            )
        url = f"http://localhost:{listen}/"
        page.navigate(url)
        prefs = {"lastUsed": 1, "barHints": 3, "soundVisual": "glow"}
        if args.phone:
            # On a phone the bar on the bottom edge, clear of the remote
            # desktop's own top bar.
            prefs["barEdge"] = "bottom"
        page.evaluate(
            SEED_JS % json.dumps([entries(int(time.time() * 1000)), prefs]),
            await_promise=True,
        )
        page.navigate(url)
        time.sleep(1.5)
        for which in () if args.session_only else ("light", "dark"):
            scheme(page, which)
            move_to(page, width / 2, height - 4)
            shoot(page, args.out, f"{prefix}card-{which}")
            if not args.phone:
                click(page, "#optionsBtn")
                click(page, "#navDisplay")
                move_to(page, width / 2, height - 4)
                shoot(page, args.out, f"{prefix}settings-{which}")
                escape(page)
        if not session:
            return
        scheme(page, "light")
        ns = argparse.Namespace(
            user=USER,
            host=args.host,
            port=port,
            domain="",
            display="Fit to browser window",
            width=None,
            height=None,
            expect_refusal=False,
            clipboard=None,
            audio=True,
        )
        if not br.connect(page, ns, os.environ["RDP_PASSWORD"]):
            raise RuntimeError(f"the page did not sign in: {page.status()}")
        sign_in(page, args.sign_in)
        run(args.prepare, "light")
        for spec in args.drag:
            drag(page, spec)
        for line in args.type:
            br.type_text(page, line)
            br.press_key(page, "Enter")
            time.sleep(0.8)
        run(args.sound)
        # The desktop drawn, and a minute of the session for Monitor.
        started = time.monotonic()
        time.sleep(8)
        for which in ("light", "dark"):
            if which == "dark":
                run(args.prepare, "dark")
                time.sleep(4)
            scheme(page, which)
            move_to(page, width * 0.62, height * 0.7)
            time.sleep(1)
            shoot(page, args.out, f"{prefix}session-{which}")
            for also in args.also:
                name, _, key = also.partition("=")
                tap(page, key)
                time.sleep(3)
                shoot(page, args.out, f"{prefix}{name}-{which}")
                tap(page, key)
                time.sleep(2)
            if args.phone or args.desktop_only:
                continue
            click(page, "#settingsBtn")
            click(page, "#navSound", settle=3)
            move_to(page, width - 4, height - 4)
            shoot(page, args.out, f"{prefix}sound-{which}")
            click(page, "#navMonitor")
            time.sleep(max(0, 65 - (time.monotonic() - started)))
            move_to(page, width - 4, height - 4)
            shoot(page, args.out, f"{prefix}monitor-{which}")
            click(page, "#navLogs", settle=1.5)
            move_to(page, width - 4, height - 4)
            shoot(page, args.out, f"{prefix}logs-{which}")
            escape(page)
        click(page, "#disconnectBtn", settle=2)
    finally:
        cdp.close()
        proc.terminate()
        proc.wait(5)
        outside.terminate()
        outside.wait(5)
        log.close()
        shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["relay"]:
        asyncio.run(relay(sys.argv[2:]))
    elif sys.argv[1:2] == ["publish"]:
        to = os.path.join(ROOT, "docs", "images", "screenshots")
        if sys.argv[3:4] == ["--to"]:
            to = sys.argv[4]
        publish(sys.argv[2], to)
    else:
        main()
