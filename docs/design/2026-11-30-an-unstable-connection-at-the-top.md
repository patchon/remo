# An unstable connection, said at the top of the window

Decided 2026-11-30, the maintainer's ask: "today we grey the picture, which
is great, but we need a popup at the top as well saying that connection is
unstable". The grey and the bar's notice stay as they are
(`docs/design/2026-11-11-quiet-connection-and-rating.md`); this adds a word
where a person looks, since the bar's notice is a dot and a live region,
and a grey picture alone can read as the remote desktop's own.

## 1. When it shows, and what it says

- **While the connection is quiet**, the same state that greys the picture
  (`linkWatch`'s `quiet`: LINK_QUIET_MS, 3 s, of hearing nothing from a
  connection that kept a cadence, or the window's `offline` event), a popup
  at the top of the window says **Connection is unstable**, and under it
  how long nothing has been heard: `No answer from the remote desktop for
  5 s`, in whole seconds, `1 min 5 s` past a minute, `1 h 2 min` past an
  hour, counted from the last thing the watch heard (`linkState.wokeAt`).
  While the browser says it is offline, the line is `This computer is
  offline` instead (`quietToastWords`).
- **Heard again**, the bolt gives way to a tick and it says **Connection is
  back** and `The remote desktop is answering again` (the bar's own news,
  ANSWERING_LINE) for QUIET_BACK_MS, 2 s, then goes.
- **A quiet cleared without a word**, by a new login, a redirect, the
  session's end or the end at LINK_SILENT_MS that starts a reconnect, takes
  it away at once: the reconnect's loading view says its own, and a
  "back" over a session that ended would be untrue.
- It is judged where the grey is, so never in Use all screens nor on a
  hidden page. It ends nothing and asks nothing, so it has no button.

## 2. How it looks

- **A pill in the bar's look**: the bar's corners (`--r-xl`), its 13 px
  text, the popovers' shadow, and the tone's colour mixed into the card's
  ground at 8 % (at 10 % the muted line fell under 4.5:1 in Steel's light
  and Silver's dark) with a border of it at 45 % over the line's, so it reads
  as a warning (or, back, as good) without shouting over the picture. The
  title at weight 600, the line under it at `--t-xs` in the muted colour,
  its digits tabular so a second's change does not shake it.
- **Its mark** is a 28 px disc of the tone at 18 % with a bolt, the
  electricity the maintainer asked for, and a ring in the tone that grows
  from it and fades every 1.8 s, by transform and opacity alone, so the
  compositor runs it; back, a tick, still. The bolt and the tick are in the
  tone's text colour (`--warn-text`, `--ok-text`), held to 3:1 on the disc
  in every theme, where the mark colour fell to 2.5:1 in the light ones.
- It comes down from 6 px above as it fades in over `--open`, and goes the
  same way; under reduced motion it appears and goes at once and nothing
  pulses.
- It takes no pointer, so the remote desktop under it keeps the mouse, and
  is hidden from assistive technology: the bar's live region says the same
  lines (QUIET_LINE, ANSWERING_LINE), and two voices would say it twice.

## 3. Where it stands

- **Centred across what shows** (the visual viewport, as the bar is
  placed), 8 px from its top (`quietToastPlace`).
- **Under the session bar** where the bar lies along the top edge and is
  out, 8 px below it; under the tab a tucked bar leaves on the top edge;
  and beside a standing bar's column, centred in the room the column
  leaves, where the two would meet (a narrow window). Held inside that
  room, as wide as it at most.
- **It follows the bar**: placed again when the bar is placed, tucks or
  comes out, moving by its transform over `--slide`, the bar's own pace,
  so it never sits under a bar that came out over it.
- Over the picture and under the bar, its popovers and the session window
  (z-index 4); the Disconnect question's dim covers it.

## Checks

- `make test_js`: the words 4.5:1 and the mark 3:1 on the tinted ground
  in every theme and both tones; `quietToastWords`' lines, the seconds and minutes,
  offline, back, nothing; `quietToastPlace` with no bar, a bar on each
  edge, a row beside it, a tab, a column in a narrow window, a shifted
  visual viewport; the page showing it at 3 s with the count going on,
  `Connection is back` when heard and gone 2 s later, the offline line,
  and an end taking it at once.
- In headless Chrome against the built page: the popup under a bar on the
  top edge, with the bar tucked, beside a column, in a light and a dark
  theme, screenshots kept out of the tree.
