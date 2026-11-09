# Full screen gives the remote desktop every key (2026-10-22)

## The ask

The maintainer, from Chrome on Windows (2026-10-22): Ctrl+W, meant to delete a word in the terminal, closes the Chrome tab. And, asked for
the alternatives: whether full control of the keyboard is possible without full screen.

## What the browsers do (read from source, 2026-10-22)

The page already cancels every key it sends, Ctrl+W included. The browser acts first.

- **Chromium, an ordinary tab** (`BrowserCommandController::IsReservedCommandOrKey`,
  `chrome/browser/ui/browser_command_controller.cc`, main): the commands
  `IsReservedCommand` names (closing a tab or window, new tabs and windows, restoring a
  tab, switching tabs, quitting: Ctrl+W among them; the 2026-09-28 design's reading) are
  reserved: the browser runs them before the page sees the key
  (`BrowserView::PreHandleKeyboardEvent`), and `preventDefault` cannot stop it.
  Deliberate since Chrome 4 (crbug 41081444): a hung page must not hold the tab. No
  setting, policy, flag or extension changes it.
- **Chromium, full screen, F11 included:** "all commands except for IDC_FULLSCREEN and
  IDC_EXIT should be delivered to the web page" (crbug 40501396). On macOS only while the
  toolbar is hidden. So in full screen the page gets Ctrl+W with no Keyboard Lock.
  Confirmed by the maintainer with F11 on testhost's deployment: Ctrl+W deleted the word.
- **Chromium, an app window** (`TYPE_APP`, `TYPE_APP_POPUP`: an installed web app,
  "Install page as app", `chrome --app=URL`): "In Apps mode, no keys are reserved." Every
  shortcut reaches the page outside full screen. Not built now (the maintainer, 2026-10-22:
  the app window skipped for now); it would be a web app manifest and two icons served by
  the proxy.
- **Firefox** (`GlobalKeyListener::IsReservedKey`, `dom/events/GlobalKeyListener.cpp`;
  `browser/base/content/browser-sets.inc.xhtml`, main): `key_close` (Ctrl+W) and
  `key_closeWindow` are `reserved="true"`, which the per-site "Override keyboard
  shortcuts" permission never reaches (it governs the keys without the attribute). The
  one exception in the code is fullscreen Keyboard Lock, which Firefox now implements
  (`HasFullscreenKeyboardLockEnabled`); View:FullScreen stays reserved.
- **Keyboard Lock** (WICG Keyboard Lock 4.2): only under a JavaScript-initiated full
  screen, never under F11. `lock()` with no list captures every key the OS lets through
  (3.2); a locked Escape leaves full screen by press-and-hold (3.2, 7), and the browser
  may say so on screen (4.1; Chrome does). Alt+Tab and the Windows key go to the page
  only with the lock; Chrome's own full screen already hands over its own shortcuts.

So the page can have the keys in full screen, in Chrome, Edge and Firefox, and nowhere
else that is a tab. "Full control" outside full screen exists only in an app window,
in Chromium alone.

## Decisions (the maintainer's, 2026-10-22: go ahead, with Esc locked and no app window)

1. **The bar's Full screen button is on every bar**, not only a touch screen's: wherever
   the document may go full screen (`document.fullscreenEnabled`), on every edge, lying
   or standing, and not in Use all screens, whose windows are full screen their own way.
   Its words: `Full screen` and `Leave full screen`; its explanation (`data-why`, the
   lying bar's title and the standing bar's tip), out of full screen: "Keys the browser
   keeps, Ctrl+W and Alt+Tab among them, reach the remote desktop in full screen"; in it:
   "Hold Esc to leave".
2. **Full screen asks Keyboard Lock of every key** (`navigator.keyboard.lock()` with no
   list), Escape included: a remote desktop needs Esc as a key, and the bar's button is
   the other way out. The lock follows the document's full screen (the `fullscreenchange`
   event): asked when the document goes full screen, let go when it leaves, so a lock
   never outlives the full screen the spec ties it to, and an F11 full screen, which
   fires no event, asks nothing (it cannot be locked, and Chrome hands its own shortcuts
   over anyway). A browser without `navigator.keyboard` (Firefox before the lock, Chrome
   on Android, Safari) gets full screen without it, logged at `info`, with nothing else
   different.
3. **A session's end leaves full screen** on every platform, as it did on a touch screen,
   so the card is never full screen and the lock goes with the session.
4. **One rule, pure and tested:** `fullScreenKeys(full, allScreens)` in `input.mjs` answers
   the button's words and explanation and whether the lock is wanted; the page reads it
   in the one `fullscreenchange` handler and when the button is shown.
5. Use all screens keeps its own lock of Escape alone (`lockEscape`,
   `docs/design/2026-09-28-use-all-screens-window.md`): its windows are full screen for
   the layout, and a lock of every key there was never measured. The one-window rule
   answers `lock: false` while Use all screens runs, and the button is hidden.

## Firefox's lock (R2-21, 2026-11-06)

The release review (R2-21 of `docs/audit/2026-11-06-release-review/`) found
Firefox handing over no key in full screen. Firefox has no `navigator.keyboard`
(Firefox 159, measured headless on testhost: undefined with
`dom.fullscreen.keyboard_lock.enabled` on or off); its fullscreen Keyboard Lock
is `requestFullscreen`'s `FullscreenOptions.keyboardLock`, whose
`FullscreenKeyboardLock` takes `none` and `browser` and refuses `system`, and
which the page never asked for. Its exit bubble under the lock reads "Exit
Full Screen (Press and hold Esc)" (`fullscreen-keyboardlock-exit-button` in its
`browser.ftl`). Decision 2's "Firefox before the lock" took the lock for
`navigator.keyboard`'s.

- **The one-window request asks for it**: `requestFullscreen` is given
  `keyboardLock: 'browser'` (`fullScreenAsk` in `input.mjs`). Chromium and
  Safari know no such member and ignore it; Use all screens' requests ask for
  none.
- **Whether it was taken is known by its read**: a browser reads the
  dictionary members it knows before `requestFullscreen` returns, and Firefox
  reads `keyboardLock` only while its lock is on (measured: read with the pref
  on, not with it off), so the page knows its browser's lock from the first
  request: `system` (`navigator.keyboard`, known at load), `browser`, or
  `none`. A request is not made only to find out: a probe on a detached element
  would fire `fullscreenerror` and a console warning at every load.
- **The words promise only that lock** (`fullScreenKeys(full, allScreens,
  lock)`): `system` keeps decision 1's words; `browser` says "Keys the browser
  keeps, Ctrl+W among them, reach the remote desktop in full screen" and "Hold
  Esc to leave", since Alt+Tab and the Windows key stay the system's; none,
  Safari's or Firefox's with the lock turned off, and a browser not yet asked,
  say "The remote desktop fills the screen" and "Press Esc to leave". Logs says
  which: the browser's own shortcuts, or no Keyboard Lock.
- What Firefox's lock hands over at the desk (Ctrl+W in a remote terminal, Esc
  tapped and held), and on macOS, is the maintainer's check. The README's
  keyboard list and browser table promised every key in Firefox; they are to
  say what is written here.

## Checks

- `make check`: `fullScreenKeys`' table in `input.test.mjs`; the page run of a desktop
  bar: the button shown, a click going full screen and logging `keyboard.lock()`, a click
  back logging `keyboard.unlock()`, Disconnect in full screen leaving it; the touch bar's
  run as before.
- The maintainer from Chrome on Windows on testhost's deployment (2026-10-22):
  it all worked. Ctrl+W in a terminal, Alt+Tab, Esc tapped and Esc held, all as
  designed.
