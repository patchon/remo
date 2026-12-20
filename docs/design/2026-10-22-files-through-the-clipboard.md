# Files through the clipboard (2026-10-22)

The design after the spike `docs/design/2026-10-21-file-transfer.md`, which settled the
road (GNOME Remote Desktop carries files only as MS-RDPECLIP file streams), the numbers (48.6 MB/s down
at 1 MiB ranges on the LAN, GNOME Remote Desktop's 128 KiB a round trip up) and, on 2026-10-22, the
browser's side on Windows: Chrome 155 hands a page the files copied in Explorer on a
Ctrl+V and on a drop, a folder as a 0-byte `File` whose item's entry is a directory.
The maintainer accepted the outline on 2026-10-22: files under the
clipboard's switch and direction, download first, then upload.

**What the page says now** (amended 2026-11-06, the release review,
`docs/audit/2026-11-06-release-review/`): the decisions below are this design's of
2026-10-22, and the page's side has since been changed by the designs after it
(`2026-10-23-files-made-clear.md`, then `2026-10-24-one-clipboard-box.md`,
`2026-10-24-file-transfer-settings.md` and `2026-10-24-large-files-stream-to-disk.md`),
so the page's words quoted in decisions 8 and 9 are not its words today. A remote copy
of files is said on the bar as news, ringing no dot (`Files copied on the remote
desktop are ready in the clipboard button`); no prompt waits for Save, and there is
no Dismiss: the one remote-clipboard box brings the files here when it is opened, its
progress `Bringing it here 40% (4.0 MiB of 10.0 MiB)` or `Bringing 2 of 5 files here
40% (…)`, then offers Save and, for a copy held whole, the row to drag (a copy over
the browser's hold streams to disk at Save instead), and its cross clears; this
computer's files show `Sending it to the remote desktop 40% (…)` or `Sending 2 of 3
files to the remote desktop 40% (…)`, then `Sent`, or `Stopped` after their cross. A fetch the session refuses was said `clipboard: the file could not
be fetched (<outcome>)`, naming core's refusal, until R4-09 of that review reworded it
on 2026-11-06: `clipboard: a file from the remote desktop could not be brought here`,
which the bar shows through `barWords` as `A file from the remote desktop could not be
brought here`.

## Who it is for

The maintainer, copying a file in the session's Files app and saving it on the computer
in front of them, over the internet on a 40 ms path as much as on the LAN; and the reverse, a
file from Explorer pasted into the session. Not a shared folder: GNOME Remote Desktop has none.

## The protocol as used (MS-RDPECLIP, April 2024)

- **Capabilities** (2.2.2.1.1.1): the client's General Capability Set gains
  `CB_STREAM_FILECLIP_ENABLED` (0x00000004) and `CB_FILECLIP_NO_FILE_PATHS` (0x00000008)
  when the login shares files; not `CB_CAN_LOCK_CLIPDATA` (0x00000010: GNOME Remote Desktop serves a
  request without a clipDataId and logs it, spike) and not
  `CB_HUGE_FILE_SUPPORT_ENABLED` (0x00000020: not in this step). GNOME Remote Desktop advertised stream
  file clip and no file paths itself.
- **The list** is the named format `FileGroupDescriptorW`, a Packed File List
  (2.2.5.2.3): `cItems` (u32) then `cItems` File Descriptors (2.2.5.2.3.1), each 592
  bytes: `flags` (u32; `FD_ATTRIBUTES` 0x4, `FD_FILESIZE` 0x40, `FD_WRITESTIME` 0x20,
  `FD_SHOWPROGRESSUI` 0x4000), 32 reserved, `fileAttributes` (u32;
  `FILE_ATTRIBUTE_DIRECTORY` 0x10 among them), 16 reserved, `lastWriteTime` (u64,
  100 ns units since 1601), `fileSizeHigh`, `fileSizeLow` (u32 each), `fileName` (520
  bytes: 260 UTF-16LE units, NUL-terminated). The name is a path relative to the copy,
  `\`-separated, since both sides said no file paths. GNOME Remote Desktop's one descriptor was 592 bytes
  with flags 0x4064 (spike).
- **File Contents Request** (2.2.5.3, `CB_FILECONTENTS_REQUEST` 0x0008): `streamId`
  (u32), `lindex` (i32, the index in the list), `dwFlags` (`FILECONTENTS_SIZE` 0x1 with
  `cbRequested` 8 and both positions 0, or `FILECONTENTS_RANGE` 0x2), `nPositionLow`,
  `nPositionHigh`, `cbRequested` (u32 each), `clipDataId` (u32, optional, absent
  without a lock). The two flags are never both set.
- **File Contents Response** (2.2.5.4, `CB_FILECONTENTS_RESPONSE` 0x0009): the
  header's `CB_RESPONSE_OK` or `CB_RESPONSE_FAIL`, `streamId` (u32), then the data: a
  u64 LE size for a SIZE request, the bytes for a RANGE, nothing on FAIL (3.1.5.4.7).
  The response matches its request by `streamId` alone.
- **Rules kept**: a Format Data Request for the list is answered as for any format;
  a request must know the size before asking for a range (3.1.5.4.5), which the list
  gives when `FD_FILESIZE` is set and a SIZE request gives otherwise; the range must lie
  within the size.

## Decisions

1. **Files share the clipboard's switch and direction and have no control of their
   own** (as images, `docs/design/2026-10-17-clipboard-images.md`, D1).
   `LoginOptions::clipboard_files`, off by default, set by the browser and the live
   checks whenever they share the clipboard. With it the client advertises the two
   flags above. Paused, nothing crosses, as for text.
2. **A list with files wins.** On a server Format List, with files on, a
   `FileGroupDescriptorW` entry is fetched before any image or text (the user copied
   files; the text beside it is their paths), under the text's conditions: the
   direction lets data come here, the first list is answered, copy intent holds.
   Delivered as `ClipboardEvent::RemoteFiles(ClipboardFileList)`.
3. **Core validates every name and delivers paths as parts.** A descriptor's `fileName`
   is read up to its first NUL, split on `\`; a part that is empty, `.` or `..`, or one
   holding a control character (Unicode Cc), one of UAX #9's explicit formatting characters
   (U+202A to U+202E, U+2066 to U+2069, added 2026-10-23: an override disguises an
   extension in the popover), a `/` or a NUL, refuses the whole list as
   `NotCopied::Unsupported` with a warning naming the index, never the name. The
   frontend gets `path: Vec<String>` (parts), `size: Option<u64>` (`FD_FILESIZE`),
   `directory: bool` (`FILE_ATTRIBUTE_DIRECTORY` under `FD_ATTRIBUTES`), `modified:
   Option<u64>` (`FD_WRITESTIME`, as sent). Names that an OS refuses (Windows' `CON`,
   a trailing dot) are the OS's to refuse at the save, which the page reports per file.
4. **The list is bounded.** `MAX_CLIPBOARD_FILES` = 1024 entries: a longer list is
   `NotCopied::TooManyFiles { count }` (amended 2026-10-23: it was `NotCopied::TooLarge
   { bytes }`, whose bytes are under every byte cap, so the page said "over the 1 MiB
   limit" of a list that was not; the cliprdr fuzz target found it) and an offer of more
   `ClipboardOffer::TooLarge`. The
   largest list (4 + 1024 × 592 = 606,212 bytes) fits `MAX_CLIPRDR_MESSAGE_LEN`, so the
   reassembly cap is unchanged. A list whose length is not `4 + 592 × cItems` is
   malformed, `NotCopied::Failed`; a well-formed list of no entries copies nothing,
   `NotCopied::NoText`, as an empty text does not (added 2026-10-23, audit BUG-013).
5. **Downloads run one range at a time, the frontend asking.** After the list,
   `RdpSession::fetch_file_range(index, offset, len)` sends a RANGE request for at most
   `MAX_FILE_RANGE_BYTES` = 1 MiB (a 1 MiB response is 8-byte header + 4-byte streamId +
   1 MiB of data, 2.2.5.4, plus the four bytes product note <1> says Windows 7/8/8.1 and
   Server 2008 to 2012 R2 append without counting them in `dataLen`, so a file fetch in
   flight lifts the reassembly cap to `MAX_CLIPRDR_FILE_MESSAGE_LEN` = 1 MiB + 16; reading
   the text cap here dropped such a response as too large, R1-63), and
   `fetch_file_size(index)` a SIZE
   request for an entry without `FD_FILESIZE`. Each answers `FileFetch`: `Sent {
   stream_id }`, or `Busy` (one in flight), `NoList` (nothing delivered, or the remote
   clipboard moved on since), `NoSuchFile`, `OutOfRange`, `TooLong`, `NoChannel`. The
   answer comes as `ClipboardEvent::FileData { stream_id, index, offset, bytes }`,
   `ClipboardEvent::FileSize { stream_id, index, size }` or `ClipboardEvent::FileFailed
   { stream_id, reason }` (`Failed`: FAIL, malformed, lost or timed out as for text;
   `TooLarge`). Stream ids count up from 1 per session; a response for another id is
   logged and dropped. One in flight, never for ever: `CLIPBOARD_REQUEST_TIMEOUT` ends
   it as it ends a text request, the late answer dropped by its id. A newer server
   list or an offer of ours drops the list: a request in flight ends `Failed`, and the
   next fetch is `NoList`. Several ranges in flight (the spike's open question 2) are
   not in this step: 1 MiB a round trip is 25 MB/s at 40 ms, enough.
6. **Uploads are an offer the server pulls from.** `RdpSession::share_clipboard_files
   (ClipboardFileOffer)` with entries `{ path: Vec<String>, size: u64, directory,
   modified }`, built only well formed (`ClipboardFileOffer::new` refuses an empty list,
   more than `MAX_CLIPBOARD_FILES`, a path over 259 units with its separators, a part
   as decision 3 refuses it, a size past `u32::MAX` without huge-file support, a
   directory with a size). It offers one format, the list, under the text's rules
   (`NotShared`, `NoChannel`, `NotReady`; never `AlreadyThere`: files have no echo).
   On the server's Format Data Request for the list's id, core sends the packed list
   (flags `FD_ATTRIBUTES | FD_FILESIZE | FD_WRITESTIME` as given, `FD_SHOWPROGRESSUI`,
   `\` between parts). On a File Contents Request: SIZE is answered from the offer at
   once; RANGE is `ClipboardEvent::FileRangeRequested { stream_id, index, offset, len
   }`, which the frontend answers with `file_range(stream_id, bytes)` (at most `len`,
   shorter at the end of the file) or `file_range_failed(stream_id)`; `bytes` go out
   as one response. One request pending at a time (GNOME Remote Desktop sends one): a second while one
   waits is answered FAIL with a warning; an answer for an unknown id is ignored. The
   offer is dropped, and every later request FAILed, when a server list arrives or
   another offer of ours goes, as text's is.
7. **Core logs counts and sizes, never a name.** A list delivered: `[cliprdr] file
   list of N entries, M bytes in all, delivered`; a range: its index, offset and length;
   a refusal: the index and the rule. The transport's dumps already print no cliprdr
   payload. **The page shows names to the person**: in the clipboard popover's
   download prompt and in the connection panel's activity, since they decide what to
   save; never in a log line, the status region, the overlay or storage. This is a
   stated departure for file names alone from "never show": a name is what the person
   chooses by.
8. **The browser: download.** On `files`, the bar rings its dot and says the offer as a
   notice, and the clipboard popover shows it: the count and size, the first three
   names and "and N more", `Save` and `Dismiss`. Save gathers each file in memory, one
   1 MiB range at a time as `downloadPlan` in `input.mjs` asks them (a size first for an
   entry the list gave none), and hands it to the browser as a download link (`<a
   download>`, a folder's file named by its parts joined with `_`), under
   `MAX_DOWNLOAD_HELD_BYTES` = 256 MiB for the whole offer, refused above it with a
   line. **No picker in this step**: the page's static guard forbids naming the File
   System Access pickers anywhere, since Use all screens may open none, so streaming
   to disk through `showSaveFilePicker` or `showDirectoryPicker` in Chrome and Edge is
   a later step with its own guard change. Progress is the popover's line (`Saving 2
   of 5, 40%`); a failed file is said and the rest go on; Dismiss drops the list; a
   new remote copy replaces an unsaved offer and stops a save under way with a line.
9. **The browser: upload.** A paste whose `clipboardData.files` is not empty and whose
   `text/plain` is empty offers the files (`pasteItemKind` gains `files`, after text and
   before an image, since Explorer puts no text beside them); a drop onto the stage
   offers them too (`dragover` and `drop` on `#canvasWrapper`, cancelled, with the
   pointer passing through to the desktop as now). Folders are walked by
   `webkitGetAsEntry` on a drop; on a paste, Chrome marks a folder but whether its
   entries can be read is measured in the first desk check, and a folder that cannot is
   refused with "Drop the folder onto the remote desktop instead". Each file's ranges
   are read on demand (`File.slice(offset, offset + len).arrayBuffer()`) and handed to
   `file_range`; the popover shows `Sending 1 of 3, 40%` while GNOME Remote Desktop pulls. The paste
   chord is held as for text and images (`pasteHold`), and V goes on after the offer.
   A paste whose files are refused (a folder, more than a copy may hold, or a list the
   wasm builds no offer of, such as one with a file of 4 GiB or more under decision 6)
   keeps V back as a text over the cap does, and says why (since the release review of
   2026-11-06, R2-09 in `docs/audit/2026-11-06-release-review/`): let go after the
   refusal, V pasted whatever the remote clipboard held, earlier files into a folder or
   stale text into a terminal, where a newline runs it.
10. **The wasm**: `ClipboardReport::Files`, `FileData`, `FileSize`, `FileFailed`,
    `FileRangeRequested`; `onClipboard` objects `{ kind: 'files', files: [{ path,
    size, directory, modified }], bytes }`, `{ kind: 'fileData', streamId, index,
    offset, bytes: Uint8Array }` (a JS-heap copy), `{ kind: 'fileSize', ... }`, `{
    kind: 'fileFailed', streamId, reason }`, `{ kind: 'fileRange', streamId, index,
    offset, length }`. `RdpController.fetch_file_range(index, offset, length)` and
    `fetch_file_size(index)` return nothing: the session task owns the session, so
    the outcome comes through `onClipboard` as `{ kind: 'fetch', outcome, streamId,
    index, offset, length }` (`streamId` 0 unless sent), as an offer's does;
    `file_range(streamId, bytes)` and `file_range_failed(streamId)` return
    nothing either. `share_clipboard_files(files)` answers whether its list
    built an offer (since 2026-11-06, R2-09 of
    docs/audit/2026-11-06-release-review/): a malformed `files`, or one core's
    rule refuses (a file of 4 GiB or more among them), answers `false` and is
    still reported as an empty offer, as an image's bad pixels are, with a
    warning naming the fault; the page keeps a paste's V back on `false`. The kinds are `files`, `file-data`, `file-size`, `file-failed`,
    `file-range` and `fetch`, and an offer's object says `files: true`. `login.rs` sets `clipboard_files`
    with `clipboard_images`. `max_clipboard_files()`, `max_file_range_bytes()`.

## Security

- A server's list cannot make the client read anything: core serves ranges only of
  files the frontend offered, by index into that offer, and only through the frontend.
- A name from the server cannot escape the save folder: parts only, no `..`, `.`, empty,
  `/`, control characters or NUL (decision 3), checked in core once; the page builds
  the tree from parts and lets the OS refuse the rest.
- Every size is bounded: the list by entries and its exact length, a range by 1 MiB
  and the message cap, a held download by 256 MiB. A response's data length is the
  message's, never the request's `cbRequested`, which the server may exceed only to be
  refused as `TooLarge`. A server's own range request is held to the same 1 MiB
  (a stated departure: MS-RDPECLIP 2.2.5.3 names no maximum for `cbRequested`): one
  for more, or for nothing, is FAILed before the frontend reads anything, and an
  answer longer than asked is FAILed rather than cut, since a short answer is the
  file's end (2.2.5.4). GNOME Remote Desktop asks 128 KiB a round trip, the spec's example 65,536
  (added 2026-10-23, audit BUG-002: the request's length went to the page unbounded).
- One request in flight each way; a flood of File Contents Requests from the server is
  FAILed one by one with a warning; the timeout and the stale-answer rules of text apply.
  *Amended 2026-10-23:* the server's range requests are served up to 8 at a time, each
  by its stream id, and only a flood past that is FAILed. GNOME Remote Desktop's FUSE mount asks two
  128 KiB ranges at once (the kernel's readahead), and failing the second turned the
  file's readahead off after three such errors, so a 290 MB paste over the internet ran as 4 KiB
  a round trip, about 150 KB/s. Our own downloads stay one range at a time.
- Nothing of a file is logged or kept beyond the transfer: a held download is released
  on save, dismiss or the session's end; an offer's `File` handles are dropped when the
  remote moves on.

## Tests

- `pdu.rs`: the descriptor, the packed list and both File Contents PDUs, parsed and
  built, from spec-built fixtures (the spike's 0x4064 descriptor) and proptests
  (arbitrary bytes never panic; `parse(build(x)) == x`).
- `handler.rs`: a list with files wins; a list refused by name, by count, by length; the
  fetch sequence with its outcomes, timeout, stale answers and a wrong stream id; the
  offer, the SIZE answered at once, the RANGE handed up and answered, FAIL on a second
  request, on an unknown index and after the remote moved on; the capabilities with and
  without files, byte for byte.
- The fuzz target gains steps: an offer of files, a frontend range answer, and a File
  Contents Request from the input; its first byte picks `clipboard_files`.
- The wasm's `clipboard_fields`; the page's `pasteItemKind`, the download holder's cap
  and progress rule (pure, in `input.mjs`), the popover's prompt in page runs, the
  `installGuards` rule (no picker in Use all screens).
- A live check (`make live_files`, `RDP_TEST_*`): a 20 MiB file each way against GNOME Remote Desktop,
  matched by SHA-256, as the spike did.

## Not in this step

Files over 4 GiB (`CB_HUGE_FILE_SUPPORT_ENABLED`), several ranges in flight, Lock
Clipboard Data, a pasted folder's entries if Chrome refuses them, macOS (unmeasured),
drag out of the browser, progress beyond a line and a fill.

## Build plan

1. Core PDUs and fixtures (`pdu.rs`), then the handler's download, then its upload,
   the session API, the capability flags and the fuzz target; `cargo test -p
   remo-core` green at each step, one commit each.
2. The wasm's reports and controller methods, with their tests.
3. The page's download (prompt, pickers, held files, progress), then upload (paste,
   drop, ranges served), with page runs; the first desk check measures a pasted folder.
4. The live check against GNOME Remote Desktop, then the maintainer's check from Windows.
