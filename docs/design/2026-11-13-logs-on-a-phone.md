# Logs on a phone

Decided 2026-11-13, from the maintainer's screenshot of Logs in the card's
window on a phone and the six things read off it, which they asked to have
fixed as suggested. Logs is `docs/design/2026-10-29-one-log.md`'s; this
adds to it.

## What the screenshot showed

1. A line's level was its colour alone: a debug line muted, a warning and
   an error coloured, no word or mark. The page's own grammar never says a
   state by colour alone (WCAG 2.2, 1.4.1).
2. Of a phone's 380 px of log, the time and the source took a third and
   said `+0.028 s  page` eight times running.
3. With Wrap lines off a long line ran into the box's border, with no sign
   that the log scrolls sideways and no inset where it ends.
4. Copy, Newest first and Wrap lines are icons named by a browser title,
   which a finger never sees, and Newest first's two arrows, one up and one
   down, said neither which way the lines run nor that they can be turned.
5. Newest first drew the build and the browser, which a screenshot of the
   log is read by, at the bottom; and the log did not begin with them, a
   line written before the build's version was read standing first.
6. The box ended with its lines, a few rows in a tall pane, and the
   console's line spoke a developer's shorthand (`?log= turns it on`).

## The rules

As built first, then as the maintainer changed them the same evening from
the phone (below, "What the maintainer changed").

- **A line says its level in a letter** between its source and its text:
  `E`, `W`, `I` or `D` (`levelMark` in `input.mjs`), named by the level's
  word for a screen reader. The filter reads a line as before, its level's
  word, time, source and text, never the letter. Copy's text is unchanged:
  it has the level's word already.
- **A level's line has the level's ground across its whole row**: a debug
  line a violet (`#7c5cff`, the sidebar's Session info's), an info line
  the theme's green (`--ok`; plain at first, green at the maintainer's
  word), a warning the theme's `--warn`, an error its `--danger`, each
  mixed thinly into the box (`--lvl-debug`, `--lvl-info`, `--lvl-warn`,
  `--lvl-error` on `#paneLogs`). Every cell of a row, its time and source too, is the
  page's own text colour, a warning's and an error's letter bold: `--text`
  holds 4.5:1 on every level's ground in every theme, and neither the
  warning's and the danger's own colours (3.9 to 4.4:1 in most) nor the
  muted one (3.4 to 4.4:1) do, so nothing on a ground is in them.
- **The levels are chips over the log**, `D`, `I`, `W`, `E`, each on its
  lines' ground, small (18 by 22 px on every screen, a quarter of the
  first build's area on a phone, at the maintainer's word; what takes the
  press reaches past the chip, 24 by 36 px, the 8 px between two chips
  keeping one's reach off the next), pressed while its lines show (`logLineShows`, with the
  filter box: a line shows when both take it). All four are on at every
  load, for the page's life and never stored, so no level is hidden
  unseen. A chip let go is a dashed outline with its letter struck
  through, never the colour alone.
- **No heading over the log.** `This page` and `Last attempt` are gone:
  the filter and the tools share a line, the filter filling it, and the
  chips stand under them at the line's end (the maintainer's ask; the
  chips were beside the filter first, the tools on a line of their own).
  The row wraps on every screen, so the tools go to a line of their own
  where a window has no room for them beside the filter. Nothing of Logs reads
  which window it is in, so it is the same before connecting and in a
  session; what differs is the window's own: the session's line under the
  title, Pop out, and Send to the server's log, which need a session, and
  the card window's Done.
- **A narrow box leaves out a lone source's column** (the box 460 px wide
  or less, the `rows` container query the panes' boxes have): while every
  line shown has the same source (`data-sources="one"` on the list, kept
  as lines come, are filtered and are dropped). Every line keeps its time.
- **A log that scrolls sideways fades at the edge more lies past**
  (`logEdges` in `input.mjs`, the scroller's `data-more`): a mask over the
  scroller's edge, 24 px, never over its scrollbars. With Wrap lines off the
  list is as wide as its longest line, so the box's inset follows the
  line's end. The stored Wrap lines is the person's and is not overridden
  on a touch screen.
- **A finger's press and hold names an icon button without pressing it**
  (`holdToName` in `input.mjs`; every `.logBtn` of the page, Statistics',
  Monitor's and Details' included, and the levels' chips): after 500 ms
  the page's tooltip card says the button's name, `: on` or `: off` after
  it for one with a pressed state, and its title where that says more
  (`toolTipLines`), over the button, until 1.5 s after the finger lifts;
  the click that lift would make is dropped. A tap still presses. Not a
  card at every tap: the bar's card flashed at a finger's tap and was
  withdrawn for a finger on 2026-10-28. A mouse keeps the browser's title.
- **Newest first's picture is the lines and an arrow**, pointing up while
  the newest is at the top and down while it is at the bottom, so the
  picture changes with the state as the pin's and Full screen's do.
  An icon button's hover is drawn only where the pointer can hover
  (`@media (hover: hover)`), as the bar's is: a touch screen keeps a
  tapped button's hover until the next tap, and the hover's square is the
  pressed state's, so a button just switched off looked switched on.
- **The log is in the order its lines came**, and Newest first reverses
  the whole column.
- **The box fills the pane** while it has lines, in both windows and in
  Pop out's, its lines scrolling inside it as before; with none it is the
  one row of its hint.
- **The console's line says what to do**: `browser console: off,
  ?log=debug in the address turns it on`, or `browser console: <level>`.

## What the maintainer changed (2026-11-13, from the phone)

- **The build and the browser are not held in place.** They were the
  log's first lines whatever was written before them, and stayed at the
  top under Newest first: two rows that did not move when the order was
  turned, with a time later than the row under them. It read as a sort
  that did not work. Taken out, with `connectLog`'s `addFirst`.
- **The time on every row.** A narrow box left a line's time out while
  the line over it had the same; the maintainer wants it on every row.
- **A debug line stands out by its row's ground**, where it was muted
  text; the other levels follow, and the levels became chips to choose
  what shows.
- **No `This page`, no `Last attempt`**: neither said what it meant; the
  filter has their room.
- **The two windows' Logs look the same.**

## Changed since

- 2026-11-14 (`docs/design/2026-11-14-bar-order-and-a-window-that-floats.md`):
  the chips are 15 by 16 px in the maintainer's own style and stand over
  the filter and the tools.
- 2026-11-15 (the same doc, The rows' look): a row shows its level by a
  3 px stripe in the level's colour at its left edge, the maintainer's
  choice from five looks, and no longer by a ground across the row. The
  row is plain, its time and source the muted colour again; the chips
  keep their grounds, on which `--text` holds 4.5:1.

## Not done

- No tooltip at a tap, and nothing for a pen or a mouse beyond the title.
- The chips' choice is not stored: a level hidden at the next load, with
  nobody having chosen it then, would hide errors unseen.

## Checks

- `make test_js`: `levelMark`, `logLineShows`, `logEdges`, `toolTipLines`,
  `holdToName` under a fake clock, `pageAbilityLines`' console line; the
  page run in the fake DOM for the letters, the chips with the filter, the
  lone source as lines come, are filtered and pass the log's limit, the
  order, and the hold; the style's rules read from the page, and `--text`
  on every level's ground in every theme.
- In a browser at a phone's size: the fade at each edge and its end at the
  line's inset, the box filling the pane in the card's window, the session
  window and Pop out, the hold on a real touch screen (the maintainer's).
