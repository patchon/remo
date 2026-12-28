# One Windows program in the tab

Written 2026-12-28, after the lab's tests. **Decided and built the same day**: the three
recommendations of section 5, the maintainer's yes to each. Sections 2 and 3 are what was known
before the decision, section 4 what was built, 6 what the lab said of it, 7 what is left out.

What a person would get: a connection that opens one program, Word or a company's own, in the
browser tab instead of a whole Windows desktop. Microsoft calls it RemoteApp, and the
specification is MS-RDPERP (v20260714, whose section numbers are used here).

## 1. Which servers can do it

| Server | One program |
|---|---|
| Windows Server 2025, with and without the session host role | yes |
| Windows 10, 11, Server 2016 and Server 2019 | yes |
| xrdp 0.10.1 | not used: it names the capability and the channel, and does not follow the order of messages (6) |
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
- **When the program closes, Windows ends the connection itself about 20 s later**, on all three. Its
  reason reads as if an administrator had done it, which would mislead. The account stays signed in,
  disconnected: Microsoft says so, and that only the policy "Set time limit for logoff of RemoteApp
  sessions" signs it out
  ([RemoteApp sessions are disconnected](https://learn.microsoft.com/en-us/troubleshoot/windows-server/remote/remoteapp-sessions-disconnected)).
- **A program left running is given back as it was**, its text included, at the next sign-in.
  Asking for it again started no second one on Server 2025, and did on Windows 11.
- **A refused program leaves an empty session** that Windows had not ended after 37 s.

## 4. What was built

**In core**, `protocol/rail/` reads the channel and the window orders, held to the specification's
own byte examples, to properties over arbitrary bytes and to a fuzz target (`program`).
`client/program.rs` is its place in a session. A login with a `LoginOptions::program` sets
INFO_RAIL, sends the two capability sets and names the channel; every other login sends none of it.
A server whose Demand Active lacks the sets "MUST" be left (3.2.5.1.5), and the card says it opens no
single programs.

- **The program is asked for once the server has listed the windows already there.** If one is a
  program's, core asks whose it is (2.2.2.6.5), and starts nothing when it is this program's.
  Otherwise, or with no answer in 3 s, it asks for the program.
- **A program is recognised by its window's Application ID**, which is "for identifying and grouping
  windows": `microsoft.windows.notepad` in the specification's own example (4.5.7). The program's
  file name has to be one of the words the ID is made of, `Windows` before it or not. Windows 11
  and Server 2025 give that ID alone and not the process's file, though the specification has a
  message for it (2.2.2.8.2), which is read too where it comes.
- **Each window is maximised once**, if its style has a maximise box. What the person does with it
  after that is theirs.
- **The window is given the keyboard** (Client Activate, 2.2.2.6.1) when it is the first after the
  program was asked for, or comes where no other is, or is brought back.
- **Minimised, it is brought back**, since there is no taskbar to bring it back from: the one
  minimised first, when the program has several and all are.
- **No work area is sent**, and no window title is read.

**In the page:**

- The loading view covers the empty desktop, saying `Starting <program>`, until the program's window
  is there. After 15 s it shows the picture as it is: Windows may be asking something.
- Closed, the page says so after a second, since a splash window goes before the program's own window
  comes, with Start again and Disconnect. It stays connected until Windows ends the session, and
  then the card says the program is closed.
- Refused, the page ends the session and the card says why, in words for a person.
- After a dropped connection it comes back to the running program, as a desktop does. Not once the
  program has closed.
- The tab is named after the connection, never the program's window: a title often holds a
  document's name, and a browser keeps tab titles in its history.
- With Two monitors or Use all screens the whole desktop opens, and the setting says so.

## 5. The choices, each decided as recommended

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

## 6. What the lab said of it

`tools/suite/live.py program` ([how to run it](../testing/one-program.md)) passes on Windows 10,
Windows 11, Server 2016, Server 2019 and Server 2025, the last with and without the session host
role. Notepad was there 1.3 to 2.8 s after the sign-in, back 0.4 to 1.1 s after a second one, and
Windows ended the session 19 to 21 s after it closed. It passes on a desktop of 200 % too, and with
`--desktop`, the fault it is there to find, it fails.

Four faults were found by it and mended before anything shipped:

- **A second Notepad on Windows 11** at the second sign-in. The program was looked for by its
  process's file, which Windows does not say; it is now known by its Application ID.
- **No keyboard after Start again, and none after a restore**, on Server 2025: the window was there
  with a grey title bar, and what was typed went nowhere. Each is now given the keyboard.
- **A window restored to less than the desktop on Windows 10**, which says twice that a window is
  minimised: asked back twice, it came back and then stopped being maximised. It is asked once.
- **"The remote desktop signs you out"**, in the page's words. It disconnects.

Tried by hand as well: several windows, where closing one is not closing
the program; a dialog over it; a file opened by Start it with,
`%windir%\win.ini`; copying there and pasting here; the printer, in the
program's own print dialog; and a file opened from a shared folder, by its
path in the program's Open dialog. Pasting there often gave nothing, a fault
as old as the paste, found here and mended the same day
(`docs/design/2026-12-28-a-paste-that-waits-for-the-clipboard.md`).

xrdp 0.10.1 answers the login as a server that opens programs does, and then sends neither a
handshake nor a window list at its sign-in window, so nothing is asked of it. The page shows that
window after its 15 s. What it does past the sign-in was not tried.

## 7. What is left out

- **Each window in a browser window of its own** (5, 1b).
- **Several programs for one server and user name.** A connection is known by its target, so there is
  one for each. A list of programs, or a connection's own name as part of what it is known by, would
  be the way, if anyone asks.
- **A program published under a name unlike its file's** (`word` for `WINWORD.EXE`) is not recognised
  when it was left running, and is asked for again.
- **The programs a server offers are not listed.** That is another protocol, the RemoteApp feed of
  RD Web Access.
- Not tried: a session collection, a program with a splash window, one that asks for an
  administrator's rights, a video in a program.
