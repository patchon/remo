# Settings: what is reachable during a session

Asked for by the maintainer 2026-10-25: a sweep to make sure every setting that
takes effect during a live session can be changed during the session, not only
before Connect or from Preferences. The prompt was that **Bundle several files
into one** changes how the next copy arrives, yet today it lives only in
Preferences, so a person in a session cannot reach it.

This doc is the rule and the inventory, written before the work, as
`CLAUDE.md` asks ("Write the rule before running work measured against it"). It
classifies every setting, says where each must be reachable, and names the gaps.
It does not change code; the fixes follow in their own commits, each against the
row it closes here.

## The rule

A setting falls into one of three kinds:

- **Server, fixed at login.** It names a channel or is carried only in the
  login, so changing it needs a reconnect. It belongs on the connect card and in
  the connection editor, and must not pretend to change mid-session.
- **Server, changeable mid-session.** Core carries it after login (MS-RDPEDISP
  for size and scale; `set_clipboard_direction`, `set_clipboard_controls`). It
  belongs on the card for the next connection **and** must be reachable during
  the session from the session bar, without opening Preferences and without a
  reconnect.
- **This browser.** A `remo.prefs` value, not a property of the server. It
  belongs in Preferences; it also belongs on the bar when it changes what the
  person sees or does *during* a session (Appearance, Swap Alt and Meta), and may
  stay in Preferences alone when it governs the bar's own behaviour or only the
  next session.

The rule this sweep enforces: **a setting that takes effect mid-session is
reachable from the session bar's popovers during the session.** The card and
Preferences stay the place to set defaults; the bar is the place to change what
is running.

## Inventory

### Server settings (on the card and in the connection editor)

| Setting | Stored as | Kind | In-session home | Status |
|---|---|---|---|---|
| Connect to (host, port, user) | `host`, `port`, `user` | fixed at login | — | correct: card only |
| Domain | `domain` | fixed at login | — | correct: card only |
| Open: the whole desktop or one program, its name and what to start it with | `openProgram`, `programName`, `programArguments` | fixed at login (it names a channel, and the program is asked for as the session starts) | — | correct: card only; the session window's Connection shows it as a fact (2026-12-28, `docs/design/2026-12-28-one-program-in-the-tab.md`) |
| Play remote audio | `audio` | fixed at login (names `rdpsnd`) | Mute and the volume on the bar's speaker, which a session without sound does not have; the session window's Sound says where to turn it on for the next sign-in, with no switch (2026-11-08) | correct |
| Volume | `volume` | **mid-session** (client-side gain; the server keeps sending full-scale PCM) | bar audio popover (the speaker) | exposed |
| Remember the volume | `rememberSound` | applied at go-live (the bar's Mute and volume change playback after, and write `startMuted` and `volume`); Start muted until 2026-11-10 | — | correct: card only |
| Keep sound whole on a shaky connection | `soundWhole` | **mid-session** (read at each block of sound, `soundPlan`) | session window, Sound, its Playback group, while the session has sound (2026-12-03, `docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md`) | exposed |
| Desktop size (on a touch screen with Fit with more space, added 2026-12-08 and one choice since 2026-12-09, `docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md`, 7 and 8) | `display` | **mid-session** (`request_desktop_size`) | session window, Display | exposed |
| Use full resolution | `density` | **mid-session** (MS-RDPEDISP carries scale; on a touch screen it also lets the desktop's density follow a zoom, `docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md`) | session window, Display | exposed |
| Share clipboard (on/off) | `clipboard` | fixed at login (names `cliprdr`) | Paused is the mid-session form, on the bar's Share clipboard switch | correct |
| Direction | `clipboardDirection` | **mid-session** (`set_clipboard_direction`) | bar clipboard popover | exposed |
| Control characters | `clipboardControls` | **mid-session** (`set_clipboard_controls`) | bar clipboard popover | exposed |
| Largest text | `clipboardLimit` | **mid-session** (`set_clipboard_text_limit`) | session window's Clipboard | exposed |
| Sync automatically | `clipboardAuto` | fixed at login (settled once at Connect, `clipboardConnect`) | — | correct: card only; the session window's Clipboard shows it as a fact (2026-12-07) |

| Share camera | `shareCamera` | **mid-session** (`add_camera`, `remove_camera`; the camera is offered at each sign-in while it is on) | session window's Devices, and the card's window's before connecting (2026-12-04, `docs/design/2026-12-03-camera-microphone-and-usb.md`, 11) | exposed |
| Share microphone | `shareMicrophone` | **mid-session** (its sound in place of silence; shared from go-live while it is on) | session window's Devices, and the card's window's before connecting | exposed |
| Print to this computer | `sharePrinter` | **mid-session** (`share_printer`, `unshare_printer`; put on the remote desktop at each sign-in while it is on) | session window's Devices, and the card's window's before connecting (2026-12-28, `docs/design/2026-12-27-printing-to-this-computer.md`, 4) | exposed |
| Which camera and microphone | `cameraDevice`, `microphoneDevice` | **mid-session** (the one shared changes with the choice) | session window's Devices, under each switch; a session's alone, since a browser names its devices only once it may use them | exposed |

Not a setting, and so no row: the USB devices shared
(`docs/design/2026-12-03-camera-microphone-and-usb.md`, 10 and 11) and the folder shared
(`docs/design/2026-12-28-a-folder-of-this-computers.md`, 4). Nothing of them is stored; they are a
session's own, picked in the browser's chooser in the session window's Devices, whose USB and Folder
groups' chips say `This session` and which the card's window does not show.

### This-browser settings (`remo.prefs`)

| Setting | Stored as | Kind | In-session home | Status |
|---|---|---|---|---|
| Theme / Appearance | `theme` | browser, affects the view now | session window, Appearance | exposed |
| Swap Alt and Meta | `swapAltMeta` | browser, affects keys now | session window, Keyboard | exposed |
| Pinch to make the desktop smaller (a touch screen's, added 2026-12-08, `docs/design/2026-10-20-phone-step-3.md`, A view made smaller) | `pinchSmaller` | browser, read at each pinch | session window, Display, on a touch screen | exposed |
| Sharper shrinking (a computer's, added 2026-12-14, `docs/design/2026-12-14-more-space-on-a-computer.md`, 8) | `sharpShrink` | browser, affects the picture now | session window, Display, on a computer | exposed |
| Correct the § and < keys (added 2026-11-05, macOS alone, `docs/design/2026-11-05-mac-iso-keys.md`) | `fixIsoKeys` | browser, affects keys now | session window, Keyboard | exposed |
| Session bar edge and place | `barEdge`, `barAlong` | browser, affects the bar now | drag the bar | exposed |
| Use all screens' tab mode | `allScreensTab` | browser, read only at Connect | — | correct: Preferences only |
| Bundle several files into one | `filesBundle` | **mid-session** (read per copy in `filePrefs`) | bar clipboard popover, Files | exposed |
| Archive format (zip or tar) | `filesArchive` | **mid-session** (read per copy in `filePrefs`) | bar clipboard popover, Files | exposed |
| Clear files once saved or dragged out | `filesClearAfter` | **mid-session** (read at save and at drag-out) | bar clipboard popover, Files | exposed |
| Reconnect automatically | `reconnect` | the connection's (the Island), affects the next drop | session window, Connection | exposed |
| Typing, how keys are sent | `typing` | **mid-session** (read at each key; Steady typing's switch from 2026-10-28, `docs/design/2026-10-28-steady-typing.md`, four modes since 2026-11-04, `docs/design/2026-11-04-typing-modes.md`, whole key presses unless the connection says another since 2026-12-07) | session window, Keyboard | exposed |
| What shows where the bar hides (tab, line or none) | `barMark` (was `barLine`) | browser, bar behaviour | session window, Appearance | exposed |
| The tab's size (Normal or Small, added 2026-10-29) | `barTabSize` | browser, bar behaviour | session window, Appearance | exposed |
| Number of bar hints | `barHints` | browser, bar behaviour | Preferences only | correct: Preferences only |
| Hide the session bar (was Keep the session bar on screen, 2026-10-29) | `barHide` (was `barKeep`, the other way round) | browser, bar behaviour | session window, Appearance; the bar's pin | exposed |
| Ask before disconnecting | `askDisconnect` | browser, bar behaviour | session window, Connection (Appearance until 2026-10-29) | exposed |
| Decoder (Software or Hardware, added 2026-10-30, `docs/design/2026-10-30-decoder-setting.md`) | `decoder` | browser, read at each Connect | — | correct: window only |
| Show the clipboard button: for files, for every copy, or always (Clipboard settings on the bar until 2026-10-29) | `barClipboard` | browser, bar behaviour (added 2026-10-28) | session window, Appearance | exposed |
| Visualizer: Glow, Bars, Wave, Mountains or None (added 2026-11-10, `docs/design/2026-11-10-sound-and-pointer-numbers.md`, 8) | `soundVisual` | browser, affects the view now | session window, Sound | exposed |
| The visualizer's preset, one a visualizer (added 2026-11-10, the same design) | `soundPresets` | browser, affects the view now | session window, Sound | exposed |
| The session window's last topics (added 2026-11-10, the same design) | `topicSettings`, `topicSession` | browser, window behaviour | the window remembers them itself | correct: no control |
| Show who you are connected as (added 2026-11-12, `docs/design/2026-11-12-bar-name-and-marks.md`) | `barWho` | browser, bar behaviour | session window, Appearance | exposed |
| Order of the buttons (added 2026-11-14, `docs/design/2026-11-14-bar-order-and-a-window-that-floats.md`, The bar's order) | `barOrder` | browser, bar behaviour | drag a control along the bar, or Alt and an arrow; Reset in the session window, Appearance | exposed |

## The gaps

**The three file settings.** `filesBundle`, `filesArchive` and `filesClearAfter`
are read fresh each time a copy is brought (`bringRows(files, filePrefs())`) or a
row is saved or dragged out (`if (prefs.filesClearAfter) rowLeaves(index)`), so
each takes effect on the next copy within the running session, yet all three
live only in the Files section of Preferences (`#prefsDialog`). A person copying
files during a session cannot change how the next copy bundles, archives or
clears without leaving the session view.

Their home during a session is the clipboard popover (`#clipboardMenu`), which
already owns the file rows (`#barRemoteClipBox`, Save, Bring here, the cross).
The three switches read from and write to the same `remo.prefs` values the
Preferences rows do; the hidden control stays the one home of each value
(`controlsSwitches`'s pattern), so the two places never disagree. They show in
the popover when the session shares the clipboard and files can move; for a
session with no clipboard channel they are hidden, as the direction choices are.

**Reconnect automatically (open question 1).** It is a browser pref that changes
what happens when *this* session's connection drops, so it is arguably
session-relevant. But it governs behaviour the person does not watch and cannot
usefully flip mid-drop, and putting it on the bar risks reading as a per-session
toggle it is not. Proposed: leave it in Preferences. The maintainer decides.

**Bar-behaviour prefs.** `barMark`, `barHints`, `barKeep` (now `barHide`), `askDisconnect` change
how the bar itself behaves, not the session's content, and are set-and-forget.
Proposed: they stay in Preferences. No gap.

## What the fix looks like (next commits, not this doc)

1. Add a Files group to the clipboard popover (`#clipboardMenu`) with the three
   switches, driven by the same handlers and hidden selects as the Preferences
   rows, shown only while the session shares the clipboard and files can move.
   One row component for the Preferences copy and the popover copy, so a later
   change to a switch lands in both (this is the "one row component" item already
   open in `todo.md` under "Preference rows").
2. A guard in `static/input.test.mjs` that fails if a setting marked
   **mid-session** in this doc's inventory has no control inside the session bar,
   so the rule is kept as the UI grows.

## As built (2026-10-25)

1. The clipboard popover ends with a Files group after `#barClipboardBox`: a
   heading (`#barFilesSettingsHead`) and a box (`#barFilesSettingsBox`) of
   Preferences' three rows under `barFiles` ids, the menu's own children as
   Display's groups are. A first build wrapped them in one element, which a
   screenshot in Chrome showed wrong: the heading was the wrapper's first
   child, so the rule for a menu's first heading took its space above, and the
   wrapper did not fade as headings and boxes do. One
   function, `fileSettings(base)`, wires either copy and draws it from the
   prefs, the one stored value, as Swap Alt and Meta's two switches mirror
   theirs; a change in either copy is stored and drawn in both. Each copy has a
   hidden select of its own behind its Archive format choices, since
   `choiceList` draws one list from one select. The rows' markup is still
   written in both places, and a test holds the two to the same markup under
   their ids, so a change to one's words fails until the other has it. The group
   is shown under Control characters' rule (`clipboardControlsShown`: the
   channel open, not paused, and a direction that lets things come here), since
   all three settle what comes here.

2. `settingsOnTheBar` in `static/input.test.mjs` reads this file's inventory
   (`SETTINGS_DOC`): every row whose Kind is **mid-session** names its stored
   keys, each needs its control in `SESSION_CONTROLS` and that control inside
   `<header id="session">`, and the row's Status must say `exposed`; a control
   listed for a key the inventory no longer marks fails too. Run against the
   tree before item 1 it named the three file settings and nothing else. A new
   setting that takes effect mid-session therefore goes into the inventory with
   its bar control in the same change. Under deno, `make test_js` lets the test
   read `docs/design` for it.

Both open questions below were built with their proposed answers; the
maintainer may still choose otherwise.

## Open questions

1. Does Reconnect automatically belong on the bar, or stay in Preferences
   (proposed: stay)?
2. Should the session's Files controls be a labelled group inside the clipboard
   popover, or a small separate popover like Display, given the clipboard
   popover is already the tallest? (proposed: a group inside it, since the file
   rows it governs live there.)
