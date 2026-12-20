# A quiet connection greys the picture, and the connection's rating

Decided 2026-11-11, the maintainer's asks: a lost connection took long to
show, so the picture greys first; and Statistics rates the connection in
words.

## 1. Quiet: the picture greys before the connection is taken for lost

A connection gone silent is ended as lost after `LINK_SILENT_MS` (20 s) of
hearing nothing from a server that kept asking for round trips (R2-19 of
`docs/audit/2026-11-06-release-review/`, `linkWatch`). Twenty seconds is
about 28 times the longest gap measured between GNOME Remote Desktop's requests on a still
desktop, so a stall the network recovers from is let be; but for those 20 s
the page looked live. Now, on the way there:

- **After `LINK_QUIET_MS` (3 s)** of the same silence, about four times the
  longest gap, the watch says the connection is **quiet** (`linkWatch`'s
  `quiet`). The picture greys and dims (`#canvasWrapper[data-quiet]`: the
  canvases' `filter`, grayscale and brightness, eased over `--slide`, set
  at once under reduced motion); the bar's dot turns amber and the session
  window's state reads **Not answering** (`connState`'s `quiet`); and the
  bar says `The remote desktop is not answering` as a notice. Nothing is
  ended.
- **Anything heard**, a byte or a request, clears it: the picture comes
  back, the dot green, and the bar says `The remote desktop is answering
  again`.
- **At 20 s** it is lost as before, and the reconnect's view shows.
- **The browser going offline** (the window's `offline` event, HTML 8.10.1)
  makes it quiet at once, in a session the watch would judge, until
  something is heard.
- Quiet is judged wherever the silence watch watches (a visible page, no
  redirect under way, outside Use all screens), whether or not Reconnect
  automatically is on: greying ends nothing. Only the end at 20 s needs the
  reconnect, which mends it.
- A new login, a redirect, the session's end and a reconnect clear it.

`LINK_SILENT_MS` stays: lowering it could end a session a shaky phone
network would have kept, and the quiet stage already tells within 3 s. A
lower value waits for the longest silences measured on a phone's own
network.

## 2. The connection's rating

Statistics' Network section opens with **Connection**, the round trip the
remote desktop last reported (MS-RDPBCGR 2.2.14.1.5's averageRTT, as Monitor
draws it) in words (`connectionRating` in `store.mjs`):

| Rating | Round trip |
|---|---|
| Local | under 15 ms, as fast as a local network |
| Excellent | 15 to 30 ms |
| Good | 30 to 80 ms |
| Fair | 80 to 150 ms |
| Poor | 150 to 300 ms |
| Bad | 300 ms or more |
| Not answering | while the connection is quiet (1) |

Written `Good (45 ms)`; with no report yet, `Not measured yet`. A server
measures nothing while its desktop is still, so a report 10 s old or more
says its age, `Good (45 ms, 2 min ago)`, rather than pass for now. Poor, Bad
and Not answering are marked as the Queued row's warning is. 300 ms is
Automatic typing's `TYPING_STALL_MS`, so the two agree on what is unsteady.
The bounds are a starting point, to be tuned from sessions on a local
network and a phone's.

## Checks

- `make test_js`: `linkWatch`'s quiet at the sixth silent tick, cleared by
  anything heard, never while unwatched; `connState`'s Not answering;
  `connectionRating`'s every bound, its age and its marks; the page greying
  the canvas, saying it on the bar, clearing it, going quiet at an
  `offline` event, and ending at 20 s only with Reconnect automatically on.
- In headless Chrome against testhost: the picture greying when the proxy
  stops relaying, and the Connection row while connected.
