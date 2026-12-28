# A folder of this computer's on the remote desktop

Written 2026-12-28, after the lab's tests. **Not decided and nothing built**: section 3 is a decision
for the maintainer, since sharing a folder with Windows cannot be done within the specification.

What a person would get: a folder they pick in the browser, read-only, under This PC in the
session, to browse and open files from without copying them over first. Files already go both ways
through the clipboard (`2026-10-22-files-through-the-clipboard.md`).

## 1. Which servers can take one

| Server | Takes a folder |
|---|---|
| Windows 10, 11, Server 2025 | yes, `\\tsclient\<name>` and `<name> on remo` under This PC |
| xrdp 0.10.1 | yes, `~/thinclient_drives/<name>` |
| GNOME Remote Desktop | no: its device redirection is smart cards alone (read in its source) |

It goes on the `rdpdr` channel printing uses (MS-RDPEFS), as one more kind of device.

## 2. What the lab said

A throwaway drive in core, answering from a test folder and writing down each request, not kept.
One run of each unless said.

- **It can come and go during a session.** Announced 18 s in, Windows 10 had it at once; taken away
  with a file open, the file's next read failed with an error and nothing hung.
- **A read-only folder is taken as one.** Making, changing, renaming and deleting a file, answered
  with STATUS_ACCESS_DENIED, gave `Access is denied` on Windows 11; on xrdp `Permission denied`
  or `Input/output error`.
- **A folder is listed a file a question**, each waiting for the answer before: "the request is for
  the next file" (2.2.3.3.10). 500 files took 0.3 s on the lab's network. With every answer 40 ms
  late, 100 files took 5.0 s and reading ten small files 8.2 s.
- **Windows 11 and Server 2025 read a file 64 KiB and then 1 MiB at a time, xrdp 128 KiB.**
- **A name has to be one of at most seven ASCII characters**, in PreferredDosName, with no
  DRIVE_CAPS_SET sent. A longer one goes in DeviceData "as a null-terminated Unicode string"
  (2.2.3.1), which in MS-RDPEFS is UTF-16 (1.1), and Windows reads that field a byte a character:
  `remo` was named `r` (SC-47).

## 3. Where Windows and the specification part

**Windows drops the folder at the first answer longer than one channel chunk, 1,600 bytes, when the
answer is sent as MS-RDPBCGR says** (SC-46). 3.1.5.2.1: "all Virtual Channel PDUs that contain
chunked data MUST specify the CHANNEL_FLAG_SHOW_PROTOCOL (0x00000010) flag". On Windows 11 and
Server 2025 the first 64 KiB answer with the flag ended the device: `The device is not connected`.
The same program without it went on to read in 1 MiB pieces on both, eight and nine of them, until
the program's own 4 MiB send buffer was full, so no large file has been copied whole that way yet.
xrdp takes the flag: files of 1,000 to 3,000,000 bytes came whole, by their SHA-256.

**The way round it inside the specification damages files.** A read asks for a "maximum number of
bytes" (2.2.1.4.3), so an answer may be short enough for one chunk. A program reading the file
itself got it whole, but Windows' `copy` said `1 file(s) copied` and wrote files of 10,000,
200,000 and 3,000,000 bytes with the right length and other contents. This must never ship.

FreeRDP and IronRDP leave the flag out on this channel, IronRDP saying in a test that Windows
drops such messages. Leaving it out departs from a MUST. That is looked at here and not proposed:
remo keeps to the specification toward a server unless the maintainer asks otherwise.

So the choices are:

1. No shared folder. Files keep going through the clipboard.
2. A shared folder on xrdp alone, within the specification, and none on Windows.
3. A shared folder on Windows and xrdp, with the flag left out on `rdpdr` toward Windows: a stated
   departure from MS-RDPBCGR 3.1.5.2.1, on this channel alone.

## 4. If it is built

- **Read-only, off, for this session alone.** Any program in the session can read everything in the
  folder and under it while it is shared, with no question for each file.
- **In Settings, under Devices**, with a button that opens the browser's own folder picker. The bar's
  mark for shared devices shows while a folder is shared, and no new button is added to it.
- **Chrome and Edge**, on a computer and, from version 132, on Android: `showDirectoryPicker` is
  theirs alone (MDN's compatibility data). Not in Use all screens, where a picker ends full screen.
- **Its answers leave in slices**, as a large paste does, so that a file being read does not hold the
  page's thread or the sound.
- **Names, paths and contents are the person's**: never logged, stored or shown in Statistics.

## 5. Not tried

Explorer's own window and its thumbnails, which read every picture in a folder; an Office
document opened from the folder; the browser's side of it (how fast a page lists a large folder); a
folder whose files change while it is shared; writing to it.
