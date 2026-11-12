# The bar's signal, a name that is not a button, and the rating's colour

Decided 2026-11-12, the maintainer's asks, after the one window
(`docs/design/2026-11-12-one-window.md`).

## 1. Who you are connected as is not a button

The bar's dot and `user@host` (`#connBtn`) say who and how; they open
nothing. The one window is the bar's Settings button's, Session info one
click away in its sidebar, so the name no longer needs to be a second way
in, and a name that opened a window read as a control for the connection.

- `#connBtn` is a `<div>`, out of the Tab order, with no hover square; its
  tooltip card (`#barTip`) still names who and the state on a mouse's hover,
  and its words stay its `aria-label`.
- **Settings opens the window where it was left**: at the topic last
  shown in this page, Session info's included, and after a reload at the
  settings topic remembered (`topicSettings`, as before; each view's last
  topic is still kept as this browser's), and **at Details while a notice
  is unread**, the ringed dot, so the notice is seen at once (`barOpensAt`).

## 2. The signal

Beside the dot and the name, four bars say how the connection is, from the
same rating as Statistics' Connection row (`connectionRating`,
`docs/design/2026-11-11-quiet-connection-and-rating.md`), by
`connectionSignal` in `store.mjs`:

| Rating | Bars | Colour |
|---|---|---|
| Local, Excellent | 4 | `--ok` |
| Good | 3 | `--ok` |
| Fair | 2 | `--warn` |
| Poor, Bad | 1 | `--danger` |
| Not answering | 0 | `--danger` |
| Not measured yet | 0 | none: the empty bars alone |

The bars not lit are the text's colour faint; Not answering draws all four faint in `--danger`, apart from Not measured yet. The colours are marks, held
to 3:1 on every tint of the bar by the tint test, which already holds
`--ok`, `--warn` and `--danger`. The signal is `role="img"`, named by the
rating's words (`Connection: Good (45 ms)`), and the bar's tooltip card
says the rating after the state. It is drawn on the page's half-second
tick and when the connection goes quiet or is heard again; a new session
starts at Not measured yet.

### The signal is the bar's one mark (the maintainer's ask of 2026-11-12, later)

The dot beside the signal said a related thing in another colour (a green
dot by amber bars on the maintainer's phone), so the signal took its place:
`#dot` is the signal.

- **Connected**: the bars as the table above says.
- **Busy** (reconnecting, signing in after the handover, resizing): the
  four sweep in `--warn` one after another, a phone searching for its
  network, where the dot turned amber and pulsed; under reduced motion they
  stand in `--warn`, still.
- **A notice unread** is a badge on the bar's **Settings** button, not on
  the signal, since Settings is what opens the window, at Details, where
  the notice is listed in Activity: Logs is the raw record, a notice one
  line among hundreds there. The badge is a dot in `--warn` at the icon's
  corner, and Settings is named `Settings, with news` meanwhile.
- On a lying bar off a touch screen it reads `▂▄▆█ user@host`; on a column
  and a phone the signal alone.

### Smoothed, so it does not flicker

A round trip rated on its own flickers on a link near a bound (a phone's
near 80 ms between Good and Fair). So (`signalStep` in `store.mjs`):

- **The round trip is smoothed** as TCP smooths it, RFC 6298 2.3's SRTT
  with α = 1/8: each fresh report moves the smoothed value an eighth of the
  way (the first is taken as it is), so one spike barely moves it and a
  real change shows within a few seconds.
- **Levels change with hysteresis**: down as soon as the smoothed value is
  15 % past the level's bound (`SIGNAL_MARGIN`), to the level it is now
  in; up only once it has been 15 % inside a better level for 5 s
  (`SIGNAL_RISE_MS`), so bad news shows at once and good news is
  confirmed, and a value on a bound cannot flap.
- **Not answering stays instant**: it is the quiet watch's, not the
  average's.
- Statistics' Connection row shows the same level and the smoothed value,
  so the bar and Statistics agree; Monitor's chart keeps the raw reports,
  where the jitter is worth seeing. A new session starts with nothing
  smoothed.

### Its changes ease

Each bar's colour fades over `--slide` (320 ms), one after another 40 ms
apart: filling from the bottom up, emptying from the top down (the
signal's `data-dir`), the colour changing with it. Nothing moves under
reduced motion.

### Four bars

Four, as a phone's signal, read at a glance; five at 13 px are bars too
thin to tell apart, and the finer rating is Statistics', a click away.

## 3. The rating's colour in Statistics

The Connection row's value is in its rating's colour: Local, Excellent and
Good in `--ok-text`, Fair in `--warn-text`, Poor, Bad and Not answering in
`--danger`. `--ok-text` is new: `--ok` is a mark's colour, held to 3:1, and
text needs 4.5:1, so each theme gets a green held to 4.5:1 on `--field`,
`--card` and `--menu`, as `--warn-text` is, its hue `--ok`'s. The row's
`[warn]` in the lines sent to the proxy's journal is unchanged (Poor, Bad,
Not answering).

## 4. A row that shows a fact takes no hand

`.prow` drew the hand cursor on every row, made for rows a click toggles.
A row with no control in it, such as a fact a session signed in with
(Decoder · Software · Set when you connect), now takes the default arrow:
`.prow` has the hand only where it holds an input or a button
(`.prow:is(label, :has(input, button, select))`), replacing the two
rules that set the arrow back for About's and Sound's rows.

## Checks

- `make test_js`: `connectionSignal`'s every level; the bar's signal drawn
  from a reported round trip, quiet and unmeasured; `#connBtn` not a
  button and nothing opened by a click on it; Settings opening where the
  window was left and at Details with a notice unread; the Connection
  row's tone; `--ok-text`'s contrast in every theme; a fact row with the
  default cursor.
- In headless Chrome against testhost: the bar's signal, the coloured
  rating, and the arrow over a fact.
