"""Cuts the header picture out of its white background: header-white.png in,
header-full.png (transparent) out. Run from the repository's root:

    python3 -I docs/images/src/header/cutout.py docs/images/src/header/header-white.png docs/images/src/header/header-full.png 40 2

The background is what a flood fill from the picture's edges reaches over
pixels near white (the darkest channel within 40 of 255) or tinted lavender
(blue above red and green, the shadows), so the robot's own white body,
inside its dark outline, stays opaque. Each background pixel, and a band of
2 pixels around the background, takes the least alpha that gives its colour
over white (GIMP's colour to alpha), so the edges stay soft and the shadow
stays a soft purple on a dark page. Needs Python 3 and Pillow.
"""

import sys
from PIL import Image, ImageDraw, ImageFilter

src, out, T, band = (
    sys.argv[1],
    sys.argv[2],
    int(sys.argv[3]),
    int(sys.argv[4]),
)
im = Image.open(src).convert("RGB")
W, H = im.size
px = im.load()
cand = Image.new("L", (W, H), 0)
cp = cand.load()
for y in range(H):
    for x in range(W):
        r, g, b = px[x, y]
        d0 = 255 - min(r, g, b)
        if d0 < T or (b - max(r, g) >= 6 and d0 < 170):
            cp[x, y] = 255
for s in (
    [(x, 0) for x in range(W)]
    + [(x, H - 1) for x in range(W)]
    + [(0, y) for y in range(H)]
    + [(W - 1, y) for y in range(H)]
):
    if cp[s] == 255:
        ImageDraw.floodfill(cand, s, 128)
region = cand.point(lambda v: 255 if v == 128 else 0)
soft = region.filter(ImageFilter.MaxFilter(2 * band + 1)) if band else region
sp = soft.load()


def unblend(c, a):
    """The channel value c had before it was blended over white at alpha a."""
    return max(0, min(255, round((c - (1 - a) * 255) / a)))


outim = Image.new("RGBA", (W, H))
op = outim.load()
for y in range(H):
    for x in range(W):
        r, g, b = px[x, y]
        if sp[x, y]:
            d = 255 - min(r, g, b)
            a = d / 255
            if a <= 0.004:
                op[x, y] = (0, 0, 0, 0)
            else:
                op[x, y] = (
                    unblend(r, a),
                    unblend(g, a),
                    unblend(b, a),
                    round(a * 255),
                )
        else:
            op[x, y] = (r, g, b, 255)
outim.save(out)
