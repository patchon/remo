# Narrow windows: the topic row, the looks, rows with two choices, About

Decided 2026-11-10, the maintainer's asks, from screenshots of the phone
(the session window at the bar's width, upright) and approved as drawn.

On a phone the session window is the bar's width (`barMenuBox`), and the
card's window is the screen's less its margins. Four places read badly
there:

1. The topics, laid as a row over the pane, did not fit across: eleven
   words on a 360 px screen scrolled sideways, and the topic shown could
   be out of sight.
2. The visualizer's looks were three thumbnails a row under 560 px of
   *viewport*, which is the wrong measure: the session window can be
   narrow on a wide screen (a tablet with the bar's width), and the
   thumbnails were small enough to be unreadable.
3. A row whose control is a segmented choice (Decoder's Software and
   Hardware, Archive format's Zip and Tar) kept the choice at its right
   end, squeezing the title and subtitle into a column of a few words a
   line.
4. About named the whole commit (40 characters, wrapping over two lines),
   linked the source as `github.com/patchon/remo at` and the commit's
   first 8 characters (wrapping too), and said `Third-party notices`
   with a line under it repeating what the heading said.

## 1. The topic row: icons, and the shown topic's word

Wherever a window lays its topics as a row over the pane (the card's
window under 760 px, the session window under 760 px, and on a touch
screen the session window of a lying bar at any width), each topic is its
icon alone, and the topic shown keeps its word beside its icon. The
icons share the row evenly (`flex: 1 1 0`), the shown topic taking what
its icon and word need (`flex: 0 0 auto`), so the row fits a phone
without scrolling and its shown topic is always in sight.

A hidden word is hidden from sight alone (the page's clip, as `.unseen`
does), never `display: none`, so each button keeps its name for a screen
reader. Each topic button is a finger's 44 px tall and at least 28 px
wide: the card's window has eight topics, which at 44 px wide did not fit
a 360 px phone (measured: a row of 430 px in 326). A row too narrow even
so slides sideways, and the topic shown is slid into view whenever it
changes (`keepTopicInView`, by the looks' rule `carouselLeft` below).

The sidebar of a wide window keeps icon and word for every topic.
Pop out's window (four topics, which fit) is unchanged.

## 2. The looks as a row that slides

The looks' group (`#soundVisualGroup`) is a size container. While it is
400 px wide or less, the thumbnails are one row that slides sideways,
snapping a look to its start, about two and a half shown at a time, so
the half look says there are more; wider, they stay five a row. 400 px
and not more: at 520, a desktop browser of 1320 px, whose session window
gives the group about 460, slid its looks too, where five a row read
well. On a touch screen the row has no scrollbar (a finger slides it); a
mouse keeps a thin one, since a wheel does not slide a row sideways.

The look chosen is brought into the row's view when it is drawn: when the
visualizer, the look or the row's width changes, and only then, so a row
the person slid is not pulled back while they look. The rule of where the
row goes is pure, `carouselLeft` in `input.mjs`: nothing moves for a look
wholly shown; otherwise the look comes to the row's start, the row's
padding before it. That is where the snap keeps it: the least move that
showed it whole put the row between two snaps, and the browser snapped it
back with the look cut (measured on a 360 px phone viewport, the ninth
look chosen). A pick slides smoothly, but under reduced motion.

The old 560 px viewport query goes.

## 3. A row with two choices stacks when narrow

Every box of rows (`.boxed`) inside the windows' panes (`#sessMain`,
`#winBody`) is a size container; the bar's popovers, which size to their
content, are not. While such a box is 460 px wide or less, a row whose
control is a segmented choice (`.prow:has(> .seg)`) lays its text over
the choice, which then fills the row's width, its buttons equal. Wider,
the choice stays at the row's end.

The visualizer's box is such a box: narrow, its four tabs take its tab row
across and its `Every connection` chip a line of its own over them, where
beside them it was cut to `Every conne` on a phone.

## 4. About

- **Commit**: its first 12 characters (as git's own short form grows to
  in a large history), the whole hash its tooltip, and a Copy button
  beside it (the log's `logBtn`, 44 px on a touch screen) that copies the
  whole hash, its tick for a moment once copied, as Logs' Copy does.
- **Source code**: the GitHub mark and the word `GitHub`, linking the
  build's own commit (`sourceLink`), or the repository where the build
  names none; its tooltip says which.
- **The notices' heading** is `Built on the shoulders of giants`; the
  line under it, `The software remo is built with, and its licences`,
  goes. The notices are what they were, as the proxy serves them.

## Checks

- `make test_js`: the row's icons-only rules in each of the three places,
  the word hidden by the clip and never `display: none`; the thumbnails'
  container query and the 560 px query gone; `carouselLeft`'s cases; the
  rows' container query scoped to the panes; About's commit, Copy, link
  and heading.
- On the phone against testhost's GNOME Remote Desktop: the session window's topics across
  the bar's width with no scrolling, upright and on its side; the looks
  sliding; Decoder's row stacked in the card's window; About's commit
  copied.
