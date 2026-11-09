# The session bar at any edge, gone when tucked

Status: chosen by the maintainer on 2026-10-20 from the design canvas
(row "The session bar at any
edge"), after asking whether the bar could disappear fully and be dragged to any
edge, hiding where it is let go. It changes
`docs/design/2026-10-19-floating-bar.md`: the bar's timing (`tuckingBar`), its
status line (`sayOnBar`) and why it floats stay; the handle goes, and the top edge
is no longer the bar's only place.

## What changes

- **No handle.** A tucked bar leaves nothing on screen. The handle covered the
  remote desktop's top centre, where GNOME has its clock.
- **Any edge.** The bar sits on the top, bottom, left or right edge, at a place
  along it, and tucks away by sliding off that edge. On a side edge it stands
  (below). Only a window too short for the standing bar, its margins included,
  has no side for it: the bar then sits on the top or bottom edge, whichever is
  nearer its place. (A first draft refused a side to a pill wider than half the
  window; the real bar is 889 px, so no ordinary window had a side for it, as
  the first run in Chromium showed. The first build kept the pill on a side and
  refused a side to a window narrower than the pill.)
- **Dragged by its grip.** A grip at the bar's start (`#barGrip`) moves it; a
  click on any other control never starts a drag. While it is held the four
  edges light up faintly, the nearest fully, and the place the bar will land is
  drawn on that edge. Let go and the bar snaps there, keeping where along the
  edge it was dropped. The edge is the one nearest where the pointer let go; the bar's own gaps were the first draft's rule,
  and a bar wider than half the window touches a side as soon as it moves.
- **Brought back by resting the pointer.** With the bar tucked, the pointer
  resting within `BAR_REST_PX` (8 px) of the bar's edge, across the stretch the
  bar covers, fills a thin line along that stretch, and after `BAR_REST_MS`
  (400 ms) the bar comes out. Leaving the stretch, or pressing a button, ends the
  wait; the remote desktop gets the pointer throughout, so passing through or
  clicking there never brings the bar out. The rest of every edge is the remote
  desktop's alone.
- **A hint for the first sessions.** For the first `BAR_HINT_SESSIONS` (3)
  sessions in a browser, the bar comes out at go-live with a line under its
  controls: how to bring it back and how to move it. It goes when the bar first
  tucks away. With no handle, it is the one place that says the bar exists.
- **Typing that stays here is said where the bar sits.** The keyboard marker
  lived on the handle too. While the bar is tucked and typing does not reach the
  remote desktop (another window or the address bar has the focus), a chip
  (`#keysAway`) shows at the bar's place, on its edge: "Typing stays on this
  computer". It is a button that gives the remote desktop the keys. While all is
  well nothing shows. Not in Use all screens, as the marker.
- **Remembered for this browser.** The edge, the place along it and how many
  sessions have shown the hint are `remo.prefs`' `barEdge`, `barAlong` and
  `barHints`, written only when they are not the default (top, the middle,
  none).
- **A way that is not a drag** (WCAG 2.2, 2.5.7 Dragging Movements):
  Preferences' "Session bar" row chooses the edge (the place along it is then
  the middle), and with the grip focused the arrow keys move the bar to that
  edge.
- **The session options open away from the edge**: upwards on the bottom edge,
  downwards on the top edge, sideways into the desktop on a side edge.

## Asked for after the first use (2026-10-20)

The maintainer, after using it, liked it a lot, and asked for:

- **The hand where the bar hides.** While the pointer is in the tucked bar's
  stretch of its edge, the cursor is a hand (`cursor: pointer`), over the remote
  desktop's own, so the place is found by feel. It shows at once, with the line
  that fills, and goes when the wait ends either way.
- **A 2 px line where the bar hides**, for those who prefer to see it: a switch
  in Preferences' Session bar group, "Show where it hides", off by default
  (`remo.prefs`' `barLine`, written only when on). The line lies along the
  stretch, at the edge, while the bar is tucked; the filling line draws over it.
- **It leaves at the pace it came.** Both ways took `--open` (180 ms), but on a
  curve that starts fast and ends slow, whose slow end leaving is off screen, so
  going looked faster than coming. Tucking now runs the coming backwards: each
  curve mirrored in time (`cubic-bezier(x1, y1, x2, y2)` becomes
  `cubic-bezier(1 - x2, 1 - y2, 1 - x1, 1 - y1)`).
- **The bar turns on a side edge**, a vertical column against that side: asked
  for, designed on the canvas (row "The bar on a side edge, standing", boards
  `Vert-*`), and approved there by the maintainer the same day. See "Standing on
  a side edge" below.

## Standing on a side edge (2026-10-20)

On the left or right edge the bar is one column (`barStands(edge)`), against
that side at the height it was dropped, 44 px wide. Nothing it does changes;
only how it is drawn and where what it opens goes.

- **Every control an icon, in the order of the pill**: the grip (its dots lying
  across the column, the way it is dragged out), the state dot, Desktop size (a
  monitor), the keyboard marker, audio (a speaker, crossed out while off or
  muted), the clipboard (struck through with no channel, in the warning colour
  while control characters are kept, which the bar must show for the whole
  session), the session options and Disconnect (a power sign). Each keeps its
  words as its accessible name: the words are hidden from sight, not from
  assistive technology. Who you are connected as is hidden the same way.
- **Named on hover and on focus.** Pointing at a control, or focusing it other
  than by a press (as a focus ring is drawn, `data-input`), shows a tooltip
  beside the column, on the desktop's side, at that control's height: its name
  with its current value ("Desktop size: 1280 × 800", "Audio off"),
  and under it the longer explanation the pill gives as the control's title,
  unless that explanation starts with the name already (`barTipLines`). While
  the bar stands those titles are not set, so the browser's own tooltip does
  not show the same words a second time.
- **The words that were rows go beside it.** The status line, the hint of the
  first sessions and the backlog are cards beside the column, on the desktop's
  side, level with its top; the status line's card is headed by who you are
  connected as. They are the same elements, so `sayOnBar` and the hint's rule
  do not change.
- **What it opens, opens sideways** into the desktop beside the button that
  opened it, moved up only as far as the window needs and never above its
  margin (`besideMenuTop`): the session options, and Desktop size's choices,
  which on a side edge are a list of choices drawn from the size select
  (`choiceList`) behind the monitor button, since a native select opens where
  the browser decides. A pick closes the list, as a select's does; the select
  stays the one home of the value. Nothing it opens is taller than what shows
  less a margin at each end, the room `placeBar` measures in the visual
  viewport (`--menu-room`), as it measures the room under or over a row
  (amended 2026-11-06, R1-24 of `docs/audit/2026-11-06-release-review/`:
  held to `100vh`, the viewport with a phone's toolbars hidden, the session
  window ran under the screen's edge with the address bar showing).
- **Dragged, it turns as it goes.** While held, the bar takes the shape of the
  edge it would land on, so the ghost on that edge is its real size, and turns
  about its grip, which stays under the pointer.
- **Hidden, and typing elsewhere**: it slides off its side as before; the line
  where it hides and the stretch that brings it back run the column's height;
  the "Typing stays on this computer" chip lies across at the column's top, so
  its words read across.
- **A window too short for the column** moves it to the top or bottom edge
  (amended 2026-10-24, the maintainer's ask: centred along it, where it had kept the
  side's place and so landed at an end; the side's place stays stored for when the
  window has room again),
  lying (`barPlacement`'s refusal is now of a side whose column, its margins
  included, is taller than the window). The page stands the bar for the edge
  asked for before it measures it, so the size `barPlacement` is given for a
  side is the column's; refused, the bar lies down and is measured again.

## A grip at each end on a touch screen (2026-10-22)

On a phone in landscape the row is wider than half the window, so dragged toward a
side it touches it while the finger, on the grip at its left end, is still mid-screen;
the drop went by the finger's gaps and the ghost stayed on the bottom edge while the
bar had stopped following the finger (the maintainer: the bar still would not turn). A push
rule was tried first (a bar pinned against a side and pushed a thumb further landed
there, held while the finger stayed beyond the pin point): it flip-flopped on testhost
between the row and the column, and on the test phone left the bar at the top
with the ghost under the finger at the bottom, which could not be reproduced here. It
is withdrawn: the drop is the finger's gaps alone again.

Instead, the maintainer's own suggestion: **a touch screen's bar has a grip at each
end** (`#barGrip2`, the same dots, at the row's right end and the column's bottom,
shown only on a touch screen), and either grip drags, the bar turning about the grip
held. The finger holds the end that leads, so the bar reaches any edge with it and the
one rule needs no help. A desktop keeps its one grip, since a mouse can go past the
bar already. The arrow keys work on both.

**On every bar (2026-10-24).** The maintainer asked for a grip at each end whether or
not the screen is a touch screen, the first step of building the drag up again from the
ground: one bar everywhere, rather than a grip that comes and goes with the kind of
pointer, and a mouse too can take the bar by the end nearer the edge it is going to.
The far grip is the same button, shown on every bar. It is outside the Tab order
(`tabindex="-1"`): from the keyboard both grips do the same thing, the arrow keys
moving the bar to an edge, so a second stop named "Move the session bar" would only be
met twice; a pointer takes either. Where the bar lands does not change (the plain rule,
above). With the far grip the bar's last control on every bar, `measureBar` measures
the column's honest height to it, where it had measured to Disconnect since the grip
came: in headless Chrome at 390 px wide with touch, the column stood at 310 and 320 px
tall with the far grip 19 and 9 px past the pill's bottom; measured to the grip, it lies
down to 330 and stands from 340, the grip 5 px inside. At 1280 × 800 with a mouse the row
is 402 px wide with both grips, and a drag by either lands on the ghost.

## A sticky edge, and the visual viewport (2026-10-22)

Two more from the test phone. **A sticky edge on a touch screen**: on a small
screen the finger is near another edge the moment it grabs the bar (the grip at a row's
end is close to a side), so the ghost jumped to that edge before the drag had begun.
The edge the bar came from keeps it while the finger is within `BAR_STICK_PX` (80 px)
of that edge (`snapBar`'s `from` and `stick`); until then the drag only moves it along
its edge. A mouse keeps the plain rule (stick 0), as the maintainer asked.

**The visual viewport.** With the address bar showing, the dragged bar ended off the
window's right side with the ghost top left: the page held the bar inside `innerWidth`,
so the browser was reporting a window wider than, or offset from, what was on screen,
which a phone's layout viewport is when the page is zoomed or scrolled by the browser,
while `position: fixed` keeps to that layout viewport. In full screen the two agree,
which is why it worked there. So the bar's window is the visual viewport
(`visualView`: its size as the room, its offset as a shift), wherever the browser has
one: placements are made in it and moved into the layout viewport by the shift
(`shiftCss`, `inLayout`), the drag reads the pointer less the shift, and a visual
viewport resize or scroll places the bar again. Not measured on iOS here (this is read
off a screenshot), which is why the connection panel and Copy details now carry
`windowLine`: the layout viewport, the visual one with its offset and scale, the pixel
ratio, and the bar's place, so the next screenshot can be read with the numbers.

Confirmed by the maintainer from the phone with the address bar showing, the same day:
it worked much better.

## Turned onto the other kind of edge: the middle, tried and withdrawn (2026-10-24)

The maintainer, from the phone: a bar dragged to an edge snapped to an end at once, where it should go to the middle unless dragged to an end. A rule was built the same day (`turnedAlong`): a bar
dropped on an edge of the other kind than the one it came from went to the middle of
that edge, unless the pointer let go within 80 px of one of its ends.

It was withdrawn the same day, on the maintainer's report (the dotted outline in the middle while the bar snapped to the top, and the outline stuck in the middle when the bar was dragged there) and their ask to start again
from dragging and moving the bar alone, with no rule that is not needed. Measured in
headless Chrome at the phone's size (390 × 664 CSS px, touch emulated, the page's own
CSS, a stand-in for the wasm so a session shows): the bar turned onto the left side is a
column 446 px tall, which leaves it 202 px to move along the side (its top from 8 to
210). The dragged bar turns about the grip held, so with the far grip the column sits
above the finger and is held to the window's top: with the finger at 150, 300 and 420 px
down the column's top stayed at 0 while the ghost was at 109, and it came away from the
top only once the finger was 429 px down (its top the finger less 429, read two
animation frames after the last move, since Chrome hands touch moves to the page a
frame at a time), the ghost still at 109. The ghost was placed by one rule and the bar
it stands for by another. In Chrome the drop landed on the ghost at every height tried
(664 down to 460 px) with either grip; what the maintainer saw was the bar and the ghost
apart during the drag.

So the drop is the plain rule again (`snapBar`): the edge nearest where the pointer let
go, at the dragged bar's own place along it (the same share of the room it can move in,
so within the 8 px margin of where the bar is), the ghost against the edge beside the
bar, and the drop landing on the ghost. Why the column so often lands at an end on an
upright phone stays as measured above (it hangs from the grip, with 202 px to move in),
for the next step to answer.

## The drop as one model (2026-10-24)

The maintainer, with five screenshots from Chrome's device mode at a Pixel 9's size:
the bar landing exactly where it is dropped and turning properly between a column and a row, a centred place rather than an end when the bar is nearly as wide as the screen, a proper implementation of the logic this time.

What the screenshots showed, reproduced in headless Chrome at the same sizes (the page had
not read device mode as a touch screen, so nothing shrank): at 412 px wide the pill was
capped at 388 (`max-width: calc(100% - 2 * var(--s-3))`) with a 402 px row inside, so the
far grip stood 9 px out of the rounded end, dots and hover box included; at 924 × 412 the
column, 402 px with 16 of margins, was 6 px too tall, so a side was refused and the bar laid
along the top or bottom, choosing between them by its own place in the 10 px of room it had,
which flipped with the finger.

The maintainer's answers to four questions: centred when the room left to slide along the
edge is under half the bar's own length (an upright phone's side, 202 px of room for a 446 px
column: centred; a laptop's 800 px side, 382 for 402: where dropped); a bar that does not fit
the edge it is dropped on shrinks to fit, as on a phone, its margins giving way to 0; the
rotation they saw was the lay-down's jump; the artifacts were the overflow.

The model, pure in `input.mjs`:

- `snapEdge(view, point, from, stick)`: the pointer's nearest edge, the edge the bar came
  from keeping it within `stick`.
- `barFits(edge, size, view)`: whether the bar's honest size, in the shape that edge takes,
  fits the window along the edge with the bar's margins (8 px each end, `BAR_MARGIN_PX`).
- `landingEdge(edge, fits, share)`: `edge` when it fits; else the nearer, by `share` (the
  pointer's place across the window, or the stored place), of the two edges of the other
  kind when that shape fits; else `edge` (nothing fits: it lies along it, overflowing).
- `barShare(edge, rect, view)`: the dragged bar's own place along the edge, a share of the
  room it can move in.
- `barAlong(along, length, room)`: 0.5 when `room < length / 2`, else `along`.
- `barPlacement(edge, along, size, view, margin)`: the place by `barAlong`, a margin from
  every side; it never refuses, and a bar longer than its edge less the margins (nothing
  fitting) is centred over it.

The page: the bar keeps its margins on any screen (the row `max-width: calc(100% - 2 *
var(--s-2))`, the column `max-height: calc(100dvh - 2 * var(--s-2))`, `--s-2` the 8 px of
`BAR_MARGIN_PX`; each control from `--control` down to 28 px; the popover wraps stepping
aside everywhere and each popover placed against the menu's positioned ancestor); a touch
screen still closes the gap to 4 px. The caps were first written as the whole window with
the margins giving way to 0 in `barPlacement`: measured, that put an upright phone's row
edge to edge (390 px at x 0, where it had floated at 366), and a cap short of the fit test
would leave a 16 px band of windows with the far grip past a capped pill, so the margins
hold and the controls give way first. `measureBar` measures both axes to the far grip.
A drag measures both shapes once at its start (`fits`), takes the landing shape about the
grip held, and draws the ghost where `barPlacement` puts it; a drag that ends any way lands
there (`pointercancel` and `lostpointercapture` as `pointerup`: a browser that ends the
pointer first would otherwise drop the bar back where it came from). Placing a stored edge
with no pointer (`placeBar`) measures the other shape only when the stored one does not fit,
and chooses by the stored place, centred along the new edge.

Measured as built, in headless Chrome (the harness of the audit's DEC-037): at 412 × 924
with a mouse the row is 396 px at x 8, its controls 33.3 px, the far grip inside the pill;
at 924 × 412 the column stands at y 8, 396 px tall, and the drag of the maintainer's fourth
screenshot turns into a column at the right edge, stays as the pointer goes down it, and
lands along the bottom where the bar is (x 514); on a 390 × 664 phone the row floats at 374
px and the column, dragged from the top with either grip, is centred at y 109; on the phone
sideways at 844 × 311 a stored side lies along the bottom, and a drag to the right lands on
the top at y 60 and the bottom at y 250, where the bar is along it; at 330 px tall the column
lies down and at 334 it stands, 318 px, the grip inside; at 1280 × 800 a column lands where
dropped (y 375); at 924 × 300, below the floor, the long edge nearer the pointer; at 380 × 800
the row is 364 px inside its margins, its controls 29.3 px.

Confirmed by the maintainer from the phone on the deployed build (2026-10-24):
it works on the phone, and works well.

## In the connection's colour (2026-10-29)

The maintainer's ask: the dotted outline and the lit edges of a drag in the connection's colour rather than the theme's. Since the bar wears its connection's tint (the Island's In a
session), the ghost's dashed border and the four lit edges (`#barEdges`) take
the connection's colour at its dot's strength, the one its dot and the colour
picker's swatches draw, where they had the theme's accent. They take the hue
when the bar does (`tintBar`), so a colour picked during the session moves them
too. Both are drawn over the remote desktop, whose colours are anyone's, as the
accent was; no contrast pair is added.

## Timing and holds

As before (`tuckingBar`): out at go-live, tucked 3 s later or 1.5 s after the
last hold, a status line out for 4 s. Holds: the pointer on the bar, the focus
inside it, the session options open, a reconnect waiting, and now a drag in
progress. The handle's hold goes with it.

## The rules, in one place

In `static/input.mjs`, pure:

- `snapEdge(view, point, from, stick)`: the pointer's nearest edge, the edge the bar came from keeping it within `stick`.
- `barShare(edge, rect, view)`: the dragged bar's own place along an edge.
- `barFits(edge, size, view)`, `landingEdge(edge, fits, share)`: whether an edge takes the bar, and where it goes when not.
- `barAlong(along, length, room)`: centred under half a bar of room.
- `visualView(win)`, `shiftCss(css, view)`: the window as the visual viewport, and offsets moved into the layout one.
- `windowLine(win, bar)`: the one line saying what the page sees of its window.
- `dragSpot(want, size, view)`: where the dragged bar sits, held inside the window.
- `barStands(edge)`: whether the bar is a column there.
- `barPlacement(edge, along, size, view)`: where the bar sits on screen (the CSS
  offsets and its rectangle), its margins along the edge giving way to 0; it never
  refuses an edge (`landingEdge` chooses one that fits).
- `restStretch(edge, rect, view)`: the strip along the edge that brings it back.
- `edgeRest({ set, clear, onFill, onReveal })`: the 400 ms wait in that strip.
- `barMenuUp(edge)`: whether the session options open upwards (the bottom edge).
- `besideMenuTop(anchorTop, height, viewHeight)`: where a sideways menu's top
  goes, against the top of the button that opened it.
- `barTipLines(name, why)`: the lines a standing bar's tooltip shows.
- `edgeForArrow(key)`: the grip's arrow keys.

In `static/store.mjs`: the three prefs fields and their normalising.
