# The page tells the proxy how its last connection ended

Status: asked for by the maintainer on 2026-10-21: a better way than copying logs from the card by hand after a disconnect, which is easy to forget. After a drop the proxy's journal says only that the browser's
side went (`no close frame`, `close code 1001`); what the browser saw is in
the card's Details, which the maintainer would have to copy and paste.

## What changes

- **At every go-live after the first in a page**, a reconnect's included, the
  page sends the proxy one note about how the connection before it ended,
  and the proxy writes it to its journal at `info`, beside that session's
  other lines:

  ```
  INFO remo_proxy: browser note from 203.0.113.7 -> "127.0.0.1:3389": "the connection before ended after 25.9 min: websocket closed abnormally (code 1006); page visible, online; back after 1 attempt, 1.2 s later"
  ```

- The note is made of known parts only (`endNote` in `input.mjs`, pure): how
  long the connection had been up, the end's text as the page has it (the
  wasm's `describe_close` or the session's error, both this tree's own
  words), whether the document was hidden and the browser online at that
  moment, and how many attempts and how long the way back took. Never a
  password, a clipboard's content, the user name or anything the server sent.
  (**Updated 2026-11-02**, the maintainer's yes to M1's second step of
  `docs/design/2026-10-30-test-automation.md`: for a session that showed a
  picture, the note ends with its video numbers, read at the session's end:
  `; video 2210 shown, 1.4 a second, 140 skipped, decode 7.1 ms a picture,
  prefer-software`, the rate over the whole session and the hint the one
  asked for. The page holds the whole note within the proxy's 300 bytes
  (`NOTE_BYTES`, held to `NOTE_MAX_BYTES` by the proxy's grammar test) by
  shortening the end's text alone, with an ellipsis, so the numbers are
  never the part cut.)
- **The way there** is a WebSocket Text message `NOTE: <text>` on the new
  session's socket, sent by `RdpController.note(text)`, which cuts the text
  to `NOTE_MAX_BYTES` (300) at a character boundary. It is not RDP and not
  counted as relay traffic.
- **The proxy** logs a Text message that starts `NOTE: ` at `info`, once the
  target's first byte has passed RDP's shape check, its text cut to 300 bytes
  at a character boundary and quoted as Rust's `{:?}` writes a string, at most
  `MAX_NOTES` (4) a session; past that, before the relay, and for any other
  Text message it stays the `trace` line it is today. A note is not activity:
  it does not reset `--idle-timeout`.
- **PRX-13** (`docs/audit/inventory.md`) keeps a client's text out of the log,
  since it lets the client write there. A note is the one exception, and is
  bounded for that reason: only in a session that reached a real RDP server,
  four of 300 bytes at most, quoted so that it cannot pass for the proxy's own
  words, and its control characters escaped as on every line (PX-51).

## Why not the page's storage or a separate request

The page stores nothing of Details (connect-details design), and a note kept
across a reload would be stored. A separate HTTP request would be a new
route on a security-sensitive proxy, with its own Origin check and limits;
the session's own socket already has them.

## A second kind (2026-10-28)

The page's layout lines, Debug's `windowLine` and `dropLine`, go the same
way as `DEBUG: ` messages, logged only by a proxy started with
`--log-browser-debug`: `docs/design/2026-10-28-debug-lines-to-the-proxy.md`.
