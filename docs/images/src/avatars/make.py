"""Builds the icons beside the README's sections from sheet.png beside this
file, the maintainer's sheet of twelve robots: docs/images/avatars/, each
robot on a round disc in the colours of avatars.json. Run it with
`python3 -I make.py`; it needs Python 3 and Pillow.

How it cuts the sheet: by shape, not by grid. The robots sit on a grid of
four columns and three rows, but a bottom-row robot's antenna reaches above
its row's line, so equal rectangles cut its ball off and hand a sliver of
it to the robot above. Instead:

- each solid piece of the sheet (alpha over 40), with its neighbours
  diagonals included, goes to the robot whose grid cell holds the piece's
  centre: a robot, its sparkles, strokes and motion lines;
- each faint edge pixel goes to the solid piece nearest it within 12 px, so
  every robot keeps its soft edge; the faint haze farther out is left out.

Each icon is then cropped to what it draws and centred on a 384 px square
with a 4 % margin, so the robots show at about the same size. An avatar puts
it on a disc: a vertical gradient from avatars.json's top colour to its
bottom one, the icon at `fill` % of the circle and 2 % below its centre, a
ring `ringw` % of the circle wide at the edge, nothing outside the circle,
drawn at four times `size` and scaled down for a smooth edge.

The ring is the avatar's edge on the page, so it keeps WCAG 2.2's 3:1
non-text contrast against GitHub's light page (#ffffff) and dark one
(#0d1117); keep it so when changing the colours.
"""

import json
from collections import deque
from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
AVATARS = HERE.parents[1] / "avatars"
# the sheet's grid, row by row, as the maintainer drew it
GRID = [
    [
        "rust-webassembly",
        "fast-performance",
        "end-to-end-encryption",
        "themes-customization",
    ],
    [
        "debugging-hacking",
        "video-audio",
        "multiple-monitors",
        "windows-linux-rdp",
    ],
    [
        "browser-based",
        "clipboard-file-transfer",
        "automatic-reconnection",
        "easy-to-use",
    ],
]
SOLID = 40
REACH = 12
SQUARE = 384
MARGIN = round(SQUARE * 0.04)


def cut(sheet):
    """Each robot of the sheet by name, cropped to what it draws."""
    sheet = sheet.convert("RGBA")
    w, h = sheet.size
    rows, cols = len(GRID), len(GRID[0])
    alpha = sheet.getchannel("A").load()
    owner = [-1] * (w * h)
    seen = bytearray(w * h)
    for y in range(h):
        for x in range(w):
            if alpha[x, y] <= SOLID or seen[y * w + x]:
                continue
            queue, piece = deque([(x, y)]), []
            seen[y * w + x] = 1
            while queue:
                cx, cy = queue.popleft()
                piece.append((cx, cy))
                for nx in (cx - 1, cx, cx + 1):
                    for ny in (cy - 1, cy, cy + 1):
                        if (
                            0 <= nx < w
                            and 0 <= ny < h
                            and not seen[ny * w + nx]
                            and alpha[nx, ny] > SOLID
                        ):
                            seen[ny * w + nx] = 1
                            queue.append((nx, ny))
            mx = sum(p[0] for p in piece) / len(piece)
            my = sum(p[1] for p in piece) / len(piece)
            cell = min(int(my * rows / h), rows - 1) * cols + min(
                int(mx * cols / w), cols - 1
            )
            for px, py in piece:
                owner[py * w + px] = cell
    # the faint edge, by distance from the solid shapes, outwards to REACH
    dist = [0 if o >= 0 else -1 for o in owner]
    queue = deque((i % w, i // w) for i, o in enumerate(owner) if o >= 0)
    while queue:
        x, y = queue.popleft()
        i = y * w + x
        if dist[i] >= REACH:
            continue
        for nx, ny in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
            j = ny * w + nx
            if (
                0 <= nx < w
                and 0 <= ny < h
                and dist[j] < 0
                and alpha[nx, ny] > 0
            ):
                dist[j], owner[j] = dist[i] + 1, owner[i]
                queue.append((nx, ny))
    src = sheet.load()
    icons = {}
    for cell, name in enumerate(n for row in GRID for n in row):
        icon = Image.new("RGBA", sheet.size, (0, 0, 0, 0))
        dst = icon.load()
        for i, o in enumerate(owner):
            if o == cell:
                dst[i % w, i // w] = src[i % w, i // w]
        icons[name] = icon.crop(icon.getchannel("A").getbbox())
    return icons


def square(icon):
    """The icon centred on the square with the margin."""
    scale = (SQUARE - 2 * MARGIN) / max(icon.size)
    icon = icon.resize(
        (
            max(1, round(icon.width * scale)),
            max(1, round(icon.height * scale)),
        ),
        Image.LANCZOS,
    )
    out = Image.new("RGBA", (SQUARE, SQUARE), (0, 0, 0, 0))
    out.paste(
        icon, ((SQUARE - icon.width) // 2, (SQUARE - icon.height) // 2), icon
    )
    return out


def rgb(colour):
    return tuple(int(colour[i : i + 2], 16) for i in (1, 3, 5))


def avatar(icon, look):
    """The squared icon on its disc, as avatars.json describes it."""
    size = look["size"]
    big = size * 4
    top, bottom = rgb(look["top"]), rgb(look["bottom"])
    disc = Image.new("RGBA", (big, big))
    draw = ImageDraw.Draw(disc)
    for y in range(big):
        t = y / (big - 1)
        draw.line(
            [(0, y), (big, y)],
            fill=tuple(
                round(top[i] + (bottom[i] - top[i]) * t) for i in range(3)
            )
            + (255,),
        )
    circle = Image.new("L", (big, big), 0)
    ImageDraw.Draw(circle).ellipse((0, 0, big - 1, big - 1), fill=255)
    inner = round(big * look["fill"] / 100)
    disc.alpha_composite(
        icon.resize((inner, inner), Image.LANCZOS),
        ((big - inner) // 2, (big - inner) // 2 + round(big * 0.02)),
    )
    disc.putalpha(circle)
    ring = round(big * look["ringw"] / 100)
    if ring:
        ImageDraw.Draw(disc).ellipse(
            (0, 0, big - 1, big - 1),
            outline=rgb(look["ring"]) + (255,),
            width=ring,
        )
    return disc.resize((size, size), Image.LANCZOS)


def main():
    look = json.loads((HERE / "avatars.json").read_text())
    AVATARS.mkdir(exist_ok=True)
    for name, icon in cut(Image.open(HERE / "sheet.png")).items():
        avatar(square(icon), look).save(AVATARS / f"{name}.png", optimize=True)
        print(f"{name}: {icon.width}x{icon.height} from the sheet")


if __name__ == "__main__":
    main()
