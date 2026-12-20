# Desktop size offers what can run

Decided 2026-10-29, the maintainer's ask, of the card window's `Use all
screens (needs a second screen)`: the setting hidden where no second screen is found, and, like Two monitors, hidden in a session if it cannot change there

## What was there

- **Before connecting**, the window's Display listed Use all screens always.
  Where it could not run, it was off with the reason in its own text, as item
  5 of `docs/design/2026-09-25-browser-multi-monitor.md` has it ("When it is
  offered"): `(not in this browser)`, `(needs a second screen)` and so on.
- **In a session**, the session window's Desktop size listed Two monitors in
  this window and Use all screens always. In a session of one desktop both
  were off, reading `(reconnect to use)` or the reason Use all screens could
  not run (`twoMonitorsOption`, `allScreensOption`).

## Can they change during a session?

No. Both are a layout sent at sign-in (decision 2 of the multi-monitor
design). GNOME Remote Desktop's system connection, the one before the first redirect, opens no
display control, so a layout asked for mid-session would have to be asked for
again after every redirect. Use all screens also opens its second window and
puts both in full screen before the login. The one thing that changes
mid-session is the tab's monitor in Use all screens' window mode, which
follows its window: a monitor's size, never how many there are. Switching
either on during a session would be a design of its own.

## The rule

- **In a session** Desktop size lists Two monitors and Use all screens only
  as the choice the session runs. A session of one desktop shows neither. A
  session of several shows the one it runs, checked, with the whole list off
  and saying why, as before (`sizeLocked`). The one rule is
  `layoutChoiceInSession(value, running)` in `store.mjs`. The Island's In a
  session had already said they go ("Two monitors and Use all screens are
  chosen before connecting"); this builds it.
- **Before connecting** Use all screens is hidden where nothing the person
  does on this page makes it run: the browser has no Window Management API
  (Firefox, Safari, phones and tablets), the page is in a frame, the page's
  policy disallows it, or there is one screen (`screen.isExtended` false, or
  one screen in `ScreenDetails` once granted). It comes back when a second
  screen is plugged in, since the page already reads them again on
  `screen`'s `change` and the screens' `screenschange`.
- It stays, off with its reason, where the person can act: blocked in this
  site's settings (whose title says where to reset it), and more than two
  screens.
- **A connection saved with Use all screens keeps it**, and the option shows,
  off with its reason, while it is the one chosen, so the list never shows
  nothing chosen. Connect still refuses it there (item 5). Once another
  choice is made it hides.
- `allScreensChoice(unavailable, chosen)` answers `hidden` beside the label,
  `disabled` and `title`, and the lists of choices (`choiceList`) leave out a
  hidden option's row. The select keeps every option, hidden ones included,
  so its value, and `tools/browser_repro.py`'s reading of it, are unchanged.

## Not chosen

- **Hiding Use all screens for every reason.** Blocked in site settings is
  the person's own to undo, and an option that vanished would leave them
  nothing to find it by.
- **Taking the options out of the select.** A stored value naming an option
  that is not there reads as no value (HTML, the select element's value
  setter), and the select is the one home of the value.
- **Hiding Two monitors before connecting.** It splits this window, so it
  runs on one screen. On a touch screen it is hidden all the same, by the
  Island's step 8 (2026-10-29), unless it is the one chosen: a phone's
  window split in two gives each remote monitor half of a small screen
  (`docs/design/2026-10-26-island.md`, On a phone).
