# Printing to this computer

Decided 2026-12-27, the maintainer's yes to section 8; built 2026-12-28. It is the first two steps of
the plan agreed on 2026-12-27: the shared groundwork for device redirection, then printers. Shared
folders come after it on the same groundwork.

What the person gets: a printer named `remo` in the Windows session. Printing to it brings the
document here as a PDF, to open, save or print on this computer's own printer.

## 1. Why a PDF, and no driver of ours

RDP carries a printer as a device on the `rdpdr` channel (MS-RDPEPC over MS-RDPEFS). The client
names a printer driver, the server looks for a driver of that name among its own (2.2.2.1, product
note <1>: an exact string comparison on some releases), and what crosses is whatever that driver
writes. So the driver's name chooses the format. `Microsoft Print To PDF`, spelled as Windows lists
it, is on Windows already and writes PDF.

Measured in the lab on 2026-12-27, with FreeRDP's client announcing one printer with that driver
and two documents printed in each session, one page of text and one page holding a large picture:

| Server | The printer appeared | Text page | Picture page | Largest message |
|---|---|---|---|---|
| Windows 10 | yes | 50,159 bytes | 672,542 bytes | 262,200 bytes |
| Windows 11 | yes | 42,851 bytes | 673,893 bytes | 262,200 bytes |
| Windows Server 2016 | yes | 47,453 bytes | 672,545 bytes | 262,200 bytes |
| Windows Server 2019 | yes | 50,162 bytes | 672,545 bytes | 262,200 bytes |
| Windows Server 2025 | yes | 49,286 bytes | 673,878 bytes | 262,200 bytes |

All ten files are PDF 1.7 of one page, and no job was left waiting in a queue, as one would be
behind a question for a file name. Every page was US Letter.

- **GNOME Remote Desktop has no printers**: 51.0 takes smart cards alone on this channel (read in
  its source).
- **xrdp refuses it**: 0.10.1 answers the printer's announcement with 0xC00000BB,
  STATUS_NOT_SUPPORTED.
- **Windows Server 2012 R2** is refused by remo before any of this (`docs/compatibility.md`).

## 2. The groundwork: `rdpdr` with devices

Today core names `rdpdr` only with sound, answers its initialization and announces no device
(`protocol/rdpdr.rs`, SC-19). What changes:

- The channel is named when the login asks for sound **or** for printing. With sound alone, every
  byte sent stays what it is today, held by the existing tests.
- **Printing with the sound off names the sound's channel, `rdpsnd`, too** (measured 2026-12-28):
  Windows 11 and Server 2025 joined `rdpdr` without it and never began device redirection, and with
  it both printed. Client Info says INFO_NOAUDIOPLAYBACK all the same, nothing reads the channel and
  the session is silent. GNOME Remote Desktop goes by that flag before it captures any sound (read
  in 51.0 and in FreeRDP 3.34.1's reading of Client Info).
- The handler keeps the printer the person shares and announces it once the user is logged
  on (MS-RDPEFS 3.2.5.1.5, 3.2.5.1.9). It reads the server's answer (2.2.2.1).
- A Device I/O Request (2.2.1.4) goes to the device its id names. One for an unknown device, or of
  a kind that device does not take, is answered with a failure and never left unanswered, since the
  server waits for its completion.
- **A message may be up to 1 MiB while a printer is announced, and 4,096 bytes otherwise**, as
  today. Windows' largest was 256 KiB of data and 56 bytes of headers; the specification sets no
  limit. A message's buffer is made at its first chunk, so 1 MiB is the most an announced length
  can take.

It is written so that a drive is one more kind of device. Nothing of drives is built here.

## 3. A print job in core

- Create opens a job, Write adds to it, Close ends it (MS-RDPEPC 3.2.5.1.7 to 3.2.5.1.9). Core
  answers each at once and hands the frontend `Started`, `Data` and `Ended`; it keeps no document.
- At most 4 jobs open at a time and 128 MiB a job. Past either the request is refused and the page
  is told why. These two numbers are choices, not measurements.
- The printer cache messages (2.2.2.3 to 2.2.2.6) are ignored, and so is a Set XPS Mode
  (2.2.2.2), XPS never being offered. Section 4's check catches a job that is not a PDF.
- **A document is the person's, under the clipboard's privacy rules**: never logged, stored or put
  in Statistics. Lines give counts, sizes and outcomes, and the types that carry it print lengths.

## 4. In the page

- **The setting is under Settings, Devices**, a Printer group with one switch, `Print to this
  computer`. No button is added to the session bar. It belongs to the connection, is off until
  turned on and is remembered, as Share camera is; a new connection starts with it off.
- The group says why where it cannot be used, in the words the other groups use. It says that the
  printer is there only once the server has accepted it.
- **A finished print shows a small card over the remote desktop**: `Your print is ready`, its size,
  and Open, Save and a cross. Open shows the PDF in a new tab, where the browser prints it. The
  card stays until it is answered; several prints share one card.
- **Nothing is saved or opened by itself.** Any program on the remote desktop can print, so a
  download that starts alone would let the server put files on this computer.
- The file is named by the page, `Print 2026-12-27 21.57.pdf`. The document's own name is inside the
  PDF, and reading it would mean a PDF parser over the server's bytes.
- Before the card offers it, the page checks that the file begins as a PDF and has its end marker.
  Anything else is said to be unfinished and dropped. It is only ever handed to the browser as
  `application/pdf`.
- Finished prints are held in memory, 256 MiB in all, until saved, dismissed or the session ends. A
  job cut by a lost connection is dropped, and the page says so.
- Not in Use all screens at first, as with the other devices.

As built (2026-12-28):

- The switch is the entry's `sharePrinter`. It works from go-live, as the microphone's does, waiting
  for no channel: core keeps the printer until the server asks for devices. While it is on, the
  page puts the printer there at every sign-in of the session, a redirect's and a reconnect's.
- Every login outside Use all screens asks for the printer's channel (section 5, 1), the switch on
  or off.
- A server that refuses the printer: the group says so. A switch just turned on goes back off; one
  the connection remembered stays, and the bar says it as a notice.
- **The card is in the lower right corner of what shows**, clear of the bar's own place and of a
  phone's row of keys, over the picture and under the bar's windows. The newest print is on top:
  the card grows upward from its foot, so the buttons already there stay under the finger. A press
  on it leaves the keys with the remote desktop.
- **Open is a link to the document in a tab of its own.** Tried in Chrome with the page's own
  policy (`object-src 'none'`) and a document Windows had printed: Chrome shows it in its PDF viewer,
  with its print button. The viewer reads the document again when the person saves from it, and
  once the page had let the document go that Save did nothing. So an opened print is kept for its
  tab after it leaves the card, until its room is needed or the page closes. The viewer names a
  file it saves after the document's address; the card's Save has the proper name.
- **Two prints of one minute are saved under two names**, `Print 2026-12-27 21.57.pdf` and
  `Print 2026-12-27 21.57 (2).pdf`. They had one name until the live check saved both and found one
  file: a browser told to save over a file does so.
- At most 20 prints wait on the card. Past that, or with no room left in the 256 MiB, a print is
  dropped and the bar says so. Opened prints that have left the card give up their room first.
- The bar has no mark for the printer. Statistics' Devices says its state, and how many prints came
  and their bytes.

## 5. What the lab answered (2026-12-28)

Asked with throwaway code in core, a printer announced and removed on a schedule:

1. **The printer can come and go during a session.** On Windows 11 and Server 2025 it appeared
   within seconds of its announcement, went after a Client Drive Device List Remove (MS-RDPEFS
   2.2.3.2), came back when announced again under a new id, and printed each time. So the switch
   acts at once. A login that may want a printer names the channel, whether or not the switch is on.
2. **A print cancelled in Windows can still arrive whole.** Cancelled 5 s into a job slowed to 25 s,
   on Windows 10 and Server 2019, all 8 pages came: Windows had finished writing the PDF before it
   began to send it. The person dismisses the card. The end check in section 4 is for a job cut on
   the way.
3. **The page is US Letter unless the program asks for another.** On an English (United States)
   Windows it stayed Letter for a user whose region was Sweden, and an ordinary user was refused
   when setting the printer's default to A4. A Windows installed in another language was not tried.
   Handing Windows back its own printer settings, edited to say A4, gave no printer at all, and was
   not looked into further. So A4 is chosen in the print dialog, and the Printer group says so.
4. **xrdp refuses a printer**, and Server 2012 R2 never gets this far (section 1).

Windows sends an Update Printer Cachedata (MS-RDPEPC 2.2.2.4) of 22 to 24 KB some seconds after a
print; the message limit of section 2 has room for it, and it is ignored.

## 6. How it is built and checked

Each step starts with its failing tests and is a commit of its own.

1. The lab questions above, with throwaway code. Done.
2. The groundwork. Tests from the annotated examples (MS-RDPEPC 4.1, MS-RDPEFS 4), properties over
   arbitrary bytes, a fuzz target (`rdpdr`), and the sound-only login unchanged byte for byte.
3. Print jobs in core and the wasm.
4. The page: the setting, the card and their tests.
5. A live check, `live.py print` (`tools/suite/live_print.py`): two documents of computed lines
   printed in the guest on the page's printer (`tools/suite/print_guest.ps1`), opened and saved from
   the card with the mouse, and each saved file's text, pages and paper held to what was printed.
   Nothing may open or be saved before a press, and the switch off has to take the printer away.
   `--alter-print` holds them to a line that was not printed, and has to fail. Passed on Windows 11
   and Server 2025 on 2026-12-28, with the switch pressed and with it remembered; so did the input
   checks on GNOME Remote Desktop and xrdp, whose logins now name the printer's channel with the
   sound off, and the sound checks on Windows 11 and GNOME Remote Desktop.
6. The README, `docs/compatibility.md`, `docs/protocols-and-formats.md` and `CLAUDE.md`.

Not tried: a phone itself (the card was looked at in Chrome made a phone's size), and what Chrome on
Android does with Open.

## 7. Not in this

This computer's own printers by name (a browser cannot list them), printing straight to paper with
no click, printer settings kept between sessions, and printing from GNOME Remote Desktop.

## 8. Decided by the maintainer

1. **The card in section 4**, not a mark on the session bar: you have just pressed Print and are
   waiting, and the bar stays as it is.
2. **Off until turned on**, for each connection, as for the camera and microphone.
