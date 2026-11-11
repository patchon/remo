# remo on the login card

Decided 2026-11-11, the maintainer's choice from the design canvas "remo's
robot in the app" (1 · Peek, on a desktop), after they removed the
splashes, put the robot at the left and the name at the right, made the
robot smaller and coloured the name by the theme.

## What the card shows

- **The robot peeks over the card.** remo at his laptop, the robot of the
  README's "Debugging and hacking" section without its three purple
  splashes, stands at the card's top left, the card hiding his lower
  part: 86 px tall, 73 px of him over the card's edge, 24 px in from its
  left, on every screen.
- **The name sits on the card at its right**, `remo` in the theme's accent
  (`--accent`), 15 px at regular weight (`--t-mark`, a new token of the
  type scale), its foot 5 px over the card's edge, 32 px in from its right.
- These are the maintainer's sizes (2026-11-11), set by hand on the built
  page after a first build at the canvas's (136 px and a 30 px bold name on
  a desktop, 120 px and 26 px on a phone): smaller, quieter, the same on
  every screen. The heading is as tall as the robot over the card, 73 px,
  so no band is left over him.
- The small monitor mark the card's heading had goes; the settings
  window's sidebar keeps its own.
- The robot is decoration: an empty `alt` and `aria-hidden`, so a screen
  reader reads the heading, `remo`, as before.
- Robot and name are the card's heading, `#loginHead`, which the page
  already hides while the settings window is open and while a session
  shows: nothing new hides them. The card is drawn over the heading, its
  ground hiding the robot's lower part, and the heading reaches down to
  the card's edge (the gap of `#login` taken back), so the robot's place
  is the same whatever the gap.

## The image

`static/robot-at-laptop.webp`, served by the proxy as every other file is
(the four edits CLAUDE.md lists for a new static file), `image/webp`,
`no-store`. Made by `docs/images/src/robot-at-laptop/make.py` from the
avatars' sheet (`docs/images/src/avatars/sheet.png`): the robot cut out by
`avatars/make.py`'s own `cut`, the three free-standing splashes and their
soft edges cleared from the corner over the laptop, the robot itself and
its 2 px edge kept, at its own 330 × 298 (over three times the 86 px it is
shown at, so sharp on any phone's screen), lossy WebP at quality 90 with
its alpha kept. The page names its width and height, so nothing moves when
it loads.

## Checks

- `make test_js`: the heading's markup (the image, its empty `alt`,
  `aria-hidden`, width and height; the name in the accent; no monitor
  mark) and its rules (the card over the heading, the sizes).
- `cargo test -p remo-proxy`: the image served as `image/webp`,
  `no-store`; the four edits held together by the build script's test.
- In headless Chrome against testhost: the card at 1320 px and on a 412 px
  phone, light and dark, the robot hidden with the heading when the
  settings window opens.
