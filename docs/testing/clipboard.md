# Checking the clipboard

This page shows you how to check clipboard sharing against the test server:
the page's headless check, core's `live_clipboard` check, and what the
server's own log says.

What each check proves, and the checks at a desk that no script can run, are
in the clipboard's design,
[sharing the clipboard](../design/2026-09-28-clipboard.md),
under "Desk checks". The other testing guides are listed in the
[testing index](readme.md).

## Before you start

Sharing the clipboard is off by default: on the page it is a setting of each
connection, and in the live check it is set by the harness itself.

Clipboard contents are the user's, whatever put them there, so every check:

- uses marker texts made for the run;
- reads its result back through the clipboard, never off the screen;
- never prints a marker.

At the login screen, nothing is ever submitted: no Enter or Tab after a field
has text in it.

## The page, headless

On the build and proxy of [checking a browser change](test-server.md#checking-a-browser-change):

```bash
# Load the credentials
$ > set -a; . ./.env; set +a

# Share the clipboard both ways, and paste into the remote field at 511,458
$ > python3 tools/browser_repro.py --url "http://localhost:9000/?log=debug"       \
                                   --host 127.0.0.1 --port 3389 --user "$RDP_USER" \
                                   --out /tmp/shots-clip                              \
                                   --clipboard both --clipboard-field 511,458 wait:8; echo "exit $?"
```

`--clipboard` sets the card before Connect. Once the actions are done, the
harness runs these checks, each `passed`, `FAILED` or `skipped` with why:

1. The session bar's marker and Statistics' Clipboard section, which it reads
   from `window.remoStatistics()`, say what the card said.
2. With `--clipboard-auto`, a marker written to this browser's clipboard is
   offered with no key, through Chrome's `clipboardchange`.
3. The paste keys, with Chrome's `paste` editing command, fire the page's
   paste event, and its offer is pasted into the field.
4. With `--mac`, the page runs as on macOS (`navigator.platform` `MacIntel`),
   so the keys are Cmd+V and Cmd+C, which the page sends as Ctrl+V and
   Ctrl+C.
5. The control-character marker of `live_clipboard` goes the same way, held
   to the mode `--clipboard-controls strip-bidi|keep` sets.

Each marker is then selected, copied back with the copy keys, and read back
from this browser's clipboard, which holds something else in between, so that
only the copy can pass. It exits with 0 when nothing failed; a check it could
not run is `skipped`, not a failure.

- Without `--clipboard-controls`, the page is first loaded with a saved
  connection from before that setting existed, so checks 1 and 5 hold an
  entry without it to `strip`. The profile's two keys are put back once the
  page has read them.
- The permissions are granted over DevTools, as Allow would grant them
  (`Browser.grantPermissions`), and the page counts as focused.

### The field

`--clipboard-field` is the position, in canvas pixels, of a text field on the
remote desktop, clicked once. At the login screen it is the "Not listed?"
button, whose click opens the user name field with the focus in it: on a
1280 × 800 desktop it is at about (511, 458).

- A `shot:` action before the checks shows where it is on another desktop,
  before anything has been pasted.
- The login screen takes no press that comes without a move first, so the
  harness moves onto the point first.
- The field is emptied at the end.

### Where it stopped

At `?log=debug`, the console (`console.log` in `--out`) has core's
`[cliprdr]` lines, which name outcomes, formats and sizes, never a character
of a text:

- `ready:` at each Monitor Ready;
- `Format List of 1 format sent, offering N bytes` for an offer;
- `the server asked for format 13` when the server fetched it;
- `server Format List of …` when the remote desktop copied.

An offer that went, with no server Format List after the copy keys, is the
remote desktop not copying: the field did not have the focus, or had no
text. A failing check also names Statistics' counts and the status line.

### What headless cannot show

These need a Mac at a desk:

- a real Cmd+V, whose paste event no DevTools command stands in for;
- a promise write resolved seconds after its keydown;
- a write refused for want of a user gesture, since every DevTools key counts
  as one;
- Use all screens, which headless Chrome refuses, with its one screen.

Before anything else, the other headless checks still pass on the same build:
the harness's plain run, and its "Two monitors in this window" check.

## The clipboard against the server: `live_clipboard`

`make live_clipboard` runs `remo-live/tests/live_clipboard.rs`, an ignored
test that drives a session with the clipboard on, through the login screen,
then the test account's session, Text Editor and Ptyxis, and then logs out.
Run it from a checkout on the server:

```bash
# Load the credentials
$ > set -a; . ./.env; set +a

# The test account must not be listed: it must have no session running
$ > loginctl list-users

# Run the check, with each check's line shown
$ > RDP_HOST=127.0.0.1 RDP_PORT=3389 RDP_SERVER_PIN='sha256//AbC...=' \
    LIVE_CLIPBOARD_NOT_LISTED=511,458                                  \
    RUST_LOG=info cargo test -p remo-live --test live_clipboard -- --ignored --nocapture
```

`make check` compiles it but never runs it, since it needs the server and the
test account, logs that account in and out, and types into its session.
`--nocapture` shows each check's line (`[live-clipboard] check …: passed`,
`FAILED` or `skipped`, and why), and the test fails if one failed.

### Its variables

| Variable | What it is |
|---|---|
| `RDP_HOST`, `RDP_PORT`, `RDP_USER`, `RDP_PASSWORD`, `RDP_SERVER_PIN` | The server, its system credential and its pin, as for `make live_login`. |
| `RDP_TEST_USER`, `RDP_TEST_PASSWORD` | The test account it signs in to at the login screen. The password is typed from the variable, and never printed. |
| `LIVE_CLIPBOARD_NOT_LISTED=X,Y` | Where the login screen's "Not listed?" button is, in desktop pixels, on the desktop `RDP_WINDOW_SIZE` asks for (1280 × 800 unless it says otherwise). |
| `LIVE_CLIPBOARD_NOT_LISTED_AGAIN=X,Y` | Where the button is at the second login screen, after the account's first sign-in added it to the list and moved the button. The first position unless given. |

The clipboard's own settings are the harness's: both ways, with control
characters kept. The harness decodes no video and takes no screenshots, so to
find the button, sign in with the browser at the same desktop size and read
its position off the page.

### Before a run

- The test account has no session running (`loginctl list-users`). The run
  refuses otherwise, and never logs one out.
- GNOME Software's update check is off for the test account. Otherwise a
  password dialog it raises can take the focus, and a paste can land in it.
- The test account's session uses the Swedish keyboard layout
  (`('xkb', 'se')`), which the harness types for.
- Fewer than about fifty remote login screens are left over
  (`loginctl list-users`, `gdm-greeter-N`). Every remote sign-in leaves one
  behind, and past that GNOME Shell cannot start another for want of a
  display lock, so nothing signs in.
- Checks 8, 12 and 13 need `wl-copy` and `wl-paste`, from the
  `wl-clipboard` package, on the server. Check 9 reads the system journal,
  which needs its user in `systemd-journal` or `wheel`. A check that cannot
  run says so and is skipped.

### Images: checks 12 and 13

These run in the terminal check 8 opened, and check what the image design
([images on the clipboard, for the browser client](../design/2026-10-17-clipboard-images.md)) asks, under "Desk checks". The
fixture is `/usr/share/icons/hicolor/48x48/apps/fedora-logo-icon.png`, from
the `fedora-logos` package, on the server, read by the harness on the same
computer.

- Check 13 runs first: the fixture's PNG is offered, then
  `(wl-paste --list-types; wl-paste --type image/png | sha256sum) | wl-copy`
  is typed, and the text that copy brings back must list `image/png` and
  hold the fixture's SHA-256.
- Check 12: `wl-copy --type image/png < <fixture>` is typed, and the image
  delivered must be a PNG of the fixture's size and bytes.

Running 13 first means the image delivered in 12 is never the one last
offered. On the Swedish layout, `|` is AltGr and the key left of Z.

### Quirks of GNOME and macOS

- A new session's first pointer move opens Activities. GNOME's pointer starts
  at (0, 0), in the top-left hot corner, and the first move out of it, from
  any client, opens the overview. A harness that drives keys makes that move
  itself right after signing in, and closes the overview with Esc, or its
  next keys land in the overview's search. `live_clipboard` sends no pointer
  at all, and presses Esc first, since GNOME also opens a new session in the
  overview.
- A single Super toggles the overview, and Esc backs out of it a level at a
  time. From a search in the app grid (Super+A), it takes three presses of
  Esc to close: the search, the grid, then the overview. Read the state
  rather than count keys: `OverviewActive` on `org.gnome.Shell`, over the
  test account's session bus, answers it.
- The overview's search can lose the first character typed just after it
  opens, so a check of the search's text accepts it without that character.
- A key event posted on macOS with only the device-independent modifier flag
  (`maskCommand`) has no side, left or right. Post each modifier with IOKit's
  device-dependent left bit as well (`NX_DEVICELCMDKEYMASK` 0x8, control 0x1,
  shift 0x2, option 0x20).

### A run that stops early

A run that stops after signing in, its connection lost or a step it could not
take, has no session left to type into, and leaves the test account's
session running. Log it out by hand before the next run:

```bash
# Log the test account out
$ > loginctl terminate-user <test account>
```

### Its log

It installs its logger at `trace`, whatever `RUST_LOG` says, so that check 10
sees every record the binary's log would hold, and finds no form of any
marker in it. What reaches standard error still follows `RUST_LOG`.

## The server's side

### Warnings in the journal

`live_clipboard`'s check 9 reads the journal at `warning` since the run's
start, and finds none of these:

- an `[RDP.CLIPRDR]` line;
- `Protocol violation` or `Possible protocol violation`;
- `Wrong message sequence: Received an unexpected format list response`;
- `Converting clipboard content failed`;
- `CheckEventHandle failed`.

```bash
# The server's warnings since a run started
$ > journalctl -p warning --since '<the run's start>'
```

The same command after a run of the page's harness holds that run to it.

### The server's debug output

The server's complaints about overlapping messages, a Format List or a Format
Data Request that overlaps another, are debug messages, and only reach the
journal with GLib's debug output on.

- The system daemon sends nothing on the clipboard before its redirect. What
  serves the clipboard, at the login screen and in the user's session, is the
  daemon each session runs, `gnome-remote-desktop-daemon --handover`, from the
  user unit `gnome-remote-desktop-handover.service`.
- So the setting goes on that user unit, for every user, and takes effect for
  sessions started after it. Whether the login screen's daemon picks it up
  has not been tried.

> [!WARNING]
> This changes the server's configuration. The server's own debug lines do
> not follow remo's rule of never logging a clipboard's text: read them
> before they go anywhere, and take the setting off after the run.

```bash
# Turn GLib's debug output on for every user's handover daemon; add these two lines in the editor:
#   [Service]
#   Environment=G_MESSAGES_DEBUG=all
$ > sudo systemctl edit --global gnome-remote-desktop-handover.service

# After a run, count every clipboard line the server wrote
$ > journalctl --since '<the run's start>' -o cat | grep -c 'RDP.CLIPRDR'
```

To take it off again, remove the file `edit` wrote. `systemctl revert` does
not undo it: it only removes drop-ins below `/etc/systemd/system` and
`/run/systemd/system`.

```bash
# Remove the setting
$ > sudo rm /etc/systemd/user/gnome-remote-desktop-handover.service.d/override.conf
$ > sudo rmdir /etc/systemd/user/gnome-remote-desktop-handover.service.d
```

Like the edit, which reloads nothing for `--global`, removing it takes effect
for sessions started after it: log the sessions out and back in.
