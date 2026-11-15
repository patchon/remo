# The bar's order, a session window that floats, and Logs' top

Decided 2026-11-14, from the maintainer's seven asks of that day, made from
Chrome on macOS with the build of `docs/design/2026-11-13-logs-on-a-phone.md`
on testhost's deployment. That doc's rules stand where this one does not
change them.

## The rules

- **The levels' chips are 15 by 16 px**, their corners 4 px (`--r-xs`) and
  their letter 7 px bold (`--t-chip`), the maintainer's own style. What
  takes the press still reaches past the chip (`::after`, 4 px across and
  8 px up and down: 23 by 32 px), the 8 px between two chips keeping one's
  reach off the next.
- **The chips stand over the filter and the tools**, on a line of their
  own at its right end, so they are above Newest first and Wrap lines.
- **A line shows its level by a stripe at its row's left edge** (below,
  "The rows' look").
- **The bar's controls can be put in any order** (below, "The bar's
  order").
- **The corner's curve does not follow the sidebar's scrollbar** (below,
  "remo on the curve").
- **The session window floats** (below).
- **Logs is Session info's panel before connecting too**: the violet panel
  with Logs alone in it, its heading and its other topics a session's, and
  About a panel of its own after it, as in a session. Logs is never moved
  between panels.

## The rows' look

**A line has a 3 px stripe in its level's colour at its row's left edge**
(decided 2026-11-15, the maintainer's choice): the row is plain, its time
and its source the muted colour again, as before 2026-11-13, and its
letter and text the page's own, a warning's and an error's letter bold.
The level's letter stays, so a level is never said by colour alone
(WCAG 2.2, 1.4.1). The stripe is a mark, held to 3:1 on the box and on
`--card` in every theme as the state dot is (`--row-mark`): a violet for
a debug line, the theme's `--ok`, `--warn` and `--danger` for the others.
The violet is `#866aff`, the sidebar's `#7c5cff` a little lighter, its
hue kept: `#7c5cff` is 2.89:1 on Adwaita dark's box, and `#866aff` is at
least 3.30:1 on every theme's box and card, light and dark (computed from
the page's tokens, 2026-11-15). The chips over the log keep their thin
grounds of the same colours (`--lvl-*`), on which `--text` holds 4.5:1.

How it was chosen: the maintainer asked on 2026-11-14 for other ways than
a ground across the whole row, and for a day Logs had a row of choices
under its chips, never stored, with five looks to try in the page:

| Name | What showed the level |
|---|---|
| `ground` | the row's ground, as built on 2026-11-13 |
| `badge` | the letter alone, on its chip's ground, a small square |
| `dot` | a dot in the level's colour before the time |
| `stripe` | a 3 px bar in the level's colour at the row's left edge |
| `quiet` | a ground for a warning and an error alone, the rest plain |

The maintainer chose `stripe`; the other four, the row of choices
(`#detailsRows`), the list's `data-rows` and the address's `?rows=` went
with the choice.

## The bar's order

- **What moves**: the connection (the signal and the name), the pin, the
  speaker, Keys, the clipboard, Settings, Full screen, the phone's
  keyboard and Disconnect, and the two dividers stay where they are while
  a control is carried past them, so a control can be put in any of the
  three groups. The grips stay at the ends.
- **By a drag**: a press on a control that moves 6 px (10 px for a
  finger) along or across the bar carries the control along the bar,
  held between the grips; the others give way as its middle passes
  theirs (`barItemDrag` in `input.mjs`, pure: where it lands and how far
  each other one moves), each by a transform, eased over `--quick`, at
  once under reduced motion. Let go, it slides into its place and the
  DOM order becomes the order shown, so Tab follows what is seen. The
  click the release would make is dropped; a press that never moved that
  far presses as before. `pointercancel` puts it back where it was.
  What the bar had open closes when a carry begins, as for the grip.
- **From the keyboard**: Alt and an arrow along the bar on a focused
  control moves it one place, the focus staying on it.
- **Stored** as `barOrder` in `remo.prefs`, this browser's, a list of
  the controls' and dividers' names, only when it is not the default
  (`normaliseBarOrder` in `store.mjs`: unknown names dropped, each once, a
  name missing from the stored list put after the one before it in the
  default order, so a new build's new control has a place).
- **Put back** from Appearance, Session bar: `Order of the buttons`, with
  Reset, which is off while the order is the default.
- A hidden control (the speaker in a session without sound, the phone's
  keyboard off a touch screen) keeps its place in the order.
- The popovers are placed by their buttons as before, wherever the button
  stands.

## remo on the curve

The maintainer set remo on the curve on Windows on 2026-11-13 and found
him off it on macOS the day after. Measured in headless Chrome 157: the
curve is `width: 92%` of the corner, the corner as wide as the sidebar's
content box, and a sidebar whose topics do not fit (a session's eleven in
a short window) gets a scrollbar, which Linux and Windows give 15 px of
the sidebar's width and a Mac's overlay scrollbar none. The curve was
201.5 px wide without the scrollbar and 187.7 px with it, remo's place in
pixels the same, so the curve's edge moved about 2 px under his hands.

- The curve is 201.5 px wide, whatever the sidebar's width is, the width
  it has with no scrollbar, which is what a Mac always draws and what the
  picture's own cut follows.
- The sidebar's scrollbar is thin and the theme's, as a pane's is.

Since 2026-11-15 the curve is 206 px wide, the maintainer's value from
the tuning panel (`docs/design/2026-11-12-bar-name-and-marks.md`, The
values to try); it is still a width of its own, never a share.

Not measured: the maintainer's picture did not arrive, so which way he
was off on their Mac is not known; a Mac with a mouse attached shows
scrollbars that take room, as Windows does.

## The session window floats

The window the bar's Settings opens was a popover hung from the bar. It
is now the card's window in a session too (the maintainer's ask):

- In the middle of what shows each time it opens (`centredBox`, the
  visual viewport), the card window's size on every screen, at most what
  shows less its margins. It no longer follows the bar's edge, side or
  width, a touch screen's included, so its sidebar is a row over the pane
  by the window's width alone (under 760 px), as the card's is.
- Moved by its title row and the sidebar's corner, by a mouse or a pen,
  held inside what shows (`windowOffset`); back in the middle at each
  opening.
- Done at its foot, as the card's has. Done, Esc, Settings again or a
  press outside it closes it, as every popover; the bar's other popovers
  still hang from their buttons.

Not done: it is not a history entry in a session, so a phone's back
gesture does not close it.

## Checks

- `make test_js`: `barItemDrag`, `normaliseBarOrder`; the page run in the
  fake DOM for a carry and its drop, the dropped click, the stored order
  drawn at load, Reset, the window's place and its drag in bar mode, the
  panels before connecting; the style's rules read from the page.
- In a browser: the carry on a row and on a column, the window dragged in
  a session, the corner with and without a scrollbar.
