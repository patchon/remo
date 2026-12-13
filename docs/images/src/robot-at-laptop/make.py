"""Make static/robot-at-laptop.webp, remo peeking over the login card.

The robot at his laptop from the avatars' sheet, cut out by avatars/make.py's
own `cut`, without the three purple splashes over the laptop, at his own size
(docs/design/2026-11-11-robot-on-the-card.md). Run from anywhere:

    python3 -I docs/images/src/robot-at-laptop/make.py
"""

import importlib.util
from collections import deque
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
OUT = ROOT / "static" / "robot-at-laptop.webp"
# The splashes' corner of the cut-out robot, over the laptop's top right:
# every shape there apart from the robot goes, with its soft edge.
SPLASH_CORNER = (222, 40, None, 118)
# How far the robot's own soft edge reaches past its solid pixels.
EDGE = 2
# A pixel at or under this alpha is soft edge, not shape.
SOFT = 8


def cut_robot():
    spec = importlib.util.spec_from_file_location(
        "avatars", HERE.parent / "avatars" / "make.py"
    )
    avatars = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(avatars)
    sheet = Image.open(avatars.HERE / "sheet.png").convert("RGBA")
    return avatars.cut(sheet)["debugging-hacking"]


def largest_shape(im):
    """The pixels of the image's largest shape over a soft edge."""
    w, h = im.size
    px = im.load()
    seen = set()
    best = []
    for y in range(h):
        for x in range(w):
            if (x, y) in seen or px[x, y][3] <= SOFT:
                continue
            queue = deque([(x, y)])
            seen.add((x, y))
            shape = []
            while queue:
                cx, cy = queue.popleft()
                shape.append((cx, cy))
                for nx, ny in (
                    (cx + 1, cy),
                    (cx - 1, cy),
                    (cx, cy + 1),
                    (cx, cy - 1),
                ):
                    if (
                        0 <= nx < w
                        and 0 <= ny < h
                        and (nx, ny) not in seen
                        and px[nx, ny][3] > SOFT
                    ):
                        seen.add((nx, ny))
                        queue.append((nx, ny))
            if len(shape) > len(best):
                best = shape
    return set(best)


def without_splashes(im):
    robot = largest_shape(im)
    for _ in range(EDGE):
        robot |= {
            (x + dx, y + dy)
            for x, y in robot
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1))
        }
    px = im.load()
    x0, y0, x1, y1 = SPLASH_CORNER
    x1 = im.width if x1 is None else x1
    for y in range(y0, y1):
        for x in range(x0, x1):
            if (x, y) not in robot:
                px[x, y] = (0, 0, 0, 0)
    return im


def main():
    robot = cut_robot()
    robot = robot.crop(robot.getbbox())
    robot = without_splashes(robot)
    robot = robot.crop(robot.getbbox())
    robot.save(OUT, "WEBP", quality=90, method=6, exact=False)
    print(
        f"{OUT.relative_to(ROOT)}: {robot.width} x {robot.height}, {OUT.stat().st_size} bytes"
    )


main()
