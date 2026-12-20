# Design: the browser client's interface

Date: 2026-09-22
Status: built (2026-09-22); CLAUDE.md's "Browser page" describes the page as
it is now.
Scope: `static/index.html`, `static/input.mjs`, one new `static/` module, and the
audio flag's path from the page into `LoginOptions`.
Mockup: a design canvas outside the repository (the artboards
named `A · …` are the agreed design).

## Why

The page is one toolbar row of eleven controls that stays on screen for the whole
session, and it has nowhere to put the three things we want next: an audio
toggle (`todo.md`), a resolution selector, and a debug view. Adding them to the
row makes it wrap to two lines and costs 84 px of desktop for the whole session.

## What this covers

1. Two screens: a connect card before connecting, a 44 px session bar after.
2. A theme: Harbor (cool blue-green, teal accent), in dark, light and auto.
3. Saved connections, managed in a dialog, stored in this browser.
4. A debug overlay behind `?debug=1`.
5. The audio toggle, end to end into the channel list.

Out of scope, deliberately: making the display selector apply *during* a session.
That needs MS-RDPEDISP (`Microsoft::Windows::RDS::DisplayControl`, which the test
server does offer — verified 2026-09-21) and gets its own design. Until it lands,
the selector applies at connect time and "Fit to browser window" sizes the desktop
to the window once, at login.

**That design is now written**: `docs/design/2026-09-22-display-control.md`.

## The two screens

**Connect card.** Centred, 428 px, on the page background. Header (`remo`,
`web client`, appearance icon), then Connection (a `<select>` of saved entries
plus a ⋯ button that opens the dialog), Host and Port, User, Password, an
**Options** disclosure, and Connect. Nothing else is visible by default: four
fields and a button.

**Options** slides open (`max-height` + opacity, 260 ms, `cubic-bezier(0.2, 0, 0, 1)`)
and holds Display, Domain, Forward audio and Swap Alt/Meta. Because the panel has
to stay in the DOM for the transition, it takes `inert` when collapsed so Tab does
not walk into invisible fields, and the transition is dropped entirely under
`prefers-reduced-motion: reduce`.

**Session bar**, 44 px: a state dot and `user@host` on the left; on the right the
backlog warning (only when behind), an `Audio off`/`Audio on` marker, the Display
selector, the appearance icon, and Disconnect. Everything below is canvas.

The secure-origin requirement is no longer printed on the card. It becomes a
status-line message at the moment it bites, which is what `wsUrlFor` returning
`null` already detects (WASM-03).

## Theme

CSS custom properties on the root element, one set as the default (dark), a
`[data-theme="light"]` set that overrides it, and `@media (prefers-color-scheme: light)`
under `[data-theme="auto"]` for auto. No per-element colours: every rule reads
`var(--…)`, which is why the session bar, the dialog and the overlay all follow
one switch.

| token | dark | light |
|---|---|---|
| `--bg` | `#0d1a1e` | `#f1f7f8` |
| `--card` / `--bar` | `#13262c` | `#ffffff` |
| `--line` | `#21434c` | `#d3e2e5` |
| `--text` | `#e2eef1` | `#0f2329` |
| `--muted` | `#8dabb4` | `#56747d` |
| `--field` | `#0b1f25` | `#f6fafb` |
| `--field-line` | `#234852` | `#cadde1` |
| `--accent` | `#2aa198` | `#0f6b68` |
| `--on-accent` | `#04201d` | `#ffffff` |
| `--ring` | `rgba(42,161,152,.3)` | `rgba(15,107,104,.22)` |

The light accent is darker than the dark one on purpose: white text on `#2aa198`
is 2.6:1 and fails, so light mode uses `#0f6b68` with white, and dark mode uses
the brighter teal with near-black text.

Auto is the default before anyone chooses. The control is an icon button (a
half-filled circle) opening a three-item menu — Light, Dark, Auto — in both the
card header and the session bar.

**Focus** is one ring, never two: `outline: none; border-color: var(--accent);
box-shadow: 0 0 0 3px var(--ring)`. The obvious `outline` + `outline-offset`
draws a second edge outside the control's own border, which reads as a double
line on a rounded field.

**Selects** set `appearance: none` and draw their own chevron: the native arrow
is placed by the browser inside the right padding, where a rounded corner crowds
it, and its size and inset differ per platform. The chevron's wrapper is
`display: flex` so it hugs the select rather than stretching to a taller sibling,
and a button beside a select takes `align-self: stretch` rather than a hardcoded
height — two controls sized by different rules never line up.

## What is stored, and where

Two keys in `localStorage`, not cookies: cookies ride on every request to the
proxy, cap around 4 KB, and this is structured data.

```
remo.connections  {"v":1,"items":[{id,name,host,port,user,domain,display,audio,density,
                      clipboard,clipboardDirection,clipboardAuto,clipboardControls}]}
remo.prefs        {"v":1,"theme":"auto"|"dark"|"light","swapAltMeta":false,"lastUsed":<id|null>,
                      "allScreensTab":"window"|"fullscreen"}
```

`allScreensTab` (added 2026-09-28, `docs/design/2026-09-28-use-all-screens-window.md`)
says whether "Use all screens" makes the tab's own window fullscreen as well. Its
default is the platform's, `'window'` on macOS and `'fullscreen'` elsewhere, anything
else read as that default, and a save leaves the field out while it is the default, so
a browser that never chose follows its platform when that default changes. It was
added without a version bump, as `density` was to the connections.

The split is not arbitrary: **`audio` and `display` describe the server you are
calling** (sound from a desktop box, silence from a server), so they travel with
the entry; **`swapAltMeta` describes your keyboard** and applies to every
connection, so it is a preference, and so does `allScreensTab`, which describes macOS's
window manager (its Spaces and Cmd+Tab), not the server. **Clipboard sharing is a
property of the server too** (`docs/design/2026-09-28-clipboard.md`, decided
2026-09-28, merged on 2026-10-02): whether to trust a server with the clipboard depends on the
server, so its switch, its direction and its control-character mode travel with the
entry beside `audio` and `density`, and nothing of what is copied is ever stored. The
schema line above lists their four fields. The card labels both, so the rule is visible
rather than folklore.

**A password is never written to either key**, and the field is left empty when an
entry is selected, with focus moving to it. The dialog says so in as many words.

Both keys carry `v` so a later shape change migrates instead of throwing the
user's list away. Unparseable or wrong-version data is replaced with the default
and logged at `warn`, never thrown.

## Saved-connections dialog

Opened by the ⋯ button. Two views in one dialog:

- **List**: one row per entry (name, `host:port · user · display`), each with edit
  and delete, then **New connection**, then the storage note.
- **Form** (edit or new): Name, Host, Port, User, Domain, Display, Forward audio,
  the storage note, then **Cancel** and **Save**.

No X and no Done: the dialog closes by clicking outside it or pressing Esc, and
while it is open focus is trapped inside it. Delete takes effect immediately —
these are four fields of connection detail, not work worth an undo.

Selecting an entry on the card fills Host, Port, User, Domain, Display and
Forward audio, and clears Password.

## Debug overlay

`?debug=1`, alongside the `?log=<level>` the wasm crate already parses
(`remo-wasm/src/lib.rs:77-81`); `?debug=1` also raises the console level to
`debug` unless `?log=` says otherwise. No control in the UI: the page forwards
every key to the session, so a keyboard chord would steal a combination from the
remote desktop for good.

A panel in the bottom-right corner over the canvas, monospace, closable, grouped
as session / transport / video / input. Nearly all of it is data the page already
computes and discards:

| field | source |
|---|---|
| desktop size, uptime, redirects | the page (`onResize`, `onStatus`) |
| queued bytes | `controller.queued_bytes()`, already feeding `backlogText` |
| codec, decoder (hardware or software) | the `VideoDecoder` config the page builds from the SPS |
| frames, dropped, decode ms | `framePresenter` already counts these |
| held keys, unmapped codes | `heldKeys`, `unmappedCodes` — today only `console.debug`'d |
| **bytes in / out** | **new**: a counter pair in `remo-wasm` (the queue gauge counts pending, not totals) |

## Audio

`todo.md`'s first browser item. An `audio: bool` reaches `connect()` from the
checkbox, becomes a field on `LoginOptions`, and decides whether `rdpsnd` and
`AUDIO_PLAYBACK_DVC` are named in the GCC channel list at login
(`remo-core/src/client/login.rs:313`). Off by default, which stops
GNOME Remote Desktop capturing the session's audio on every connect.

The session cannot change it: the channels are negotiated during login, so the
session bar shows a marker, not a control, and it says why on hover.

## Files

`static/index.html` keeps all DOM wiring. `static/input.mjs` keeps the existing
pure input helpers. One new module, `static/store.mjs`, holds the DOM-free parts
of the new work: parse, validate, migrate and serialise both storage keys, resolve
a theme choice to a `data-theme` value, and format the debug panel's rows.

A new static file is four edits, and they must land together or the proxy will not
build: a copy rule in the `Makefile`, the name in `ASSETS` in
`remo-proxy/build.rs` (whose array length is declared, so bump `[&str; 4]`), a
route in `remo-proxy/src/lib.rs:1014`, and its serve function beside
`serve_input_mjs`.

`make test_js` runs exactly one file today. It changes to run every
`static/*.test.mjs`, so `store.test.mjs` joins `input.test.mjs` without another
Makefile edit the next time.

## Testing

Everything in `store.mjs` is a pure function over values, so it is unit-tested in
`static/store.test.mjs`: round-tripping each key, rejecting a wrong `v`, rejecting
junk, migrating, and the property that **no serialised connection ever contains a
password field**, whatever is passed in. The DOM wiring in `index.html` is not
unit-tested, as today; the audio flag gets a Rust test in core proving the channel
list changes, which is the part that can silently regress.

## Order of work

1. **Shell**: the two screens, Harbor tokens, appearance menu, Options disclosure,
   theme persisted in `remo.prefs`.
2. **Audio** end to end, with the core test.
3. **Saved connections**: `store.mjs`, the dropdown, the dialog.
4. **Debug overlay** behind `?debug=1`, plus the byte counters in wasm.
5. **Display selector**, connect-time only.

Each step is shippable on its own and each ends with `make check` green.
