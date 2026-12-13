#!/usr/bin/env python3
"""Why the remote desktop looks soft on one client: a test pattern shown on
the remote desktop, and an analyser that compares a screenshot of it, taken
on the client, with the pattern pixel for pixel.

    python3 tools/sharpness.py page sharpness.html
    python3 tools/sharpness.py analyse sharpness.html screenshot.png
    python3 tools/sharpness.py --self-test

`page` writes one HTML file holding the pattern. Open it in a browser on the
remote desktop (it draws one pattern pixel per device pixel whatever the
zoom), take a PNG screenshot on the client with both magenta corners in it,
and give both files to `analyse`, which reads the pattern back out of the
page, so it compares against exactly what was shown. docs/testing/measuring.md,
"Sharpness: a screenshot from the client", has the steps.

Each tile isolates one cause:

    luma stripes    1 px black and white. Lost to resampling and to a
                    sub-pixel shift, untouched by colour subsampling.
                    Vertical lines are lost to a horizontal process alone,
                    horizontal lines to a vertical one.
    chroma stripes  1 px of two colours of equal brightness (BT.601 and
                    BT.709 within 2 of 255), so only colour tells them
                    apart. Lost to 4:2:0 colour subsampling (ITU-T H.264
                    6.2: chroma at half width and height).
    text            small text in black and in colour, rendered into the
                    pattern, so the reference is exact.
    solids          pure colours and greys: a colour matrix or range error.

The marker squares give the pattern's place and size in the screenshot, so a
scale other than 1 is measured, not assumed.

What it found (2026-10-21, Chrome on Windows at 100%): vertical lines kept
8% of their contrast and horizontal lines 100%, every edge in place. Chrome
there drew each picture through the display size grd's sample aspect ratio
gives it, a 0.31% stretch and back; the self-test's "stretched and back"
case is that. The same day the verdicts were checked against grd's own
encoder, NVENC through ffmpeg: AVC420 at QP 22 and 38 gave "colour at half
resolution" with luma kept, as grd's stream does. That needs a GPU, so the
self-test uses PIL alone.

Needs Pillow (python3-pillow).
"""

import argparse
import base64
import io
import math
import re
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFont, ImageStat

W, H = 1040, 600
MAGENTA = (255, 0, 255)
MARK = 24  # the markers' side; they sit at (0, 0) and (W - MARK, H - MARK)
RED, BLUE = (152, 0, 0), (24, 16, 248)  # equal brightness, as above
TILE = 128
FONTS = (
    "/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf",
    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
)
# A tile keeps "most" of its stripes above this share of the reference's.
KEPT = 0.7
# Colour stripes are lost below this share.
LOST = 0.5


def font(size):
    for path in FONTS:
        if Path(path).exists():
            return ImageFont.truetype(path, size)
    return ImageFont.load_default(size)


def tiles():
    """(name, x, y) of each stripe tile, in pattern coordinates."""
    names = [
        "luma vertical",
        "luma horizontal",
        "luma checker",
        "luma 2 px",
        "chroma vertical",
        "chroma horizontal",
        "chroma checker",
        "chroma 2 px",
    ]
    return [
        (n, 48 + (i % 4) * (TILE + 32), 56 + (i // 4) * (TILE + 40))
        for i, n in enumerate(names)
    ]


def stripe(kind, a, b, x, y):
    """The colour of pixel (x, y) of a tile."""
    if kind.endswith("vertical"):
        return a if x % 2 == 0 else b
    if kind.endswith("horizontal"):
        return a if y % 2 == 0 else b
    if kind.endswith("checker"):
        return a if (x + y) % 2 == 0 else b
    return a if (x // 2) % 2 == 0 else b


def pattern():
    im = Image.new("RGB", (W, H), (255, 255, 255))
    d = ImageDraw.Draw(im)
    for x0, y0 in ((0, 0), (W - MARK, H - MARK)):
        d.rectangle([x0, y0, x0 + MARK - 1, y0 + MARK - 1], fill=MAGENTA)
    label = font(13)
    for name, x0, y0 in tiles():
        a, b = (
            ((0, 0, 0), (255, 255, 255))
            if name.startswith("luma")
            else (RED, BLUE)
        )
        d.text((x0, y0 - 18), name, font=label, fill=(0, 0, 0))
        for y in range(TILE):
            for x in range(TILE):
                im.putpixel((x0 + x, y0 + y), stripe(name, a, b, x, y))
    ty = 400
    for size in (13, 16):
        f = font(size)
        for i, (fg, bg) in enumerate(
            [
                ((0, 0, 0), (255, 255, 255)),
                ((255, 255, 255), (36, 36, 36)),
                ((192, 28, 40), (255, 255, 255)),
                ((255, 255, 255), (28, 113, 216)),
                ((38, 162, 105), (255, 255, 255)),
            ]
        ):
            x0 = 48 + i * 192
            d.rectangle([x0, ty, x0 + 183, ty + size + 10], fill=bg)
            d.text((x0 + 6, ty + 4), "Sharp text 0123", font=f, fill=fg)
        ty += 36
    for i, c in enumerate(SOLIDS):
        d.rectangle([48 + i * 48, 480, 48 + i * 48 + 39, 519], fill=c)
    # A grey ramp, black to white, 2 px a step.
    for x in range(232):
        v = x * 255 // 231
        d.rectangle([560 + x * 2, 480, 561 + x * 2, 519], fill=(v, v, v))
    return im


SOLIDS = [
    (255, 0, 0),
    (0, 255, 0),
    (0, 0, 255),
    (0, 255, 255),
    (255, 0, 255),
    (255, 255, 0),
    (128, 128, 128),
    (16, 16, 16),
    (235, 235, 235),
    (0, 0, 0),
]

PAGE = """<!doctype html><meta charset="utf-8"><title>Sharpness test</title>
<style>html,body{margin:0;background:#fff;font:15px sans-serif;color:#222}
p{margin:12px 16px}#c{display:block;margin:8px 16px}</style>
<p>Leave the pointer off the pattern, wait three seconds, then take the screenshot on
<b>this computer</b> (Windows: Win+Shift+S, or Snipping Tool) with both magenta squares in it. PNG only.</p>
<p id="z"></p><canvas id="c"></canvas>
<script>
const img = new Image();
img.onload = () => {
  const c = document.getElementById('c');
  c.width = img.naturalWidth; c.height = img.naturalHeight;
  // One pattern pixel per device pixel, whatever this page's zoom.
  c.style.width = (img.naturalWidth / devicePixelRatio) + 'px';
  c.style.height = (img.naturalHeight / devicePixelRatio) + 'px';
  c.getContext('2d').drawImage(img, 0, 0);
  if (devicePixelRatio !== 1) document.getElementById('z').textContent =
    'Note: devicePixelRatio is ' + devicePixelRatio + ' here; the pattern is still drawn one pixel per pixel.';
};
img.src = 'data:image/png;base64,%s';
</script>
"""


def write_page(out):
    buf = io.BytesIO()
    pattern().save(buf, "PNG")
    Path(out).write_text(PAGE % base64.b64encode(buf.getvalue()).decode())


def reference(path):
    """The pattern a page holds, or a PNG of it."""
    if str(path).endswith(".html"):
        m = re.search(
            r"data:image/png;base64,([A-Za-z0-9+/=]+)", Path(path).read_text()
        )
        if not m:
            sys.exit(f"{path} holds no pattern: write it with `page`")
        return Image.open(io.BytesIO(base64.b64decode(m.group(1)))).convert(
            "RGB"
        )
    return Image.open(path).convert("RGB")


# ── analysis ────────────────────────────────────────────────────────────────


def magenta_mask(im):
    r, g, b = im.split()

    def hi(ch):
        return ch.point(lambda v: 255 if v > 170 else 0).convert("1")

    def lo(ch):
        return ch.point(lambda v: 255 if v < 110 else 0).convert("1")

    return ImageChops.logical_and(ImageChops.logical_and(hi(r), lo(g)), hi(b))


def find_pattern(shot):
    """The pattern's box in the screenshot: the outermost magenta, since the
    markers are its corners. Anything else magenta in the screenshot would
    spoil it, so the screenshot should be of the pattern's region."""
    box = magenta_mask(shot).getbbox()
    if not box:
        raise ValueError(
            "no magenta markers found: is the whole pattern in the screenshot?"
        )
    return box


def stripes_kept(ref, shot, name, x0, y0):
    """How much of a tile's stripes survive, 0..1: the mean difference
    between each pixel and its neighbour across the stripes, against the
    reference's, in brightness for luma tiles and in Cb plus Cr for chroma
    ones. A checker is measured across columns."""
    planes = (0,) if name.startswith("luma") else (1, 2)

    def energy(im):
        ycc = (
            im.crop((x0 + 8, y0 + 8, x0 + TILE - 8, y0 + TILE - 8))
            .convert("YCbCr")
            .split()
        )
        total = 0.0
        for i in planes:
            p = ycc[i]
            if "horizontal" in name:
                a, b = (
                    p.crop((0, 0, p.width, p.height - 1)),
                    p.crop((0, 1, p.width, p.height)),
                )
            else:
                a, b = (
                    p.crop((0, 0, p.width - 1, p.height)),
                    p.crop((1, 0, p.width, p.height)),
                )
            total += ImageStat.Stat(ImageChops.difference(a, b)).mean[0]
        return total

    e = energy(ref)
    return energy(shot) / e if e else 1.0


def psnr(a, b):
    hist = ImageChops.difference(a, b).histogram()
    mse = sum(v * v * n for v, n in enumerate(hist)) / (a.width * a.height)
    return 99.0 if mse == 0 else 10 * math.log10(255 * 255 / mse)


def analyse(ref, shot):
    """The lines of a report, the last of them the verdict."""
    x0, y0, x1, y1 = find_pattern(shot)
    sx, sy = (x1 - x0) / W, (y1 - y0) / H
    lines = [
        f"screenshot {shot.width}x{shot.height}: the pattern at ({x0},{y0}), {x1 - x0}x{y1 - y0} for {W}x{H}, scale {sx:.4f} x {sy:.4f}"
    ]
    scaled = abs(sx - 1) > 0.002 or abs(sy - 1) > 0.002
    if scaled:
        lines.append(
            "not one pixel per pixel: scaled by browser zoom, the canvas box, the display "
            "scaling or the screenshot tool; compared after scaling back, which blurs too"
        )
        shot = shot.crop((x0, y0, x1, y1)).resize((W, H), Image.LANCZOS)
    else:
        shot = shot.crop((x0, y0, x0 + W, y0 + H))
    kept = {
        name: stripes_kept(ref, shot, name, tx, ty) for name, tx, ty in tiles()
    }
    for name, share in kept.items():
        lines.append(f"  {name:18s} {share * 100:4.0f}% of the stripes kept")
    box = (40, 395, 1000, 470)
    ry, rcb, rcr = ref.crop(box).convert("YCbCr").split()
    qy, qcb, qcr = shot.crop(box).convert("YCbCr").split()
    text_y, text_c = psnr(ry, qy), (psnr(rcb, qcb) + psnr(rcr, qcr)) / 2
    lines.append(
        f"  text               brightness PSNR {text_y:.1f} dB, colour PSNR {text_c:.1f} dB"
    )
    worst = 0
    for i in range(len(SOLIDS)):
        sample = (48 + i * 48 + 8, 488, 48 + i * 48 + 32, 512)
        a, b = (
            ImageStat.Stat(ref.crop(sample)).mean,
            ImageStat.Stat(shot.crop(sample)).mean,
        )
        worst = max(worst, max(abs(p - q) for p, q in zip(a, b)))
    lines.append(f"  solid colours      worst channel error {worst:.0f}/255")
    lines.append("verdict: " + "; ".join(verdict(kept, scaled, text_y, worst)))
    return lines


def verdict(kept, scaled, text_y, worst):
    across = kept["luma vertical"] >= KEPT  # vertical lines: horizontal detail
    down = kept["luma horizontal"] >= KEPT  # horizontal lines: vertical detail
    # Colour is judged only in a direction brightness survived, since what
    # resamples brightness takes colour with it.
    judged = ([kept["chroma vertical"]] if across else []) + (
        [kept["chroma horizontal"]] if down else []
    )
    colour_lost = bool(judged) and min(judged) < LOST
    causes = []
    if scaled:
        causes.append("scaled (see above)")
    elif not across and not down:
        causes.append(
            "resampled or shifted by a fraction of a pixel both ways: "
            "1 px lines are lost in both directions"
        )
    elif not across:
        causes.append(
            "resampled horizontally only, with every edge in place: vertical lines are "
            "lost, horizontal ones kept. A picture stretched and shrunk back, such as one "
            "drawn through a non-square display size (docs/testing/test-server.md)"
        )
    elif not down:
        causes.append(
            "resampled vertically only, with every edge in place: horizontal lines are "
            "lost, vertical ones kept"
        )
    if colour_lost:
        causes.append(
            "colour at half resolution (4:2:0): 1 px colour detail lost where "
            "brightness detail was kept"
        )
    if across and down and text_y < 30:
        causes.append(f"compression: text brightness PSNR {text_y:.1f} dB")
    if worst > 12:
        causes.append(
            f"colours off by up to {worst:.0f}/255: a colour matrix, range or "
            "colour profile mismatch"
        )
    return causes or ["pixel exact or near it"]


# ── self-test ───────────────────────────────────────────────────────────────


def on_background(img):
    """`img` placed on a page, as a screenshot holds it."""
    page = Image.new(
        "RGB", (img.width + 200, img.height + 160), (255, 255, 255)
    )
    page.paste(img, (100, 80))
    return page


def stretched_and_back(img, ratio, axis):
    """`img` resized by `ratio` along `axis` (0 across, 1 down) and back,
    bilinear, each resize sampling at pixel centres as a GPU blit does."""

    def resize(src, factor):
        w, h = src.size
        size = (round(w * factor), h) if axis == 0 else (w, round(h * factor))
        return src.resize(size, Image.BILINEAR, reducing_gap=None)

    return resize(resize(img, ratio), 1 / ratio).resize(
        img.size, Image.BILINEAR
    )


def subsampled(img):
    """`img` with its colour at half width and height (4:2:0)."""
    y, cb, cr = img.convert("YCbCr").split()
    half = (img.width // 2, img.height // 2)
    cb = cb.resize(half, Image.BOX).resize(img.size, Image.BILINEAR)
    cr = cr.resize(half, Image.BOX).resize(img.size, Image.BILINEAR)
    return Image.merge("YCbCr", (y, cb, cr)).convert("RGB")


def self_test():
    ref = pattern()
    shift = (1, 0, 0.5, 0, 1, 0.5)
    cases = [
        ("exact", ref, "pixel exact or near it"),
        ("4:2:0 colour", subsampled(ref), "colour at half resolution"),
        (
            "half-pixel shift",
            ref.transform(ref.size, Image.AFFINE, shift, Image.BILINEAR),
            "resampled or shifted by a fraction of a pixel both ways",
        ),
        (
            "stretched and back across",
            stretched_and_back(ref, 1.0031, 0),
            "resampled horizontally only",
        ),
        (
            "stretched and back down",
            stretched_and_back(ref, 1.0031, 1),
            "resampled vertically only",
        ),
        (
            "scaled 1.25",
            ref.resize((round(W * 1.25), round(H * 1.25)), Image.BILINEAR),
            "scaled",
        ),
    ]
    failed = []
    for name, img, want in cases:
        got = analyse(ref, on_background(img))[-1]
        ok = want in got
        print(f"{'ok  ' if ok else 'FAIL'} {name:26s} {got}")
        if not ok:
            failed.append(name)
    with tempfile.TemporaryDirectory() as tmp:
        page = Path(tmp) / "sharpness.html"
        write_page(page)
        same = ImageChops.difference(reference(page), ref).getbbox() is None
    print(f"{'ok  ' if same else 'FAIL'} the page holds the pattern")
    if not same:
        failed.append("page")
    if failed:
        sys.exit("self-test failed: " + ", ".join(failed))
    print("self-test ok")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="check the analyser on known causes",
    )
    sub = parser.add_subparsers(dest="cmd")
    p = sub.add_parser("page", help="write the pattern page")
    p.add_argument("out")
    a = sub.add_parser("analyse", help="compare a screenshot with the pattern")
    a.add_argument(
        "page", help="the page `page` wrote, or a PNG of the pattern"
    )
    a.add_argument("screenshot")
    args = parser.parse_args()
    if args.self_test:
        self_test()
    elif args.cmd == "page":
        write_page(args.out)
        print(args.out)
    elif args.cmd == "analyse":
        try:
            print(
                "\n".join(
                    analyse(
                        reference(args.page),
                        Image.open(args.screenshot).convert("RGB"),
                    )
                )
            )
        except ValueError as e:
            sys.exit(str(e))
    else:
        parser.print_help()


if __name__ == "__main__":
    main()
