# robot-saved

`saved.png` is the maintainer's picture of remo holding a folder with an
empty screen on it (2026-11-12), with a checkerboard painted into it.
`make.py` cuts the board away with `../robot-error/make.py`'s
`cut_checkerboard` and writes `static/robot-saved.webp`, 300 px wide, twice
the 150 px the empty Saved pane draws it at
(`docs/design/2026-11-12-remo-saved-error-head.md`).

    python3 -I docs/images/src/robot-saved/make.py
