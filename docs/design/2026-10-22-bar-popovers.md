# The bar's buttons each open their settings (2026-10-22)

## The asks (the maintainer, from Chrome on Windows and Android, 2026-10-22)

With the one-grammar markers and the clipboard popover deployed:

1. Full screen works as the other buttons do, shown selected while in full screen.
2. No square around a radio button, and no green tap highlight anywhere on the page when a button or anything else is pressed.
3. Each popover centred under the button that opens it.
4. A display button holding the display settings.
5. The keyboard marker becomes a button opening a popover, as the others do, holding Swap Alt and Meta, with no marker for where the keyboard focus is, a change of mind.

## What the page did

- The full screen button was outlined in both states; only its name changed.
- The square around a radio was the page's own ring: `input:focus` drew a 2 px accent
  box shadow on every input, ungated, since a text field's ring draws on every focus
  (CLAUDE.md, "Focus rings, but a text field's, draw only after a key"), and a radio is
  an input. The clipboard popover focused the checked radio when opened, so a click drew
  it. The green region on Android was the browser's tap highlight
  (`-webkit-tap-highlight-color`), which the page never turned off.
- A popover hung from its button's right edge (`.menu { right: 0 }`).
- Desktop size and Use full resolution were the session options' first groups, with
  Swap Alt and Meta beside Use full resolution.
- The keyboard marker was an indicator of where typing goes, with a chip at the tucked
  bar's place (`#keysAway`), from the maintainer's own suggestion of 2026-10-19.

## Decisions (the maintainer's, 2026-10-22)

1. **Full screen is filled while the document is full screen** (`data-live`, the markers'
   fill), set in the one `fullscreenchange` handler that gives it its words.
2. **No ring after a pointer, anywhere, and no tap highlight.** The ungated `input:focus`
   ring is a text field's alone (`input:not([type="radio"]):not([type="checkbox"])`); a
   radio's ring is a gated `:focus-visible` rule like every other, round, inside its row.
   `-webkit-tap-highlight-color: transparent` on every element, so Android draws nothing
   where a finger lands. Keyboard focus rings stay, after a key, as before.
3. **Each popover opens centred under its button**, on a lying bar, held inside the
   window's margins: `menuAcross(buttonLeft, buttonWidth, menuWidth, viewWidth, margin)`
   in `input.mjs` answers the menu's left edge relative to its button, the centre clamped
   so the menu keeps `margin` from either side (at the left margin when it cannot fit);
   `placeMenus` sets it as `--menu-x` whenever the bar is placed or a popover opens, and
   again once the popover's opening has filled it (2026-10-29: the clipboard box, placed
   while it still held the settings the markup gives it, first opened far above its button
   on a side edge). A
   standing bar's popovers open sideways as before, and a touch screen's span the window,
   but the Disconnect question (7). (**Updated 2026-11-02**: a touch screen's row-bar
   popovers no longer span the window; they match the bar's width, centred on it
   (`barMenuBox`), so they line up with the bar — the maintainer saw them wider than the
   bar on their phone. A floor (`BAR_MENU_MIN`) keeps the settings usable, and the session
   window's topics draw a little tighter on a narrow window so the last is not clipped, else
   the tab row scrolls. The Disconnect question still opens at its own width. Confirmed by
   the maintainer from the phone on testhost's deployment, 2026-11-02. **Amended
   2026-11-06**, R1-02 of `docs/audit/2026-11-06-release-review/`: the session window at
   the bar's width lays its topics as a row over the pane at any window's width, as a
   narrow window does, where it had done so only under 760 px: a phone on its side or a
   tablet kept the 220 px sidebar beside a pane about 140 px wide. A standing bar's window
   takes the room beside the bar and keeps its sidebar.)
4. **A Display button opens a Display popover**: Desktop size (the choices, as they were)
   and Use full resolution, on every bar. Its icon is a monitor.
5. **The keyboard marker becomes a Keyboard button** opening a popover with Swap Alt and
   Meta; it says nothing of where typing goes. The indicator, its words, `keysMarker` in
   `input.mjs` and the `#keysAway` chip go; the one-grammar design's keys decisions are
   withdrawn. Hidden on a touch screen, which has the phone's keyboard button instead.
   The session options keep Appearance alone.
6. **A mouse press on any bar button but the grip and Disconnect takes no focus**, as the
   markers' did, so opening a popover never stops the typing; Tab still reaches each.

7. **Ask before disconnecting** (the maintainer, 2026-10-22: a setting to ask before disconnecting, so that a Disconnect pressed by mistake can be called off).
   A Preferences switch in the Connection box, off by default and stored in `remo.prefs`
   as `askDisconnect` only when on, like the bar's own. With it on, Disconnect opens a popover
   like every other bar button (`#disconnectMenu`, centred under it on a row, sideways from a
   column): the question, End this session?, and one row
   button, Disconnect, in the danger colour as the editor's Delete is. A tap elsewhere or
   Escape closes it with nothing done, and the bar stays out while it is open as it does for
   any popover. It is a popover and not a dialog so it follows the bar's one grammar and never
   calls `confirm()`, which Use all screens' windows forbid. It asks before ending a session
   or a reconnect that waits; while the button reads Cancel during a Use all screens attempt
   it cancels at once, since nothing is ended. Off by default (decided with the maintainer):
   a desktop user clicking Disconnect wants it done, and the press by mistake is mostly a
   phone's.

   On a touch screen it spanned the window, as the other popovers there do, until the
   maintainer's screenshot from a phone (2026-10-29) found it too wide for what it holds:
   since then it opens under its button at its own width on every screen, held inside the
   window by `menuAcross`. Its one row button became Cancel and Disconnect at its right end
   the same day, and then, at the maintainer's asks, Disconnect alone, first under the
   question and then without it: a tap elsewhere or Escape is the way back, as from every
   popover, and the button's word says what a press does. Confirmed by the maintainer from
   the phone on testhost's deployment (2026-10-29), with the popovers placed once their
   opening has filled them (3).

   Since 2026-11-03 the desktop behind it is dimmed while it is open (`#disconnectDim`,
   the maintainer's ask; `docs/design/2026-11-03-leaving-a-session.md`): a press on the dim
   closes it as a press elsewhere did, and reaches nothing under it. The same day it moved
   from under its button to the middle of what shows, over the dim, whichever edge the bar
   is on (the maintainer's ask; the same design, "In the middle"), and then became one
   large solid danger button under the connection's dot and name, on a dark panel ("Its
   look").

## Checks

- `make check`: `menuAcross`'s table; the page runs: Full screen filled in full screen;
  the Display and Keyboard popovers with their rows; `--menu-x` set on open; the radio
  ring gated and the text-field ring narrowed; the tap highlight off; no keys marker,
  chip or `keysMarker`.
- The maintainer from Chrome on Windows and Android on testhost's deployment: the fill, no
  ring or highlight on a click or tap, the centred popovers, the two new popovers.
