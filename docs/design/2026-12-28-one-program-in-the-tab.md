# One Windows program in the tab

Written 2026-12-28, after the lab's tests. **Not decided and not built**: section 5 has the choices
that are the maintainer's.

What a person would get: a connection that opens one program, Word or a company's own, in the
browser tab instead of a whole Windows desktop. Microsoft calls it RemoteApp, and the
specification is MS-RDPERP (v20260714, whose section numbers are used here).

## 1. Which servers can do it

| Server | One program |
|---|---|
| Windows Server 2025, with and without the session host role | yes |
| Windows 11 | yes |
| Windows 10 | the refusal below is what it said; no program run there |
| xrdp 0.10.1 | not tried; its configuration names the channel |
| GNOME Remote Desktop | no: it names no such capability |

**The server decides which programs may be started.** Every Windows guest as installed refused each
program asked for with RAIL_EXEC_E_NOT_IN_ALLOWLIST (2.2.2.3.2), whether or not it existed. An
administrator publishes a program in a session collection, or on any other Windows machine adds it
under `TSAppAllowList\Applications` in the registry. The client then asks for it by its short name,
`||notepad`.

## 2. How the picture comes

There are two ways, and the client chooses by a flag in Client Info (3.2.5.1.3):

- **Enhanced** (INFO_HIDEF_RAIL_SUPPORTED): each window of the program is a surface of its own,
  which the client places, stacks and clips. Seen with FreeRDP on Windows 11 and Server 2025.
- **Ordinary**: the server draws the program's windows itself, on black, into the one picture remo
  already shows, and says beside it where each window is.

The flag is a request a client makes "if the client supports Enhanced RemoteApp", so asking for the
ordinary way is inside the specification.

## 3. What the lab said

A throwaway version of remo, not kept, asking for the ordinary way, in the page as it ships. One
run of each unless said, on Windows Server 2025 (with and without the session host role) and
Windows 11.

- **It works in remo's own picture with no new drawing code.** Notepad was on the page within 4 s
  of Connect; typing, menus and dialogs came as on a desktop. The codecs were ClearCodec and
  Progressive, both of which remo has.
- **Every window message the server sent was read to its last byte** by the structures of
  2.2.1.3.1.2.1 and 2.2.1.3.3.
- **The program can fill the page**: a System Command PDU (2.2.2.6.3) with SC_MAXIMIZE, once its
  window is there. It then followed a new desktop size by itself, 1280 × 800 to 1440 × 900.
- **The client must not name a work area** (SPI_SETWORKAREA, 2.2.2.4.1) and forget it: a program
  told 1280 × 800 at the start went back to that 1.6 s after the desktop had grown. With none sent
  it kept to the desktop.
- **Not every program can fill it.** Character Map has no maximise box in its window's style.
- **A minimised program is gone from the page**, moved to -32000, -32000 with only black left.
  SC_RESTORE brought it back filled.
- **When the program closes, Windows ends the session itself about 20 s later**, on all three. Its
  reason reads as if an administrator had done it, which would mislead.
- **Leaving as soon as the program closes leaves the session signed in on the server**: it was still
  there, disconnected, 45 s later, when it was ended by hand.
- **A program left running is given back as it was**, its text included, at the next sign-in. Asking
  for it again then started no second one, and neither did asking for none.
- **A refused program leaves an empty session** that Windows had not ended after 37 s.

Not measured: a desktop above 100 %, a video in a program, two monitors, a program that shows a
splash window first, one that needs an administrator's rights.

## 4. What would be built

In core, a channel (`rail`) and the reader of the window messages, both held to the specification's
own byte examples and fuzzed as every parser is. A server whose Demand Active lacks the two
capability sets "MUST" be left (3.2.5.1.5), and the card says it cannot open single programs.

In the page:

- The program fills the page as soon as its window is there, if it can. One that cannot stays the
  size it is.
- Minimised, it is brought back, since there is no taskbar to bring it back from.
- Closed, the page says so at once, in the program's name, and stays connected until Windows ends the
  session, so that none is left behind.
- Refused, the session is ended by the page and the card says why in words for a person, naming the
  allow list.
- After a dropped connection the page comes back to the running program.
- The tab is named after the connection. **The program's own window title is not used**: it often
  holds a document's name, and a browser keeps tab titles in its history. It is in no log line
  either.
- Not with Two monitors or Use all screens.

## 5. Choices

1. **How the program is shown.**
   a. It fills the tab, as a web application does, its menus and dialogs over it. *Recommended.*
   b. Each of its windows is a browser window of its own, as Microsoft's client has it on a Windows
      desktop. This needs the enhanced way, popup permission from the browser for each window, and
      several times the work.
2. **Where it is chosen.** In the connection's settings, under Connection: Open, with Whole desktop
   (the default) and One program, and for the second the program's name and what to start it with.
   It is read when you connect and stored with the connection, so a saved connection can be "Word".
   *Recommended*, over a field on the card, which most people would never use.
3. **When the program closes.** The page says that it has closed, with Start again and Disconnect,
   and goes back to the start page when Windows ends the session. *Recommended*, over leaving at
   once, which leaves a session behind on the server.
