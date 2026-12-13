"""Make static/robot-saved.webp, remo holding an empty folder, for Saved with nothing saved.

The maintainer's picture, saved.png, its checkerboard cut away by
robot-error/make.py's `cut_checkerboard`, at twice the 150 px the pane
draws it at (docs/design/2026-11-12-remo-saved-error-head.md, 1). Run from
anywhere:

    python3 -I docs/images/src/robot-saved/make.py
"""

import importlib.util
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
OUT = ROOT / "static" / "robot-saved.webp"
WIDTH = 300


def cutter():
    spec = importlib.util.spec_from_file_location(
        "robot_error", HERE.parent / "robot-error" / "make.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


if __name__ == "__main__":
    cut = cutter()
    cut.save(cut.cut_checkerboard(HERE / "saved.png"), OUT, WIDTH)
