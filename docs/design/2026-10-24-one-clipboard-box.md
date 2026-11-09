# One clipboard box, files brought here when it opens, and a zip for many

Decided by the maintainer 2026-10-24 (DEC-034 in `docs/audit/2026-10-22-overnight/`),
after trying `docs/design/2026-10-23-files-made-clear.md` on the deployed build. What
they found: the Shift line explained a click rather than what it does; "files are
ready" rang the connection dot and wrote orange, as a failure does; after Dismiss the
popover still described the file with nothing to do; two boxes said nearly the same
thing; a "Sending 0 B of ..." line stayed while nothing was sent, after a text copy too;
a file had to be downloaded before it could be dragged out; and several files saved
one download each, their folders squashed into their names.

Chrome takes a dragged-out file from the URL given at `dragstart` and fetches it after
the drop through its download manager, not through the page's service worker (spike of
2026-10-23: a service worker's URL came back "File wasn't available on site"). A URL
the proxy served would work, but the proxy would then read the files, which the
browser TLS design (D1 of `docs/design/2026-10-09-browser-tls.md`) rules out. So a file
must be whole in the browser before it can be dragged, and the page brings files here
when the person opens the popover, the moment they show they want them.

The words follow `docs/design/2026-10-19-wording.md`; each text below is the page's.

## 1. The drop overlay names the effect

- Title: "Drop to paste into the window you last clicked"
- Line: "Or hold Shift as you drop to paste into the window under the pointer"
(The behaviour is as built: Shift on the picture clicks there first.)

## 2. One box says what is on the remote clipboard

The popover's "On the remote clipboard" box is the one place for it; the files box
(`#barFilesBox`) folds into it and Dismiss goes. One sentence says what Ctrl+V on the
remote desktop would paste (`clipboardSummary`):

- "52 characters of text, copied on the remote desktop" ("Text, copied on the remote
  desktop" while its size is not known); "52 characters of text, from this computer"
- "An image, 1920 × 1080, copied on the remote desktop" ("An image, copied on the remote
  desktop" without a size); the same "from this computer"
- "3 files, copied on the remote desktop"; with folders, "2 folders and 14 files, copied
  on the remote desktop"; the same "from this computer"
- "Something other than text, an image or files, copied on the remote desktop"
- "Nothing yet" before anything is known, "Empty" for a list of no formats.

Under it, for what came from this computer, the paste line as built: "Paste it on the
remote desktop with Ctrl+V. In a terminal, use Ctrl+Shift+V." Withdrawn on 2026-11-04
at the maintainer's word: the page names no keys to paste with
(docs/design/2026-10-23-files-made-clear.md, 3).

## 3. Files copied on the remote desktop are brought here when the box opens

- When a remote copy of files arrives, the bar says, as news (no ring, no warning
  colour): "Files copied on the remote desktop are ready in the clipboard button". The
  clipboard marker carries its dot (`data-files="waiting"`) until the popover is next
  opened.
- Opening the popover starts bringing them here, one range at a time as now
  (`downloadPlan`), held in memory under `MAX_DOWNLOAD_HELD_BYTES` (256 MiB) for the
  whole copy. A copy over it is not brought: "Too large to bring here: 1.2 GiB, more
  than 256 MiB". Closing the popover does not stop it; a newer copy on either side, a
  redirect or the session's end does, and drops what was brought.
- While they come, a progress bar (`<progress>`, value the bytes brought of the copy's
  total) and a line: "Bringing it here, 40%" for one file, "Bringing them here, 12 of
  340 files, 40%" for several.
- One file comes as itself: a row with its name, draggable into a folder once whole
  (Chromium, `DownloadURL` as built), and a Save button that downloads it.
- Several files, or any folder, come as one zip: a row named after the copy's one top
  folder (`photos.zip`), or "Remote desktop files.zip" when the copy has several
  top-level entries, draggable once whole, and Save. Its entries keep their folders.
- Once whole, the line: "Drag it into a folder, or save it to your Downloads folder." in
  Chromium, "Save it to your Downloads folder." elsewhere; and always, under the
  sentence: "Files cannot be pasted on this computer, since a browser cannot put files on
  its clipboard."
- A file that cannot be brought ends the copy's bringing with: "A file could not be
  brought here, so nothing was". (Names stay in the box only, never in the bar's
  lines, the activity or Details.)

## 4. Files from this computer show progress only while they move

The remote desktop pulls an offer of this computer's files as it pastes them. A progress
bar and "Sending them to the remote desktop, 2 of 3 files, 40%" ("Sending it to the
remote desktop, 40%" for one) show from the first range the remote asks for until the
last is sent, then "Sent"; nothing shows before the first range, and any newer offer
that goes, or copy, takes it away at once. A newer offer refused, by the wasm or by
core, leaves it, since core still holds it and the remote may still pull it (added
2026-11-06, R4-02 in `docs/audit/2026-11-06-release-review/`: the page took a newer
offer of files for the one the remote pulled before the wasm had answered, and failed
every range of the first once the newer was refused). A direction that sends nothing to
the remote desktop, paused or from the remote desktop only, stops a send before its last
range, and the line says "Stopped", as after the cancel cross (added 2026-11-06, R2-10
in `docs/audit/2026-11-06-release-review/`;
`docs/design/2026-10-22-clipboard-paused.md`, 6).

## 5. The zip (`zipStored` in `static/input.mjs`)

PKWARE's APPNOTE.TXT 6.3.10: each entry a local file header (4.3.7) and its data, then
the central directory (4.3.12) and the end of central directory record (4.3.16).
Method 0, stored: the bytes have already crossed the network, so compressing them here
would only cost time. Names in UTF-8 with general purpose bit 11 set (4.4.4), folders as
entries ending `/` (4.3.8), every folder of the copy included, empty ones too. CRC-32
(4.4.7, the ISO 3309 polynomial `0xEDB88320` reflected). Times from each file's
modified time as DOS date and time (4.4.6), else the time it was brought. No ZIP64: a
copy is at most `MAX_CLIPBOARD_FILES` (1,024) entries and 256 MiB. The paths are core's
validated parts, joined with `/`, so no entry can escape the folder it is unpacked into.
Built as a `Blob` of the headers and the brought chunks, so no second copy of the data
is made in script.

## Desk checks

1. Drag files over the desktop: the overlay's title and Shift line.
2. Copy a file on the remote desktop: the bar's news (no orange, no ring), the dot.
   Open the popover: the bar runs, the row arrives, drag it into a Finder folder, or Save.
3. Copy a folder of many files: the bar counts files, one zip row, its folders inside
   when unpacked.
4. Copy a file over 256 MiB: the too-large line, nothing brought.
5. Drop files on the remote desktop and paste them there: the sending bar while the
   remote pulls them, "Sent" after; then copy text: the sending line is gone.
6. The box's sentence for text, an image and files each way.

## As built (2026-10-24)

- Built on 2026-10-24 (page only; no core or wasm change). `bringOnOpen` is the one rule for when a copy is brought: at the popover's open, or at once for a copy that comes while it is open, and at most once a copy; the answers are matched to the fetch in flight by stream id, and any fetch not sent or a `file-failed` ends the bringing and drops what came. Once whole, one file becomes a Blob of its chunks and anything else `new Blob(zipStored(...))`; the chunks are let go, so the data is held once.
- `zipStored(entries, now)` returns the Blob's parts, each entry's chunks the very objects brought (no copy); CRC-32 chained per range as it arrives (`crc32(bytes, prev)`). It refuses (null) past 65,535 entries or 4 GiB, and a path part that is empty, `.`, `..`, or holds `/` or `\`. Tested by a reader in the test file against the APPNOTE fields, and CRC-32("123456789") = 0xCBF43926.
- Departures kept: the too-large line prints the cap as `formatBytes` does ("256.0 MiB"), the page's one spelling of a byte count; a copy that comes while the popover is open is brought at once; "Bringing it here" when the copy holds one file, even inside a folder (which still comes as a zip); a busy fetch ends the bringing too. The marker's title says the files "are waiting in the clipboard popover".

