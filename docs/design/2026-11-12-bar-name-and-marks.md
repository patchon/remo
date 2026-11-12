# The bar's name, its order, and remo's two marks

Decided 2026-11-12, the maintainer's asks, after the signal
(`docs/design/2026-11-12-signal-and-quiet-name.md`).

## The bar

- **The signal first and alone**, after the grip and before the first
  divider, with who you are connected as; then the pin, the speaker, Keys,
  the clipboard and Settings; then the divider, Full screen, the phone's
  keyboard and Disconnect (the maintainer's ask of 2026-11-12, after a
  try with the pin first).
- **Disconnect stands 4 px nearer** what comes before it: its X is drawn
  in its box's middle half, where the other icons fill theirs, so the same
  gap between boxes looked wider before it.
- **Who you are connected as can be hidden**: Appearance's Session bar
  group has **Show who you are connected as** (`barWho`, this browser's, on
  by default, stored only when off). Off, the signal stands alone in a
  square the size of every other button's, with the same room around it;
  on, on a lying bar off a touch screen, the name follows the signal at
  `--t-who` (10 px), 4 px lower than the bar's middle so its letters sit
  on the bars' foot. A column and a touch screen show the signal alone
  whatever the setting, as before.
- **The signal's tooltip card** says the state and the signal, one a line
  (`Connected`, then `Signal: Local (4 ms)`; `connTipLines` in
  `input.mjs`), and names who you are connected as first only while the
  bar does not show the name. Assistive technology hears the same through
  the signal's description, as before.

## remo's marks

- **The loading view's robots are the card's robot's height**, 86 px
  (the card's picture is 330 × 298 px as a file and drawn 86 px tall):
  remo flying was drawn 150 px wide, about 115 px tall, and the cloud
  robot 90 px.
- **The window's corner is remo peeking over a curve** (the maintainer's
  mockup and picture of 2026-11-12): the sidebar's top left filled with
  the accent mixed into the sidebar's ground, its edge a quarter of an
  ellipse from the sidebar's top right down to its left side, and remo
  over it, his hands on its edge (`static/robot-peeking.webp`, made by
  `docs/images/src/robot-peeking/make.py` from the maintainer's
  `peeking.png`, decoration). No name: the picture is the mark. It
  replaces the head and the name beside it (`robot-head.webp` is gone),
  stays inside the window, and is hidden with the heading where the
  sidebar is a row.

## Checks

- `make test_js`: `connTipLines` with and without the name shown; the
  bar's order; `barWho` stored only when off and the switch hiding the
  name; the robots' heights; the corner's name in the card's style.
- In headless Chrome against testhost: the bar with and without the name,
  the tooltip both ways, the loading view, the corner.
