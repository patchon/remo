# A paste that waits for the clipboard

Found and mended 2026-12-28, while checking the clipboard inside a single
program (`docs/design/2026-12-28-one-program-in-the-tab.md`). A text copied
on this computer and pasted on a Windows desktop often gave nothing, and
sometimes gave the copy before it.

## 1. What was found

**It is as old as the paste itself, and has nothing to do with single
programs.** Notepad on four Windows servers, a new text copied here and
pasted there with Ctrl+V, 12 times in a desktop and 15 in a program, 1.3 to
1.5 s apart. How many the server asked for:

| | Desktop, before | Desktop, after | Program, before | Program, after |
|---|---|---|---|---|
| Server 2025, session host | 9 of 12 | 12 of 12 | 0 of 15 | 15 of 15 |
| Server 2025 | 9 of 12 | 12 of 12 | 13 of 15 | 15 of 15 |
| Windows 11 | 11 of 12 | 12 of 12 | 2 of 15 | 15 of 15 |
| Windows 10 | 5 of 12 | 12 of 12 | 1 of 15 | 15 of 15 |

The desktop's column before is master's build, the program's is the branch
that brought single programs, both with the page's paste as it was. On
Server 2025 the document had one text twice and lacked the next: the older
copy was pasted in its place.

**The keys overtook the clipboard.** The page sent the Format List that says
what this computer has, and Ctrl+V behind it in the same stream. The order on
the wire was right. In Windows two programs read them: `rdpclip.exe` puts the
offer on the clipboard, and the pressed key goes to the application. Nothing
keeps those two in step, so the application often read a clipboard that did
not have the offer yet.

That is read from what mended it, and was not seen inside Windows.

**Why the suite's checks did not see it.** They paste into a browser's page,
which came late enough every time.

## 2. What the specification says

The server says when it has the offer. A Format List's recipient "has to
update its local system clipboard" and "then send the Format List Response
PDU in response" (MS-RDPECLIP 1.3.2.2.1, and 3.1.5.2.2). Core has reported
that answer since dropped files needed it: a drop presses Ctrl+V only then,
and never had this fault.

## 3. The rule

**The paste chord's keys go when the server has answered the offer's Format
List**, one round trip later than before. `pasteHold` in `input.mjs` keeps
them, as it already did for a text taken in pieces.

- For a text, a picture and files alike: each offer function answers
  `{ seq, whole: true }` when it handed the offer over whole.
- Whatever else becomes of the offer lets them go at once: nothing sent, no
  channel, a list the server refused, a clipboard the server restarted.
- A text the remote clipboard holds from us already, automatic mode having
  offered it, goes at once if that offer's list is answered.
- A server that never answers holds them for `PASTE_ANSWER_MS`, 2 s.
- What is typed meanwhile waits behind them, in order.

A text past one slice and a picture past one are as they were: they wait for
the answer and then for their data to leave
(`docs/design/2026-11-23-a-paste-in-slices.md`,
`docs/design/2026-11-24-a-text-that-arrives-late.md`).

## 4. How it is held

- `input.test.mjs`: the hold for each of the cases above, two tests that
  fail without the change, and every run of the page that pastes now has the
  server answer. `offerWiring` holds the page's three offer functions to it.
- `live.py program` pastes ten texts into Notepad, cuts them back and
  compares. It passes on Server 2025 with and without the session host role.
  With the build before (`--proxy`) it has to fail, and did: 9 and 2 of the
  ten texts were missing.
- On GNOME (Ubuntu 24.04) `live.py clipboard` gives what the build before
  gave, with 40 ms each way too: every text there, the two with characters
  past ASCII escaped by the server (SC-24). `images` and `files` pass.
- Read in their sources, not run with this change: GNOME Remote Desktop 51.1
  updates its clipboard and then answers (`update_server_format_list` in
  `grd-clipboard-rdp.c`). xrdp 0.10.1 answers every list, first, and updates
  after (`clipboard_process_format_announce` in its `clipboard.c`), so there
  the keys still come behind the offer by one round trip and no more.
