"""Make static/robot-reconnecting.webp, remo standing by while a reconnect is under way.

The robot of the README's "Automatic reconnection" section, the cloud with
its circled arrows, cut out of the avatars' sheet by avatars/make.py's own `cut`,
at its own size (docs/design/2026-11-11-remo-flying-while-connecting.md). Run from
anywhere:

    python3 -I docs/images/src/robot-reconnecting/make.py
"""

import importlib.util
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
OUT = ROOT / "static" / "robot-reconnecting.webp"


def main():
    spec = importlib.util.spec_from_file_location(
        "avatars", HERE.parent / "avatars" / "make.py"
    )
    avatars = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(avatars)
    sheet = Image.open(avatars.HERE / "sheet.png").convert("RGBA")
    robot = avatars.cut(sheet)["automatic-reconnection"]
    robot = robot.crop(robot.getbbox())
    robot.save(OUT, "WEBP", quality=90, method=6, exact=False)
    print(
        f"{OUT.relative_to(ROOT)}: {robot.width} x {robot.height}, {OUT.stat().st_size} bytes"
    )


main()
