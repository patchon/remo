# Design: overhauling the connect card and the settings

Date: 2026-10-17
Status: variation 5 chosen and built on 2026-10-18 (see "Decision"); the
remaining open decisions are taken there, provisionally.
Scope: the connect card, the saved-connections dialog and the session bar's
options menu in `static/index.html`. Five static mockups in
`docs/design/2026-10-17-login-settings-mockups/`, each one self-contained HTML
(open it in a browser; `?theme=dark`, `?theme=light` or `?theme=auto`), with a
light and a dark screenshot beside it.

The maintainer asked for a full overhaul of the login and settings pages, as
five mockup variations, with no behaviour. Every mockup carries every control the
page has today; grouping and wording change, the meaning of the warnings does
not. Nothing in `static/`, `store.mjs` or the wasm changes until one is chosen.

## What the page has today

From `static/index.html` and `store.mjs`, and `docs/design/2026-09-22-web-client-ui.md`:

- **Connect card** (428 px): header (`remo`, `web client`, the appearance
  menu: Light, Dark, Auto); Connection (`<select>` of saved entries and the `⋯`
  button that opens the dialog); Host, Port; User; Password (`never saved`); an
  **Options** disclosure; Connect; and the status line under the card, where the
  secure-origin refusal appears.
- **Options** holds eleven controls in one column: Display (`1024 × 768`,
  `1280 × 800`, `1440 × 900`, `1920 × 1080`, `Fit to browser window`,
  `Two monitors in this window`, `Use all screens`, each fixed size read as
  "Looks like …" on a high-DPI display), Domain, Forward audio, Match display
  density, Share clipboard (with its hint), Direction, Control characters (with
  its hint, shown only while sharing toward this computer), Automatic (Chrome),
  Swap Alt/Meta, and Use all screens: this window fullscreen too.
- **Saved-connections dialog**: a list (name, `host:port · user · display`, edit,
  delete), New connection, the storage note; and a form (Name, Host, Port, User,
  Domain, Display, Forward audio, Match display density, Share clipboard,
  Direction, Control characters, Automatic (Chrome), the note, Cancel, Save).
- **Session bar** (44 px): dot, `user@host`, the status line (and its standing
  lines), Size, the audio marker, the clipboard marker (`clipboard ⇄`, `, controls
  kept`), the backlog warning, the options menu (Swap Alt/Meta, Match display
  density, Mute, Clipboard direction, Control characters), the appearance menu,
  Disconnect.
- **Stored**: `remo.connections` holds `{id, name, host, port, user, domain,
  display, audio, density, clipboard, clipboardDirection, clipboardAuto,
  clipboardControls}`; `remo.prefs` holds theme, Swap Alt/Meta,
  `allScreensTab` and `lastUsed`. No password, ever: no mockup has a "save
  password" control.

## What is wrong with it (observations)

1. **Three scopes in one list.** Options mixes settings saved with the
   connection (Display, Domain, audio, density, the clipboard four), settings of
   this browser (Swap Alt/Meta, Use all screens' tab) and one that is neither
   until saved. The only cue is a muted hint per row ("saved with the
   connection", "this browser, every connection").
2. **Two editors of one record.** The card's Options and the dialog's form edit
   the same fields with different layouts, different hints and no visible link:
   a change on the card is what Connect asks for, a change in the dialog is what
   is saved, and nothing says which is which.
3. **Three copies of the same controls.** Card, dialog and session menu each have
   their own markup for density, direction and control characters (`barDensity`,
   `connDensity`, `density`, and so on); the wording drifts between them
   ("sharper on high-DPI screens" against "ask for the desktop in this display's
   own pixels").
4. **The `keep` warning reads as a hint.** The control-character hint is a muted
   paragraph of the same weight as every other hint, although it is the one place
   the page tells the user a server may run commands through a paste.
5. **Opening Options doubles the card's height**, and with sharing on it is the
   tallest thing on the page: a daily user who changes nothing still scrolls past
   it on a small window.
6. **A select does not scale.** The Connection `<select>` is fine for four
   entries; at twenty it is a long native menu with no filter and no detail.
7. **Appearance is an icon menu**, the only setting not in Options or the dialog.
8. **Focus rings under 3:1** in light mode (the 2026-10-17 browser inventory,
   `docs/audit/2026-10-17-inventory-browser.md`).

## The five variations

All five keep Harbor's tokens (`--bg`, `--card`, `--accent`, …) and the
dark/light/auto mechanism; they differ in structure. Each file shows the connect
screen, the settings (saved connections, per-connection options, this-browser
preferences) and the session bar with its options open. Labels are associated
with their inputs, focus is a visible ring, switches show their state by the
knob's side and by an ON/OFF label (5 by the knob alone), and the `keep`
warning is a bordered block with an icon and a bold lead word, never colour
alone.

### 1. Quiet card

`1-quiet-card.html` · ![light](2026-10-17-login-settings-mockups/1-quiet-card-light.png) · [dark](2026-10-17-login-settings-mockups/1-quiet-card-dark.png)

- **Idea**: today's card, tidied. Four fields and Connect; Options opens to four
  named groups (Account, Display and audio, Clipboard, This browser), each
  closed by default with a one-line summary of what is inside.
- **Changes**: saved connections as chips with `+N more`; groups with
  summaries; the dialog's editor uses the same groups; This browser and
  Appearance move into the dialog's list view; the `keep` warning is a block.
- **Keeps**: the card, the `⋯` dialog with its two views, the session menu's
  contents (sectioned).
- **Trade-offs**: cheapest to build; still two editors of one record; chips stop
  helping past about eight entries.

### 2. Settings sheet

`2-settings-sheet.html` · ![light](2026-10-17-login-settings-mockups/2-settings-sheet-light.png) · [dark](2026-10-17-login-settings-mockups/2-settings-sheet-dark.png)

- **Idea**: the card only connects. One **sheet** holds every setting, and it is
  the same sheet before a session (beside the card), in the dialog (Edit opens it
  for that entry) and during a session (docked over the desktop from the bar's
  gear), with the rows a session cannot change locked and saying why
  ("fixed at login · a change is a reconnect").
- **Changes**: Options becomes one line on the card naming what Connect will ask
  for; the dialog shrinks to a list; the session menu becomes the sheet; the
  appearance button moves into the sheet; one "Save to desk-01" button says
  where a change goes.
- **Keeps**: Size in the bar (it names the running size, a status); every
  control's wording.
- **Trade-offs**: one editor and one copy of each control (observations 2 and 3
  go away); the sheet is tall, so it scrolls during a session; locked rows need
  care so a user does not think a reconnect happens silently.

### 3. Tabs

`3-tabs.html` · ![light](2026-10-17-login-settings-mockups/3-tabs-light.png) · [dark](2026-10-17-login-settings-mockups/3-tabs-dark.png)

- **Idea**: the card gets four tabs (Connection, Display, Clipboard, This
  browser), with a dot on a tab whose settings differ from the defaults, and a
  summary of what Connect will ask for above Connect on every tab. The dialog
  becomes a list beside an editor with the same tabs.
- **Changes**: no disclosure; the card keeps a fixed height; the session menu
  has the same tabs less Connection.
- **Keeps**: the dialog as the place a record is saved.
- **Trade-offs**: fixed height and clear scopes; tabs hide settings, so the
  summary line and the dots carry the weight; a tablist needs arrow-key handling
  (WAI-ARIA tabs pattern) the page does not have yet.

### 4. Manager

`4-manager.html` (no screenshot was taken of this one)

- **Idea**: the page **is** the connection manager. Saved connections on the
  left with a filter (`/`), last used first, badges for display, audio and
  clipboard (`⇄ kept` in the warning colour); every setting of the chosen one
  visible on the right in three columns; Connect (`Enter`), Save (`Ctrl+S`),
  Revert, Duplicate, Delete. No card and no dialog.
- **Changes**: the biggest: one screen replaces card and dialog; unsaved changes
  are named in the footer; the session menu becomes a two-column panel with its
  own "Save to desk-01".
- **Keeps**: every control, all visible at once; the status line in the footer.
- **Trade-offs**: fastest for a daily user with many servers; scales to twenty
  and more; dense for a first-time user and too wide for a phone (it needs a
  single-column fallback). The shortcuts exist only before a session, so they
  take nothing from the remote desktop.

### 5. Preference rows

`5-preference-rows.html` · ![light](2026-10-17-login-settings-mockups/5-preference-rows-light.png) · [dark](2026-10-17-login-settings-mockups/5-preference-rows-dark.png)

- **Idea**: GNOME (libadwaita) boxed lists. Every setting is a row with its
  title and subtitle on the left and its control on the right; entry rows carry
  their label inside; settings are a Preferences window with a page per saved
  connection and one for This browser.
- **Changes**: the connect screen is three short groups (Saved, the chosen
  connection, an Options row with a summary); Delete is a row of its own; the
  session popover holds Size as well, which leaves the bar the session's name,
  status and markers.
- **Keeps**: the scopes, now as pages; every control's wording.
- **Trade-offs**: familiar on a GNOME desktop and calm to read; rows
  are tall, so a full page scrolls; it reads less like a web page on other
  platforms; moving Size changes a behaviour CLAUDE.md describes in detail.

Considered and left out: a **wizard** (host, then account, then options, then a
summary). It suits a first connection and slows every later one, which is the
common case for this client.

## Comparison

Scores 1 (poor) to 5 (good); cost is against today's page structure (5 = least
work).

| | 1 Quiet card | 2 Settings sheet | 3 Tabs | 4 Manager | 5 Preference rows |
|---|---|---|---|---|---|
| Clarity for a first-time user | 4 | 4 | 4 | 2 | 4 |
| Speed for a daily user | 3 | 4 | 3 | 5 | 3 |
| Scaling to 20 saved connections | 2 | 3 | 4 | 5 | 4 |
| Mid-session settings | 3 | 5 | 4 | 4 | 4 |
| Accessibility (as drawn) | 4 | 4 | 3 | 4 | 4 |
| Implementation cost | 5 | 3 | 3 | 2 | 2 |

Notes: 3 scores lower on accessibility until the tablist keyboard pattern is
built; 4 and 5 score lower on cost because they replace the card and the dialog
rather than reshape them; 2 scores best mid-session because the session sees the
very controls the card does, locked where login fixed them.

## Recommendation

**Variation 2, the settings sheet, with variation 1's group summaries in its
section headers and variation 4's filterable list once the saved connections
pass about eight.** It is the only one that removes observations 2 and 3 at the
root: one editor of a record, one copy of each control, one place a change is
saved, and the same rows before and during a session. That also shrinks the page
script, since three hand-kept sets of elements (`density`/`connDensity`/
`barDensity` and their siblings) become one. The card stays as quiet as today's
with Options closed, and the cost is moderate: the controls exist, the work is in
moving them into one component and giving it the three placements.

## Open decisions for the maintainer

1. Which variation, or which mix (the recommendation is 2, with 1's summaries
   and 4's list)?
2. May a change made during a session be saved to the entry (2, 4 and 5 show a
   "Save to desk-01")? Today a mid-session direction or mode is not written back.
3. Does Appearance move out of its icon menu into the settings (1, 2, 4, 5)?
4. Saved connections as chips (1, 2), a list (3, 4, 5) or today's select?
5. Does Size stay in the bar (1 to 4) or move into the options (5)?
6. Should every switch carry an ON/OFF label, as 1 to 3 draw them, or is the
   knob's side enough (5)?
7. Locked rows during a session (2): show them dimmed with the reason, or leave
   them out and let the markers say it, as today?
8. Should the `keep` warning stay a block whenever `keep` is chosen, in every
   placement, as all five draw it?

## Decision (2026-10-18)

The maintainer chose **variation 5, preference rows**, and asked for it built
with the details worked out afterwards. The first build takes the open
decisions as follows, each one to revisit at the desk:

1. Variation 5.
2. A change made during a session is still not saved to the entry: the
   session options have no Save. Unchanged from today.
3. Appearance moves into the settings: a Style row in Preferences' This
   browser page and in the session options. The icon menus are gone.
4. A list: the card's Saved list shows the first four entries (the chosen one
   always among them, `savedShortlist`), a row for the rest, and New
   connection. No filter yet; Preferences lists every entry.
5. **Size stays in the bar**, departing from the mockup: it names the size the
   session is running, a status as much as a setting, and moving it is a
   behaviour change of its own (CLAUDE.md, "Size and density").
6. The knob's side and the fill say a switch's state, as GNOME's does; the
   ON/OFF word is gone.
7. Locked rows: as today, dimmed with the reason (density, Mute) where a row
   already did so; no new locked rows.
8. Yes: `keep`'s cost is a warning block under every copy of the select
   (`showControlsHint`), observation 4.

Where the build departs from the mockup otherwise:

- **The card's Options row expands in place** (an expander row, as the
  mockup's caption says) rather than opening Preferences. The card's settings
  stay what Connect asks for and are never saved, so observation 2 remains:
  the card and a connection's page in Preferences still edit the same fields.
  Preferences is the one place an entry is written.
- Preferences is the old dialog rebuilt as two panes: the list of saved
  connections and This browser on the left, the chosen page on the right,
  stacked on a narrow window. A connection's page has Cancel and Save in its
  header and Delete as a row; This browser's page applies at once and closes
  with a button that reads Save since 2026-10-18 (it was Done): the maintainer
  wanted the header's button to stay put across the cross-fade to a
  connection's page, whose Save is in the same place. Nothing waits for it.
- Observation 3 remains: card, Preferences and session options still have
  their own markup for density, direction and control characters, now in one
  row style.

## Revision at the desk (2026-10-18)

The first build was deployed to testhost and looked at by the maintainer, who
kept the preference rows and the grouping of a connection's page in
Preferences, and changed the card:

- **The card's Options open a sheet** rather than expanding in place. Expanded,
  the card was one tall box of eleven rows with Connect below all of them. Of
  three layouts offered (Connect above options that open below it as groups; a
  sheet; two columns on a wide window), the maintainer chose the sheet. The
  card keeps the Saved list, the connection (Host and Port, User and Domain,
  Password) and the Options row naming what Connect will ask for (its
  `optionsSummary`), then Connect.
- **The sheet is a connection's page without its Connection group**: Display
  and audio, and Clipboard, in the same rows, groups and headings as in
  Preferences, under a header saying they are for this Connect, with Done
  alone, then a Login group with the Domain: the first build put Domain on
  the card beside User, where a connection's page has it, and the maintainer's
  second look (2026-10-18) took it off the card, which is Host and Port, User,
  Password and Options.
- **Done only, no Save** (the maintainer's choice): the card and its sheet are
  still never saved, and Preferences is still the one place an entry is
  written. A "Save to connection" button from the sheet was offered and left
  for a decision of its own.
- Unchanged: Size in the bar, the session options, Preferences.
- From the same look: the Display select and the Options row drew a focus
  ring after a click (Chrome's `:focus-visible` on a select, and on the element
  a closing dialog hands the focus back to), so the rings are gated on the
  page's own record of the last input (CLAUDE.md, "Browser page"); and the
  browser's password manager is let fill User and Password, which the form's
  `autocomplete="off"` had stood in the way of in some browsers.

## Revision: the editor out of Preferences (2026-10-19)

The maintainer's next look found Preferences hard to read: one dialog held two
unrelated things, the settings of this browser and the editing of saved
servers, behind one side list, and a connection's Cancel and Save looked dead.
Save stored the entry and drew the same page again; Cancel put the stored
values back and stayed. Of three shapes offered (a dialog of its own opened
from the card; a Connections dialog of list and editor beside a Preferences of
this browser; one Preferences dialog that drills down), the maintainer chose
the first.

- **Preferences is This browser alone**: one page, no side list, the same
  groups (Keyboard, Appearance, Use all screens), opened by the card's
  Preferences button. Its switches still take effect at once, so it closes
  with **Done**, as the Options sheet does: the reason it read Save, a header
  button that stayed put across the cross-fade to a connection's page, went
  with the cross-fade. A click on the backdrop or Esc closes it.
- **A connection is edited in a dialog of its own** (`#connDialog`), the page
  it had in Preferences: Connection, Display and audio, Clipboard, Delete for
  a stored entry, and the note. It is opened from the card: a pencil button at
  the right of each saved row edits that entry, and an **Add** button beside
  the Saved heading opens it empty, or with what the card holds when the card
  shows a connection that is not saved, so typing a host and pressing Add
  keeps it. Add rather than New, since the Saved list's last row, New
  connection, keeps its meaning: it empties the card for a host that is not
  saved. The Saved group shows its heading and Add even with nothing saved, so
  the first entry is made from the card.
- **Every way out of the editor returns to the card.** Save stores the entry,
  closes the dialog, shows the entry on the card and puts the focus on its
  Saved row; Cancel and Esc close it with nothing written and the focus back on
  the button that opened it; Delete removes the entry, closes it, and puts the
  focus on the next saved row, else on Add. A click on the backdrop does not
  close the editor, since that would throw away what was typed.
- **No page turns are left**, so the view transition between Preferences'
  pages and its style go; the dialogs keep their opening and closing motion.
- A saved row's title (its tooltip) is the entry's longer line,
  `connectionLabel`, which Preferences' side list showed.

### A header stuck to the top keeps its margin

Every page header (`.panehead`: the editor's, Preferences', the Options
sheet's) is sticky in a scroll container padded by `--inset`. It was stuck at
`top: calc(-1 * var(--inset))`, flush with the container's edge, and the rows
scrolled up against its bottom. Measured with a probe (a container padded by
20 px, scrolled) in Firefox 158 and Chromium 156, 2026-10-19: a sticky box's
`top` is taken from the container's padding edge, so `top: -inset` sits at 0
from the edge and `top: 0` at 20 px, the inset; but at `top: 0` the rows
scroll up through the inset above the header. So the header sticks at `top:
0` and paints the card's colour over the inset above it and over a gap of
`--s-3` below it with two box shadows, `0 calc(-1 * var(--inset)) 0
var(--card)` and `0 var(--s-3) 0 var(--card)`, which take no room in the
layout: at rest the page is where it was, and scrolled, the header keeps the
inset above it and the rows stop a gap short of it.

## How the mockups were checked

Each file was rendered with headless Chrome at 1280 px wide, light and dark,
and every screenshot looked at for overflow, overlap and contrast. The boards are
taller than 900 px, so they were taken at 1280 × 2200 and trimmed to the
content rather than at the 1280 × 900 first intended, which would cut each session
board off. The PNGs are reduced to 192 colours to stay under 300 KB.
