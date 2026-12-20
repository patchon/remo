# Files between this computer and the remote desktop (2026-10-21)

The maintainer's ask (2026-10-21): files moved between this computer and the remote desktop. This is the spike that comes before the design (CLAUDE.md,
"Spike before designing"); the design follows once the open questions below are settled.

## The way there is the clipboard

GNOME Remote Desktop has two channels that could carry files, and only one does:

- **Device redirection (`rdpdr`, MS-RDPEFS)** would show a folder of this computer inside
  the session, as Windows' own client does. GNOME Remote Desktop 51's `rdpdr` serves smart cards alone
  (`grd-rdp-smartcard.c`, and no drive device in its binary), so this is not open.
- **The clipboard's file streams (MS-RDPECLIP)** are what GNOME Remote Desktop supports: a file list as
  the named format `FileGroupDescriptorW` (2.2.5.2.3.1, `FILEDESCRIPTORW`), and its
  bytes through File Contents Request and Response (2.2.5.3, 2.2.5.4). GNOME Remote Desktop mounts a
  client's files with FUSE and offers them to GNOME as `x-special/gnome-copied-files`,
  and turns a GNOME copy of files into a file list for the client
  (`grd-clipboard-rdp.c`, `grd-rdp-fuse-clipboard.c`).

Through the proxy nothing changes: the files travel inside the session's TLS, which the
proxy relays and cannot read.

## Spike (2026-10-21, GNOME Remote Desktop 51.0, the test account at 1280 × 800)

A throwaway hook in core (every clipboard message received kept, a raw send on the
channel, the client's general flags with `CB_STREAM_FILECLIP_ENABLED` and
`CB_FILECLIP_NO_FILE_PATHS`) and a live test that drove the Files app in the session
with keys. Reverted; nothing of it is in the tree.

- **Capabilities.** GNOME Remote Desktop logged `Client capabilities: long format names, stream file
  clip, file clip no file paths`.
- **Download** (a file copied in the Files app, fetched here): GNOME Remote Desktop's Format List named
  `FileGroupDescriptorW` (id 0xd014) and CF_UNICODETEXT. The Format Data Response for
  0xd014 was one `FILEDESCRIPTORW`, 604 bytes, flags 0x4064 (attributes, write time,
  size, progress UI), size and name right. A FILECONTENTS_SIZE request answered the
  size. FILECONTENTS_RANGE requests, one in flight at a time, each took about 21 ms
  whatever its size, so throughput followed the range: 20 MiB in 109 s at 4 KiB, 6.8 s
  at 64 KiB, 3.4 s at 128 KiB, 0.85 s at 512 KiB and 0.43 s at 1 MiB (48.6 MB/s). Every
  copy matched by SHA-256. No Lock Clipboard Data was needed (no `CB_CAN_LOCK_CLIPDATA`;
  GNOME Remote Desktop logs `FileContentsRequest does not have a clipDataId` and serves it).
- **Upload** (a file offered here, pasted in another folder of the Files app): GNOME Remote Desktop
  answered the Format List OK, asked for `FileGroupDescriptorW`'s data once, never for a
  size, and read the 20 MiB as 160 ranges of 128 KiB, one at a time: 2.3 s and 4.3 s in
  two runs (9.2 and 4.8 MB/s). The pasted file matched by SHA-256.
- **Core's handler and a file copy.** The keys of the copy are copy intent, so core
  fetched the list's CF_UNICODETEXT (the file's path as text) beside the file list. A
  design decides which a list with both delivers.

## What the numbers mean away from the LAN

Both directions are one request in flight, so each range costs a round trip. Uploads
are GNOME Remote Desktop's 128 KiB a round trip: at 40 ms that is at most about 3 MB/s, and GNOME Remote Desktop sets it.
Downloads are the client's choice of range size, up to core's message cap
(`MAX_CLIPRDR_MESSAGE_LEN`, a 1 MiB range's response exactly), and of how many ranges
are in flight, which the spike did not try.

## Open questions, before the design

1. **Pasting files in the browser.** Whether Chrome on Windows and macOS hands a page the
   files copied in Explorer or Finder on a paste (`clipboardData.files`), or only drag and
   drop and a file picker reach them. To measure in the maintainer's browsers.

   **Measured 2026-10-22, Chrome 155 on Windows**, with a probe page (a paste or drop
   target that lists `clipboardData.files` and each item's `webkitGetAsEntry`, reading no
   file): a file copied in Explorer and pasted with Ctrl+V arrives as one `File` (name,
   size, `text/plain`) under `types: ["Files"]`; a folder pasted arrives as a 0-byte
   `File` whose item's entry `isDirectory`; a drop gives the same for both. So the page
   can take an upload from Ctrl+V on the desktop as it takes text and images, with a
   drop as the second way; a folder needs its entry walked (`FileSystemDirectoryEntry`,
   or `getAsFileSystemHandle`), which the design measures on paste as well as drop.
   macOS not measured yet.
2. **Several ranges in flight** on a download, and what GNOME Remote Desktop does with them.
3. **Saving a download**: the File System Access API's pickers in Chrome and Edge write
   to disk as bytes arrive; elsewhere a download is held in memory, so it needs a cap.
4. **Several files and folders**: a `FILEDESCRIPTORW` list with directories, and names
   from the server cleaned before anything is written.
