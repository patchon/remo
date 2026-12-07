# One window for settings and the session, before connecting and in a session

Decided and built 2026-11-12, the maintainer's ask: one single pane for
settings and logs, the same window before a connection has ever been made
and inside a session. It replaces the morning's draft, which kept two
windows and merged their insides. What was built differs from the proposal
in two places, said where they are: the clipboard's switches keep their
name, and the steps were one change rather than three commits.

## Why

The page has two windows that look alike and are built twice:

- **The card's window**, opened by the gear on the card, is the card
  itself grown in place (`#winSide`, `#winHead`, `#winBody`, Done).
- **The session window**, opened from the session bar, is a popover. It
  has its own sidebar (`#sessSide`), title row and panes, in two views:
  - the dot and `user@host` open Details, Statistics, Monitor and Logs;
  - Settings opens the settings topics.

Measured in `static/index.html` on 2026-11-12:

- **Two frames.** 14 and 20 style rules; the narrow-window row layout is
  written twice, line for line. Two functions show a topic (`showPane`,
  `showSessionTopic`) and repeat the same steps.
- **Two sets of panes.** 10 and 12 sections. About, Logs and the clipboard's
  settings already exist once and move between them (`homeAbout`,
  `homeDetails`, `homeClipboard`).
- **Second copies of controls**, kept in step by hand both ways, though
  CLAUDE.md says a control exists once. The pairs are:
  - Desktop size, `display` and `sizeSelect`;
  - Use full resolution, `density` and `barDensity`;
  - Swap Alt and Meta, `swapAltMeta` and `barSwap`;
  - Correct the § and < keys, `fixIsoKeys` and `barFixIsoKeys`;
  - Typing, `typing` and `sessTyping`;
  - Reconnect automatically, `reconnectAuto` and `sessReconnect`;
  - Ask before disconnecting, `askDisconnectSwitch` and `sessAskDisconnect`;
  - Hide the session bar and the bar's rows, `barHideSwitch` and
    `sessBarHide`, with the `sess*` rows;
  - four help buttons.
- **Look changes made twice, or missed once.** Most recently: the robot's
  head went into one sidebar and not the other.
- **One thing, two names.** Sign-in before connecting, Connection in a
  session, for the same settings.
- **Two things, one name.** "Share clipboard" is the card's switch that
  names the clipboard at sign-in, and the session's switch that pauses it.

## The window

One window, its contents the same in both states:

```
Before connecting            In a session
┌──────────────┐             ┌──────────────┐
│ ☺ remo       │             │ ☺ remo       │
│ Saved        │             │ SETTINGS     │
│ SETTINGS     │             │  Display     │
│  Display     │             │  Sound       │
│  Sound       │             │  Clipboard   │
│  Clipboard   │             │  Keyboard    │
│  Keyboard    │             │  Connection  │
│  Connection  │             │  Appearance  │
│  Appearance  │             │ SESSION INFO │
│ Logs         │             │  Details     │
│ About        │             │  Statistics  │
└──────────────┘             │  Monitor     │
                             │  Logs        │
                             │ About        │
                             └──────────────┘
```

- **The settings topics are the same** in both states: the same topics in
  the same order, with the same rows. Saved stands above them before
  connecting; in a session **Session info** follows them (the maintainer's
  ask of 2026-11-12: the settings first, the group named Session info,
  written in sentence case as the page's headings are).
- **Session info** is everything the bar's `user@host` button opens today:
  Details, Statistics, Monitor and Logs.
- **Logs** is one list in both states. Before connecting it shows the
  page's lines and the last attempt's, as now; in a session, the session's.
- **The head and name** head the sidebar in both states.
- **The corner is remo's head and name alone**, the same on every topic
  and in both states (the maintainer's ask of 2026-11-12: the state and the
  connection there changed the corner as the topic changed). The session's
  state is Details' first line, whole (`Connected`, `Reconnecting, attempt
  2 of 8`, `The remote desktop is not answering`), by the state dot; the
  connection's colour dot, its picker, stands in Details' Connected as row
  before who you are connected as. The bar's dot shows the state at a
  glance, and each group's chip names the connection.
- **Keyboard** is left out on a touch screen, in both states, as now.

### How it opens

The contents are one thing. How the window opens is the state's, as now:

- **Before connecting**, from the gear on the card:
  - it grows out of the card and is a history entry, so a phone's back
    gesture closes it;
  - it moves by its title row and is centred again at each opening;
  - it has Done at its foot and hands the focus back to the gear.
- **In a session**, from the bar:
  - it is a popover, beside a column or under or over a row, as wide as the
    bar on a touch screen;
  - a grip's drag, Esc, its button again or a press outside closes it;
  - the desktop keeps the keyboard.
  - **The bar's two buttons open it at different topics.** `user@host`
    opens it at the last Session info topic (Details at first), and
    Settings at the last settings topic, each remembered as now
    (`topicSession`, `topicSettings`).
  - **Each button closes the window it opened.** The other button moves
    the open window to its own topic rather than closing it.
  - This keeps "one button, one thing" from the bar (the maintainer's of
    2026-10-28) while there is one window, every topic a click away.

The bar's small popovers stay as they are: they are quick actions at the
bar, not settings: the volume slider, the clipboard box, Keys and the
Disconnect question. **Pop out** pops Session info's topics into a window of
their own, as it pops the session view's today.

## Rows that do not apply in a state

Three kinds, each with one rule (the maintainer agreed the rules on
2026-11-12):

### A. Exists only in a session: hidden before connecting

There is nothing to show yet, and greyed controls would be noise:

- the Session info topics: Details, Statistics, Monitor;
- what is on the remote clipboard (`#barRemoteClipBox`);
- pausing the clipboard (Paused);
- this session's sound line and the visualizer (`#sessSoundRow`,
  `#soundVisBox`).

### B. Read when you connect: a fact in a session, not a control

The row keeps its title and shows its value in words, with one line, *Set
when you connect*, and no switch or list. What is in effect is seen,
nothing looks pressable, and the text is readable: no grey, and no tooltip
to hover for, which a phone has not. This is what the session's Sound does
for Play remote audio today, made the rule.

The value is the session's own, what it signed in with, which can differ
from the connection's stored setting. A change before the next Connect is
made in the card's window.

| Row | Topic | In a session reads |
|---|---|---|
| Play remote audio (`audio`) | Sound | On or Off |
| Share clipboard at sign-in (`shareClipboard`) | Clipboard | On or Off |
| Sync automatically (`clipboardAuto`) | Clipboard | On or Off, shown while the clipboard is shared: built 2026-12-07 as `#barAutoRow` in the session's Sharing box, what the session runs (Off once its grant ends), where the browser has automatic mode |
| Domain (`domain`) | Connection | the domain, or None |
| Decoder (`decoder`) | Display | Software or Hardware: the hint asked for |
| Full screen on both screens (`allScreensTab`) | Display | On or Off, in a Use all screens session alone, as now |

- **Desktop size** stays a live list in a session. Two monitors and Use
  all screens are listed only as the choice the session runs, since neither
  can be switched to (`layoutChoiceInSession`, as now).
- **Play remote audio off** still says, in Sound, where to turn it on for
  the next sign-in, as now.
- **The clipboard's two switches keep one name** (built so, against the
  proposal of a second name). The one read at sign-in shows before
  connecting alone and the session's, which pauses it, in a session alone,
  so the two are never on screen together, and in a session the switch
  means what it says: sharing now. A session that does not share says so
  in the session's own clipboard settings, as before.
- **What "Set when you connect" is.** It is the wording rules' one phrase
  with no full stop. The value and the line sit where a control's subtitle
  would, in the subtitle's type, which holds the text's contrast.

### C. Only before connecting: hidden in a session

- **Saved.** Choosing a connection fills the card, and there is no card in
  a session. The card's chips stay where they are.

### Everything else works in both states

- **Live in a session:** Use full resolution, Typing, Swap Alt and Meta,
  the § and < keys, the clipboard's direction, control characters and file
  settings, Reconnect automatically.
- **This browser's:** Ask before disconnecting, Remember the volume,
  Appearance, the visualizer's choice, Logs, About.
- **What a change means.** Before connecting, a change is the chosen
  connection's. In a session it acts on the session and is its
  connection's, as the scope chips already say. Paused stays the session's
  alone.

## Building it

On a branch, three steps, each its own commit. After each, `make check`
passes and the browser loop runs against testhost: both states at 1280 ×
800, 412 and 360 px wide, light and dark. CLAUDE.md is rewritten first (the
card's window, the session window, "One set of rows").

1. **One copy of each control.**
   - The second copies go. Use full resolution, Reconnect automatically and
     Typing, the three the card and a session share, act on the running
     session while the window is open in one and on the chosen connection
     otherwise: the card's own values are held while the window is the
     session's and drawn back when it closes (`holdCardControls`), a change
     stored for the card's chosen connection taking them on.
   - Desktop size keeps two lists in its one group, the fallback this doc
     allowed: before connecting the stored choice (`displayChoices`), in a
     session the size running, a pick sending the request (`sizeChoices`),
     each shown by its state. The clipboard likewise: the connection's
     settings before connecting, the session's own (Paused included) in a
     session, moved into the pane as before (`homeClipboard`).
   - Rows are marked `data-when="card"` or `data-when="session"` in the
     markup, and B rows `data-read="connect"`, with their fact rows beside
     them (`factDomain`, `factDecoder`, `factAllScreensTab`), which
     `drawFacts` fills with `connectFact`'s words. Play remote audio's fact
     is the session's sound line as before, and the clipboard's the
     session's own settings, which say whether it shares.
   - `oneWindowGuard` fails on a second `#win`, a second window's part
     (`sessSide`, `sessPane*`, …), a removed copy of a control, or any id
     twice in the page. `settingsOnTheBar`,
     `SESSION_CONTROLS` and the inventory of
     `docs/design/2026-10-25-settings-exposed-in-session.md`, which that
     test reads, point at the one control.
2. **One sidebar and one topic function.**
   - The two groups, Saved and Session info, show by state.
   - Sign-in becomes Connection.
   - `showTopic` replaces `showPane` and `showSessionTopic`.
   - The bar's two buttons open the window at their topics.
3. **One frame.** The sidebar, title row and pane area are one element,
   `#win`, moved into the card or into the bar's popover as it opens.
   - The two are never open together: a Connect closes the card's window
     first, and the card is hidden in a session. A guard holds it.
   - The style is written once against `#win`'s parts. Each state's
     differences go under `#win[data-mode]`: card mode's history entry,
     Done and drag, and bar mode's placement and width.

## What it costs, and the risk

- **The tests.** They name the deleted ids about 110 times, `sizeSelect`
  alone 34. Most move to the remaining id; the tests that held two copies in
  step go.
- **The narrow and touch layouts**, which the maintainer tuned on the
  phone. Each step is screenshotted there, and the maintainer's look on the
  phone is asked for after step 3: synthetic touch is no proof.
- **Pop out** with one window is checked on Windows and in Firefox, where
  the maintainer confirmed it before.
