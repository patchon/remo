# remo with nothing saved, when the page cannot start, and by the name

Decided 2026-11-12, the maintainer's ask, from the mockups of 2026-11-11
(the design canvas's "Saved, with nothing saved yet", "When the page cannot
start" and "The settings window, the robot's head by the name"), with the
two pictures the maintainer made for them.

## 1. Saved, with nothing saved yet

The window's Saved pane, while nothing is saved, shows remo holding a
folder with an empty screen on it (`static/robot-saved.webp`, 65 px wide (150 until the maintainer's ask of 2026-11-12),
decoration: `alt=""` and `aria-hidden`), and under him **No saved
connections yet** and *A connection is kept here the first time its session
goes live. No password is ever kept.*, centred in the pane's room
(`#savedEmpty`). The pane's line saying how the list works goes while it
shows, since it describes a list that is not there. A search that matches
nothing still says so in the list, as before: something is saved.

## 2. When the page cannot start

The card's red box for a page whose module could not start (T2-05 of
`docs/audit/2026-11-06-release-review/`) shows remo sitting with his hands
up beside a warning sign (`static/robot-error.webp`, 72 px wide, decoration)
at its left, before its title and hint (`#msgRobot`). The page's first
script, which writes that box, shows him; nothing else does, so every other
box is as it was. A browser where the page's style is blocked still gets
`#startFailed`'s plain line, with no picture.

## 3. The settings window, by the name

(Replaced the same day by remo peeking over the corner,
`docs/design/2026-11-12-bar-name-and-marks.md`.)

The window's sidebar heading (`#winMark`) is remo's head, smiling, 30 px,
beside the name, in place of the screen icon (`static/robot-head.webp`,
decoration). It still carries the window, as before. The session window's
sidebar starts with the same heading (`#sessMark`), over the connection's
name, in both its views; both are hidden where a sidebar lays out as a row
of icons, as before.

## The pictures

The maintainer's two pictures came with a grey and white checkerboard
painted into them, no transparency. `docs/images/src/robot-error/make.py`
cuts it away: a flood from the edges over the board's neutral light greys,
which the robot's dark outline stops, plus any pocket the outline encloses
that is board, neutral and of both its tones (the robot's white highlights
are one tone); the rim it leaves is softened to the outline's colour, and
specks under 400 px go. `robot-saved/make.py` uses it on the folder
picture. The head is the page's own icon, the favicon's 256 px frame,
which the mockup used; `robot-head/make.py` scales it. Each is saved as
WebP at two to three times its drawn width.

## Checks

- `make test_js`: the empty Saved pane shows the picture and its words, and
  a saved connection or a search hides them; the first script shows the
  picture with its box and nothing else does; the sidebar's heading is the
  head, no screen icon.
- The proxy serves each picture as every embedded file is.
- In headless Chrome against testhost: the empty pane, the box, the head.
