"""Make static/robot-peeking.webp, remo peeking over the one window's corner.

The maintainer's picture, peeking.png (the first of the five of
2026-11-13, chosen from the sidebar's tuning panel), is transparent
already; it is trimmed to what it draws and scaled to three times the
105 px the corner draws it at (docs/design/2026-11-12-bar-name-and-marks.md).
Run from anywhere:

    python3 -I docs/images/src/robot-peeking/make.py
"""

from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
OUT = ROOT / "static" / "robot-peeking.webp"
WIDTH = 315


def main():
    robot = Image.open(HERE / "peeking.png").convert("RGBA")
    robot = robot.crop(
        robot.getchannel("A").point(lambda a: 255 if a > 8 else 0).getbbox()
    )
    robot = robot.resize(
        (WIDTH, round(robot.height * WIDTH / robot.width)), Image.LANCZOS
    )
    robot.save(OUT, "WEBP", quality=90, method=6, exact=False)
    print(
        f"{OUT.relative_to(ROOT)}: {robot.width} x {robot.height}, {OUT.stat().st_size} bytes"
    )


main()
