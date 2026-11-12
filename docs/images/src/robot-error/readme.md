# robot-error

`error.png` is the maintainer's picture of remo sitting with his hands up
beside a warning sign (2026-11-12), with a checkerboard painted into it.
`make.py` cuts the board away (`cut_checkerboard`, which
`../robot-saved/make.py` uses too) and writes `static/robot-error.webp`,
216 px wide, three times the 72 px the box of a page that cannot start
draws it at (`docs/design/2026-11-12-remo-saved-error-head.md`).

    python3 -I docs/images/src/robot-error/make.py
