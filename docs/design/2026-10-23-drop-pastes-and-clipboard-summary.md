# A drop pastes, and the popover says what is on the remote clipboard

Decided by the maintainer 2026-10-23 (DEC-031 in `docs/audit/2026-10-22-overnight/`):
"Drop pastes" and "Summary only", from the choices offered with previews.

## Why

A drop on the desktop put the files on the remote clipboard and nothing more
(`docs/design/2026-10-22-files-through-the-clipboard.md`, 9). The person then had to
paste on the remote desktop, and nothing said so. Worse, Ctrl+V on the remote desktop
first offers this computer's clipboard (the paste chord's hold), so any text there
replaced the dropped files and was pasted instead. RDP has no drag and drop:
MS-RDPECLIP carries copies, and nothing in it names a drop point. The page also could
not show what is on the remote clipboard: it knew what it offered and what it fetched,
but core fetches a remote copy only on copy intent, so a copy made with the mouse alone
went unseen.

## 1. A drop pastes into the active window

- While files are dragged over the stage (`dragenter`/`dragover` whose
  `dataTransfer.types` holds `Files`), an overlay over the stage (`#dropHint`) says what
  a drop will do. Its words come from one pure rule, `dropHintText` in
  `static/input.mjs`: with the channel open and a direction that lets this computer's
  copies go out (`both`, `to-remote`), "Drop to paste into the active window on the
  remote desktop"; otherwise why a drop does nothing (no clipboard in this session, or
  the clipboard not sending to the remote desktop now, `from-remote` or `paused`). It
  goes at `drop`, `dragend`, the last `dragleave` (counted, since a `dragleave` fires
  for every child the pointer crosses), a blur and the session's end.
- A drop the direction lets go out is offered as before (`offerFiles`, its folders
  walked by `dropEntries`, which takes every item's entry before its first await: after
  the drop event returns the drag data store is protected, HTML 6.11.3, and a walk that
  read the items in turn took the first alone). The page then waits for the server's answer to that offer's Format List
  (MS-RDPECLIP 2.2.3.2, Format List Response), reported by core (section 3). GNOME Remote Desktop sets
  its selection in Mutter synchronously before it answers (GNOME Remote Desktop 51.0,
  `update_server_format_list` calls `grd_clipboard_update_server_mime_type_list`, whose
  `grd_session_set_selection` is `..._call_set_selection_sync`, then
  `ServerFormatListResponse`), so after the answer a paste reads the new list.
- With an OK answer the page presses Ctrl+V on the remote desktop itself: Left Ctrl
  (scancode 0x1D) down, the key that types v on this computer's layout down and up, Ctrl
  up (`dropPasteKeys`: from `navigator.keyboard.getLayoutMap()`, read at each drop where
  the browser has it, else KeyV, 0x2F; the page sends physical keys, so this is the key
  the person's own Ctrl+V would send), through the controller's one input queue, so the browser's paste event never fires and this computer's clipboard is never
  read. It lands in whichever remote window has the keyboard focus, as a paste from the
  keyboard would; no click is made at the drop point, since a click there would do
  whatever a click on that spot does. A refusal (`CB_RESPONSE_FAIL`), no answer within
  `CLIPBOARD_REQUEST_TIMEOUT` (5 s), a list core would not offer (a file of 4 GiB or
  more, a name it cannot send; its outcome `empty`), a newer offer or remote copy, a
  redirect or the session's end cancels the paste, and the first three say so on the
  bar (a notice).
- A file dragged anywhere off the stage (the floating bar, the debug panel) is refused
  at the document, its operation none: left to the browser, its drop would open the file
  in the tab and end the session. A text drag is left to the browser.
- Keys the person holds when the paste goes are left as they are: the page sends its
  four events and nothing else. On macOS the keys are Ctrl and V too, since the remote
  desktop is GNOME's.
- Use all screens keeps refusing a drop on its views (unchanged). A touch screen has no
  file drag.

## 2. The popover says what is on the remote clipboard

- The clipboard popover (`#clipboardMenu`) opens with a box, "On the remote clipboard",
  whose lines come from one pure rule, `clipboardSummary` in `static/input.mjs`, over
  the page's record of the remote clipboard (`remoteClip`, kept by a pure reducer beside
  it). What it says: the kind (text, an image, files, something else), its size
  (characters, width × height, a file count) where the page knows it, where it came from
  (this computer, or copied on the remote desktop), and for files their names, the first
  three and how many more, with the upload's progress line as now. Before anything is
  known, "Nothing yet"; a server list of no formats, "Empty".
- Never a text's characters: the summary is the Clipboard privacy rule's counts and
  sizes, and file names, which the popover already shows to the person who decides by
  them. It is written only into the popover: not the bar's live region, the activity,
  Details, Copy details, the overlay or any store.
- The record changes at: an offer of ours sent (text, image or files, from this
  computer); a server Format List (copied on the remote desktop, its kinds, from core's
  new report, section 3); a fetched remote text or image (its size); a remote file list
  (count and names). A redirect forgets it until the new login's first server list.

## 3. Core and the wasm

- `ClipboardEvent::RemoteList { text, image, files, other, intent }` (wasm
  `{ kind: 'remote-copy', text, image, files, other, intent }`) for every server Format
  List core answers OK, whether or not it fetches: `text` for CF_UNICODETEXT (13), `image`
  for a format core reads as an image (PNG, CF_DIBV5, CF_DIB), `files` for
  FileGroupDescriptorW, `other` for any other format. Format ids only, as the logging
  rules allow. `intent` (amended 2026-11-07, Q1-21 of
  `docs/audit/2026-11-06-release-review/`) says whether the list followed the person's
  own key or button within core's copy-intent window, whatever the direction.
- `ClipboardEvent::OfferAnswered { ok }` (wasm `{ kind: 'offer-answered', ok }`) when
  the server's Format List Response settles core's latest offer (MS-RDPECLIP 2.2.3.2,
  `msgFlags` CB_RESPONSE_OK or CB_RESPONSE_FAIL): only that one, since an older list's
  answer says nothing of a newer offer, and `ok` only while core still holds the offer
  (one forgotten by a direction that no longer sends is answered `false`). Not for the
  empty list sent at Monitor Ready, whose answer core already reads for its copy-intent
  rule. The page's record takes an answer as settling the latest offer sent and every
  one owed before it, so an answer it never sees (a second Monitor Ready forgets those
  owed) cannot shift the later ones.
- `ClipboardEvent::OfferDropped` (wasm `{ kind: 'offer-dropped' }`, its kind alone)
  when the server sends Monitor Ready again (MS-RDPECLIP 2.2.2.2, a restarted
  rdpclip.exe) and core, beginning the channel again (3.2.5.1.2), drops the offer of
  this computer's it held or the server's range requests for it that waited on the
  page; never at the first Monitor Ready (Q2-10 in
  `docs/audit/2026-11-06-release-review/`). No answer to that offer follows. The page
  stops a send of files under way as its cancel cross does, the box saying Stopped,
  but sends no clear, there being no offer left to clear (one already whole stays
  Sent); a drop waiting for its answer ends at once with "The remote desktop restarted
  its clipboard, so nothing was pasted" (`DROP_RESTARTED`); and the record owes
  nothing and no longer knows what the restarted clipboard holds.

## Desk checks

1. Drag a file over a remote Files window: the overlay says it will paste into the
   active window. Drop it: it appears in that window's folder, whatever this computer's
   clipboard held.
2. A folder dropped the same way arrives with its contents.
3. With the direction set to from the remote desktop only, the overlay says a drop does
   nothing, and nothing is sent.
4. The popover after: a drop (files from this computer, names, progress); a text copied
   on the remote desktop with the mouse alone (text copied on the remote desktop, no
   size); the same with Ctrl+C (with its size); an image pasted from this computer (its
   size).
