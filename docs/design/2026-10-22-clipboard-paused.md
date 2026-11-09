# Pausing the clipboard for a session (2026-10-22)

## The ask

The maintainer (2026-10-22, with the bar's popovers deployed): a way to turn the clipboard off entirely, even though the channel itself cannot close mid-session. Proposed back and accepted: a fourth direction in core, a Share clipboard switch in the popover for
the session alone, and a paste while off going to the remote desktop as a plain key.

## What is fixed and what is not

The `cliprdr` channel is named at login and cannot close mid-session
(`docs/design/2026-09-28-clipboard.md`). What can stop is everything that crosses it:
core fetches the remote's text only where the direction lets text come here, and
offers text only where it lets text go out (`ClipboardDirection::allows_to_local`,
`allows_to_remote`, the one rule). A direction that allows neither is the clipboard off
for the session, with the channel open and every server Format List still answered OK.

## Decisions

1. **Core's `ClipboardDirection` gains `Paused`**, spelled `paused`, in words `paused`:
   `allows_to_remote` and `allows_to_local` both false, so nothing is fetched and every
   offer is refused as `NotShared`. Its connect line is `clipboard: paused`. It is a
   direction like the other three: `set_clipboard_direction("paused")` takes it
   mid-session, a redirected login keeps it, and the wasm's parsers list it with the
   others. `connect()`'s `clipboard: 'off'` still means no channel at all.
2. **It is never stored.** `remo.connections`' `clipboardDirection` keeps its three
   values (`CLIPBOARD_DIRECTIONS`), and a stored `paused` repairs to both ways as any
   unknown value does. A new session starts with the connection's direction.
   *Added 2026-11-06 (R1-40 in `docs/audit/2026-11-06-release-review/`):* an
   automatic reconnect is not a new session but the lost one brought back, so
   each of its attempts connects with `clipboard: paused`, keeping `resume`,
   and the switch stays off as it was before the loss. Until then an attempt
   connected with the card's direction, and sharing came back with nothing
   said but `Reconnected`. A Connect from the card still starts with the
   connection's direction.
3. **The popover's first row is a Share clipboard switch**, for this session: off, the
   page sends `paused` and remembers the direction it had (`resume`); on, it sends that
   direction back. The Direction choices and the control-character rows hide while
   off, with the settings' motion; the heading says `Off for now`.
4. **The marker while paused**: outlined, its arrows kept for the direction it will
   resume, never the warning colour; name `Clipboard ⇄` (or an arrow); explanation
   `Clipboard sharing is off for this session. Click to turn it back on.`
   `clipboardMarkerIcon` answers `live` as well, so the page keeps no rule of its own.
5. **The keys follow the direction as they always did**: with `paused` the paste chord
   is not held and goes to the remote desktop as a plain key, the copy chord makes no
   promise, and automatic mode offers and writes nothing, since
   `clipboardToRemote('paused')` and `clipboardToLocal('paused')` are both false.
6. *Added 2026-11-06 (R2-10 in `docs/audit/2026-11-06-release-review/`):* **a send of
   this computer's files stops.** Core forgets this computer's offer at any direction
   that sends nothing to the remote desktop (`paused`, or `to-local` from the popover)
   and fails every range the remote asks of it after, with no word to the page. So the
   page marks a send under way stopped, and the box says `Stopped` with no cross, as
   after the cancel cross, until something newer; the range being read is failed rather
   than sent. One already whole stays `Sent`. Turning sharing back on does not bring the
   send back, since core has dropped the offer: a new paste or drop offers anew. Until
   then the box stayed at `Sending ... N%`, its cross clearing nothing, for the rest of
   the session.

## Checks

- `cargo test -p remo-core` (the direction's spellings, words, filter and connect
  line), `cargo test -p remo-wasm` (the parsers' lists), the page runs in
  `input.test.mjs` (the switch, the marker, the rows, the keys while paused).
- The maintainer from Chrome on Windows on testhost's deployment.
