"""Builds docs/images/connection.svg, the README's connection picture,
from template.svg beside this file. Run it with `python3 -I make.py`; it
needs nothing but Python 3.

What it adds to the template:

- Every logo but the remo robots as a phone's app icon: a 20 px tile cut by
  a superellipse (n = 5, the continuous corner phones draw), each drawn in
  its own 100-unit box so one shape serves them all. The template's
  `<!--ICON name x y-->` markers say where each one goes.
- Chrome, Edge, Firefox, Tux, nginx and Cloudflare stand on a tile of their
  brand's colour: on a light page mixed with white (10 %), lighter at the top
  and a little darker at the bottom; on a dark page mixed with the page's
  dark grey (15 %), darker at the bottom. Safari's logo is its own icon;
  Windows, Rust and WebAssembly fill their tile.
- The logos themselves (logos/, each project's licence beside them):
  single-colour marks as <symbol>s of their one path, simple-icons for nginx
  and Rust's mark, devicon for Windows and the WebAssembly letters; coloured
  logos with gradients and ids of their own as <image>s of their whole SVG,
  so nothing in one can collide with another, browser-logos for the four
  browsers and SVG Logos for Tux and Cloudflare. The files are read as data.
- The two robots as PNGs: remo-128.png, the favicon's 128 px frame, and
  remo-proxy-160x144.png, remo-proxy.png with its background and the three
  strokes above the shield removed.
"""

import base64
import math
import re
from pathlib import Path

HERE = Path(__file__).resolve().parent
LOGOS_DIR = HERE / "logos"
OUTPUT = HERE.parent.parent / "connection.svg"
S = 20  # every tile's side

BRAND = {
    "chrome": "#1a73e8",
    "edge": "#0091e1",
    "firefox": "#ff6a05",
    "tux": "#f5a800",
    "nginx": "#009639",
    "cloud": "#f38020",
}
LIGHT = {"mix": ("#ffffff", 0.10), "top": 0.60, "bottom": 0.06}
DARK = {"mix": ("#151b23", 0.15), "top": 0.0, "bottom": 0.30}

# name: (kind, ref, fill, box side in tile units, the logo's centre in its box,
# tile)
LOGOS = {
    "chrome": (
        "logo",
        "browser-logos-chrome.svg",
        None,
        72 / 0.93,
        (0.500, 0.501),
        True,
    ),
    "edge": (
        "logo",
        "browser-logos-edge.svg",
        None,
        72 / 0.93,
        (0.500, 0.500),
        True,
    ),
    "firefox": (
        "logo",
        "browser-logos-firefox.svg",
        None,
        74 / 0.932,
        (0.499, 0.4525),
        True,
    ),
    "safari": (
        "logo",
        "browser-logos-safari.svg",
        None,
        100 / 0.93,
        (0.500, 0.500),
        "outline",
    ),
    "windows": ("use", "windows", "#0078d4", 100, (0.500, 0.500), False),
    "tux": ("logo", "svg-logos-linux-tux.svg", None, 110 / 0.914, None, True),
    "nginx": ("use", "nginx", "#009639", 72, (0.500, 0.500), True),
    "cloud": (
        "logo",
        "svg-logos-cloudflare-icon.svg",
        None,
        110,
        (0.460, 0.520),
        True,
    ),
    "rust": ("use", "tile-rust", None, 100, (0.500, 0.500), False),
    "wasm": ("use", "tile-wasm", None, 100, (0.500, 0.500), False),
}


def mix(colour, ground, k):
    a = [int(colour[i : i + 2], 16) for i in (1, 3, 5)]
    b = [int(ground[i : i + 2], 16) for i in (1, 3, 5)]
    return "#%02x%02x%02x" % tuple(
        int(x * k + y * (1 - k) + 0.5) for x, y in zip(a, b)
    )


def tile_vars(theme):
    ground, k = theme["mix"]
    return (
        " ".join(f"--bg-{n}: {mix(c, ground, k)};" for n, c in BRAND.items())
        + f" --tt: {theme['top']}; --tk: {theme['bottom']};"
    )


def superellipse(n=5, points=160):
    pts = []
    for i in range(points):
        t = 2 * math.pi * i / points
        c, s = math.cos(t), math.sin(t)
        pts.append(
            (
                50 + 50 * math.copysign(abs(c) ** (2 / n), c),
                50 + 50 * math.copysign(abs(s) ** (2 / n), s),
            )
        )
    return "M" + "L".join(f"{x:.2f} {y:.2f}" for x, y in pts) + "Z"


def icon(name, cx, cy):
    kind, ref, fill, side, centre, tile = LOGOS[name]
    if name == "tux":
        # Tux's head a little under the tile's top, his feet cut off below.
        x = 50 - side * 0.5035
        y = 12 - side * 0.003
    else:
        x = 50 - side * centre[0]
        y = 50 - side * centre[1]
    attrs = f'x="{x:.2f}" y="{y:.2f}" width="{side:.2f}" height="{side:.2f}"'
    logo = (
        f'<use href="#logo-{name}" {attrs}/>'
        if kind == "logo"
        else f'<use href="#{ref}" {attrs}'
        + (f' fill="{fill}"' if fill else "")
        + "/>"
    )
    body = ""
    if tile is True:
        # The tile's colour, then white fading down and black fading in.
        body += (
            f'<rect width="100" height="100" class="tb-{name}"/>'
            '<rect width="100" height="100" class="tt" fill="url(#sheen-top)"/>'
            '<rect width="100" height="100" class="tk" fill="url(#sheen-bottom)"/>'
        )
    if name == "nginx":
        # nginx's N is a hole in its hexagon: white under it keeps it white.
        body += '<rect x="28.4" y="28.4" width="43.2" height="43.2" fill="#ffffff"/>'
    body += logo
    out = (
        f'<svg x="{cx - S / 2:g}" y="{cy - S / 2:g}" width="{S}" height="{S}" viewBox="0 0 100 100" '
        f'overflow="visible"><g clip-path="url(#app-icon)">{body}</g>'
    )
    if tile in (True, "outline"):
        out += '<use href="#app-icon-shape" class="ring" fill="none" stroke-width="2.5"/>'
    return "  " + out + "</svg>"


def one_path(file):
    s = file.read_text()
    paths = re.findall(r'<path(?: fill="[^"]*")? d="([^"]+)"', s)
    assert len(paths) == 1 and re.fullmatch(r"[0-9A-Za-z.,\- ]+", paths[0]), (
        file
    )
    return paths[0]


def wa_letters(file):
    """The W and the A of the WebAssembly mark, whose one path is the square
    and then the two letters as holes. After a z the pen is back at that
    subpath's start, so the letters' relative moves are made absolute: the W
    starts 29.595, 68.746 from the square's (0.223, 0.222), the A 59.994 right
    of the W's."""
    d = re.search(r' d="([^"]+)"', file.read_text()).group(1)
    square, w, a = [s for s in re.split(r"(?<=z)", d) if s.strip()]
    assert (
        square.startswith("M.223.222")
        and w.startswith("m29.595 68.746")
        and a.startswith("m59.994 0")
    ), file
    wx, wy = 0.223 + 29.595, 0.222 + 68.746
    return (
        f"M{wx:.3f} {wy:.3f}"
        + w[len("m29.595 68.746") :]
        + f"M{wx + 59.994:.3f} {wy:.3f}"
        + a[len("m59.994 0") :]
    )


def data_uri(file, kind):
    return (
        f"data:{kind};base64," + base64.b64encode(file.read_bytes()).decode()
    )


def build():
    svg = (HERE / "template.svg").read_text()
    svg, n = re.subn(
        r"<!--ICON (\w+) ([0-9.]+) ([0-9.]+)-->",
        lambda m: icon(m[1], float(m[2]), float(m[3])),
        svg,
    )
    assert n == len(LOGOS), n
    logo_symbols = "\n".join(
        f'    <symbol id="logo-{name}" viewBox="0 0 100 100"><image href="{data_uri(LOGOS_DIR / ref, "image/svg+xml")}" width="100" height="100"/></symbol>'
        for name, (kind, ref, *_rest) in LOGOS.items()
        if kind == "logo"
    )
    proxy = data_uri(HERE / "remo-proxy-160x144.png", "image/png")
    svg = svg.replace(
        "<!--ICON-DEFS-->",
        f'''    <!-- A phone's app icon: a superellipse, n = 5, in a 100-unit box -->
    <path id="app-icon-shape" d="{superellipse()}"/>
    <clipPath id="app-icon"><use href="#app-icon-shape"/></clipPath>
    <linearGradient id="sheen-top" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#ffffff" stop-opacity="0"/></linearGradient>
    <linearGradient id="sheen-bottom" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#000000" stop-opacity="0"/><stop offset="1" stop-color="#000000"/></linearGradient>
{logo_symbols}
    <symbol id="proxy-robot" viewBox="0 0 73.3 66"><image href="{proxy}" width="73.3" height="66"/></symbol>''',
    )
    svg = svg.replace("/*TILES-LIGHT*/", "          " + tile_vars(LIGHT))
    svg = svg.replace("/*TILES-DARK*/", "            " + tile_vars(DARK))
    svg = svg.replace(
        "/*TILE-RULES*/",
        "    "
        + " ".join(f".tb-{n} {{ fill: var(--bg-{n}); }}" for n in BRAND)
        + "\n    .tt { opacity: var(--tt); } .tk { opacity: var(--tk); } .ring { stroke: var(--line); }",
    )
    svg = svg.replace(
        "<!--SYMBOLS-->",
        "\n".join(
            f'    <symbol id="{name}" viewBox="{box}"><path d="{one_path(LOGOS_DIR / file)}"/></symbol>'
            for name, file, box in [
                ("nginx", "simple-icons-nginx.svg", "0 0 24 24"),
                ("windows", "devicon-windows11.svg", "0 0 128 128"),
            ]
        ),
    )
    svg = svg.replace(
        "ROBOT_PNG", data_uri(HERE / "remo-128.png", "image/png")
    )
    svg = svg.replace(
        "RUST_PATH", one_path(LOGOS_DIR / "simple-icons-rust.svg")
    )
    svg = svg.replace("WA_LETTERS", wa_letters(LOGOS_DIR / "devicon-wasm.svg"))
    assert not re.search(
        r"<!--(ICON|SYMBOLS)|/\*TILE|[A-Z]+_(PNG|PATH|LETTERS)\b", svg
    )
    OUTPUT.write_text(svg)
    print(OUTPUT, len(svg.encode()), "bytes")


if __name__ == "__main__":
    build()
