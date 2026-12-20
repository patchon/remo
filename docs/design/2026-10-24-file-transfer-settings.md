# File transfer: settings, clearing, cancelling, and plainer words

Asked for by the maintainer 2026-10-24 (DEC-035 in `docs/audit/2026-10-22-overnight/`)
after trying `docs/design/2026-10-24-one-clipboard-box.md`, with their answers to four
questions: the cross clears the page and the remote clipboard; a file is cleared once
saved or dragged out, a setting that is on by default; the settings live in Preferences;
both directions can be cancelled. The words follow `docs/design/2026-10-19-wording.md`
and the maintainer's ask of no commas in these sentences.

## 1. The box's sentence, without commas

`clipboardSummary`:
- "52 characters of text copied on the remote desktop" ("1 character of text ...";
  "Text copied on the remote desktop" while the size is not known); "52 characters of
  text from this computer"
- "A 1920 × 1080 image copied on the remote desktop" ("An image copied on the remote
  desktop" without a size); "... from this computer"
- "1 file copied on the remote desktop", "3 files ...", "2 folders and 14 files ...",
  "1 folder ..."; "... from this computer"
- "Something this page cannot show copied on the remote desktop"
- "Nothing yet"; "Empty" for a list of no formats and after a clear (section 4).

The line "Files cannot be pasted on this computer, since a browser cannot put files on
its clipboard." goes.

## 2. Counters with sizes

`formatBytes` spells every size.
- Bringing: "Bringing it here 45% (123.0 KiB of 44.0 MiB)"; "Bringing 12 of 340 files
  here 45% (123.0 KiB of 44.0 MiB)".
- Sending: "Sending it to the remote desktop 45% (123.0 KiB of 44.0 MiB)"; "Sending 2 of
  3 files to the remote desktop 45% (...)"; then "Sent".
- Too large, naming what it is: "report.iso is too large (350.0 MiB is bigger than the
  256.0 MiB limit)" for one file, the folder's name for a copy of one top folder, and
  "These 340 files are too large (...)" otherwise. Names stay in the box (Clipboard
  privacy: never the bar's lines, the activity or Details).

## 3. Icons in place of words

- Save becomes an icon button (a downward arrow into a tray), its name "Save" for
  assistive technology and its tooltip card "Save to your Downloads folder".
- Beside it a cross icon button, name "Clear", tooltip "Clear it from the clipboard here
  and on the remote desktop" (section 4).
- Beside each progress bar a cross, name "Cancel", tooltip "Stop bringing them here" or
  "Stop sending them to the remote desktop" (section 5).
- The icons are the page's own inline SVG, drawn as the bar's are (`overflow: visible`,
  room inside their edges), and every button keeps the page's focus ring rule.

## 4. Clear: the page and the remote clipboard

GNOME Remote Desktop 51 sets its selection only for a client Format List that names a format
(`grd_clipboard_update_server_mime_type_list` calls `grd_session_set_selection` only for
a non-empty list), so an empty Format List would leave the remote copy as it is. Clear
therefore offers an empty text: core's new `RdpSession::clear_clipboard` (wasm
`RdpController.clear_remote_clipboard()`) sends a Format List of CF_UNICODETEXT alone
(MS-RDPECLIP 2.2.3.1) and answers its Format Data Request with the empty string, its
closing NUL alone (2.2.5.2, the one clipboard codec), so a paste on the remote desktop
inserts nothing. It is an offer of ours like any other: it drops the remote's file list,
moves the echo rule on, and its outcome comes back as `{ kind: 'offer' }`, the page
recording it as "Empty". Core refuses it where it refuses any offer (no channel, not
ready, a direction that does not send), with the same outcomes.
- The cross clears the files brought here (their chunks, their blob URL) and the remote
  clipboard.
- With **Clear files once saved or dragged out** on (the default), Save and a completed
  drag-out do the same once the browser has the file: after Save's click, and at the
  row's `dragend` when `dataTransfer.dropEffect` is not `none` (HTML 6.11.5; a drag that
  was cancelled reports `none`). The blob URL a Save handed the browser stays alive a
  minute before it is revoked, so the download reads it whole.

## 5. Cancel, both ways

- Bringing here: the cross stops asking for ranges, drops what came and the answer in
  flight, and the box shows the copy with a bring icon (a downward arrow, name "Bring
  here", tooltip "Bring them here") to start again, and the clear cross.
- Sending to the remote desktop: the cross answers the request in flight and every later
  one for the offer with `file_range_failed`, so the remote desktop's paste fails with
  its own message, then clears the remote clipboard (section 4), so a later paste there
  does not fail again. The line says "Stopped".

## 6. Settings, in Preferences under This browser

Stored in `remo.prefs` only when not the default (`store.mjs`, parsed as every
preference is: a stored value of the wrong shape is the default):
- **Clear files once saved or dragged out** (`filesClearAfter`, default on): "A file you
  save or drag into a folder leaves the clipboard here and on the remote desktop".
- **Bundle several files into one** (`filesBundle`, default on): "Several files or a
  folder come as one archive, so the browser asks you once". Off, each file of a copy
  comes as its own row, its path's folders joined into its name (`downloadFileName`), and
  a copy of folders alone has no row.
- **Archive format** (`filesArchive`, `zip` or `tar`, default zip), shown while bundling
  is on, drawn as a list of choices from its hidden select (`choiceList`): "Zip opens
  anywhere. Tar keeps Unix permissions and long names." Since 2026-10-27 "Zip opens on
  any computer. Tar is for Linux and macOS tools.", the maintainer's ask: the tar's
  permissions are made up (0644 and 0755, section 7), since a File Descriptor
  (MS-RDPECLIP 2.2.5.2.3.1) carries no mode, and the zip keeps long UTF-8 names too.

## 7. The tar (`tarStored` in `static/input.mjs`)

POSIX.1-2017 pax interchange format (XCU pax, "pax Interchange Format"): each entry a
512-byte ustar header (magic `ustar\0`, version `00`), its data padded to 512 bytes,
then two zero blocks. A pax extended header (typeflag `x`) before an entry whose name is
over 100 bytes or not ASCII, carrying `path` in UTF-8 (records `"%d path=%s\n"`, the
length counting itself); folders typeflag `5` with names ending `/`, every folder of the
copy included; mode 0644 for files and 0755 for folders; mtime from the file's modified
time; the header checksum as the standard gives it (the header's bytes summed with the
checksum field as spaces). Named as the zip is, ending `.tar`. Built as a `Blob` of the
headers and the brought chunks, as `zipStored` is.

## Desk checks

1. The box's sentences, comma-free, each way; no "cannot be pasted" line.
2. Bringing a folder of many files: the counter with sizes; cancel it, bring it again.
3. Save a file with the icon: it saves, and with the setting on the box then says
   "Empty" and Ctrl+V on the remote desktop pastes nothing. The cross does the same.
4. Drag a file into a Finder folder: with the setting on it clears; cancel a drag by
   dropping it back: it stays.
5. Turn bundling off: several files come as rows; turn it on with Tar: one `.tar` that
   unpacks with its folders.
6. Send files and cancel while the remote desktop pulls them: "Stopped", the remote
   paste fails with its message, and a later paste there pastes nothing.
7. A file over 256 MiB: "<name> is too large (... is bigger than the 256.0 MiB limit)".

## As built (2026-10-24)

- Core and the wasm: `RdpSession::clear_clipboard` sends the one CF_UNICODETEXT entry a text offer lists and answers every request for it with `encode_unicode_text("")` (`00 00`), through `send_offer`, so it is an offer in every other respect; refused as NoChannel, NotShared or NotReady, never Empty; `share_clipboard_text("")` stays Empty. `RdpController.clear_remote_clipboard()` reports `{ kind: 'offer', outcome, ..., clear: true }`, every other offer `clear: false`. From GNOME Remote Desktop 51.0's and Mutter 51.1's source, not measured: GNOME Remote Desktop converts the empty text to 0 bytes, which it takes for a failed request (`SelectionWriteDone(FALSE)`), and Mutter 51.1 ignores that flag, so a paste on the remote desktop after a clear may end empty only when Mutter's 15 s transfer cleanup cancels it. The desk check looks at that wait.
- The page: as sections 1 to 7, with these departures kept: a copy with one file beside an empty folder is named by that file; with bundling off one Clear cross on the first row clears the whole copy, while Save or a drag clears its own row and the remote clipboard clears with the last; a link handed to the browser (Save or a drag) lives `SAVED_URL_MS` (60 s), so for that minute an old copy's blob may sit beside a new one; a stopped bringing shows no line; the Preferences group is "Files" with choices "Zip" and "Tar"; the line once whole is "Drag it into a folder or save it to your Downloads folder." ("them" for several rows).


## Amended 2026-10-25 (DEC-047, from the maintainer's desk checks)

The maintainer's run of the desk checks above (2026-10-25, on the checklist page) failed
checks 4 and 5 and the audit summary's eighth, and the scratch harness (`stream-e2e`:
the real page over the proxy with a fake wasm, Chrome 157) reproduced two defects behind
them:

- **Save closed the popover.** `saveRow` hands the browser a hidden `<a download>` and
  clicks it; the synthetic click bubbled to the document, whose click handler closes
  every popover (`closeMenus`), so after a Save the clipboard popover was gone. With
  bundling off that read as the other rows' Save icons disappearing. Now the link is
  `saveLink` (`static/input.mjs`), whose click goes no further than itself.
- **A row dropped back on the page cleared.** The stage's `dragover` set `dropEffect`
  `copy` for any drag while a drop is taken, so a row of the box dragged and dropped on
  the page ended with `dropEffect` `copy`, which `filesRowDropped` takes for a landing in
  a folder, and the copy was cleared here and on the remote desktop. Now the operation is
  `stageDropEffect(taken, files)`: `copy` only for a drag that carries files, `none`
  otherwise (HTML 6.11.5: no drop fires, and the drag ends as `none`), and the drop
  handler takes files alone. Check 4's "it stays" holds.
- **Many rows grew the popover to the window.** With bundling off a copy of 50 files was
  50 rows; `#barFilesMore`, the rows after the first, is bounded (`max-height` 240 px, as
  the connection panel's activity is) and scrolls inside the box.
- **A clear the direction refuses says so.** Save and the cross clear by an offer, which
  a direction that sends nothing to the remote desktop refuses (`not-shared`), and a
  refused offer of that kind said nothing, the direction being the person's own setting;
  the row then shows Bring here and the cross seems to do nothing. The clear's refusal
  is now one line: "clipboard: the remote clipboard was not cleared; this direction sends
  nothing to it".

Also from that run: a paste on the remote desktop after Save or the cross pastes nothing
at once, with no visible wait (check 3; the as-built note's 15 s did not show).

Not reproduced: the maintainer also saw a zip row stay after Save and the cross, and text
copied on the remote desktop no longer reach the box, until a reload. The harness shows
the row back only where the server announces the same files again after the clear
(which GNOME Remote Desktop does not for its own selection: `on_remote_desktop_session_selection_owner_changed`
returns on `session-is-owner`, GNOME Remote Desktop 51.0) or where the clear is refused. If it happens
again, Copy details from the connection panel at that moment: the activity lists each
offer, its outcome and each list from the remote desktop.
