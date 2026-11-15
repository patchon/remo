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

## remo on the curve, and the sidebar's groups (later the same day)

- **remo tilts to the curve** (the maintainer saw his hands at two
  heights: the curve slopes and he stood upright). The curve is a quarter
  ellipse from the corner's top left, radii 92 % of its width and its
  height (202 × 112 px in the 220 px sidebar); his hands' feet, 30 and
  87 px into his 110 px picture, at 16 px from the left, meet it at
  y = 109 and 96 px, a slope of 12.6°. So he is turned 12.6° about the
  midpoint of his hands' feet, and that point set on the chord between
  them: both hands rest on the edge. A mask cutting him at the curve was
  tried in the tuning panel and left off, since it also cuts his fingers
  flat where the mockup drapes them over the edge.
- **The sidebar's groups are tinted**, each its own (the maintainer's
  choice of 2026-11-12, of the two shown): Settings, Session info (in a
  session) and About (with Logs before connecting), each a rounded panel
  (`.navGroup`: `#groupSettings`, `#groupSession`, `#groupAbout`) with
  its colour mixed into the sidebar's ground; Saved stands on the ground.
  Logs moves into Session info in a session and back beside About before
  connecting (`homeWin`). Where the sidebar is a row of icons the groups
  are not boxes (`display: contents`).
- **A tuning panel, for one evening**, behind `?tune=1` as the
  visualizer's: each group's colour and strength, the panels' roundness
  and padding, the corner's tint, remo's angle, place and width, and five
  more pictures of remo the maintainer drew on 2026-11-13. Its values were
  kept for the page's life alone, with Copy values to send them back.
- **Both hands in front of the menu** (the maintainer's ask of
  2026-11-13: the left hand was hidden behind it): the corner clips
  nothing and stands over the groups, so remo holds the menu.

## The values chosen (2026-11-13)

From the tuning panel, the maintainer's: the first of the five new
pictures (`docs/images/src/robot-peeking/peeking.png` now, the picture of
2026-11-12 in git's history), 105 px wide, 25.5 px from the corner's
left, 31.6 px from its top, turned -8.8° about the point the old picture's
hands' feet had (53.2 %, 93.75 % of the picture). The corner's tint is
the accent at 16 %; Settings is the accent at 10 %, Session info
`#7c5cff` at 10 % in every theme, About the theme's `--ok` at 10 %; the
panels have `--r-l` (12 px) corners and `--s-1` (4 px) padding. The panel
and the other four pictures are gone.

## The tuning panel again (2026-11-15)

The maintainer asked for the panel back, to finetune the groups' colours
and remo on the corner. It is written again (the first was never
committed), temporary as before, and goes once the values are chosen.

- **Behind `?tune=1`**, as the visualizer's: a Tune button at the
  sidebar's foot (`#sideTuneOpen`, hidden without the flag and where the
  sidebar is a row, which has no corner and no panels) opens a window
  floating over the page (`#sideTuneWin`), dragged by its title.
- **A row a value** (`SIDE_TUNING` in `input.mjs`): each group's colour
  and strength, the panels' roundness and padding, the corner's colour,
  strength and height, the curve's width, and remo's width, place and
  angle. No pictures to choose among: the four not chosen are gone. Each
  default is the page's own value, which a test holds to the style.
- **The values are laid over the page's style, never written into it**:
  a stylesheet the script makes (`CSSStyleSheet`, adopted by the
  document) holds a rule for each value that was moved and nothing for
  one that was not (`sideTuneCss`), so the committed style stays what the
  tests read, a colour not moved still follows the theme, and a page
  without the flag is untouched. Measured in headless Chrome 158 against
  testhost's deployment: the page's Content-Security-Policy lets such a
  sheet apply, with no violation reported.
- **For the page's life alone**, never stored. Copy values puts every
  value on the clipboard as text (`sideTuneText`), a colour not moved as
  its token; Reset puts the page's own back.

## The groups match the theme, and a hover that shows (2026-11-15)

The maintainer's two asks from the page with the panel open, as a start
to tune from:

- **Every group's panel is the theme's accent**, mixed into the
  sidebar's ground at 10 % as Settings' was. Session info's violet
  (`#7c5cff`, the same in every theme) and About's green (`--ok`) go, so
  the three panels match the theme. They stay three rules, each tunable
  apart.
- **A topic under the pointer shows.** Its hover was `--menu-hover`,
  made for a menu's ground: on a tinted panel it is the panel's own
  colour within a few levels (Moss light: `#e0e9d2` on a panel of about
  `#e1e7d9`), so nothing was seen. In the sidebar it is now the page's
  text colour mixed over the panel at 8 %
  (`#winSide .nav:not([aria-current="true"]):hover`), which darkens a
  light panel and lightens a dark one whatever its tint: there, and
  subtle. The topic shown keeps the accent.
- **The panel's colour rows choose among the theme's colours**: a hex
  from a colour picker cannot follow a theme, so each of the four
  colours (the three groups' and the corner's) is a choice of `accent`,
  `ok`, `chart-out`, `warn`, `danger`, `text` or `own`, with a colour
  picker beside it for `own`. The hover's strength is a row too.

## The values to try, Saved a section, and spacing in the panel (2026-11-15)

The maintainer sent the panel's values back to try, and asked for two
more things.

- **The values are the page's style now**, so every page has them and
  the panel opens on them: each group the accent at 8 % (10), the
  hover 8 %, the panels' corners 9 px (`--r-l`, 12) and padding 5 px (4),
  the corner the accent at 9 % (16) and 113 px tall (112), the curve
  206 px wide (201.5), remo 107 px wide (105), 27.9 px from the left
  (25.5), 30.1 px from the top (31.6), turned -5.6° (-8.8). The corners
  and the padding are a token and a pixel (`calc(var(--r-s) + 1px)`,
  `calc(var(--s-1) + 1px)`), which the style's scale allows. They are
  values to try, not yet chosen: the panel stays.
- **Saved is a section of its own** (`#groupSaved`, a `.navGroup` as the
  others, the accent at 8 %), before connecting alone: the panel is
  hidden in a session with its topic (`data-when="card"`). It stood on
  the sidebar's ground until now. remo's hands rest over it, as they did
  over Settings' panel.
- **The panel tunes Saved and the spacing too**: Saved's colour, own
  colour and strength; and, beside the sections' roundness and padding,
  the gap between two sections, their margin at the sidebar's sides
  (the sidebar's own side padding, the corner still bleeding to its
  edges), the buttons' height, their padding across and the gap between
  two buttons.

## A hover across the section, tried and withdrawn (2026-11-15)

The maintainer, from the page: the hover covered the button alone, and
the panel's 5 px of padding stood uncovered around it, which on Saved, a
section of one button, read as a hover that missed the button's edge. A
hover drawn across the whole section, from the panel's edge to its edge
and cut by its corners, was built and deployed, and withdrawn the same
evening at their word: a square strip as wide as the panel beside the
shown topic's rounded box read as two different things.

## The selection fits its panel (2026-11-15)

The maintainer's ask after it: defaults with which the selection looks
right, shown and under the pointer, the padding and margins consistent.
What was wrong was measured off the page: the panel's corners were 9 px
and its padding 5, and a topic's box inside it has 8 px corners, so the
box's corner was nearly the panel's own and the margin between them
5 px along a side and 6.7 across a corner (the corners' centres 4 px
apart each way), wider where it turns;
and a heading's line was 15.4 px tall, so every topic under a heading
stood 0.4 px off the pixel grid, its box's edges soft.

- **A panel's corner is its topic's box's and its padding together.**
  The box keeps the page's control corner, 8 px (`--r-s`), the padding
  is 4 px (`--s-1`) and the panel's corner 12 px (`--r-l`), so the two
  corners share a centre and the margin round the box is 4 px
  everywhere. They are the scale's own steps, with no pixel added, and
  the values of 2026-11-13. A box with 4 px corners in the 9 px panel
  was the other way to the same fit; it was pictured beside this one
  and left, since every other control of the page has 8.
- **The shown topic and the hovered one are the same box**, the accent
  and the text's colour at 8 % over the panel: one shape, two grounds.
- **A heading's line is 16 px** (`--s-4`), so a heading is 24 px tall
  and every topic's box stands on whole pixels.
- **What stays**: 8 px from the sidebar's sides to a panel and between
  two panels, 8 px from a box's side to its icon, which stands under
  its heading's first letter, 2 px between two boxes.
- **The tuning panel keeps the fit**: moving the sections' roundness or
  padding gives a topic's box the corner that fits, the roundness less
  the padding and never under 0 (`sideTuneCss`).

## Checks

- `make test_js`: `connTipLines` with and without the name shown; the
  bar's order; `barWho` stored only when off and the switch hiding the
  name; the robots' heights; the corner's name in the card's style.
- In headless Chrome against testhost: the bar with and without the name,
  the tooltip both ways, the loading view, the corner.
