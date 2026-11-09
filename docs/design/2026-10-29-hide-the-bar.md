# Hide the session bar, and how it hides

Decided 2026-10-29, the maintainer's ask: a setting, Hide the session bar from screen, off by default, which when on offers how the bar hides: a thin line, a tab with an arrow or nothing, on a phone and a desktop alike, and
then the tab on every screen.

## What was there

Since `docs/design/2026-10-19-floating-bar.md` the bar tucked away three
seconds after go-live, and Appearance's **Keep the session bar on screen**
(`barKeep`, off by default; `docs/design/2026-10-22-bar-tidy.md`, 2) held it
out. Under it, **Show where it hides** was two controls: on a touch screen a
choice of Tab, Line and None, and on other screens, which had no tab, a switch
for the line. So a person read one switch to learn whether the bar hides and
another, of a different kind on each screen, to learn how.

## The rule

- **Hide the session bar** (`barHide`, off by default, stored only when on;
  anything else is off) is the switch in Appearance, in the card's window and
  the session window. Off, the bar stays on screen for the whole session and
  the first sessions' hint about hiding is neither shown nor counted, as Keep
  on screen did. On, the bar tucks away as it did before: three seconds after
  go-live, and 1.5 s after the pointer leaves it. Its subtitle says what it
  does: `It slides off its edge when you are not using it`. The ask's "from
  screen" is left out of the title, since "Hide the session bar from screen" is
  not how English says it and the subtitle says where it goes.
- **The default flips.** A browser with nothing stored now keeps the bar on
  screen. `barKeep` is no longer read: an older build's `barKeep: true` is the
  new default, and an older build's absent `barKeep`, which hid the bar, cannot
  be told from a browser that never chose, so it reads as off too. A person who
  had the bar hiding turns Hide on once in each browser.
- **The pin** (`#pinBtn`) stays the bar's way to the same pref: pressed while
  Hide is off, the bar kept on screen, and a press turns Hide on, the bar then
  tucking as it would. Its name stays `Keep the session bar on screen`, which
  is what pressed means.
- **Show where it hides** (`#barMarkRow`, `#sessBarMarkRow`) shows only while
  Hide is on, in both windows, under it. It is a choice of **Tab**, **Line** and
  **None** on every screen; the switch rows other screens had (`#barLineRow`,
  `#sessBarLineRow`) go. Its subtitle: `What shows on the edge while the bar is
  hidden`.
- **Tab is the default everywhere** (`barMark` absent; `line` or `none` stored
  when chosen). A browser off a touch screen that stored nothing, which showed
  nothing where the bar hid, now shows the tab.
- **What each does with a mouse.** The tab (`#barTab`, the arrow pointing the
  way the bar comes) is clicked to bring the bar out; its area is what is
  drawn, since the 16 px it reaches further under a finger would take clicks
  meant for the remote desktop. The line is drawn and takes no click, and None
  draws nothing and takes nothing: a band along the edge that took clicks would
  take them from the remote desktop's own top bar. With the line or None, the
  pointer resting on the edge brings the bar out, as before, the line filling
  under a hand meanwhile. With the tab it does not: the tab is clicked (the
  maintainer's ask of the same day: a click on the tab to bring the bar out). None keeps the rest, since with a mouse it is its only way
  back, and the maintainer, asked, kept it so: None works well as it is (2026-10-29).
- **On a touch screen nothing changes**: the tab and the line take taps, the
  line's band reaching 20 px in, and None's band, undrawn, too.
- **The first sessions' hint** names the tab with a mouse when the tab is
  there: `Click the tab on this edge to bring it back` (its arrow since the
  tab became a handle, below); with the line or None it says to rest the
  pointer, as before.

## A press on the remote desktop tucks it

The maintainer's ask of the same day: a hidden bar that tucks away at its timeout or at a click outside it.

- While Hide is on, a press on the remote desktop (`#canvasWrapper`, the
  picture and the black around it, by mouse, pen or finger) tucks the bar at
  once, as its timer would, closing a popover or the session window that was
  open, which the press's click closes anyway. The timer still tucks it
  too, whichever comes first.
- Only the remote desktop. A press on the bar, its popovers or the session
  window is using it; on the tab or the line brings it out; on the phone's
  row of extra keys is typing.
- What still holds it out holds it out: a reconnect waiting, the focus inside
  the bar (a mouse's press on the desktop gives the desktop the focus first,
  so that hold is gone by then), a drag. `tuckingBar`'s `tuck()` is the rule:
  at once unless a hold is on.
- The press still reaches the remote desktop as before.

## The tab, smaller, and a handle

The maintainer's ask of the same day: a much smaller tab, 15 by 40 px, that can be grabbed and moved, the bar coming out only at a click on its arrow, the arrow lit on hover. Then, once it was built: the tab 45 px along its edge and a drag of the tab moving the tab rather than bringing the bar out, and a tab moved to an end bringing the bar out at that end rather than in the middle.

- **Its size**: 45 px along its edge and 15 px deep (as built, `BAR_TAB_SIZES`,
  one table for Appearance's Tab size, Normal 64 by 28 or Small 45 by 15, the
  maintainer's ask of 2026-10-29), where it was 64 by 28: 15 by 45 on a side edge, 45 by 15 on
  the top or the bottom (40 along in the first build). Its two far corners are
  rounded at `--r-s`, which a 15 px depth takes.
- **The arrow is the button**: the middle 16 px of its length
  (`BAR_TAB_ARROW`, `onTabArrow`) brings the bar out at a click. With a mouse
  it is lit while hovered, with the dimmed square the bar's buttons draw on
  hover, and shows a hand; the rest of the tab shows a grab cursor.
- **The tab is a handle, and what moves is the tab**: a press anywhere on it
  that moves 4 px (`BAR_TAB_DRAG_PX`) moves the tab, the bar staying hidden.
  The tab follows the pointer along its edge, and goes to another edge when
  the pointer is nearer to it, by the bar's drag's rule (`snapEdge`, then
  `landingEdge`, so an edge the bar does not fit is not one the tab lands on);
  the edge it will land on is lit and the ghost shows where the bar will come
  out, both in the connection's colour. Ended any way, the tab stays where it
  was let go, a corner included (`tabDragPlace`). A press on the arrow that
  moves less than 4 px is a click. In the first build the press brought the
  bar out under the pointer and dragged it as its grip does; the maintainer
  asked for the tab alone.
- **The tab keeps its own place**: `remo.prefs`' `barTabAt`, a share of
  the room it slides in along its edge, as `barAlong` is the bar's, stored
  only while the tab has been moved. A drop of the tab stores the edge, the
  tab's place, and the bar's place made from it (`barAlongForTab`).
- **The bar comes out from the tab**: centred on the tab, held inside the
  window less its margins. In the middle of an edge that is as before; with
  the tab in a corner the bar cannot be centred on it, so it comes out at the
  tab's end of the edge, at its 8 px margin, rather than in the middle.
  Where the room left to slide is under half the bar's length (`barAlong`'s
  rule: an upright phone, a window little wider than the bar) it comes out
  centred, and the tab stays where it was put.
- **Back to the middle**: a drag of the bar by its grip, an arrow key on the
  grip and an edge chosen in Appearance forget the tab's place, and the tab is
  drawn at the middle of the bar's stretch again. So does a window in which
  the bar's edge cannot take it, where the bar moves to an edge of the other
  kind.
- **On a touch screen** the tab is drawn the same, keeps its 16 px of reach
  beyond what is drawn, and a tap anywhere on it brings the bar out: a 15 px
  arrow is narrower than a fingertip. A drag moves the tab as with a mouse.
  The rule is one, `barTabPress`: `drag` once the press has moved 4 px, else
  `open` at the release on the arrow or for a finger, else nothing.
- **The keyboard** is unchanged: the tab is a button, and Enter or Space
  brings the bar out.
- **The hint** with the tab says to click the arrow, or tap the tab, and that
  the tab or the grip drags it.

## The tab's two sizes

The maintainer's ask of the same day, once the tab was a handle: a choice of tab size, Normal and Small, shown only while the tab is chosen. Asked which
sizes and which first, they chose Normal as the tab before it shrank, and as
the default.

- **Tab size** (`barTabSize`, this browser's, `small` stored when chosen,
  anything else Normal) is a choice of **Normal** and **Small** in Appearance,
  in the card's window and the session window, under Show where it hides. Its
  row shows only while Hide the session bar is on and Show where it hides is
  Tab, since it is about nothing else. Its subtitle: `Small covers less of
  the remote desktop's edge`.
- **Normal** is 64 px along its edge and 28 deep, its arrow the middle 24 px,
  its far corners rounded at `--r-xl`: the tab's size before this day, as a
  handle now. **Small** is the 45 by 15 above, its arrow the middle 16 px, at
  `--r-s`. Both are one table, `BAR_TAB_SIZES`, read through `barTabSize`,
  which every rule of the tab takes (`barTabPlace`, `onTabArrow`,
  `tabDragPlace`, `barAlongForTab`); the page sets the arrow's length on the
  tab from it, so the style keeps no second copy.
- **The default flips back.** A browser with nothing stored, the
  maintainer's included, gets the Normal tab; Small is one choice away.
- The tab's place (`barTabAt`) is a share of the room it slides in, so it
  keeps its place when its size changes. A change of size redraws the tab at
  once while it shows.
- Everything else is the same at both sizes: the drag, the ghost, the 16 px
  of reach beyond what is drawn on a touch screen, a tap anywhere on it.

## Not chosen

- **Keeping `barKeep` and turning it around in the page.** A pref that means
  the opposite of its name, written when false, is one more thing to explain
  in every place that reads it; a new name with the old one left unread is
  plain.
- **Moving an older build's hiding browser to Hide on.** Absent `barKeep` was
  every browser that never opened Appearance, so moving it would keep the old
  default for everyone, which is what the ask changes.
- **A press anywhere outside the bar tucking it**, the phone's row of extra
  keys included, which is typed on while the bar may be wanted.
- **The line and None taking clicks with a mouse**, as they take taps on a
  phone. A mouse has the edge rest, and a band that takes clicks hides the
  remote desktop's edge from it.
