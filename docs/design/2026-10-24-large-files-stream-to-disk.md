# Large files: Save streams them to disk through a service worker

Asked for by the maintainer 2026-10-24 ("Let's work on how the large file transfer
should work", and the TODO row "Save a big file by streaming it to disk"). DEC-036.

## The spike (2026-10-24, testhost, headless browsers against a local page)

- Chrome 157: a download started by `<a download>` does not pass through the page's
  service worker (the server's 404 came back); a navigation does. A hidden iframe whose
  `src` is the service worker's URL, answered with a `Response` over a `ReadableStream`
  and `Content-Disposition: attachment`, saved 300 MiB to disk in 1.5 s, the stream fed
  1 MiB at a time. A stream that errors midway ends as a cancelled download and leaves
  no file.
- Firefox 158: the same iframe navigation saved the same 300 MiB; a stream that errors
  leaves its failed download (a `.part` and an empty file), which Firefox's downloads
  panel shows as failed.
- Safari: not tested (no Safari here); StreamSaver.js, the known library for this,
  documents Safari as unsupported. Safari keeps the in-memory path.
- A drag-out still cannot stream (2026-10-23): Chrome fetches a dragged file itself.

## 1. What a person sees

- A copy the browser can hold (the whole copy under `MAX_DOWNLOAD_HELD_BYTES`) works as
  now: brought here when the popover opens, then dragged or saved.
- A copy over it, in Chrome or Firefox, is not brought into memory: its row has Save
  alone, and Save streams it to the Downloads folder as it comes, with the counter and
  the cancel cross. The line: "<name> is too big to drag (350.0 MiB). Save streams it to
  your Downloads folder." Several files or a folder stream as one archive (the Archive
  format setting): zip with data descriptors (APPNOTE 4.3.9), since each CRC is known
  only after its data; tar as it is.
- Safari, or a page its service worker does not control yet: the too-large line as now.

## 2. How

- `static/sw.js`, a new static file, with the four edits a static file needs (the
  Makefile's copy rule and `PROXY_ASSETS`, `remo-proxy/build.rs`'s `ASSETS`, a route
  and its serve function in `remo-proxy/src/lib.rs`), served `Cache-Control:
  no-store` and `text/javascript` as every embedded file is. The page registers it with
  scope `./` once in a secure context; it takes control at once (`skipWaiting`,
  `clients.claim`, as the spike did). It answers only `__stream/<id>` under its scope
  and leaves every other request to the network (no `respondWith`), so it never serves
  the page, its modules, the wasm or the WebSocket. The proxy's `frame-ancestors 'none'`
  is on the proxy's responses, not on the service worker's. Since 2026-11-07 (R1-54 of
  `docs/audit/2026-11-06-release-review/`) its install adds static routes where the
  browser takes them (Service Workers, `InstallEvent.addRoutes`): `__stream/` to the
  fetch event and every other request to the network, so a page load no longer waits
  for the worker to start only to be let go (measured in headless Chrome 158 over
  loopback, the worker stopped before each reload: the navigation's responseStart 6.8
  ms median as it was, 4.7 with the routes, 3.4 with no fetch listener at all). A
  browser without them starts the worker for every fetch in scope, as before.
- For a Save that streams, the page makes a `MessageChannel`, posts one port to the
  controlling service worker with the id, the file name and the total size, and then
  adds a hidden iframe on `__stream/<id>`, removed when the stream ends. The service
  worker waits a few seconds for an id it does not know yet (the message and the fetch
  are separate tasks), then answers with a `Response` over a `ReadableStream` with
  `Content-Disposition: attachment; filename*=UTF-8''<name>` (RFC 6266, RFC 8187) and
  `Content-Length` when the size is known. Its `pull` asks the port for the next chunk;
  the page answers each with the next range it fetches from the session
  (`fetch_file_range`), its `ArrayBuffer` transferred, so one range is held at a time.
- A long transfer keeps the service worker awake: the chunks themselves are messages,
  and while a range is slow the page sends the port a keepalive every 10 s. Chrome
  stops an idle service worker after 30 s and may stop one whose event runs past 5
  minutes; a transfer of an hour over the internet must survive both, so the build measures one
  run of 10 minutes in headless Chrome and Firefox with the stream throttled.
- Several files or a folder stream as one archive, the Archive format setting's:
  - zip with a data descriptor after each entry (APPNOTE 4.3.9, general purpose bit 3),
    since a CRC is known only after its data, and ZIP64 (4.5.3, 4.3.14, 4.3.15) for an
    entry or an archive over 4 GiB or over 65,535 entries;
  - tar as it is, with a pax `size` record for an entry over 8 GiB.
  The writers stream (`zipStream`, `tarStream`, beside `zipStored`/`tarStored`, sharing
  their header code), each an async generator of chunks the page feeds the port from.
- Cancel (the cross), a newer copy on either side, a redirect, the session's end or the
  page going away (the tab's `pagehide`, whether it unloads or goes into the
  back/forward cache, which brings it back with the copy at Save) errors the stream,
  which the browser shows as a failed or cancelled download (Chrome leaves no file;
  Firefox leaves its `.part`). The service worker keeps nothing, logs nothing, and holds
  an id only until its stream ends (Clipboard privacy).
- Which browsers stream: Chrome, Edge and Firefox, read from the page's own
  `navigator.userAgentData` (Chromium) or Firefox's engine (`'MozAppearance' in
  document.documentElement.style`), and only when the page has a controller. Safari and
  everything else keep the in-memory path and its too-large line.
- With Clear files once saved or dragged out on, a streamed Save that ends whole clears
  the copy as a Save does.

## Desk checks

1. In Chrome, copy a 1 GiB file on the remote desktop, open the popover, Save: the
   counter runs and the file arrives in Downloads whole (its sha256sum the remote's).
   Cancel one midway: the download shows cancelled.
2. The same in Firefox.
3. A folder over the limit: one archive streams and unpacks whole.
4. Safari: the too-large line, as before.

## As built (2026-10-24)

- Built on 2026-10-24: `static/sw.js` with its four edits held by a test; one header writer each for the zip and the tar, shared by `zipStored`/`tarStored` and the streaming `zipStream`/`tarStream`; `bringOnOpen`'s `stream` act and `streamSave`.
- End to end against the real proxy build serving the real page and `sw.js` (a fake session filling ranges, every file's sha256 checked): Chrome 157 saved 300 MiB in 0.6 to 0.9 s and a folder over the cap as one zip `unzip -t` and `7z t` pass; a failed file or the cancel cross left nothing on disk; a throttled run of 611 s came whole. Firefox 158 saved 300 MiB in 3.6 s and the folder zip in 6.3 s, a failed file or a cancel leaving an empty file and its `.part`, and a throttled run of 614 s came whole. A 4 GiB ZIP64 zip passed `unzip -t`, Python's zipfile and `7z t`; an 8 GiB tar with a pax size passed GNU tar.
- Firefox stops a service worker 30 s after its last event, messages on the port and the response being read not counting, and then finalizes the download truncated with no `.part`: so the page messages the worker itself every 10 s for the whole stream. Chrome kept a stream alive without the keepalive (perhaps through the debugging attachment).
- Departures kept: Firefox told by `CSS.supports('-moz-appearance', 'none')` (`'MozAppearance' in style` is false in 158); a hard-reloaded page keeps the too-large line (a claim made Chrome stream but Firefox's iframe still went to the network); a copy with an unsized file does not stream; a file shorter than its listed size fails; an archive has no Content-Length; 10 s each way for the worker and the page to meet; at exactly 65,535 entries `zipStored` writes the ZIP64 end records (APPNOTE 4.4.1.4).
- Open: no watchdog for a stream that stalls (an open Save As dialog stalls the pulls legitimately); if a browser stops the worker for another reason, Firefox keeps a truncated file and the page waits at its counter, its cross still working. `make test_js` takes about 20 s, 10 of them the ZIP64 test's CRC over 4 GiB.


## A worker that is gone (2026-10-24, DEC-040)

The open point above, built the same day (TODO's "A streamed Save that stalls waits
for ever"). A page cannot see its download's progress, and an open Save As dialog holds
the download's reads with the worker alive and well, so no watch on the pulls can tell
a stall from a worker that is gone. What can is the worker itself: a service worker the
browser stopped starts again for the next message posted to it with nothing of what it
held (Service Workers, 4.1.4 `postMessage`, which runs the Run Service Worker
algorithm), and one made redundant by a newer version refuses the message
(`InvalidStateError`, the same section). So each keepalive names the stream and carries
a port, and the worker answers on it `{ kind: 'alive', known }`: whether it holds that
stream, posted and not yet fetched, or being served (a `serving` set, kept until the
stream ends, errors or is cancelled). A keepalive without an id or a port is what it
was, kept the worker running by its dispatch and answered nowhere.

The page reads the answers by one rule, `streamPulse` in `input.mjs`, over `{ asked }`,
the keepalives sent since the worker last answered: the worker that served the
download is gone once an answer says it does not know the stream, the browser refuses
a keepalive, or `STREAM_SILENT_ASKS` (2) keepalives in a row went unanswered. Two,
since a worker starting again answers well within a tick, a false verdict loses a Save
and a late one costs 10 s at the counter; the count is of keepalives, not seconds, so a
background tab whose timers are slowed counts no silence it did not send. The verdict
is acted on once the worker has said the fetch came; before that `STREAM_START_MS`
rules alone. Then the Save fails as a file that fails does: the stream errored (in case
anything still reads it), the iframe gone, and the copy's state `lost`, whose line
says what is now on disk: "The download stopped before the end. A file it left in your
Downloads folder is incomplete." (Firefox finalizes a truncated file with nothing to
mark it; Chrome keeps the partial `.crdownload` of a failed download.) Nothing is
offered to Save again, as after a file that failed: the copy on the remote desktop is
copied again.

Measured end to end (the harness above, the proxy built with the change): in Chrome 157
the worker stopped over CDP (`ServiceWorker.stopAllWorkers`) at 60 MiB of 300 made Chrome
cancel the download at once and the page's box say the download stopped 7.5 s later, at
the next keepalive, with no iframe left and nothing on disk. in Firefox 158 with the worker's idle timeout cut to 5 s (`dom.serviceWorkers.idle_timeout`), Firefox stopped the worker between two keepalives and finalized the file at 20 MiB of 300 with nothing to mark it, and the next keepalive, 10 s after the one before, started a worker that answered it did not know the stream, at which the box's line changed and the iframe went; with the keepalives lost on their way instead (dropped in the page for 45 s), the page gave the Save up at the third tick, 20 s of silence, before Firefox's own stop, the download left failed (its `.part` of 20 MiB beside an empty file).

## The CRC (2026-10-25, DEC-043)

The ten seconds the ZIP64 test spent on its CRC over 4 GiB were `crc32`'s own speed, 391
MiB/s from one table, which every byte of a copy brought here paid on the main thread as
well. `crc32` now slices by 8 over two aligned 32-bit words on a little-endian host, the
bytes before the first word boundary and the tail one at a time: 1,419 MiB/s
(`tools/crc32_bench.mjs`, committed first against the unchanged code, as the rules ask),
the page tests from 20.8 s to 12.2 s, and the test's zlib CRC over 4 GiB kept as the check
of a CRC carried across 4,097 ranges.

## The page going away (2026-11-06, R1-52)

A page that unloads mid-Save (a reload or a closed tab, the leave prompt confirmed, or a
navigation) ran nothing that ended the stream: its session's end, which errors it, runs
from the page's own status and Disconnect handlers, and a document being unloaded runs
neither. The worker's `pull` then waited on a port nothing fed, and with no keepalive
coming Firefox stopped the idle worker and finalized the bytes received as the whole
file, with no `.part` and nothing to mark it; Chrome left its `.crdownload` in progress
(measured by the release review, `docs/audit/2026-11-06-release-review/`). So the tab's
one `pagehide` listener stops a Save under way as the cancel cross does
(`streamStopped(saving, true)`): the port's `error` reaches the worker as the page
unloads, which Firefox shows as a failed download and Chrome as a cancelled one. It
does so whether the page unloads or goes into the back/forward cache, which brings the
page back with the copy at Save, its answer owed dropped when it comes. Still open: a
tab that crashes or is discarded fires no `pagehide`, and only the worker could see its
page gone (`clients.get` of the page's id resolving to nothing); nothing in the tree
does that yet.

## A worker that refuses the stream (2026-11-06, R1-55)

The keepalive was the only message to the worker the page guarded against a worker made
redundant (Service Workers 4.1.4, `InvalidStateError`); the one naming the stream at
Save was not, and it came after the copy was marked streaming, so a refusal there (site
data cleared mid-session, or a newer version activating before `controllerchange`) left
the copy streaming at 0% with no start wait, no keepalive and no iframe to end it, and
Save doing nothing. The page now posts the stream's message first, inside a `try`, and a
refusal makes the copy too large, as where no worker controls the page, before anything
of the stream is made (release review, `docs/audit/2026-11-06-release-review/`).
