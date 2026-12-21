# Design: the tab's screen as an ordinary window in "Use all screens"

Date: 2026-09-28
Status: **done**: built and checked at the desk on 2026-09-28 and 29
("Checked at the desk", its last part). Item 6 of
`docs/design/2026-09-25-browser-multi-monitor.md`, kept in a file of its own for its
size: "item 5", "spike 2", "spike 3", "decision 2" and "the Desk" below are that
document's. Its three checks ran on 2026-09-28 and are recorded here.
Superseded in part by item 7, `docs/design/2026-09-29-use-all-screens-follow.md`:
"Settled 1"'s layout that stays as sent at login (a larger monitor needing a
reconnect) became one that follows the tab's window (`desk.follow`). Superseded in
part on 2026-10-18 (variation 5 of
`docs/design/2026-10-17-login-settings-overhaul.md`): the switch moved from the card's
Options to Preferences > This browser ("The control"). The desktop client this text
compares the page with was removed on 2026-10-18: what it says of that
client is history and no longer applies, and the page's parts stand as built.
Scope: `static/` (the page, its helpers and tests), `remo-wasm` (`Desk::view_measured`),
docs; no change to `remo-core`.

The tab's screen as an ordinary window was decided by the maintainer on
2026-09-28 after spike 3, and designed in detail the same day, before
building, as item 5 was. It was revised the same day after a risk review and a
build review, and again once the maintainer had settled the questions it left
open ("Settled", below). In "Use all screens" on macOS the tab's screen is by
default an ordinary, maximised window, and only the other screen's companion
goes fullscreen. Elsewhere the default stays item 5's, the tab fullscreen too,
until a desk pass on that platform. Either way the other is a choice this
browser remembers (`remo.prefs`, beside Swap Alt/Meta). The reason is
Cmd+Tab: macOS brings back only a fullscreen window's own Space, so with the tab
fullscreen, Cmd+Tab back from an application on the tab's screen left that
screen on the other application, and the page can do nothing about it (spike
3). An ordinary window shares the desktop's Space with the other applications,
and Cmd+Tab back raised it with the rest of Chrome every time spike 3 tried,
with the other application an ordinary window on the tab's screen. Check 1
(below) found two other placements where one screen still stays behind, which
the page says rather than fixes. What it costs:
- The tab's monitor is the window's viewport: 1800x1043 CSS px on the laptop
  where fullscreen gave 1800x1130 (Chrome's tab strip and toolbar), measured.
- In an ordinary window Chrome keeps its reserved commands from the page, as it
  does for one monitor today: closing a tab or a window, new tabs and windows,
  restoring a tab, switching tabs, and quitting ("Keys", below). On macOS their
  keys are Cmd+W, Cmd+T, Cmd+N, Cmd+Shift+T and Cmd+Q, whose loss is small,
  since the remote would take them as rarely used Super chords. They also include
  Ctrl+Tab, Ctrl+Shift+Tab and Ctrl+PageUp/PageDown, whose loss is not: those are
  the remote's own tab switching, in a terminal or a browser. The tab loses them
  all; the companion, fullscreen, keeps them.
- Keyboard Lock, which needs fullscreen, is not there.
- The page cannot maximise its own window: `resizeTo` does nothing to a window
  the user opened (CSSOM View 4), and `maximize()` rejects outside an installed
  web application (Window Management 3.2.2). So it asks the user to.
- The layout is fixed at login (decision 2), and an ordinary window can be moved
  and resized. So a window changed mid-session shows its monitor scaled to fit,
  with its proportions kept, and a drag across the border then steps by however
  far the view moved ("The tab's window changed mid-session", below).
- Only macOS has been measured, so the window is the default there alone
  (settled 7). Off macOS it is the user's choice, unmeasured, and the reserved
  commands are whatever Chrome binds there.

Two rules shape everything below. **The fullscreen choice is item 5**: every path
it takes is item 5's code, and every item 5 test runs against it with its mode
stated and none of its assertions changed. It gains one thing, the bar's line for
a hidden companion ("Hidden windows", below), which no item 5 test reads. **The
window is the smallest change that works**: one new wasm method, no change to
core's code, and no new rule for the layout, which stays fixed at login
(decision 2). The method, `Desk.view_measured`, moves the tab's view on the
`Desk` when its window changes, and touches nothing the login sent.

## Settled by the maintainer on 2026-09-28

The questions this item left open,
each answered as below, and written into the text where it applies:
1. The tab's window moved, resized or changed inside mid-session, in the window
   mode: **stretch, keeping proportions**, not "view gone". The page measures
   the tab's view again and the monitor is shown scaled into it, letterboxed in
   black, with the pointer mapped inside it. The layout stays as sent at login.
   Across the border, after a move, a drag steps vertically by however far the
   view moved, which is accepted and stated. The view is still taken away, with
   a note saying what to do, for a view under the `Desk`'s minimum side, a
   window no longer wholly on the screen it was measured on, and anything the
   `Desk` refuses ("The tab's window changed mid-session").
2. The page advises maximising, in the bar, and refuses only a window not
   wholly on one screen (`'outside'`) at Connect.
3. The tab's corner is `viewportCorner`'s: a pointer sample, then the window's
   chrome, then a refusal.
4. The companion shows a one-line hint at its top for a hidden tab only if
   check 1 finds Cmd+Tab back leaving the laptop behind; otherwise nothing.
   Check 1 found it, 4 times of 4, so the line is built ("Hidden windows").
5. The companion's texts are measured first (check 2), then built. Check 2
   found the companion focused at the open, so they are item 5's one-click
   texts.
6. The switch is in the card's Options, after Swap Alt/Meta, and its hint shows
   this platform's default.
7. The window is the default **on macOS only**. Elsewhere the default is the
   fullscreen choice until a desk pass on that platform. The stored value
   stays the same closed set, and absent reads as the platform's default.
8. The bar's line for a hidden companion goes in both modes.
9. If the desk finds the session frozen or discarded while its tab is a
   background tab, master waits, and a remedy is designed first.

**Still open**: nothing the maintainer has to decide before building. The
three checks have been run (below), and each answer is written where it
applies. What is left is the desk check's to measure: whether settled 9's remedy is
needed, and whether a physical Cmd+Tab agrees with check 1's scripted one.

## Already measured

- Chrome 153 on macOS puts 87 CSS px of tab strip and toolbar above an ordinary
  window's viewport and nothing at its sides or below it:
  - the clipboard spike's tab window read `screenX` 22, `screenY` 61, an outer
    size of 1200x1086 and an inner size of 1200x999
    (the clipboard spike's report, `layout.tab`);
  - every pointer event spike 2 logged in that tab before it went fullscreen
    (145 in run `c8ig`) had `screenX - clientX` = 22 and `screenY - clientY` =
    148, which is 61 + 87 (`autosave-0927-c8ig.json`, `pointer`);
  - spike 3's maximised tab read (0, 39) with an inner size of 1800x1043
    (spike 3's report, `setups`, layout 3). Its outer size was
    not recorded: 1800x1130 is 1043 + 87, the laptop's usable height below the
    menu bar. The desk harness records it (below).
- A fullscreen window has none: outer size equal to inner size in all 88 of
  spike 2's snapshots, and its pointer events' offsets were (0, 39) in the tab
  and (1800, 0) in the companion, each window's own `screenX`/`screenY`.
- With the tab ordinary, `window.open` gave the companion the focus at once:
  the tab's `blur` and the companion's `focus` 3 ms after the open, with no
  click (spike 3's report, log, setup 3). That run was the
  harness, over the DevTools protocol, which also lets a first click through;
  check 2 found the same with nothing attached.
- With the tab ordinary and maximised, Cmd+Tab back brought both screens back 4
  times of 4 with the companion fullscreen (spike 3, layout 3), and 2 of 2 with
  both windows ordinary (layout 4). The terminal, the other application, was an
  ordinary window on the laptop's desktop Space in every round
  (`cmdtab_auto.py`), 2 s away.
- Spike 3's harness logged `displays have separate Spaces: False` in all seven
  of its automated runs. It reads `NSScreen.screensHaveSeparateSpaces` from a
  command-line tool. On a Mac `defaults read com.apple.spaces
  spans-displays` finds no key, which is macOS's default, separate Spaces on,
  and spike 2 saw two fullscreen windows showing at once on the two displays,
  which only separate Spaces allow. So the reading is the harness's fault, and
  the harness reads the default from now on.

## Three checks came first

They came first because parts of this item depend on them. The
first two ran on a Mac with nobody at the keyboard, the third headless on
testhost, all on 2026-09-28 before this item was committed, so their results are
recorded with it. Their harnesses and reports were kept outside the repository,
as spike 3's were; the names below identify them.
1. **Cmd+Tab in two more configurations, and a covered tab.** Spike 3's
   rounds in a harness of their own (`check1.py`), with its scratch page in
   layout 3: the tab maximised on the laptop (`Browser.setWindowBounds` to its
   usable area), the companion fullscreen on the external display. The other application was
   TextEdit, since the harness runs in the terminal, placed three
   new ways:
   - (a) fullscreen in its own Space on the laptop, leaving from each window,
     two rounds each;
   - (b) an ordinary window on the external display's desktop Space, leaving from each
     window, two rounds each;
   - (c) maximised over the tab on the laptop, then the companion clicked.

   Each round was read as spike 3's were, from macOS's window list and Spaces,
   with each page's `visibilityState` and `document.hasFocus()`, 3.5 s after
   the return (check 1's report):
   - (a) 4 of 4 came back with the companion showing on the external display and the
     laptop still on TextEdit's Space: the tab hidden. Leaving from the external display,
     the companion had the keys; leaving from the laptop, no window had them.
   - (b) 4 of 4 came back with the tab showing on the laptop, with the keys,
     and the external display still on TextEdit: the companion hidden, still fullscreen in
     its own Space.
   - (c) The tab read `hidden` with TextEdit in front of it, and still
     `hidden` after the companion was clicked (Chrome's occlusion tracking).
     The companion read `visible`.
   - The press was scripted, through the HID event tap. Spike 3 once found a
     scripted Cmd+Tab more pessimistic than a physical one with two Chrome
     windows, so (a) and (b) are pressed by hand at the desk (below) before
     they are taken as the rule. Spike 3's own layout 3, the other
     application an ordinary window on the laptop, passed under the
     scripted press.

   What it changes. The window mode fixes the placement spike 3 measured. It
   does not fix a screen left on another application's own Space, whether
   that is a full screen on the tab's screen (a) or a window on the
   companion's screen, whose fullscreen is a Space of its own (b). The page
   cannot raise a window, so it says which one is hidden and how to bring it
   back:
   - (a) The companion shows item 5's hint as one line at its top (settled 4,
     "Hidden windows"). It shows whenever the tab is hidden and the companion
     is not, with no condition on the focus: leaving from the laptop no
     window had the keys, so a line shown only while the companion had the
     focus would miss half the cases it is for.
   - (b) The bar's line for a hidden companion, in both modes (settled 8),
     shows in this placement every time.
   - (c) A covered tab reads `hidden`, so the line of (a) also shows while a
     local window covers the tab. That is the cost settled 4 accepted.
2. **The companion's focus and first click, with nothing attached to Chrome.**
   Spike 3 saw the companion take the focus at the open with the DevTools
   protocol attached, and DevTools lets a first click through to a window that
   is not key (`acceptsFirstMouse:`, `render_widget_host_view_cocoa.mm`).
   - The harness (`check2.py`) started Chrome on a fresh profile with no
     remote debugging, maximised the tab through the accessibility API, and
     made every click a real one through the HID event tap, at positions the
     page posted to the scratch server (`reports/check2-0928.json`, the
     page's log in `autosave-check2-0928.json`).
   - The `window-management` grant was given at the real prompt. It arrived
     about 10 s after the prompt showed, during a later accessibility query,
     so how exactly it was given is not known. That does not bear on what
     follows.
   - `window.open` from a real click on the tab: the tab's `blur` 1 ms after
     the open and the companion's `focus` 3 ms after, with no click.
   - The first click on the companion's button reached the page as a
     `pointerdown`, with `hasFocus` true, and its `requestFullscreen`
     succeeded at once: one click.
   - After a click on the tab, which is what maximising the tab does, a click
     on the companion gave it `focus` and no `pointerdown`: the click only
     brought it forward, macOS's key-window rule as in spike 2.

   So the window mode takes item 5's one-click texts, and a `companionFocus`
   after a `companionBlur` is item 5's `click again` (settled 5; Connect,
   below).
3. **An odd monitor at login.** At ratio 1 a monitor is its view's CSS size, and
   an ordinary window's viewport less the bar can be any whole number: 1800 x
   999 with density off on the laptop, and 3840 x 1439 with the tab maximised on
   the external display, whatever the density. Every monitor item 5 sent was even. The page
   has a rule against odd sizes for one desktop (`displaySize`, `store.mjs`):
   H.264's 4:2:0 planes have no odd side, and a server that pads the desktop to
   even leaves the picture on another grid from the pointer. Neither core nor
   the Desk rounds a layout at login, since neither GNOME Remote Desktop nor MS-RDPBCGR asks for
   it (CLAUDE.md).
   - GNOME Remote Desktop's source takes such a monitor as asked and pads only inside the codec
     (GNOME Remote Desktop main at [8ef46be7](https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/commit/8ef46be70ff55433576238955c18111eacd756b8) and Mutter main at [50607074](https://gitlab.gnome.org/GNOME/mutter/-/commit/50607074f7f40a6ad28245357e0eaf42c6deee59),
     read 2026-09-28):
     - its monitor config checks 200..8192 and nothing else
       (`grd-rdp-monitor-config.c`, 73-74);
     - Mutter makes the virtual monitor at the size negotiated
       (`meta-stream-source-virtual.c`, 647-656);
     - GNOME Remote Desktop ignores a stream's size when it is not its monitor's, and warns
       `Unexpected video size change of PipeWire stream`
       (`grd-rdp-layout-manager.c`, 380-387). So a monitor that Mutter had
       rounded would show in GNOME Remote Desktop's journal;
     - the encoder pads each surface to 16 columns and 64 rows
       (`grd-rdp-dvc-graphics-pipeline.c`, 270-284 and 1084-1085), which the
       page clips back to the surface's visible size (`surfaceClip`).
   - That is read, not run, and the design depends on the server honouring the
     size, so it was spiked (`check3.md`). A scratch copy of the page on testhost,
     with `store.mjs`'s `even()` returning the size unrounded, ran headless
     Chrome 155 at ratio 1 with "Two monitors in this window" over a stage of
     2002 x 1001, whose halves are 1001 x 1001, against GNOME Remote Desktop 51.0's greeter. An even control at 2000 x 1000, and item 6's own
     1800 x 999 and 3840 x 1439, ran the same way. The copy was deleted
     afterwards.
   - All three criteria passed, odd and even:
     - the parts back equal the layout sent, at both logins, and GNOME Remote Desktop made
       mapped surfaces of 1001 x 1001, encoded at 1008 x 1024;
     - the primary's last column and row are opaque, every sample along x =
       1000 and y = 1000 at alpha 255. The decoded frames show the picture
       through column and row 1000 and the codec's padding from 1001, one
       pixel on from the control's;
     - GNOME Remote Desktop's journal has no `Unexpected video size change`, in any run or
       anywhere that boot.
   - Not determined: Mutter's mode size itself, a logged-in desktop (the runs
     stayed at the greeter, with 2 to 5 pictures per surface), ratios other
     than 1, GNOME Remote Desktop's other encoder paths, hardware decoding, and an odd size
     mid-session over MS-RDPEDISP, which item 6 never sends.
   - So nothing rounds, and item 6's numbers stand, 999 and 1439 included. The
     desk check's logged-in runs read the last row again (below).
   - A view stretched mid-session changes no monitor (settled 1), so this check
     covers it too.

## The choice this browser remembers

- One new field in `remo.prefs`: `allScreensTab`, `'window'` or
  `'fullscreen'`. It describes macOS's window manager (Spaces, Cmd+Tab),
  not the server, so it is a preference, beside Swap Alt/Meta, and not a
  connection field (CLAUDE.md, "Browser page"; the split in
  `docs/design/2026-09-22-web-client-ui.md`). `CONNECTION_KEYS` and the
  no-password property do not change.
- **Its default is the platform's** (settled 7): `'window'` on macOS,
  `'fullscreen'` anywhere else, until a desk pass on that platform moves it.
- **How the page decides "macOS".** It keeps the test it already has, `const
  isMac = /Mac/.test(navigator.platform)` in `static/index.html`, which today
  sets the Num Lock state a Mac keyboard lacks (`toggleFlags`), picks item 5's
  macOS click texts (the flow's `connect` event carries `mac: isMac`) and the
  Dock in the hidden-window hints (`strandedHint`). There is one test, not a
  second one for the default, so a browser that gets the macOS texts gets the
  macOS default with them.
  - The expression moves to `input.mjs` as `macPlatform(platform)`, so that
    `make test_js` sees it, and `isMac` becomes
    `macPlatform(navigator.platform)`, unchanged in what it answers.
  - `isMac` also moves up, above `let prefs = loadPrefs(…)`, since loading the
    prefs now needs it and a `const` read before its declaration throws.
  - HTML 8.10.1.1 has `platform` return a string for the platform the browser
    runs on (`MacIntel`, `Win32`, `Linux x86_64`, `Linux armv81` are its
    examples), or, "for privacy and compatibility", one commonly returned on
    another platform. So the test is what the browser says it runs on, which
    is all a page can know. A browser on a Mac that says otherwise gets the
    fullscreen default and the other platform's texts together, which is item
    5 as it runs there today.
- It is a closed set, read the way `theme` is (`THEMES`, `normaliseTheme`), not
  the way `swapAltMeta` is. Only the exact strings `'window'` and
  `'fullscreen'` are kept. Anything else, `'FULLSCREEN'`, `true`, `'true'`,
  `'false'`, `1`, `null`, `{}`, or no field at all, reads as the platform's
  default. `Boolean()` would read `'false'` as on, and a stored value of the
  wrong shape must give the default this platform was given for a reason.
- **Absent means the default, and a save keeps it absent.** `serialisePrefs`
  writes the field only when it is not the platform's default. A browser that
  never chose therefore follows its platform's default, including when a later
  desk pass changes it. The alternative, writing the value in force at every
  save, would pin the old default into nearly every browser, since the prefs
  are saved whenever the theme or Swap Alt/Meta changes and whenever the card
  comes to show another saved connection than the one remembered
  (`rememberLastUsed`, from `showConnection` and `storeConnections`, writes
  only on a change). A browser that chose its platform's default on
  purpose is stored the same way, so it too follows a later change of the
  default. That is the price of absence meaning the default, and a small one,
  since the choice is one switch away.
- A string, not a boolean named `tabFullscreen`: `allScreensFlow` already uses
  that name as an event, an action and a state field, and its `connect` event's
  `fullscreen` means "the tab already is".
- The two values are spelled once, as `TAB_WINDOW` and `TAB_FULLSCREEN` in
  `input.mjs`, and so is the rule that reads them, `normaliseAllScreensTab(value,
  mac)`, since the flow reads its `connect` event's `tab` by the same rule
  ("Connect in the window mode"). `store.mjs` imports all three, since
  `store.mjs` imports `input.mjs` and not the other way round.
- The prefs functions take the platform as a last argument, `mac`, a boolean
  that is false when left out: `defaultPrefs(mac)`, `parsePrefs(text, mac)`,
  `serialisePrefs(prefs, mac)`, `loadPrefs(storage, mac)` and
  `savePrefs(storage, prefs, mac)`. Every early return inside them that falls
  back to the defaults passes `mac` on.
- **The page binds the platform once.** It loads with `loadPrefs(localStorage,
  isMac)` and saves only through one function, `storePrefs(p)`, which is
  `savePrefs(localStorage, p, isMac)`. The three places that save today (Swap
  Alt/Meta, the theme and `rememberLastUsed`) and the new switch call it. A
  site that left `mac` out would silently drop a macOS `'fullscreen'`, which
  is the other platforms' default, and write a `'window'` that should stay
  absent, so the page names `savePrefs(` once, which a `wiringGuard` entry
  holds.
- `PREFS_VERSION` stays 1. `parsePrefs` has no migration, so a bump would reset
  theme, Swap Alt/Meta and `lastUsed` in every browser, and an older build would
  do the same on meeting a 2. An object stored before the field reads it as
  absent, which is the default. An older build drops the field on its next save,
  the trade `density` made in the connections at `CONNECTIONS_VERSION` 1, and
  that browser is back on its default. The comment on `PREFS_VERSION`, "Bumped
  when the shape below changes", is reworded in the same commit: a field added
  with its default is not a bump.
- **The control** is one switch in the card's Options, after Swap Alt/Meta
  (settled 6): `Use all screens: this window fullscreen too`.
  - Its hint shows this platform's default, from `allScreensTabHint(mac)` in
    `store.mjs`: `this browser, every connection; off by default on macOS` on
    macOS, and `this browser, every connection; on by default outside macOS`
    elsewhere. The hint is made from `defaultPrefs(mac)`, so the two cannot
    disagree, and a test holds them together. It names the platform because a
    default that differs by platform with no word of it reads as a bug to the
    person who meets the other one.
  - It is ticked when the value in force is `'fullscreen'`. Its handler is the
    theme's (`prefs = Object.assign(...)`, then `storePrefs`), with no
    `releaseAllInput`, since it acts only at the next Connect.
  - It is hidden where `window.getScreenDetails` does not exist (Firefox,
    Safari), read once at load, which is when the panel is closed, so its
    height never changes under an open panel, and the hint is set then too.
  - It is not in the saved-connections dialog, and not in the session bar.
  Superseded on 2026-10-18 (variation 5 of
  `docs/design/2026-10-17-login-settings-overhaul.md`): the switch is `This window
  fullscreen too` in its own Use all screens group on Preferences' This browser page,
  which writes `remo.prefs` at once; the card's Options no longer has it. Its hint
  is the default alone (`off by default on macOS`, `on by default outside macOS`), since
  2026-10-18: the page's heading says that its settings are this browser's, for every
  connection.
- **Read once, at Connect**, and kept for the session, as audio is. A change
  during a session changes nothing until the next Connect: the tab's fullscreen
  is asked for in Connect's click or not at all (below), and the layout is fixed
  at login (decision 2).
- Tests, written first:
  - in `input.test.mjs`, `macPlatform`: `'MacIntel'` is macOS; `'Win32'`,
    `'Linux x86_64'`, `'Linux armv81'`, `'iPhone'` and `''` are not, and
    neither is `undefined` or `42`. `normaliseAllScreensTab`: the two values
    kept on both platforms, and every wrong shape above, and `undefined`,
    reading as `'window'` with `mac` true and `'fullscreen'` with it false or
    left out;
  - in `store.test.mjs`, the closed set and the wrong shapes on parse, on both
    platforms;
  - `serialisePrefs` leaves the field out for the platform's default and writes
    the other value, on both platforms, and `parsePrefs(serialisePrefs(p, mac),
    mac)` gives `p` back for each value on each platform;
  - a v1 object without the field keeps its theme, Swap Alt/Meta and
    `lastUsed`, and reads the platform's default, with `PREFS_VERSION` still 1;
  - `savePrefs` then `loadPrefs` keeps `'fullscreen'` on macOS and `'window'`
    elsewhere, the two values that are stored;
  - unreadable text, a wrong version and a storage that throws on read each
    give the platform's default, on both platforms, so that a fallback that
    forgot `mac` fails on macOS;
  - `allScreensTabHint(mac)` says `off` where `defaultPrefs(mac).allScreensTab`
    is `'window'` and `on` where it is `'fullscreen'`, on both platforms.

  Four existing tests pin the prefs' shape. Read against the rule above, not
  run: "defaultPrefs follows the system", "prefs survive a round trip" and
  "parsePrefs repairs a field of the wrong type" turn red when the field is
  added, and change on purpose in the same commit; the round trip gains
  `allScreensTab: 'fullscreen'` on macOS, so it proves a stored value is kept.
  "serialisePrefs writes the known keys" stays green, since it passes no field
  and so writes none, and is extended on purpose with the field written for
  the value that is not the default. The earlier prototype ran the rule this
  replaces, not this one, so the count is to be seen when track A builds
  it.

## Connect in the window mode

- The page reads `prefs.allScreensTab` once, in `allScreensWindows`, into the
  page's `allScreensTab` and into the flow's `connect` event as `tab`. The event
  also carries `placement`, `tabPlacement(windowGeometry(window), the tab's
  screen)` (below), which only the window mode reads.
- The flow reads `tab` through `normaliseAllScreensTab(e.tab, e.mac)`, the rule
  the prefs use, so a missing or malformed `tab` is the platform's default in
  the flow too.
- `start()` refuses what it refuses today, in the same order: what
  `allScreensUnavailable` says (with the zoom), a tab already fullscreen, and no
  grant (it asks, and the flow stops for a second Connect, as item 5's step 1).
  The fullscreen tab is still refused in the window mode, for another reason: it
  is the Cmd+Tab problem this mode exists to avoid. The page never makes the tab
  fullscreen outside C, so this is the refusal item 5 has, and its text does
  not change.
- Then, in the window mode only, a `placement` of `'outside'` is refused, before
  anything opens (settled 2): `Use all screens: move this window fully onto one
  screen, then press Connect again`. An ordinary window can straddle two
  screens or hang off the bottom of one, where the Desk's `does not lie inside
  its screen`, meant to catch a wrong measurement of a fullscreen window, would
  be what the user read. The Desk keeps its check as the backstop.
- Then, with `tab` read as the window, `start()` goes straight to phase
  `opening` and asks for `openCompanion` in the same step. `tabFullscreen` is
  never asked for, and the state's `tabFullscreen` stays false, so the
  fullscreen exit of view 0, `stop()`'s `exitFullscreen` and the late
  `tabFullscreen` report are never reached.
- **The activation each call needs.**
  - `window.open` runs in Connect's click, on the click's own transient
    activation. With no activation and a popup blocker a new top-level
    traversable is not created; otherwise the call consumes the activation
    (HTML, "the rules for choosing a navigable"). Window Management 3.2.8's
    waiver after a screen-targeted `requestFullscreen` is not needed and not
    used. Nothing after the open needs the tab's activation.
  - A Connect by Enter carries activation too: a `keydown` is an activation
    triggering input event unless it is Esc or a shortcut the browser reserves
    (HTML 6.4.2).
  - The companion's `requestFullscreen({ screen })` needs the companion's own
    activation, from its own click or key (Fullscreen, `requestFullscreen()`
    steps; HTML 6.4.2 activates the window an event fired in, its ancestors'
    and its same-origin descendants', and the companion is none of those for a
    click in the tab). That is item 5's step 5, unchanged.
  - `window.open`'s `left` and `top` are read against the multi-screen origin
    (Window Management 3.2.7), and the flow opens nothing without the grant, as
    in item 5.
- `companionFeatures` is unchanged, its rule that no value is 0 included, since
  Chrome does not tell a 0 from a value left out (`web_contents_impl.cc`,
  `WebContentsImpl::ShowCreatedWindow`). What a companion placed on the tab's
  screen costs is less in the window mode: `ShowCreatedWindow` drops fullscreen
  only on the new window's display, and nothing there is fullscreen, so the flow
  just ends at `companionPlaced` with `the browser put the second window on this
  screen`. Only the comment's reason changes.
- A press from `tools/browser_repro.py` has no activation. On a profile
  without the `window-management` grant it ends first at the permission
  prompt, `Use all screens: allow window management in the browser's prompt`,
  since `start()` asks for the grant before it opens anything, and a prompt
  needs a person. The harness keeps Chrome's profile under `--out`, so a grant
  given once outlives the run. With the grant, in the window mode, macOS's
  default, it ends at the popup blocker, `Use all screens: the browser
  blocked the second window`. In the fullscreen choice, the default everywhere
  else, it ends where item 5's did, at `the browser refused fullscreen`.
  Headless Chrome on testhost has one screen, so the harness's `--expect-refusal`
  run ends earlier, at `needs a second screen`, in both modes.
- **The companion's texts are item 5's one-click ones** (settled 5). Check 2
  found the companion opening with the focus with nothing attached to Chrome,
  as spike 3 had with DevTools attached. So on every platform the bar reads
  `click the window on <label> to make it fullscreen`, and the companion's
  button reads `click to show <who> on this screen` with no macOS line. The
  first `companionFocus`, at the open, changes nothing.
  - What follows a blur is item 5's, though. The page reports the companion's
    window `blur` in the windows phase as `companionBlur`, and on macOS a
    `companionFocus` after one gives item 5's `click again to make this window
    fullscreen`. On macOS a focus that follows a blur is the click the
    key-window rule swallowed (spike 2).
  - That is the maximise path, not an exception. Option-clicking the tab's
    green button makes the tab key, so the next click on the companion only
    brings it forward, as check 2 found after a click on the tab.
- **The page asks for a maximised window** (settled 2).
  - `placement` is `'fills'`: no advice.
  - Otherwise the bar reads `maximise this window first for the largest monitor
    here (Option-click its green button), then click the window on <label> to
    make it fullscreen`, without the parenthesis off macOS. This covers
    `'outside'` too, if the window was moved there after Connect, since
    maximising puts it on one screen.
  - The tab's `resize` in the windows phase reports `placement` with
    `resized`. In phase `waiting` the flow says the bar's text again whenever
    it changes, so the advice goes once the window fills its screen.
    - While the companion waits, the window mode reads that placement once
      the tab's window has settled (`tabPlacementSettled`, one settle at a
      time, as `tabWindowSettled` measures it mid-session). The desk check of
      2026-09-29 ("maximised while the companion
      waits") found Chrome firing a maximised tab's one `resize` with its
      inner size new and its `screenX`, `screenY` and outer size still old,
      (22, 61, 1200, 1086) against the (0, 39, 1800, 1130) it ended at, which
      read as `'inside'`, and no later event came, so the advice stayed.
    - A settle that ends at `SETTLE_MAX_MS` with a resize under
      `SETTLE_QUIET_MS` old (`settleWindow` tells its callback whether the
      window was quiet) is told as it stands and then settled once more: its
      last resize may be the one read half updated, and nothing reads the
      placement again until another resize. Mid-session `tabWindowSettled`
      needs no second settle, since the next input event measures again.
    - From the companion's fullscreen on, the tab's `resized` goes at once, as
      before: the flow times its settle by each resize as it comes, and one
      told late would let it measure a window still resizing. So it does in
      the fullscreen choice's `waiting` too, where no placement is read: the
      tab resizes as it goes fullscreen, and that resize told once settled
      would reach the flow after the companion's fullscreen and hold the
      measure back for a resize that was over.
  - The tab is measured only after the companion's fullscreen settles, so a
    window maximised while this shows is measured maximised. One maximised
    after the session is live gets a monitor stretched to the larger room, not
    a larger monitor, which only a reconnect gives (settled 1).
  - Nothing but `'outside'` at Connect is refused: the layout is right for a
    window anywhere inside its screen, and the page cannot maximise it (CSSOM
    View 4: `resizeTo` and `moveTo` return for a window not created by script;
    Window Management 3.2.2 and 3.2.4: `maximize()` rejects unless the document
    is an installed web application).
  - The advice names the Option-click because the green button's default is
    macOS's own full screen, a Space of its own. That brings the Cmd+Tab
    problem back, and the page cannot tell it from maximised (below). That the
    Option-click, and Window > Zoom, maximise without a Space in Chrome 153 on
    macOS 26, giving exactly the usable area, is checked at the desk.
- `tabPlacement(geometry, screen)`, from the window's `screenX`, `screenY`,
  `outerWidth` and `outerHeight` and its screen's (a `ScreenDetailed`, or a
  copy of one's numbers):
  - `'fills'` when the window's rectangle equals the screen's usable area
    (`availLeft`, `availTop`, `availWidth`, `availHeight`);
  - `'inside'` when it lies within the screen's rectangle (`left`, `top`,
    `width`, `height`);
  - `'outside'` otherwise;
  - `null` when a number is missing or not finite, which refuses nothing and
    advises nothing, leaving the measure to decide.

  Spike 3's maximised tab, (0, 39) 1800x1130, fills the laptop; spike 2's
  window, (22, 61) 1200x1086, is inside it. A window with its left edge at 1000
  and 1200 wide crosses onto the external display and is outside.

  A green-button full screen fills the laptop as well, since a window below
  the notch has the same rectangle (spike 2's fullscreen tab read (0, 39)
  1800x1130). Window Management 3.6.1's `display-state` media feature would
  tell the two apart. Whether Chrome 153 exposes it to a page that is not an
  installed web application is recorded at the desk, and this item does not
  rely on it.

  This is not the Desk's check. The Desk checks the view, and never sees the
  window. `tabPlacement` checks the window, at Connect before anything opens,
  and again whenever the tab's view is measured mid-session.
- After the open, the flow is item 5's from step 3 on. It differs in one place,
  at `companionFullscreen`, where it locks Esc in the companion only (Keys,
  below).

## Measuring the tab's view

- A view is `(corner + rect.left, corner + rect.top, rect.width, rect.height)`,
  where the corner is the viewport's on the screens. Item 5 takes it as
  (`screenX`, `screenY`), which CSSOM View 4 defines as the top left of the
  *client window*, the browser's frame. That is the viewport's corner only when
  the two are the same size, which a fullscreen window is (Already measured). In
  an ordinary window it is 87 CSS px too high, and no spec says where the
  viewport sits inside the client window.
- **The Desk cannot tell.** Item 5's measure gives the two-display setup's maximised tab the
  view (0, 83, 1800, 999). It lies inside its screen, so `Desk::new` takes it
  without a word, and the external display's monitor goes to (3600, -166), with a union of
  7440 x 2164, 174 device rows off: a drag from the tab onto the external display at CSS
  (1900, 100) lands at (1, 3700, 183) where it should be (1, 3700, 270). So the
  corner is got right in the page, by a pure helper in `input.mjs`, tested
  first.
- **`viewportCorner(geometry, sample)`** (settled 3) takes two arguments.
  `geometry` is `windowGeometry(window)`: the six numbers `screenX`, `screenY`,
  `outerWidth`, `outerHeight`, `innerWidth` and `innerHeight` (CSSOM View 4).
  `sample` is the last trusted pointer event in the tab. It returns `{ left,
  top, from }`, where `from` is `'pointer'` or `'chrome'`:
  1. A sample taken at the same geometry gives the corner as `(round(screenX -
     clientX), round(screenY - clientY))`, from `'pointer'`.
     - CSSOM View 10 defines `clientX` from the viewport's origin and
       `screenX` from the screen area's.
     - Window Management 3.2.7 moves `Window.screenX` to the multi-screen
       origin and says nothing of `MouseEvent.screenX`. That Chrome puts both
       in one space was measured: in spike 2 the companion on the external display read
       `screenX - clientX` = 1800, its `window.screenX`.
     - A sample at another geometry is stale and is not used: the window
       moved or resized after it.
  2. Otherwise, a window with no chrome at its sides, `outerWidth` equal to
     `innerWidth`, has all of it above the viewport. The corner is
     (`screenX`, `screenY + outerHeight - innerHeight`), from `'chrome'`. That
     is Chrome's layout on macOS as measured, not a spec's rule. It is wrong
     with DevTools docked at the bottom, which the desk never has open.
  3. Otherwise it refuses: `this window's page could not be placed on its
     screen; press Connect again with the mouse`. A side panel on macOS, or a
     window whose frame has sides, puts chrome at the sides, and a Connect
     clicked with the mouse gives case 1.

  A value that is not a finite number is refused as `the windows could not be
  measured`. In a fullscreen window case 2 gives (`screenX`, `screenY`), item
  5's answer. A test pins that, but the fullscreen choice keeps item 5's own
  `viewRect`, since "exactly item 5" is the rule there.
- The sample is kept by one listener: `pointerdown` in the capture phase on the
  tab's `window`. For an event whose `isTrusted` is true, it records
  `pointerSample(e, windowGeometry(window))`. Connect's own click is such an
  event, so case 1 is the usual one at Connect. Only the measures read the
  sample: this one, and the tab's view measured again mid-session (below),
  where a press in the tab has already recorded its own sample when the view's
  listener runs, since the window's capture listener runs first.
- `measureWindows` branches on `allScreensTab`:
  - In the window mode it first takes `tabPlacement` again. The window may
    have moved since Connect, and `'outside'` is refused with Connect's text.
    The tab's view is then `viewportCorner`'s corner plus
    `stageEl.getBoundingClientRect()`.
  - A refusal goes to the flow as `measured` with `error`, which the flow
    already turns into `Use all screens: <error>` after its zoom check.
  - The corner is logged once, at `debug`: `Use all screens: the tab's corner
    is 0,126, from a pointer sample` (or `from the window's chrome`). The desk
    harness reads that line, since on the two-display setup the two cases give the same
    corner.
  - In the fullscreen choice the view is `viewRect(window, stageEl)`, as today.
  - The companion is `windowRect(c.win)` in both modes, since it is fullscreen
    in both.
  - In the window mode the page also keeps, for the tab's window changing
    mid-session (below), the six numbers of this measure and a copy of the tab
    screen's rectangle and usable area. A copy, since a `ScreenDetailed`'s
    getters give the screen's values as they are now (Window Management 3.4),
    and the view is held to the screen it was measured on.
- **Numbers for the two-display setup**: the maximised tab on the laptop under the bar,
  and the external display. They were checked with a transcription of core's
  `remote_monitors` and `desktop_point`, which reproduces item 5's own fixtures
  first, and again with the real `remo_wasm::desk::Desk` in a scratch crate.
  - The tab's corner is (0, 126) and its view (0, 170, 1800, 999) at ratio 2;
    the external display's view is (1800, 0, 3840, 1600) at ratio 1.
  - Density on: `(0, 0, 3600, 1998)`, primary, at 200%, and `(3600, -340, 3840,
    1600)`. The union is 7440 x 2338, the same as item 5's, since both views end
    at their screens' bottom edges. The parts are `(0, 340, 3600, 1998)` and
    `(3600, 0, 3840, 1600)`.
  - Density off: `(0, 0, 1800, 999)` and `(1800, -170, 3840, 1600)`, a union of
    5640 x 1600, with parts at `(0, 170)` and `(1800, 0)`. The 999 is odd
    (check 3).
  - The pointer:
    - `(0, 1900, 100)` gives `(1, 3700, 270)`;
    - `(1, -100, 183)` gives `(0, 3400, 366)`;
    - `(1, -100, 100)` gives `(1, 3600, 100)`: it is above the tab's top, so it
      stays on the external display;
    - `(0, 10.5, 20.5)` gives `(0, 21, 381)`;
    - after `view_gone(0)`, `(1, -100, 183)` gives `(1, 3600, 183)`: held at the
      external display's edge.
  - The tab maximised on the external display (usable area (1800, 30, 3840, 1570)), with the
    companion fullscreen on the laptop. The tab's corner is (1800, 117) and its
    view (1800, 161, 3840, 1439) at ratio 1, beside `(0, 39, 1800, 1130)` at
    ratio 2.
    - Density on: `(0, 0, 3840, 1439)`, primary, and `(-3600, -122, 3600, 2260)`
      at 200%, a union of 7440 x 2260, with parts at `(3600, 122)` and `(0, 0)`.
    - Density off: `(0, 0, 3840, 1439)` and `(-1800, -122, 1800, 1130)`, a union
      of 5640 x 1561.
    - The 1439 is odd at any density.
  - Spike 2's window, not maximised, view (22, 192, 1200, 955): `(0, 0, 2400,
    1910)` and `(2400, -384, 3840, 1600)`. The 578 CSS px between the window and
    the external display collapse on the remote side, where the two monitors touch. So a drag
    out of the tab's right edge is held there until it reaches the external display
    (`retarget_pointer` finds no window in the gap).
  - Each CSS px of chrome more above the viewport, an infobar for example,
    moves `monitor 1` up and `part 0` down by two device px at ratio 2, and
    leaves the union as it is. With 40 px more, `monitor 1` is at `(3600,
    -420)` and `part 0` is `(0, 420, 3600, 1918)`, from the real Desk. That is
    why the desk harness checks the chrome's height before it reads a layout.
- Core needs no change. `remote_monitors` decides which displays touch by the
  screens' bounds, and offsets a display along the shared edge by the
  difference between the views' corners. So a view below a toolbar is placed as
  item 5's view below the bar is.
- The `Desk`'s constructor needs no change either. Its checks hold for any
  window: whole numbers, sides of 200 CSS px, a view inside its screen, no
  overlap. Its refusal of a view not inside its screen stays as the backstop
  behind `tabPlacement`. The `Desk` gains one method, for the tab's window
  changing mid-session (below), and doc comments that say "fullscreen" change.
  `Rect::whole` is split for the new method, with the constructor's answers
  and messages as they are.
- Page zoom: `outerHeight - innerHeight` mixes a screen length with a CSS one,
  which agree only at 100%. C already refuses any other zoom, and the flow checks
  the ratios before it reads a measuring error.

## The tab's window changed mid-session (settled 1)

In the window mode, when
the tab's window is moved, resized or changed inside (a Chrome bar, a side
panel), the tab's view follows it: the page measures the view again, by the
rules it used at Connect, and the monitor is shown scaled into the view's new
room with its proportions kept. The layout stays as it was sent at login
(decision 2), and so do the other view, the parts and the cursors.
- **What the page measures.** The room the view has now: `viewportCorner`'s
  corner plus `stageEl.getBoundingClientRect()`, exactly as at Connect. It hands
  that to the Desk, `desk.view_measured(0, room)`, and the Desk answers with
  the view it placed there, or with no view (below).
- **The picture.** The view's canvas keeps its store, which is the part's
  pixels, and so the pictures it draws and `surfaceClip` do not change. Its box
  (`buildView`'s `box`) takes the Desk's rectangle: its width and height as
  the box's CSS size, and its offset in the stage as the box's margins, so the
  picture is scaled without being squashed and sits centred in the stage.
  - The letterbox is the stage's own black (`#canvasWrapper`, `background:
    #000`), with nothing drawn in it.
  - **The letterbox takes no input.** The view's listeners are on its canvas,
    so a hover or a press there sends nothing, and the bars show the local
    arrow, since the remote cursor is the canvas's CSS `cursor`. Under the
    view's pointer capture, a drag over a bar is held at the monitor's edge
    (`retarget_pointer` finds no view there, and `DesktopPart::point`
    clamps).
  - **A press there keeps the keys on the view.** The stage cannot take the
    focus. HTML says what a click on a click-focusable area does (the focusing
    steps, "click focusable") and leaves the rest to the browser, and
    browsers take the focus off the focused element at a press on something
    that cannot take it, as a default action of the `mousedown`. That was not
    measured here. The view's canvas would then blur, which releases view 0,
    and its `keydown` is where the tab's keys are read, so they would go
    nowhere, with nothing on screen saying why, until the picture was
    clicked. Item 5 never had bars, since its box filled the stage. So in the
    window mode the stage's `mousedown` is cancelled when its target is the
    stage itself. That this keeps the keys on the view is checked at the desk,
    and a guard entry holds the listener.
  - The page places the box by margins made from the Desk's rectangle, its
    left and top less the room's, not by `margin: auto`, which could centre it
    on a half CSS px the Desk does not have. That subtraction is all the page
    computes. Where the picture is and where the pointer is mapped from are
    then the same rectangle, to the CSS px.
  - The box never overflows the room, so the stage does not scroll once the
    view is placed again. Between a resize and its settle the box keeps its
    old size, and a smaller window scrolls for those 300 ms as item 5's does.
    So does a window the view is taken away from, for as long as it is away
    (below).
  - At the login's size and place the Desk gives back the login's view
    exactly, so the box is what item 5 made it.
- **The pointer.** `view_measured` replaces the view's rectangle and pointer
  space on the Desk and nothing else. **Core needs no change**: `desktop_point`
  already maps a view whose size is not its part's, since its `Viewport` takes
  the view's pointer space onto the part as the same share of it. That is how
  the desktop client of the time, since removed, drew its window while a resize
  waited for the server, with the old desktop stretched over the new window. Checked while designing, with
  core's own `desktop_point` and `PixelRatio::pointer_pixel` in a scratch crate,
  over the `windowed()` layout (below) with its login parts:
  - the window made spike 2's, (22, 61) 1200x1086: the room is (22, 192, 1200,
    955) and the view (22, 336, 1200, 666), whose pointer space is 2400 x 1332
    against a part of 3600 x 1998. Its centre, (600, 333), gives (0, 1800,
    1339), the laptop monitor's centre, which is what the login's view's centre
    gives. Its last CSS px, (1199.5, 665.5), gives (0, 3598, 2336), a pixel
    short of the corner, since the `Viewport` rounds toward zero;
  - with 40 CSS px more chrome above, an infobar for example: the room is (0,
    210, 1800, 959) and the view (36, 210, 1727, 959), with black at its sides.
    Its centre, (863.5, 479.5), gives (0, 1800, 1339).
- **Across the border.** A position past a view's edge still moves to the view
  it is over by where the views are now (`retarget_pointer`), so the remote
  pointer stays under the real one on both screens. What stays as at login is
  where the two monitors meet on the remote desktop. So after the tab's view has
  moved, what a drag carries across the border lands higher or lower on the
  other monitor than the same drag did before the move, by however far the view
  moved, in that monitor's pixels. Accepted (settled 1).
  - The two-display setup's numbers, from a window at the laptop's right edge, (600, 61)
    1200x1086, whose view (600, 192, 1200, 955) touches the external display's: a drag from
    the external display crossing at screen row 400 lands at (0, 2398, 800) at login, and at
    (0, 2398, 760) once the window has moved 20 CSS px down. That is 40 rows,
    the move at the laptop's ratio of 2. The comparison is with the same drag
    before the move, since at two densities the rows at the border differ from
    one side to the other at login already, by the density.
  - In a view stretched as well as moved, the step also changes along the edge
    with the stretch.
  - Where the view no longer reaches its screen's edge, as with bars at its
    sides, or a window moved away from the edge, a drag is held at the edge of the
    monitor it is on until it reaches the other view: `retarget_pointer` finds
    no view in a bar. From the external display at (-100, 400), with spike 2's window's view,
    that is (1, 3600, 400).
- **The cursor is kept at its size.** `desk.cursor` sizes a pointer image by the
  ratio the view's monitor was asked at (item 5, "Pointer images are sized per
  view by core"), which a stretch does not change, so the view keeps the cursor
  it had, with the same `key`. The hotspot is still exact, since positions map
  through the stretch; what differs is the image's size against the picture. In
  spike 2's window, stretched to two thirds, the cursor is half as large again
  as the remote's own pointer against the picture. Why kept:
  - the pointer is what the user aims with, and the local pointer beside it is
    not scaled with the page either;
  - scaling it would need a ratio the monitor was never asked at, a cursor made
    again at every stretch, and a rule in the Desk or core that neither has;
  - the page's one cursor rule that follows a stretch, `cursorFit` for one
    monitor and A, is a known copy whose way out, as CLAUDE.md lists it under
    "exists once", is to follow the ratio the desktop was asked at instead.
- **When the page measures again.** Nothing reports a move: CSSOM View 13.1
  fires `resize` only when the viewport's size changes, and Window Management
  3.3.4's `currentscreenchange` only when the window's screen, or a property of
  it, does. So one function, `tabWindowChanged()` in the page, compares
  `windowGeometry(window)` with the six numbers kept at the last measure
  (`sameWindow`) and measures again when they differ.
  - It returns at its first line unless the session is live, the mode is the
    window and the tab's document is visible. That is the one test of the mode
    on this path: in the fullscreen choice it is still called from
    `inputView`, and does nothing.
  - A hidden tab is not measured, since whether Chrome keeps a hidden or
    background tab's `innerWidth` and `innerHeight` current through a window
    resize was not measured, and `viewportCorner`'s case 2 would pair a new
    outer size with a stale inner one. The companion's events meanwhile map by
    the tab's view where it was last placed.

  It runs:
  - at the tab's `resize`, once settled (`settleWindow(window, …)`, one pending
    settle at a time), which covers a resize, a zoom and a Chrome bar that
    pushes the page down;
  - at `currentscreenchange` on the tab's `ScreenDetails`, settled the same
    way, which covers the window moved onto the other screen before any input;
  - at every input event of either view, in `inputView`, before the view is
    judged able to take input, and at once, so the event is mapped from the
    view's new place. This covers a move. A move matters only to the pointer,
    and every pointer event passes through there;
  - at every `pointermove` and `pointerdown` on the tab's stage, the view's
    included as they bubble, which take no input for it. The black around a
    view kept at its last placement while it is away reaches no view, so a
    window moved back would otherwise keep saying to move it back until the
    pointer crossed the picture, and a press on the black would measure
    nothing (added after the desk check of 2026-09-29, with the kept box
    below). The press is still cancelled at its `mousedown`;
  - at the tab's `visibilitychange` to visible, since nothing was measured
    while it was hidden;
  - once at go-live, in `allScreensGoLive` after its
    `allScreensSend({ type: 'live' })`, since it acts only while the session is
    live, and the window may have changed during the login.

  It reads six numbers off `window`. A pointer event's handler already brings
  layout up to date with `getBoundingClientRect`, so they add nothing a pointer
  event does not already pay, and keys are few.
- **The measure again**, `remeasureTab()` in the page, in this order:
  1. `tabPlacement` of the window against the screen copied at the login's
     measure, where `'outside'` takes the view away. It comes first because a
     window moved onto the external display, or mostly onto it, takes the external display's ratio (a
     window reads 2 on the laptop and 1 on the external display, the ratios item 5's layout
     is built from), which a zoom check against the copied screen would read as
     a zoom, and the zoom's advice cannot help. A `null` here refuses
     nothing, and the Desk's check of the view's screen is the backstop;
  2. the tab's `devicePixelRatio` against its current screen's, as Connect
     checks it (`zoomed`, against `screenDetails.currentScreen`), since a zoom
     mixes screen and CSS lengths in the corner. Once the window is wholly on
     its screen, that screen is the current one;
  3. `viewportCorner(geometry, sample)`, whose refusal takes the view away;
  4. the room and `desk.view_measured(0, room)`: a rectangle is the view's new
     place, and anything else takes the view away (below).

  It keeps the six numbers it measured at, whatever came of it, so a window
  that stays as it is is not measured again at every event. On success it logs
  at `debug`: `Use all screens: the tab's view is now 22,336, 1200 × 666, from
  the window's chrome` (or `from a pointer sample`), which the desk harness
  reads.
- **When the view is taken away**, as in item 5 for a view out of fullscreen:
  `releaseView(0)`, `desk.view_gone(0)` (already so after the Desk's own
  answers, and harmless then), its input dropped without being
  cancelled until it is back, and a note over the stage (below). Its picture still draws
  (`view_at` ignores a view that is gone). The note stands in place of item 5's
  `click to return to fullscreen`, and says what to do:
  - `'outside'`: `this window is no longer wholly on <label>`, then `move it
    back onto that screen to use this monitor, or reconnect`, where `<label>`
    is the screen it was measured on;
  - a zoom: `the page zoom is no longer 100%`, then `ZOOM_ADVICE`'s text;
  - no corner: `this window's page could not be placed on its screen`, then
    `click here to place it again`. This note alone is a button. Its press is a
    trusted `pointerdown` at the window's present geometry, so the capture
    listener has a sample when `notePressed` measures again, and case 1
    applies. On macOS, with no chrome at a window's sides, it does not arise;
  - no view from the Desk, for a room its view does not fit at the minimum
    side: `this window is too small to show its monitor`, then `make it larger
    to use this monitor, or reconnect`;
  - a refusal from the Desk: `this window's monitor could not be placed:
    <the Desk's message>`, then `maximise this window (Option-click its green
    button) to use this monitor, or reconnect`, without the parenthesis off
    macOS. Maximised on its own screen, the window gives a room at least the
    login's, inside its screen and clear of the companion's.

  **While the view is away its box keeps its last placement**, its size and
  margins as the last measure that placed it left them, and **its note is
  laid over what the stage shows**, not over the box. So a window moved away
  and back is placed again where its picture already is, and the click that
  measures it lands where the user saw its target.
  - The note is `position: fixed` over the stage's scrollport, its box less
    any border and scrollbar (`stageShown()`: `getBoundingClientRect()` with
    `clientLeft`, `clientTop`, `clientWidth` and `clientHeight`, CSSOM View
    4), read each time the note is written, which a remeasure after every
    settled resize does. It is centred on what the window shows, whatever the
    box's size, so it is read in the very cases it is written for: a window
    too small, where a note inside a box kept at 1800 x 999 CSS px would be
    centred about 900 px into a stage 300 px wide, or a page zoomed to 200%,
    where the box is twice what shows. The box's `overflow: hidden` does not
    clip it, since its containing block is the viewport. That holds only
    while no ancestor (the box, the stage, `body`, `html`) has a `transform`,
    `perspective`, `filter`, `backdrop-filter`, a `will-change` naming one,
    or layout or paint containment: one that did would be the note's
    containing block, placing it from that ancestor's corner and clipping it
    with the box in exactly these cases, and no run would see it, since the
    fake has no layout. None has one today; `showNote` says so where the
    style is set.
  - Under the note, which is 0.85 opaque, the picture stays where the box
    is, and the stage scrolls (`overflow: auto`) when the box is larger than
    it. Nothing maps the pointer while the view is gone. The next event over
    the picture or the black around it measures the window again (above), and
    the next rectangle from the Desk sizes and places the box again, and puts
    the note back inside it (`position: absolute; inset: 0`), as item 5's is.
  - The first build filled the stage instead, width and height 100% and
    margins 0, so that the note inside the box was centred on the stage.
    The desk check of 2026-09-29 ("moved back")
    found what that cost: with the window hanging below the laptop the
    picture was stretched to the stage; moved back, a click aimed at GNOME's
    clock where that picture showed it had its leading `pointermove` measure
    the window again in `inputView`, which placed the view at its
    letterboxed rectangle, and the press then landed in the letterbox above
    it, whose `mousedown` is cancelled, so the click never reached the
    remote. A second click, at the clock where the placed view showed it,
    did.
  - Whether Chrome lets a window get small enough for the too-small note at
    100% zoom was recorded at the desk on 2026-09-29: asked for
    100 x 100, Chrome 154 on macOS gave 500 x 375, whose room fits a view of
    439 x 244, so on the two-display setup the note is not reached by a size alone.

  Each note goes when a later measure succeeds. `notePressed` never asks for
  fullscreen for view 0 in the window mode: making the tab fullscreen would
  bring back the Cmd+Tab problem and a view measured for another window. A press
  on the tab's note has its `mousedown` cancelled, as a press in the letterbox
  does, and a press that places the view again gives the view's canvas the
  focus, as a press on the picture does, so the next key reaches the remote;
  a press the Desk still refuses leaves the focus where it was (found by
  track C's review).
- **The status line.** While the tab's view is not its login size, the bar's
  status line reads `the monitor in this window is scaled to fit it; reconnect
  to size it to the window`. A picture that changed size with nothing saying
  why would read as a fault, and a reconnect is the way to a monitor the
  window's size (decision 2).
  - The line is one of two **standing lines**, with the hidden companion's
    ("Hidden windows"). Other code writes the same slot and clears it:
    `onStatus('connected')`, `'redirecting…'`, `sizeSettled`, the screens
    changing, and the flow's `live` action. After GNOME Remote Desktop's redirect, which every
    desk run goes through, a line written once would be gone while the view
    stayed stretched.
  - So the text comes from state, by one pure helper in `store.mjs`,
    `standingLine({ hidden, scaled })`: the hidden companion's text when there
    is one, else the scaled line when `scaled`, else none.
  - The page's `showStanding()` writes it when the line is empty or still
    holds the last standing line it wrote, and clears it when there is none
    and the line still holds one. So a line another writer put there, such as
    `the screens changed; …`, stays until one of them clears it.
  - It runs when either condition changes, and after each writer that clears
    the line: `onStatus('connected')`, `sizeSettled`, and the flow's `live`
    action, which is why `allScreensGoLive` measures the tab after it.
- **The Desk's new method**, `view_measured(view, room)`: pure in
  `remo-wasm/src/desk.rs`, with the class method in `lib.rs` and its reader
  in `options.rs`, like the others.
  - `room` is `{ left, top, width, height }` in CSS px on the screens, read by
    a new `options::desk_room`, whose errors name `room.width` and the rest.
  - **Its values are held by the constructor's rule with its floor at 0.**
    `Rect::whole` refuses a side under `MIN_SIDE` with the constructor's
    message (`one measured before it was laid out is 0`), and every message
    it makes starts `Desk:`. So it is split: `whole_as(who, at, min_side)`
    does the checking, and `whole` is `whole_as(WHO, at, MIN_SIDE)`. The room
    is read with `whole_as("Desk.view_measured", "room", 0)`: whole numbers,
    a negative side refused, and no floor, since a small room is an answer.
    `MIN_SIDE` is applied to the fitted view instead. A 0 x 0 room, a stage
    not laid out, then gets the too-small note rather than a refusal, which
    is harmless, since the stage is never hidden while the session shows.
  - **The fit.** With the view's size at login `(w0, h0)` and the room's `(W,
    H)`: when `W * h0 <= H * w0` the view is `W` wide and `floor(W * h0 / w0)`
    high, otherwise `floor(H * w0 / h0)` wide and `H` high. It is placed at
    `floor((W - w) / 2)` and `floor((H - h) / 2)` inside the room, all in whole
    CSS px, in 64-bit arithmetic.
    - The proportions are the view's at login, not the part's. They are the
      picture's as item 5 shows it, the part drawn into the box measured at
      login, and a window back at its login size gets exactly the login's
      view.
    - It scales up as well as down: a window made larger than at Connect shows
      its monitor larger, softer since the part has no more pixels.
    - It was the one geometric rule the Desk had that core did not. Nothing
      else letterboxed then: the desktop client of the time, since removed,
      stretched its window without keeping proportions while a resize waited.
      The rule was to move to core once anything else letterboxed, and it did,
      as `monitors::letterbox`, when one window on a touch screen came to fit
      the whole desktop (`docs/design/2026-10-20-phone-step-1.md`). The page
      computes nothing of the fit: it sizes the box by the answer and makes its
      margins from it ("The picture").
  - **Its answers.**
    - `{ left, top, width, height }`, the view on the screens, when the fitted
      view is whole, has sides of at least 200 CSS px (`MIN_SIDE`), lies inside
      that view's screen as given at login, and overlaps no other view where
      the Desk last placed it. The screen is checked first, then the overlap,
      against the other views' `measured`, never their `windows`: a gone
      view's live place is (0, 0, 0, 0), which `overlap` finds inside any
      rectangle that spans the origin.
    - On that answer the view's rectangle and pointer space, its device size
      at its ratio (`PixelRatio::device_size`, as `new` makes it), replace
      what the Desk had for it in **both** `measured` and `windows`.
      `Desk::pointer` takes a view as gone when the two differ, so writing
      `windows` alone would leave the view's own events mapping to nothing
      while the other view's drags still retargeted onto it. The prototype
      showed that dropping the `measured` write fails 5 of the native tests
      below, but the rule is stated, not left to them.
    - `undefined` when a side of the fitted view is under 200. A small window
      is something a user does, not a measurement gone wrong, so it is an
      answer, where the constructor's side under 200 is a refusal. Only
      `windows[view]` then becomes gone, as after `view_gone`.
    - A throw, naming the key or the rule, for anything else: a `room` value
      that is not a whole number or a negative side, a view not inside its
      screen, an overlap. Only `windows[view]` becomes gone then too, since its
      old place no longer holds and a page that forgot to take it away would
      go on mapping the pointer by it.
    - A `view` that is not the index of a view throws, naming `view`, and
      changes nothing, as for every method.
    - The answer's keys come from a `rect_fields`, beside `monitor_fields`,
      `point_fields` and `cursor_fields`, with a native test like theirs, and
      the class builds its answer from it. So the keys are pinned where `make
      check` runs, not only in the browser suite.
  - It leaves `monitors()`, the parts, the ratios and the cursors as they are.
    `view_back` restores the last place the Desk accepted, the login's or
    `view_measured`'s. The window mode never calls it for the tab, and item
    5's paths call it only for a view `view_measured` never moved.
  - The Desk keeps two things it does not keep today: each view's screen, as
    given at login, for the check, and each view's size at login, for the fit.
- **What it costs.** A monitor stretched smaller or larger than it was asked
  for, until a reconnect; the step across the border above; and a window made
  too small, moved off its screen or zoomed takes that monitor's input away
  until it is undone.
  - In a view shrunk below its part a hover cannot reach every remote pixel.
    The `Viewport` maps a pointer pixel `v` to `floor(v * desktop / space)`
    (`scale_axis`, `monitors.rs`), so in spike 2's window, at two thirds and
    a ratio of 2, one pointer pixel is 1.5 desktop pixels, and one column in
    three and one row in three are skipped. The last column and row are
    reached only by a drag past the edge: `(0, 1199.5, 665.5)` gives `(0,
    3598, 2336)` and `(0, 1250, 300)` gives `(0, 3599, 1240)`. At the login's
    size the pointer space is the part, and in a view scaled up every pixel
    is reachable.
- The fullscreen choice keeps item 5's rule: the tab out of fullscreen is gone,
  with `click to return to fullscreen`, and back when it measures as at login
  (`viewFullscreenChanged`). `tabWindowChanged()` is called from `inputView`
  and returns at its first line, so nothing is measured again and
  `view_measured` is never called.

## The bar and the overlay

- The bar stays, as item 5 settled it (its open question 3), under Chrome's
  toolbar: the tab's monitor is the viewport less 44 CSS px. `sizeLocked`, the
  Size handler's return on `ALL_SCREENS` and `allScreensOption` are unchanged.
- There is no control for the new choice in the bar (The choice, above).
- The status line gains two standing lines, the scaled monitor's and the
  hidden companion's, from `standingLine` ("The status line", above).
- The overlay is unchanged. Its `tab window` row reads `not fullscreen` in the
  window mode, which is the mode working; the desk check knows which mode it
  chose.

## Keys

- **No Keyboard Lock in the tab.** Keyboard Lock captures keys only while the
  focused top-level document has a fullscreen element (WICG Keyboard Lock 3.2),
  and only for the Fullscreen API's fullscreen (4.2).
  - Chromium's `KeyboardLockController::LockKeyboard` unlocks a `WebContents`
    that is not fullscreen (`keyboard_lock_controller.cc`).
  - `RequestKeyboardLock` goes through a permission request when
    `kKeyboardLockPrompt` is on, which during the companion's fullscreen would
    drop it.

  So at `companionFullscreen` the window mode locks Esc in the companion alone.
- **Esc.** In the tab it is an ordinary key. No command Chromium reserves is
  bound to Esc (below), so its `keydown` reaches the page, and `viewKey` cancels
  it and sends it to the remote, with no lock needed. In the windows phase an
  Esc in either window, with its document focused, still cancels, as in item 5.
  In the companion, item 5's lock applies: a short Esc reaches the remote, and
  one held for about 1.5 s ends the companion's fullscreen, whose view goes
  away as item 5's does.
- **Reserved commands.** Outside fullscreen,
  `BrowserCommandController::IsReservedCommandOrKey`
  (`browser_command_controller.cc`, Chromium main, read 2026-09-28) reserves
  these commands:
  - closing a tab or a window;
  - a new tab, window, incognito or isolated window;
  - restoring a tab;
  - selecting and cycling tabs;
  - quitting.

  On macOS their keys include these (the two files named, Chromium main, read
  the same day):
  - Cmd+W, Cmd+T, Cmd+N, Cmd+Shift+N, Cmd+Shift+T and Cmd+Q;
  - Ctrl+Tab and Ctrl+Shift+Tab (`accelerators_cocoa.mm`, 105-106);
  - Ctrl+PageDown and Ctrl+PageUp, Cmd+Shift+] and [, and Cmd+Option+Right and
    Left (`global_keyboard_shortcuts_mac.mm`, 117-122).

  Cmd+1 to Cmd+9 select a tab too, but that command is not on the list, so the
  page gets them. The tab's page never sees a reserved keydown, as the
  one-monitor page never has. So in the window mode:
  - Cmd+W in the tab closes the tab, and with it the session and the companion,
    as item 5 meant it to. `viewKey`'s Cmd+W exemption is not reached there, and
    stays for the companion and the fullscreen choice.
  - Cmd+T or Cmd+N in the tab opens a Chrome tab or window. The session's tab
    is hidden or loses the key window, and that `visibilitychange` or `blur`
    releases the tab's view and drops a Command held back for it (`metaGate`).
    So nothing reaches the remote and nothing is left held. Only the
    companion's Cmd+T reaches the remote, as Super+T.
  - Ctrl+Tab and Ctrl+PageDown in the tab never reach the remote. Ctrl does,
    since it is not held back, and is let go by its own keyup, or by the tab's
    hide when another tab takes over. From the companion both reach the remote,
    where they switch a terminal's or a browser's tabs.
  - Cmd+Q may leave Chrome's quit warning up with the tab still key. Whether the
    Command's release then reaches the page, as a Super tap, is a desk check by
    hand, since the automated check must not quit its browser.

  Off macOS the window mode is not the default (settled 7), and which keys
  Chrome binds to those commands there was not read for this item.
- The companion's keys are item 5's, fullscreen in both modes.

## Hidden windows

- **The fullscreen choice keeps item 5's hint** and its reason: Cmd+Tab can
  strand the tab's Space, and the companion then reads `the session's window on
  <label> is hidden: to bring it back, right-click Chrome in the Dock and
  choose "<tab title>"` (`… is hidden` off macOS). A session that ends meanwhile
  keeps the companion with the reason, that hint and `click to close this
  window`.
- **A hidden companion, in both modes** (settled 8). While the companion's
  document is hidden and the tab's is not, the bar's status line reads `the
  window on <label> is hidden: to bring it back, right-click Chrome in the Dock
  and choose "<companion title>"`, or `… is hidden` off macOS. It is a standing
  line ("The status line", above), so it is said again after a redirect and
  goes when the companion is visible again.
  - That is check 1's (b): an application's window on the external display's desktop Space,
    Cmd+Tab away, and back. It left the external display behind 4 times of 4, leaving from
    either window.
  - Item 5 had nothing for it and neither spike tried it. The bar is the one
    place on screen then, and a line there covers nothing.
  - It is in both modes, since (b) turns on the tab being key and on screen,
    which it is in either. No item 5 test reads the status line after hiding
    the companion.
  - That the Dock's window list brings the companion's Space back, as it did
    the tab's in spike 2, is checked by hand.
- **A hidden tab in the window mode** (settled 4). Check 1's (a) left the
  laptop on another application's full-screen Space 4 times of 4, so the
  companion shows item 5's hint as a single line at the top of its view, in
  place of item 5's note over all of it.
  - The line is the same note element, set at the top by CSSOM with its height
    left to its text, so the rest of the external display's picture stays in view.
  - It shows whenever the tab's document is hidden, which is item 5's
    condition for its note (the tab's `visibilitychange`). There is no
    condition on the
    focus: leaving from the laptop, check 1 found no window with the keys
    after Cmd+Tab back, so a line shown only while the companion had the focus
    would miss half the cases it is for.
  - It goes at the tab's `visibilitychange` to visible.
  - What it costs: it also shows whenever the tab is hidden for another
    reason while the user works on the external display. A local window over the tab reads
    `hidden` (check 1's (c)), and so does a minimised window, another
    application in full screen on the laptop, and another Chrome tab chosen
    in the tab's window. That is the cost settled 4 accepted: a line, not a
    note over the picture.
  - For the last of those, the Dock lists the window by the tab in front, not
    by the session's title. So on macOS the window mode's line ends `, or its
    tab, if another tab is in front`.

  The fullscreen choice keeps item 5's note unchanged.
- A session that ends while the tab is hidden is item 5's in both modes: the
  companion is kept, since the reason would otherwise be on a card nobody is
  looking at, with the reason, the hint and `click to close this window`. It
  closes, as today, when the tab is visible again or on a click.
- The tab's hide still releases the tab's input, in both modes.
- **The session's tab in the background** is new.
  - In the window mode the tab can be a background tab of its window: after
    Cmd+T, or a click on another tab. Item 5's stranded tab was hidden, but
    still the active tab of its window.
  - The decoders, their ledgers and the acknowledgements all live in that
    tab. If Chrome froze or discarded it, GNOME Remote Desktop would stop, and the external display with it.
  - Chrome's freezing and discarding rules for a background tab were not read
    for this item. The desk measures six minutes of it ("Checked at the
    desk"). If it finds the session frozen or discarded, master waits, and a
    remedy is designed first (settled 9): a note on the companion once the tab
    has been hidden longer than the stall takes, or the session's periodic
    work moved further off the tab, for example.

## Lifecycle, where the window mode differs

- A failure before the session is live closes the companion, brings the card
  back and removes the guards; there is no fullscreen to leave (`stop()` asks for
  `exitFullscreen` only when the tab's was granted).
- Disconnect and the session closing: `closeWindows` is unchanged. Its
  `exitFullscreen` runs only when `document.fullscreenElement` is set, which in
  the window mode it never is: the page asks for none, and macOS's own full
  screen is not the Fullscreen API. `unlockEscape` has nothing to unlock. The tab
  stays the window it was, with its title back, and the tab's view goes with
  its box, stretched or not.
- A redirect keeps the Desk, and with it the tab's view where it was last
  measured, stretched or not: the layout goes out again as sent at login
  (`LoginOptions::follow`), and `tabWindowChanged()` goes on as before. The
  scaled line, which `redirecting…` overwrites and `connected` clears, is said
  again after `connected` (`showStanding`).
- The companion's Cmd+W, the tab reloading or closing, and the screens
  changing are item 5's. After the companion's Cmd+W, which window Chrome makes
  key is not measured in the window mode.
- **The never-call list binds both windows in both modes.**
  `WebContentsImpl::ForSecurityDropFullscreen` (`web_contents_impl.cc`, 7892
  on) works in two passes:
  - it takes out of the Fullscreen API's fullscreen every window that has the
    calling window in its opener chain;
  - it then takes the caller and its openers out, and blocks them from entering
    fullscreen while the call's dialog or picker is up.

  What counts depends on the call:
  - a `focus()` (`DidCallFocus`), a dialog, `beforeunload`'s confirm and a file
    picker act on every display;
  - a window moved, resized or opened (`MoveWindowTo`, `ResizeWindowTo`,
    `ShowCreatedWindow`) acts only on the display it lands on.

  So a `focus()`, a dialog or a picker in an ordinary tab still ends the
  companion's fullscreen, and a `resizeTo` in the tab would reach no fullscreen
  on its own display and, by CSSOM View 4, do nothing anyway. The list stays
  exactly as it is, moves and resizes included, as house policy. The view
  follows the window the user moves; the page never moves it.

  The static guard and the runtime guards do not change. Only the runtime
  guard's message is reworded, from "would end fullscreen in both windows" to
  `can end these windows' fullscreen`, which is true in both modes.

## The fullscreen choice is item 5

With `allScreensTab` read as
`'fullscreen'`, the default off macOS:
- the flow is item 5's, step for step: `tabFullscreen` in Connect's click, the
  companion on Window Management 3.2.8's waiver, the macOS texts (`once to bring
  it forward, then again`), `click again` at every `companionFocus`, and Esc
  locked in both windows. `placement` and `companionBlur` are ignored;
- the tab is measured with `viewRect(window, stageEl)`, goes away at its
  fullscreen exit with `click to return to fullscreen`, and comes back through
  `viewFullscreenChanged`. Nothing is stretched, and `view_measured` is never
  called;
- the hidden tab shows the Dock hint, and `closeWindows` takes the tab out of
  fullscreen;
- the keys, the guards and the lifecycle are item 5's;
- the bar's line for a hidden companion is the one thing added ("Hidden
  windows").

What shows it: every flow test and page run item 5 has passes with its mode
stated and none of its assertions changed.
- The flow tests' `CONNECT` gains `tab: 'fullscreen'`. It already says `mac:
  true`, where an absent `tab` is now the window.
- `runPage` takes the mode and stores it in the fake's `remo.prefs` before
  the page's script runs, as a browser that chose it would have it. The fake's
  `navigator.platform` is `'MacIntel'`, so the stored value for the fullscreen
  choice is the one the page writes, the value that is not macOS's default.
- Item 5's helpers, `cWaiting` and those built on it, state `TAB_FULLSCREEN`
  unless a run asks for the window. The one item 5 run that presses Connect
  itself, "its Connect replaces a one-window attempt still logging in", states
  it to `runPage`.
- The fake's `window.open` throws in a run that stated no mode. So a run that
  starts a C session any other way fails, rather than falling into the
  default unnoticed.
- Every window-mode path in the page is behind one test of `allScreensTab`
  (for the tab's window changing, the first line of `tabWindowChanged`), and
  the flow's behind one test of the `tab` it read.

## Guards and runs

Each is written and seen failing before the code it holds,
in the commit that adds that code, except where it says it is a pin.
- `store.test.mjs` and `input.test.mjs`: the prefs and platform tests above.
- `store.test.mjs`, `standingLine`: the hidden companion's text wins over the
  scaled line, the scaled line shows alone, and neither gives none.
- `input.test.mjs`, the helpers, with the numbers above:
  - `viewportCorner`:
    - spike 2's window with and without its sample: (22, 148);
    - spike 3's maximised tab: (0, 126);
    - a fullscreen window: (0, 39), item 5's answer;
    - `from` in each case;
    - a sample at another geometry ignored;
    - a sample that disagrees with case 2 at the same geometry wins (DevTools at
      the bottom);
    - side chrome refused without a sample and taken with one;
    - `outerHeight` under `innerHeight` refused, and so is a value that is not a
      number.
  - `pointerSample` rounds a fractional difference and gives nothing for a
    position that is not a number. `sameWindow` compares all six numbers, and
    differs for each one changed alone.
  - `tabPlacement`:
    - spike 3's tab fills the laptop;
    - spike 2's is inside it;
    - a window at 1000 wide 1200 is outside;
    - a window partly below the bottom edge is outside;
    - a plain copy of a screen's numbers answers as the `ScreenDetailed` does;
    - a missing screen or a NaN gives `null`.
- `input.test.mjs`, the flow:
  - The window mode on macOS from Connect to live:
    - `[openCompanion]` in the Connect step;
    - then item 5's four actions and the one-click bar text;
    - the first `companionFocus` changes nothing;
    - `companionBlur` then `companionFocus` gives `click again`, on macOS only;
    - `[lockEscape 1, companion, wake]` at `companionFullscreen`;
    - `open.fullscreen` false throughout.
  - `placement: 'outside'` refused at Connect with nothing opened. `'inside'`
    gives the maximise advice, on macOS and elsewhere, and a `resized` with
    `'fills'` in `waiting` gives the plain text back. `null` gives the plain
    text.
  - A `tab` that is absent, `'FULLSCREEN'` or `true` is the window with `mac`
    true and the fullscreen choice with it false.
  - Every failure of item 5's list that the window mode can meet, against a
    happy path one step shorter (no `tabFullscreen`), each leaving nothing
    open. `window.open` returning `null` after Connect gives `the browser
    blocked the second window`, and a `fullscreenExit` of view 0 changes
    nothing.
  - Connect refuses an already fullscreen tab in both modes.
  - The random walk gains window-mode Connects, with blurs, focuses and
    placements. The next Connect after a window session starts in the mode it
    is given.
- `input.test.mjs`, the page runs (the fake DOM):
  - **The fake.**
    - It grows `outerWidth` and `outerHeight`, equal to the inner size for item
      5's fullscreen tab.
    - `runPage` takes the mode (above), an option that leaves
      `getScreenDetails` out of the tab, and an option for
      `navigator.platform`, `'MacIntel'` unless a run says otherwise.
    - `cWaiting` takes the mode, and for the window the maximised geometry:
      `screenY` 39, outer 1800x1130, inner 1800x1043, stage (0, 44, 1800, 999).
    - The fake `Desk`'s `monitors()` answers the run's layout, item 5's by
      default, and its `view_measured` logs its arguments and answers what the
      run gives it: a rectangle, `undefined` or a throw.
    - Pointer events dispatched on the tab's window carry `isTrusted`.
    - Its `dispatch` gives a `pointerdown` to the tab window's capture
      listeners before the target's own, as a browser's capture phase does
      (DOM, "dispatching events"). Today it calls the target's listeners
      alone, and a press on a view or a note would then never be sampled,
      unless each run arranged the order by hand.
    - The fake `Desk`'s `view_measured`, when it answers a rectangle, takes the
      view out of its `gone` set and makes the rectangle that display's view,
      as the real one makes the view a target again. On `undefined` or a
      throw it puts the view in `gone`. Without that, the run that moves the
      window back and expects the next press to go out would fail on the
      fake's `pointer`, not on the page.
  - **New runs**, each in the commit of the wiring it holds:
    - The switch off (C's first commit): Connect opens the companion and never
      asks the tab for fullscreen. Only `requestFullscreen in the companion`
      and `keyboard.lock(Escape) in the companion` are logged. This run fails
      first against A's hard-coded `TAB_FULLSCREEN`.
    - The switch on: item 5's Connect, and the choice is in `remo.prefs`.
    - The platform's default, with nothing stored: on `'MacIntel'` the switch
      is off and Connect opens the tab as a window; on `'Win32'` the switch is
      on, its hint says `on by default outside macOS`, and Connect asks the tab
      for fullscreen as item 5 does.
    - The switch is hidden with `getScreenDetails` left out, and shown with it.
    - On `'MacIntel'`, the switch ticked, then the theme and Swap Alt/Meta
      changed: `remo.prefs` still holds `allScreensTab: 'fullscreen'`. A
      save that left the platform out would drop it.
    - The measure (its own commit): Connect pressed after a trusted
      `pointerdown` on the tab's window at (900, 500) in the viewport and (900,
      626) on the screen. The Desk is given the tab's view (0, 170, 1800, 999),
      and the console has the corner's `debug` line, `from a pointer sample`.
      This run fails first against item 5's measure, which gives (0, 83, 1800,
      999) in this fake.
    - With no sample and no side chrome, the corner is the same, `from the
      window's chrome`. With side chrome and no sample, it ends at the
      refusal, with nothing left open.
    - A window across both screens is refused at Connect, and nothing opens.
    - The tab's window changed, each in the mid-session commit:
      - A resize to spike 2's window: after the settle, `view_measured(0, {
        left: 22, top: 192, width: 1200, height: 955 })`; given (22, 336, 1200,
        666), the view's box is 1200 x 666 CSS px with margins of 144 px above
        and 0 at the left, the status line has the scaled line, the console
        has the `debug` line, and a press on the view reaches the Desk's
        `pointer` and goes out. Back at the login's geometry and given the
        login's view, the box is 1800 x 999 and the line is cleared.
      - A move, `screenY` changed with no event, is measured again at the next
        pointer event in either view: `view_measured` is logged before that
        event's `pointer`. The same with no change measures nothing.
      - A window hanging off the bottom of its screen: the `'outside'` note,
        over the stage, `view_gone 0`, a press on the view sends nothing and
        is not cancelled, the box kept where it was, and `view_measured` is
        not called; moved back, the next press measures again and goes out.
      - The same after a stretch, as the desk measured it: stretched to spike
        2's window at (22, 61), then hanging off the bottom, where a click at
        GNOME's clock takes the view away and its press is dropped, then moved
        back to (22, 81), 20 px lower, as the desk left it. The fake lays the
        view's box out from its style, since it has no layout, and a point is
        on the view's canvas where the box is and on the stage around it; its
        Desk fits the view into each room as the real one does. A trusted
        `pointermove` then `pointerdown`, aimed at a point of the picture
        where it shows now, measures again at the move, and the press is on
        the view's canvas and goes out, mapped from the view the Desk placed,
        (22, 356, 1200, 666) as at the desk. With the box filling the stage
        while away, the first build, the press is on the stage and nothing
        goes out.
      - The same moved back with the pointer on the black above the view: a
        `pointerdown` there with no move before it, and after another hang a
        `pointermove`, each measures the window again and takes the note
        away, the press still cancelled at its `mousedown` and nothing sent.
      - The Desk answering `undefined`: the too-small note, laid over the
        stage (`position: fixed` at the stage's scrollport) while the box
        keeps its last size, wider than the stage; a rectangle after it
        sizes the box again, and puts the note back inside it. Throwing: the
        refused note with the Desk's message, the same way.
      - The tab's window moved onto the external display (`screenX` 1800 or more,
        `devicePixelRatio` 1, the tab's `currentScreen` the external display's, then
        `currentscreenchange`): the `'outside'` note naming the laptop, no
        zoom note, `view_gone 0`, and no `view_measured`.
      - The tab's `devicePixelRatio` at 2.2 on a screen at 2: the zoom note.
      - Side chrome with no sample after a resize: the button note; a trusted
        press on it measures again, `from a pointer sample`.
      - A press on any of the notes asks for no fullscreen.
      - A resize during the login measures nothing until go-live, and then
        once, after the flow's `live`, so the scaled line is in the bar at the
        end.
      - The tab hidden: a companion's pointer event measures nothing, though
        the tab's numbers changed; the tab visible again measures once.
      - Stretched, then a redirect (`onStatus('redirecting')`, `'connected'`,
        then `onResize` with the parts): the scaled line is in the bar at the
        end. With the companion hidden as well, the bar has the companion's
        line, and the scaled line comes back when the companion shows.
      - A press on the stage outside the view's box, after a stretch: the
        stage's `mousedown` is cancelled, nothing is sent, and a key after it
        still goes out. The fake does not move the focus, so what the cancel
        keeps is the desk check's to see; the run holds that the cancel happens and
        only for the stage itself.
      - The fullscreen choice: a resize of the tab out of fullscreen calls no
        `view_measured`, and item 5's note shows.
    - The companion hidden with the tab visible puts the Dock line in the bar,
      in both modes, and the companion visible again clears it.
    - A hidden tab in the window mode: the line at the top of the companion's
      view, and no note over it, with the companion focused or not, ending `,
      or its tab, if another tab is in front`; gone at the tab's
      `visibilitychange` to visible. A session that ends while the tab is
      hidden keeps the companion with the reason, the hint and `click to close
      this window`.
    - Disconnect closes the companion, and the tab was never fullscreen.
    - The maximise advice, as the desk measured it (after the desk check of
      2026-09-29): a tab `resize` whose window, at the event, has only its
      inner size new, and which settles to the screen's usable area with no
      event of its own, gives the plain text back once settled. The same
      maximise 1.9 s into a drag of the window's edge, so that the settle
      ends at its cap 100 ms later and reads it half updated, gives the plain
      text back once the window has been quiet for `SETTLE_QUIET_MS`, and
      tells nothing after: the companion's fullscreen is then measured at its
      own settle. Once the companion is fullscreen, in both modes, a tab
      `resize` still holds the measure back from the moment it comes (a pin,
      which the phase's condition fails without). In the fullscreen choice a
      tab `resize` while the companion waits holds nothing back after the
      companion's fullscreen (a pin, which the mode's condition fails
      without).
- `allScreensGuard` gains five checks. Each has a page it must reject, and each
  goes in the commit of the wiring it holds, with its `ALL_SCREENS_WIRING` entry
  and its `C_WIRED` line:
  - the `connect` event's `tab` is the page's `allScreensTab`, which is
    assigned from `prefs.allScreensTab`, in C's first commit. It rejects A's
    `tab: TAB_FULLSCREEN`, so it fails first, and it would reject a page that
    went back to a constant;
  - `measureWindows` calls `viewportCorner(`, in the measure's commit;
  - `inputView` calls `tabWindowChanged(`, in the mid-session commit;
  - `desk.view_measured(` joins the Desk calls C uses, called once, in
    `remeasureTab`, in the mid-session commit;
  - the stage has a `mousedown` listener that calls `preventDefault()` for a
    target that is the stage itself, in the mid-session commit.

  Its check that `window.open` is performed in `openCompanion`, and the tab's
  `requestFullscreen({ screen })` in `tabFullscreen`, in one function, still
  holds, since the fullscreen choice keeps that action. `wiringGuard` gains one
  entry in C's first commit: the page names `savePrefs(` once, in
  `storePrefs`, and `loadPrefs(` once, with `isMac`. `connectGuard` does not
  change.
- `remo-wasm/src/desk.rs`:
  - `windowed()` and `windowed_on_lg()` fixtures beside item 5's, with the
    numbers above. They cover the layout both ways and the parts, and, for the
    laptop, the five pointer cases.
    - These are pins, not failing tests: nothing in the constructor changes, so
      they pass at once. They are checked by mutation instead: with the
      fixture's view at item 5's top of 83, the layout's pins fail.
    - The 999 and 1439 in them are check 3's to stand behind, and check 3
      found both drawn to their last row and column at GNOME Remote Desktop's greeter.
  - `view_measured`'s native tests, written first, against `windowed()` with
    its parts `(0, 340, 3600, 1998)` and `(3600, 0, 3840, 1600)`. Every number
    below was worked out with core's own functions in the scratch crate:
    - the login's room gives the login's view, and every pointer case of
      `windowed()` answers as before;
    - the room (22, 192, 1200, 955) gives (22, 336, 1200, 666). Then
      `pointer(0, 600, 333)` gives (0, 1800, 1339), `(0, 1199.5, 665.5)` gives
      (0, 3598, 2336), `(1, -100, 400)` gives (1, 3600, 400), held at the external display's
      edge, and `(0, 1250, 300)` gives (0, 3599, 1240), held at the tab's;
    - the room (0, 210, 1800, 959) gives (36, 210, 1727, 959). Then
      `(0, 863.5, 479.5)` gives (0, 1800, 1339), `(1, -50, 400)` gives (0, 3572,
      735), `(1, -1, 400)` gives (1, 3600, 400), since a bar is no view, and
      `(0, 1800, 100)` gives (1, 3636, 310);
    - on the external display, `windowed_on_lg()` with its parts `(3600, 122, 3840, 1439)` and
      `(0, 0, 3600, 2260)`: the room (2000, 200, 1920, 1000) gives (2000, 340,
      1920, 719), the odd 1439 rounding down, and its centre, `(0, 960,
      359.5)`, gives (0, 5520, 840);
    - the rooms (0, 192, 300, 955) and (0, 192, 1800, 150) give no view, their
      fits being 300 x 166 and 270 x 150, and the view is then gone: `pointer(0,
      …)` gives none, and `(1, -100, 400)` gives (1, 3600, 400);
    - a 0 x 0 room gives no view, and is not refused;
    - the room (1000, 170, 1200, 900) is refused as not inside its screen and
      leaves the view gone; a `room.width` of 1200.5 is refused naming it, and
      so is a negative side, both with messages that start
      `Desk.view_measured:`; a `view` of 2 is refused naming `view` and leaves
      the Desk as it was;
    - `monitors()` is the same before and after each call, and `cursor(0, idx)`
      gives the same `key` and size before and after a stretch;
    - `view_gone(0)` then `view_back(0)` after a stretch gives the stretched
      view back;
    - a proptest: no room and no index panics; a view it answers lies inside
      its room, meets two opposite sides of it, and keeps the login's
      proportions to within a CSS px; a position at its centre maps into the
      view's part; and `monitors()` does not change;
    - `rect_fields` gives `left`, `top`, `width` and `height`, in that order,
      as the tests of `monitor_fields`, `point_fields` and `cursor_fields` do
      for theirs.
- `remo-wasm/tests/desk_browser.rs` reads `view_measured`'s answer's keys,
  `{ left, top, width, height }`, its `undefined` for a room too small, and its
  throws naming `room.width` and `view`. The keys are pinned natively by
  `rect_fields` as well; this is the class building its answer from it. It
  is compiled by `check_wasm` and run with `wasm-pack test --headless
  --firefox remo-wasm` on testhost, since item 5's waves left the file
  compiled only.
- `tools/browser_repro.py`'s doctest for `the browser blocked the second window`
  is a pin, not a failing test: `connect_outcome` already takes every `Use all
  screens: ` message for an attempt that ended without a session. With the
  prose it goes in as one commit. The doctests are not part of `make check`,
  so the testhost step below runs them.

## Build order

CLAUDE.md's parallel-agent rules apply:
- one worktree per track, branched from one base, with a disjoint file list
  each;
- agents sign normally, and report a boundary rather than cross it;
- `git stash` is forbidden in every prompt;
- branches are merged one at a time into item 6's branch, after which `git log
  --format='%G?'` shows only `G` and every merged branch is deleted.

`make check` runs on testhost for every track, at every commit. Master gets
item 6 only after the desk check.
1. **On master first**, one commit each:
   - this item;
   - CLAUDE.md, the rule first, merged into "Browser page" and "exists once":
     - the tab an ordinary window by default on macOS, the fullscreen choice
       elsewhere, and how the page decides macOS;
     - the corner of a view, and where the window's numbers belong;
     - the tab's view following its window, stretched with its proportions
       kept, the fallbacks that take it away, and `view_measured`'s fit as the
       one rule the Desk has that core does not;
     - the reserved keys and the one lock;
     - the never-call list as the source has it;
     - the hidden windows.

     With it goes the prefs schema in
     `docs/design/2026-09-22-web-client-ui.md`, which is the same rule written
     down twice: the field, its platform default, and its absence when it is
     the default.
   - the todo.md entry, pointing at this plan.

   The three checks ran on 2026-09-28, before this item was committed, and
   their results are in it ("Three checks came first"), so nothing below
   waits on them, and CLAUDE.md's sentence on a hidden tab in the window mode
   is written from check 1's result from the start.
2. **Wave 1**, three tracks:
   - **A, page helpers**: `static/input.mjs`, `static/store.mjs`,
     `static/store.test.mjs`, and `static/input.test.mjs` above "Guard: the
     page connects through connectAttempts" (the helpers and the flow). It
     also makes two edits to `static/index.html` in one commit (below): the
     `tab:` field of `allScreensWindows`' `connect` event, and `TAB_FULLSCREEN`
     added to the page's import from `./input.mjs`. B and D do not touch that
     file, and C starts after A merges, so the tracks stay disjoint.

     Commits:
     - `macPlatform`, and the `allScreensTab` preference with `TAB_WINDOW`,
       `TAB_FULLSCREEN`, `normaliseAllScreensTab`, the platform argument of
       the prefs functions and `allScreensTabHint`;
     - the measurement helpers: `windowGeometry`, `sameWindow`,
       `pointerSample`, `viewportCorner` and `tabPlacement`;
     - `standingLine` in `store.mjs`, the bar's standing lines by priority;
     - the flow's window mode: `tab` and `placement` in the `connect` event,
       `start()`, the texts, the advice, `companionBlur`, and the one lock.

     The flow commit is what makes an absent `tab` mean the window on macOS, so
     it also makes the page state item 5's mode: it adds `tab: TAB_FULLSCREEN`
     to `allScreensWindows`' `connect` event in `static/index.html`, and
     `TAB_FULLSCREEN` to the page's import from `./input.mjs`. Without them
     the unchanged page, which the fake runs as macOS, would fall into the
     window mode, and item 5's page runs would fail on track A and on
     item 6's branch until C merged. The review prototype showed exactly three
     going red: the tab's `requestFullscreen`, the tab still fullscreen after
     the companion's Cmd+W, and the overlay's `tab window=fullscreen`. With
     the two edits, all of them pass. The commit's
     first test line is `CONNECT`'s `tab: 'fullscreen'`, so that every item 5
     flow test runs against the fullscreen choice from then on.
   - **B, wasm and core**: `remo-wasm/src/desk.rs`,
     `remo-wasm/src/lib.rs`, `remo-wasm/src/options.rs`,
     `remo-wasm/tests/desk_browser.rs`, and
     `remo-core/src/display/monitors.rs` for a doc comment only. Commits:
     - the `windowed()` and `windowed_on_lg()` pins;
     - `Desk::view_measured` in `desk.rs`, with its native tests written first
       and seen failing: `Rect::whole` split into `whole_as`, `fit`, the two
       things the Desk now keeps, and `rect_fields` with its test;
     - the class's `view_measured` in `lib.rs`, building its answer from
       `rect_fields`, `options::desk_room`, and `desk_browser.rs`'s test, run
       with `wasm-pack test` on testhost;
     - the doc comments, which say "the window" where they say "the fullscreen
       window", or change meaning: `Desk`'s module doc; `MIN_SIDE`, which now
       says a small room is an answer and a small measurement a refusal; the
       `measured` field, "each view as it was measured", which becomes where
       the Desk last placed it; `Desk::pointer`'s test of a gone view, which
       compares `windows` with `measured`; `DisplayRequest`; `view_gone`;
       `view_back`, "back where it was measured at login", which becomes where
       the Desk last placed it; the class in `lib.rs`; and
       `LocalDisplay::window`.
   - **D, docs beside the code**: `remo-proxy/readme.md` and
     `tools/browser_repro.py`.
     - The README's gateway notes: the tab is a window by default on macOS, and
       there a CSP `sandbox` without `allow-popups` shows as the blocked second
       window before anything is fullscreen; elsewhere as before.
     - The script's prose, which says today that the tab's
       `requestFullscreen` is refused, now true off macOS only, and the
       doctest pin.
3. **Wave 2**, after A and B merge, one track. C's page runs use a fake Desk,
   but the branch it hands the desk is the whole build, so it waits for both:
   - **C, the page**: `static/index.html`, `static/input.test.mjs` from "Guard:
     the page connects through connectAttempts" down (the guards and the runs),
     and `docs/test-server.md`. Each commit has its runs first, and each new
     guard entry goes in the commit of the wiring it holds:
     - `isMac` from `macPlatform`, above the prefs, which now take it, with
       `loadPrefs(localStorage, isMac)` and `storePrefs` at every save; the
       switch and its hint; the `connect` event from `prefs.allScreensTab` in
       place of A's `TAB_FULLSCREEN`, and `placement`. The fake's mode and
       platform go in with it, so that every item 5 run states the fullscreen
       choice and keeps its assertions. This commit also adds the switch's,
       the platform's and the saved choice's runs, the guard entry for `tab`
       and the `wiringGuard` entry for `savePrefs(`. Its "switch off" run
       fails first against A's hard-coded value, and so does the `tab` entry;
     - the measure: the sample listener, `viewportCorner`, the placement
       refusal, the corner's `debug` line, and what the page keeps of the
       measure, with the fake's capture phase for `pointerdown` and the guard
       entry for `viewportCorner(`;
     - the tab's window mid-session: `tabWindowChanged()` and its five
       triggers, `remeasureTab()`, `desk.view_measured`, the box's size and
       margins, the box filling the stage while the view is away (kept at
       its last placement instead since the desk check of 2026-09-29, "When
       the view is taken away"), the notes
       that take the view away, the stage's `mousedown`, and `showStanding`
       with the scaled line. The fake `Desk`'s `view_measured` goes in with
       it, and the guard entries for `inputView`, `desk.view_measured(` and
       the stage's `mousedown`;
     - `companionBlur` and the tab's `resized` with `placement`;
     - the hidden windows: the bar's line for a hidden companion in both
       modes, and the window mode's line for a hidden tab;
     - `docs/test-server.md`'s "Use all screens", for the window, the choice,
       the platform default, the stretch, the test account and the harness
       below.
4. **Then** testhost's headless loops, the desk check, and this item marked done,
   with todo.md.

## Checked at the desk

Mostly automated, with spike 3's harness approach and
nobody at the keyboard, against GNOME Remote Desktop on testhost: the system credential for the
greeter, and the test account for a GNOME session. **Logged-in checks can now
be automated**: the test account's credential is in testhost's `.env` as
`RDP_TEST_USER` and `RDP_TEST_PASSWORD`, so the harness logs in at GNOME Remote Desktop's greeter through the page, as a
user would, and GNOME Remote Desktop's second redirect takes the session to that account's
desktop, where both monitors change. The automated run has DevTools attached,
so what depends on nothing being attached is check 2's (the clicks, answered)
or the by-hand pass's (possibly a background tab's freezing).
- **Setup.**
  - A proxy built from item 6's work on testhost, serving HTTPS on 9000:
    `make serve_tls LISTEN=<testhost's address>`, from a separate checkout. It
    kills whatever listens on 9000, the desk proxy included, so the
    maintainer is asked first.
  - The desk harness beside spike 3's, kept outside the repository: `c_desk_auto.py`,
    with the `desk` Swift tool, which gains a `key` command for a keystroke through
    the HID event tap.
  - It starts its own Chrome with exactly spike 3's flags: remote debugging on
    a loopback port, a fresh `--user-data-dir`, `--no-first-run` and
    `--no-default-browser-check`. It adds no certificate flag:
    `--ignore-certificate-errors-spki-list` is one of Chrome's bad flags, whose
    infobar sits between the toolbar and the page and does not expire
    (`bad_flags_prompt.cc`, 83-112 and 287-296), and it would move every
    number below. The proxy's self-signed certificate is accepted over the
    protocol instead (`Security.setIgnoreCertificateErrors`). If that does
    not take, the run goes over the SSH tunnel to `http://localhost:9000`.
  - It grants `windowManagement` for the page's origin
    (`Browser.grantPermissions`) and opens the page with
    `?debug=1&log=debug`. Its first check is that the page is a secure context
    and reads the grant, and that `navigator.platform` reads as macOS, so the
    window is the default it runs.
  - It reads "Displays have separate Spaces" from `defaults read
    com.apple.spaces spans-displays`, not from `NSScreen`.
  - Both credentials go into the harness's environment, read from testhost's
    `.env` over SSH, and never into its output or its report. The target is
    GNOME Remote Desktop on testhost, port 3389.
  - **The test account.** Before it logs in, the harness checks over SSH that
    the account has no session running (`loginctl list-users`), since GDM
    otherwise asks to log that session out, and on 2026-09-28 doing so closed
    the new remote session too (`docs/test-server.md`). A session found
    running stops the run for the maintainer; the harness does not log it out.
    At the end it logs the account out through the session itself, with
    GNOME's log-out dialog (Ctrl+Alt+Delete, GNOME's default), so the next
    run finds none.
  - The external display is connected, the terminal has a window on the laptop, and nothing else
    of the maintainer's is in front. The Mac is on its charger, and that is
    recorded.
- **Before every Connect**, the harness records:
  - the tab's six window numbers, the placement they give against its
    screen's, and `outerWidth - innerWidth` and `outerHeight - innerHeight`.
    Anything but 0 and 87 is a harness fault, such as an infobar or a bar, not
    a finding;
  - the expected layout, worked out from that geometry by the real `Desk` in
    the scratch crate, so that a chrome of another height is not taken for the
    corner rule failing. The numbers below are those for 87.
- **The run, window mode first.**
  - It sets the tab's bounds to the laptop's usable area
    (`Browser.setWindowBounds`, as spike 3's layout 3) and checks that the tab
    has the focus (`document.hasFocus()`).
  - It fills the card over the protocol with the system credential, then
    clicks Connect through the event tap. That is a real click, with the
    activation `window.open` consumes and the pointer sample.
  - A capture listener the harness puts on the tab first records that click's
    `clientX` and `clientY`. The harness knows where on the screen it clicked,
    so the corner it expects is that position less those: a check of the
    sample that does not go through the page's rule.

  Then it reads, and records in its report:
  - the companion opened on the external display, and whether it had the focus at once (each
    window's `document.hasFocus()`). The clicks it takes are recorded, not
    judged, since DevTools lets the first through;
  - the tab never fullscreen, and the console's `Escape is locked in the window
    on External Display`, with no lock logged for the tab;
  - `Use all screens: the tab's corner is 0,126, from a pointer sample`;
  - the overlay's `layout sent` `7440 × 2338, 2 monitors`, `monitor 1` `3600,
    -340, 3840 × 1600` and `part 0` `0, 340, 3600 × 1998`, and the same after
    GNOME Remote Desktop's redirect to the greeter;
  - pictures at the greeter, where only the primary's picture changes
    (`docs/test-server.md`): view 0's `pictures` rising, and view 1's at 1 or
    more, its first full frame;
  - **the login**: it types the test account's name and password into the
    greeter through the event tap, on the tab's view, which shows the primary,
    and presses Enter. After GNOME Remote Desktop's second redirect: the same layout and parts
    in the overlay; both views' `pictures` rising, with a desktop on both
    monitors; each view canvas's four corner pixels opaque, read over the
    protocol from the canvas in each window, which is a picture drawn to its
    edges; a screenshot of each display (`screencapture -D`) kept with the
    report;
  - **a clock on the external display**, through the page's own keys, as a user would make
    it: Super, `terminal`, Enter; `watch -n1 date` and Enter; Super+Shift+Right,
    GNOME's default for moving a window to the monitor on the right. The
    companion's canvas, read over the protocol once a second, then changes
    every second;
  - Cmd+Tab:
    - eight rounds to the terminal and back, four leaving from each window, as spike
      3's, with both screens back each time by macOS's own window list and
      Spaces;
    - then check 1's (a) and (b), one round from each window, with TextEdit
      placed as check 1 placed it;
    - after each: each window's `visibilityState` while away; in (a), if the
      laptop stayed behind, the line at the top of the companion's view and
      no note over it; in (b), if the external display stayed behind, the bar's
      hidden-companion line; and the session live with `queued` at 0 B.
  - **The tab's window changed**, each over the protocol
    (`Browser.setWindowBounds`) and then read, the expected views worked out by
    the real `Desk` in the scratch crate from the geometry the harness read. If
    Chrome or macOS clamps bounds the harness asked for, it records what it got
    and leaves that case to the by-hand pass:
    - made spike 2's size and place, (22, 61) 1200x1086: after the settle, the
      `debug` line `the tab's view is now 22,336, 1200 × 666`, the view
      canvas's box 1200 x 666 at (0, 144) in the stage and black above and
      below it in the display's screenshot, and the bar's scaled line;
    - a click through the event tap in the black above the view, then Super:
      GNOME's Activities overview opens, read as the tab's canvas changing,
      and Super again closes it. A key that reaches the remote after a press
      in the letterbox is the focus kept on the view;
    - a click through the event tap on GNOME's clock, at the top centre of
      the primary's top bar where the stretched view shows it: the calendar
      opens under it, read as the tab's canvas changing below its top centre,
      and Esc, which in the window mode reaches the remote, closes it. That is
      a click landing where the stretched view shows its target, with no
      pointer logging needed;
    - moved 20 px down with its size kept, checked by reading its outer size
      after the move: after the next click on the view, the `debug` line gives
      (22, 356, 1200, 666), and no note shows;
    - moved to hang 100 px below the laptop's bottom edge: after the next
      click, the `'outside'` note, and that click opens no calendar; moved
      back, the next click measures again and opens it;
    - moved onto the external display, its left edge at 1900: the `'outside'` note naming
      the laptop, and no zoom note, in the tab's console and on its page.
      Where macOS shows a window moved onto a screen whose Space is the
      companion's full screen is recorded. Moved back and maximised: the
      login's view;
    - made as small as Chrome allows, asked for 100 x 100: the bounds Chrome
      clamps it to are recorded, so the design can say whether the too-small
      note is reachable at 100% zoom. The too-small note if the fit is under
      200 CSS px either way, its text inside the display's screenshot of the
      window, and otherwise the view the harness's `Desk` gives. Then 300 px
      wide, or as narrow as Chrome allows, the same way. Maximised again: the
      login's view, (0, 170, 1800, 999), no note and no scaled line.
  - Keys, each keydown's arrival read by a capture listener the harness puts on
    each window. The listeners go on after the login, so the password typed at
    the greeter is in no record:
    - Cmd+T through the event tap with the tab key. A new Chrome tab opens, the
      session's tab is hidden, and the companion stays fullscreen with the
      hidden tab's line at its top, ending `, or its tab, if another tab is in
      front`, and nothing over the rest of its view.
    - The harness then stays in the new tab for six minutes. Before, it puts a
      Page Lifecycle `freeze` and `resume` listener on the session's
      document; during, it reads the companion's canvas once a second, where
      the clock should change every second; after, it reads
      `document.wasDiscarded`, the overlay's summed `frames` and `queued`.
      Then it closes the new tab over the protocol, and reads the overlay's
      `held keys` at 0 and `queued` at 0 B. A frozen or discarded session, or
      a clock that stopped, is a finding for the maintainer before anything
      merges (settled 9).
    - Ctrl+Tab and Ctrl+PageDown in each window: the Tab and PageDown keydowns
      reach the page in the companion and not in the tab.
  - `matchMedia('(display-state: maximized)')` and `(display-state:
    fullscreen)` in the tab, for the record.
  - Disconnect: the companion closed, the tab an ordinary window, and the card
    with `Disconnected`. Then a Connect again for the runs below, which log in
    the same way and log out at the end.
- **Then density off**, the same Connect. The run expects:
  - `layout sent` `5640 × 1600`, `monitor 1` `1800, -170, 3840 × 1600`, and
    `part 0` `0, 170, 1800 × 999`;
  - view 0's corner pixels opaque, which is its 999th row drawn.
- **Then the tab maximised on the external display**, the companion on the laptop: `monitor
  1` at `-3600, -122`, union `7440 × 2260`, and view 0's 1439th row drawn.
- **Then Connect by Enter**, after a reload, with no pointer event in the tab
  since. The harness fills the card and focuses the password field over the
  protocol, and presses Enter through the event tap. It expects the same
  layout as the first run, and the corner's line `from the window's chrome`.
- **Then the window not maximised** (spike 2's 1200x1086 at (22, 61)):
  - the bar's maximise advice;
  - the bar's plain text back once the harness maximises the window while the
    companion waits for its click;
  - in a second Connect, left as it is, `monitor 1` at `2400, -384`.
- **Then a window across both screens**: Connect refused with `move this window
  fully onto one screen`, and nothing opened.
- **Then the fullscreen choice**, the switch ticked through the page, Connect
  clicked through the event tap. This is the fullscreen choice's regression
  check:
  - the tab's `requestFullscreen`, and locks in both windows;
  - item 5's layout (`3600, -166`);
  - both windows fullscreen through two Cmd+Tab rounds, with what each screen
    shows recorded. Spike 3 found the tab's screen left behind; that is this
    choice's known cost, not a failure;
  - the tab's window taken out of fullscreen by the harness: item 5's `click
    to return to fullscreen`, and no `the tab's view is now` line;
  - Disconnect taking the tab out of fullscreen.
- **What the answers change.**
  - Cmd+Tab not bringing both screens back with the real page, in spike 3's
    configuration: item 6's premise fails, and the run stops there for the
    maintainer. In (a) or (b), a screen left behind is check 1's finding
    again, and what is checked is the line that says so.
  - A corner from the sample that disagrees with the click's own position, or
    a layout other than the one the harness worked out: the corner rule is
    wrong on the two-display setup, and nothing is merged.
  - A stretched view other than the one the harness's own `Desk` gives for the
    room it read, or a click through it that misses the clock: the fit and the
    pointer disagree, and nothing is merged.
  - A corner pixel not drawn on an odd monitor: check 3 was wrong about the
    greeter's first frame or about GNOME Remote Desktop, and nothing is merged until the even
    rule is designed.
  - The session frozen or discarded in the background: master waits, and a
    remedy is designed first (settled 9).
  - The tab reading hidden while the terminal covers it: expected from check 1's
    (c), and the companion's line shows meanwhile. Recorded; its cost is the
    one settled 4 accepted.
- **By hand, briefly, no DevTools, no harness**, logged in to GNOME as the test
  account or another user with no session running (`docs/test-server.md`),
  with `watch -n1 date` on the external display's monitor as the clock:
  - the external display's clock ticking with the session's tab in the background for six
    minutes, after a Cmd+T, since the automated six minutes had DevTools
    attached and whether that changes Chrome's freezing or discarding was not
    read;
  - the remote pointer under the real one on both screens, in the login's
    view and in a view stretched smaller and larger, with the cursor kept at
    its size in both;
  - a window dragged across the border both ways with no vertical jump, which
    is what the corner rule is for; then, after moving the tab's window 20 px
    from the laptop's right edge and back to it, the step of settled 1, seen
    and recorded;
  - Option-click on the tab's green button, and then Window > Zoom, each from a
    smaller window, maximising without a Space. After each, the next Connect
    shows no maximise advice, which is `tabPlacement` reading `'fills'`: the
    window then has exactly its screen's usable area;
  - View > Always Show Bookmarks Bar mid-session: the view stretched to the
    shorter stage, with black at its sides; undone, the login's view back;
  - View > Zoom In mid-session: the zoom note; View > Actual Size: the view
    back. The page cancels Cmd+plus in the view, so this is Chrome's menu;
  - check 1's (a) and (b) with a physical Cmd+Tab, leaving from each window,
    since spike 3 once found the scripted press more pessimistic than a
    physical one: what each screen shows after, the companion's line in (a),
    and in (b) the companion brought back through the Dock's window list, as
    the bar's line says;
  - Cmd+Q in the tab with Chrome's quit warning on: whether a Super tap reaches
    the remote (Activities opens).
- **Headless on testhost, on the same build:**
  - step 2's and step 3's lists;
  - `tools/browser_repro.py` exiting 0;
  - `--display "Use all screens" --expect-refusal` ending at `Use all screens:
    needs a second screen` with no session;
  - `python3 -m doctest tools/browser_repro.py`;
  - `wasm-pack test --headless --firefox remo-wasm`, for `desk_browser.rs`.

### Checked on 2026-09-28 and 29

- **Automated**, with the desk harness's `c_desk_auto.py` (kept outside the repository), Chrome
  154 on macOS 26, the laptop and the external display, against GNOME Remote Desktop on testhost with the system credential
  and the test account. A first full run on item 6's branch passed every check the design names as a blocker (Cmd+Tab 20
  of 20, the corner and the layout against the harness's own `Desk` in every
  configuration, the odd monitors drawn to their last row, a click through a stretched
  view on GNOME's clock, six minutes in a background tab neither frozen nor discarded,
  the fullscreen choice 43 of 43), and 22 checks the harness got wrong; its fixes and
  reruns left two
  failures that were the page's: a window moved away and back took its first click
  only to be placed again, and the maximise advice read the tab's window half-updated
  and stayed. Both fixed test-first; the rerun of the steps they touch, with density off
  and the tab on the external display, on item 6's head, passed 151 of 151.
- **By hand**, by the maintainer on 2026-09-29, in their own Chrome with nothing
  attached, logged in as themselves, over a proxy built from item 6's head: the list above,
  physical Cmd+Tab included, all as expected. One observation, not a failure: a tab
  window made larger than at login shows the monitor at its login size with black
  around it, where the desktop client of the time (since removed), which asked the
  server for a new size, filled its window. That is decision 2 as this item kept it; asking GNOME Remote Desktop for a new layout
  mid-session is the follow-up (`todo.md`).

## Not in this step

- Asking the server for a new layout when the tab's window changes. The layout
  is fixed at login (decision 2), and a reconnect is the way to a monitor the
  window's new size.
- Scaling the cursor with a stretched view.
- Windows and Linux desk passes. Until one, their default is the fullscreen
  choice (settled 7), and the window mode is theirs only by choice. A window
  whose frame has sides needs a pointer sample, so Connect by Enter is
  refused there with its reason. The reserved commands are whatever Chrome
  binds there, and neither platform is at the desk.
- Telling macOS's own full screen from maximised (`display-state`, if Chrome
  exposes it; or an outer size equal to the inner with no
  `fullscreenElement`, which a hidden toolbar gives), to warn that it brings
  the Cmd+Tab problem back.
- A control in the session bar for the choice.
- A remedy for a session frozen in a background tab, unless the desk finds one
  is needed, in which case it comes first (settled 9).
