# A folder of this computer's on the remote desktop

Written 2026-12-28, after the lab's tests. **Decided and built the same day**: read-only, on Windows
and xrdp, with the one departure from the specification that Windows needs (section 3). Sections 2
and 3 are what was known before the decision, section 4 what was built, 5 how it was checked.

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
drops such messages. Leaving it out departs from a MUST.

So the choices were:

1. No shared folder. Files keep going through the clipboard.
2. A shared folder on xrdp alone, within the specification, and none on Windows.
3. A shared folder on Windows and xrdp, with the flag left out on `rdpdr` toward Windows: a stated
   departure from MS-RDPBCGR 3.1.5.2.1, on this channel alone.

**Decided 2026-12-28, the maintainer: as IronRDP does it, with a comment about why.** So `rdpdr`'s
chunks never carry the flag, toward any server and for printing's and the sound's messages too:
one rule for the channel, not one a server. It is `ShowProtocol::Never` in
`remo-core/src/client/channel.rs`, the reason beside it, and every other channel keeps the flag.
xrdp takes the messages either way.

## 4. What was built

**For the person.** Settings, under Devices, has a group Folder between Printer and USB devices, with
Choose, which opens the browser's own folder picker, and Stop. The folder is **read-only and for this
session alone**: it follows its session through a reconnect, and nothing of it is stored. While it is
shared any program in the session can read everything in it and under it, with no question for each
file, which the group's ? says. The bar's mark for shared devices shows a folder, never lit, and no
button was added to the bar. Where no folder can be shared the group says why: a browser without
`showDirectoryPicker`, which is Chrome's and Edge's alone (on a computer and, from version 132, on
Android; MDN's compatibility data), Use all screens, where a picker ends full screen, and a remote
desktop that takes none.

**The name.** At most seven ASCII characters of the folder's own, `folder` where it has none
(`folderShareName` in `input.mjs`), in PreferredDosName with no DeviceData and no DRIVE_CAPS_SET
(SC-47). The group says the name the remote desktop has.

**Core** (`remo-core/src/protocol/drive.rs`) speaks MS-RDPEFS and touches no file. It keeps what the
server has open, answers alone what it can, and asks the frontend three things (`DriveAsk`): what a
path names, what is in a folder, and a part of a file. Each question has a number, which its answer
names, so a late answer is never taken for another's. What it holds to:

- A read is answered whole or refused, never short but at the file's end (section 3).
- A path is taken apart into names, and one with `.`, `..`, a colon or a separator inside a name is
  refused, so nothing outside the folder can be asked for.
- Whatever would change something is refused with STATUS_ACCESS_DENIED, but a file that is not there
  is said not to be there (STATUS_NO_SUCH_FILE), since a program that looks before it writes would
  otherwise stop at the look.
- The open files, the questions waiting and the size of a read each have a limit.

**Its answers leave in slices at the line's pace.** A paste leaves a slice a task, which keeps the
page's thread free but fills the line's queue, and a file is larger than a paste and read again and
again: on a home connection every key and click would wait behind it. So the session loop sends
16,000 bytes at a time with a ping to the proxy behind each, and keeps as much on its way as holds the
wait that adds near 40 ms (`remo-wasm/src/pace.rs`, after LEDBAT, RFC 6817). A line with room is used
whole.

**The page** (`folderServer` in `static/devices.mjs`) reads the folder through the browser's File
System Access handles. A file is held as it was when it was found, so every part of it is of one
version, and a file that changed meanwhile is a failed read rather than a mix. Names are found in any
case of their letters, as Windows expects, from a list kept for two seconds, since a program asks
about every file in a folder one after another. A folder whose permission the browser takes back is
said to be lost and is stopped.

**Names, paths and contents are the person's**: never logged, stored or in Statistics, which count
the files opened, the folders listed and the bytes read.

## 5. How it was checked

`live.py folder` (`tools/suite/live_folder.py`): a folder of computed files is shared by the page's
own button, the guest copies it with its own copying, and each copy's SHA-256 has to be the file's.
Names with spaces, with `å` and in Japanese, an empty file and folders in folders are among them. The
guest then tries to make, change, rename and delete, all of which have to be refused, asks for a file
that is not there, and after Stop the folder has to be gone. The folder comes to the page as a drop,
which gives the same kind of handle, since no script can press the browser's picker: **the picker
itself is a person's to try**. `--alter-folder` holds one file to a byte it does not have, and fails.

One run of each, 2026-12-28, 210 files with the largest of 32 MiB unless said:

| Guest | Line | The largest file | The page's round trip, 95 in 100 |
|---|---|---|---|
| Windows 11 | the lab's | 1.5 s | 1 ms |
| Windows 10 | the lab's | 1.4 s | 1 ms |
| Windows Server 2025 | 20 Mbit/s up | 8 MiB in 3.6 s | 51 ms |
| xrdp | the lab's | 0.5 s | 1 ms |
| Windows 11 | 20 Mbit/s up, 40 ms round trip | 16 MiB in 8.4 s | 96 ms |
| xrdp | 20 Mbit/s up, 40 ms round trip | 16 MiB in 7.1 s | 175 ms |
| Windows Server 2025 | 5 Mbit/s up, 60 ms round trip | 1 MiB in 3.9 s | 133 ms |

**Many small files over a slow path are slow, and that is the protocol's.** A server asks a question
at a time and waits for each answer: at a 40 ms round trip Windows 11 took 8 s to go through 15 files
and 4 folders. With 210 files there the check's own time ran out. The clipboard sends such files in
one go.

**A lost connection.** With `--cut` the proxy is stopped for 2 s once the folder is shared, and the
folder has to come back with the session by itself: 3.2 s on Windows 10, 3.1 s on xrdp, whose own
sign-in window has to be signed in to again first. Of fourteen such cuts on Windows 10, 11 and Server
2025, one took 31 s: Windows 11 waited 27.6 s between licensing and its Demand Active, before anything
of the folder's. It was not seen again and its cause is not known. With and without a folder a
reconnect took the same 3.1 to 3.2 s.

**A fuzz target**, `folder`, gives core a server's requests and a frontend's answers in any order:
1.2 million runs in 90 s without a finding.

Explorer on Windows 11 shows the folder under This PC as `<name> on remo`, and thumbnails of the 24
pictures tried.

Not tried: the picker, as said; an Office document opened from the folder; a folder of thousands of files through the
browser; files changing while they are read; the page on Android. Writing to the folder is not built.
