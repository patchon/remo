# A paste in slices

2026-11-23. Two asks of the maintainer's, the same day. A paste of 1.2 MiB
was refused (`1.2 MiB is over the 1.0 MiB limit. Not pasted.`), and they
want to paste more, with a setting: 2 MiB unless set, up to 32 MiB. And a
large paste into a terminal on the remote desktop made the sound stutter (a
radio playing in a browser there). The measurements below show the two are
one piece of work: the paste itself is what breaks the sound, so a larger
limit needs the paste fixed first. The order, the maintainer's: the
benchmark, then the slicing, then the setting.

## 1. Where the limit comes from

MS-RDPECLIP sets none: a Format Data Response's `dataLen` is a UINT32
(2.2.1), about 4 GiB. `MAX_CLIPBOARD_TEXT_BYTES`, 1 MiB each way, is this
client's number (`2026-09-28-clipboard.md`, "The text"), counted as the text
crosses, CF_UNICODETEXT: two bytes a UTF-16 unit, a CR before each LF and a
closing NUL, so about 524,000 characters. It was set from four things. A
server announces a message's length and the client has to hold the whole
message before it can read it, so without a bound a server makes the browser
hold what it likes. The wasm's memory never shrinks. Offering is sending,
with no cancel (GNOME Remote Desktop fetches an offered text at once). And
nothing over 100 kB had been tried (spike A).

## 2. What the servers take

Spiked 2026-11-23 in a scratch build with the limit at 32 MiB, through the
page as it ships otherwise and the lab's guests, by the test suite's
clipboard scene changed to say a text by its length and a hash: ASCII lines,
1, 2, 8 and 32 MiB on the wire, pasted into the guest's browser and copied
there back. Every text arrived whole, each way, on every guest measured.
Seconds from the paste chord to the guest's paste event, and from the
guest's copy to this browser's clipboard (read every half second):

| Server | to it: 1, 2, 8, 32 MiB | from it: 1, 2, 8, 32 MiB |
|---|---|---|
| GNOME Remote Desktop 51.0, Fedora 45 | 0.13, 0.19, 0.60, 2.21 | 0.78, 0.70, 0.81, 2.14 |
| GNOME Remote Desktop 46.3, Ubuntu 24.04 | 0.15, 0.22, 0.60, 2.21 | 0.71, 0.73, 0.79, 2.14 |
| Windows Server 2025 | 0.14, 0.24, 0.69, 2.61 | 0.71, 0.73, 1.30, 3.46 |
| Windows 11 | 0.16, 0.22, 0.73, 2.62 | 0.72, 0.73, 1.48, 4.95 |

xrdp was not measured: its guest answered on neither ssh nor RDP that day.
The lab's network adds nothing, so these are the page's and the servers' own
times.

The wasm's memory after each paste to the remote desktop, in MiB (it never
shrinks, so each is the most so far):

| Server | at the start | after 2 MiB | after 8 MiB | after 32 MiB |
|---|---|---|---|---|
| GNOME Remote Desktop 51.0 | 25.7 | 25.7 | 49.8 | 145.8 |
| Windows Server 2025 | 14.8 | 20.9 | 43.1 | 139.1 |
| Windows 11 | 14.6 | 18.6 | 42.8 | 138.8 |

About three times the text's size on the wire: the text is held encoded,
copied into its response, cut into chunks that are the response again, and
framed and encrypted a send at a time. On one of the GNOME Remote Desktop
runs the large pastes also read as a stall of the path and switched
Typing's Automatic to whole key presses, which is true of them: nothing
typed gets through while one is sent.

## 3. Why the sound stutters

The page schedules each block of sound on its main thread
(`audioSlot`, `2026-11-01-sound-settings.md`), 150 ms ahead once the queue
has run dry. A paste is prepared and sent on the same thread, in one task
for the offer and one for the answer. A task longer than the sound buffered
is a gap.

Reproduced 2026-11-23 on the Fedora guest: a tone of 30 s playing in the
guest's browser, a terminal there running `cat` with its echo on, and a
text pasted into it through the page 12 s in. Each block the page handed
the browser was kept with the moment it came and the moment it was to
sound, and the page's long tasks with them.

| Run | main thread held at the paste | gap in the sound | Statistics, Sound |
|---|---|---|---|
| 0.9 MiB, full speed | 66 ms | none | Ran dry 0 |
| 0.9 MiB, the browser's CPU 4 times slower | 153 ms | 169 ms | Ran dry 1, 6 blocks dropped |
| 8 MiB, full speed | 338 ms | 368 ms | Ran dry 1, 19 blocks dropped |

The tone arrived whole in every run: no quiet stretch inside a block, and
no block late but the ones behind the long task. So there it was the page,
not the server and not the network. The text reached the terminal whole
(7,259 lines scrolled). Not measured: the maintainer's own session, where
Statistics' Ran dry says whether it was this, and a server or a path that
adds holes of its own.

## 4. Where the time goes

The page's main thread sampled through an 8 MiB paste (DevTools' profiler,
a sample every 200 µs, which slows what it measures; the function names
from a bundle built with its name section kept):

| | ms |
|---|---|
| the paste event's handler (`pasteArrived`), all of it | 198 |
| of which the text copied into the wasm to be measured (`clipboard_text_bytes`) | 67 |
| of which copied in again to be offered (`share_clipboard_text`) | 83 |
| of which the handler itself, the browser's `getData` in it | 48 |
| its characters counted for the clipboard's record (`characters`) | 38 |
| core's offer (`send_inputs`), all of it | 145 |
| of which the text made CF_UNICODETEXT a byte at a time (`encode_unicode_text`) | 109 |
| of which measured again (`unicode_text_len`) | 31 |
| of which made its normal form for the echo rule (`normalise`) | 12 |
| the answer's encryption (ChaCha20, Poly1305) | 75 |
| `WebSocket.send` | 16 |

Three parts of about a third each: the page's handler, core's offer, and
the answer. The first two run in one task, since the offer is queued by the
handler and the session's task runs as that task's microtask; the answer
runs in the task that brings the server's request, a few milliseconds
later. In the same seconds the terminal's echo, a screen of Progressive
tiles a frame on this guest, took 590 ms of the thread in core's decoder,
spread over three seconds.

## 5. The benchmark

Three, each run against the unchanged code first.

**Core's part** (`cargo bench -p remo-core --bench cliprdr`): a text at the
cap, with the shape a pasted text has (lines of uneven length ending in
LF, some with characters of two and three UTF-8 bytes, some with a
surrogate pair), through a session on the scripted transport.
`paste_text/offer_at_the_cap` is `share_clipboard_text`;
`paste_text/answer_at_the_cap` is the server's request for format 13
answered. Before: 9.99 ms the offer (100 MiB/s) and 350 µs the answer.

**The answer's encryption** (`cargo bench -p remo-wasm --bench transport --
tls_send`): `text_answer_1m`, a Format Data Response at the cap through
core's framing and the tunnel, beside the file range's case. Before: 710 µs,
17 WebSocket messages. On ring's native assembly here, where the browser
has its portable C, so this weighs the framing and the copies.

**The page, live** (`tools/suite/live.py sound --paste-bytes BYTES`,
section 17 of `2026-11-17-the-test-suite.md`): the page as it ships signs
in to a real server with sound and the clipboard, the guest's browser shows
the stage's `sound-paste` scene, a tone of ten seconds, and two seconds in
the page pastes a text of that many bytes into it. Held: the tone, as the
sound check holds it, each side its own frequency for as long with no gap;
the paste, by the guest's word, its length and CRC-32; and the page's main
thread, no task while the paste crosses longer than 50 ms
(`--task-budget-ms`), the length from which a browser reports a task as
long (Long Tasks API). `--cpu-slowdown N` runs the page N times slower, as
on a slower computer. `--paste-ascii` is for a server whose own side
escapes every character past ASCII (SC-24). The text is put on this
browser's clipboard before the tone starts, so the harness's own write is in
no measurement.

Before, a paste at the cap, 2026-11-23:

| Server | CPU | main thread held | the tone |
|---|---|---|---|
| GNOME Remote Desktop 51.0 (ASCII) | as it is | 77 ms | whole |
| GNOME Remote Desktop 51.0 (ASCII) | 4 times slower | 176 ms | a gap of 201 ms |
| Windows 11 | as it is | 68 ms | whole |
| Windows 11 | 4 times slower | 154 ms | a gap of 105 ms |

So the check sees the fault as the page stands: it fails on the task's
length at full speed, and on the tone as well at a quarter of the speed.

## 6. The plan

In this order, each measured by section 5's three before the next.

1. **The answer leaves in slices** (section 7, built).
2. **A cheaper offer** (section 8, built).
3. **The offer in pieces** (section 12, built): the wasm reads a large
   text a piece a task, and core builds the offer as the pieces come.
   Decided from the measurements at 2, 8 and 32 MiB (section 10).
4. **The paste follows the text** (section 13, built): the paste chord's
   keys are held until a large text has left.
5. **The setting** (section 14, built): the largest text, the
   connection's, under Clipboard, 2 MiB unless chosen, 8 and 32 MiB the
   other choices.

What no step here changes: the browser's own `getData`, which hands the
page a pasted text whole in one task (about 8 ms a MiB here, section 9),
and whatever a server or a path adds.

## 7. The answer in slices

**Core.** A login that sets `LoginOptions::clipboard_in_slices` gets a
session whose clipboard channel has an outbox (`client/channel.rs`,
`Outbox`). A clipboard message past one slice waits there instead of being
sent, and so does every message of the channel made while one waits,
whatever its size: a static channel's message is its chunks in order
(MS-RDPBCGR 3.1.5.2.1), so nothing else of that channel may come among
them. `RdpSession::send_clipboard_slice` sends the next slice, and
`clipboard_slices_waiting` says how many are left. A slice is at most 40
chunks of one message, 64,000 bytes of it (`CLIPBOARD_SLICE_BYTES`): framed,
40 chunks are 64,920 bytes, one send of at most a TPKT frame's 65,535, which
in the browser is one WebSocket message. The chunks are cut a slice at a
time by the one writer of the CHANNEL_PDU_HEADER (`chunks_of`), so a
message waiting is held once and never as a second copy in chunks. What
crosses is what crosses without the option, chunk for chunk
(`tests/cliprdr_slices.rs`, and the outbox's property in `channel.rs`).

Three things follow from the queue.

- **A frontend waiting in `recv_event` has to hear of it.** The read that
  takes the server's request makes no event, so the session would wait for
  the server with the slices unsent, and the server for the slices. Core
  says `ClipboardEvent::SlicesWaiting` when a message starts to wait with
  none waiting before it, which ends that `recv_event`.
- **An offer is not overtaken by the keys after it.** The page sends the
  paste chord's keys straight after an offer. A Format List waiting behind
  an earlier message's slices would reach the server after them, and the
  remote desktop would paste what it had before. So the four offers (a
  text, an image, files, a clear) first send what is waiting, whole and at
  once, and then their list. It costs a pause only where a paste follows
  another whose answer is still leaving.
- **Input and the other channels go between slices.** A key pressed while
  a megabyte leaves is sent at once.

A frontend that does not set the option gets every message whole as it is
made, as before: the live harness, and every test that does not ask.

**The wasm.** The session loop (`session.rs`) sets the option for every
login of a session that shares the clipboard, and owes the slices: while
any wait it holds one breath (`SessionHost::breath`) beside its two arms,
the input and the read, and sends one slice each time the breath comes. A
breath is a turn of the page's event loop (`timer::next_task`): a message
posted through a `MessageChannel`, which queues a task at once (HTML
9.4.1). Not a settled promise, which yields only to other microtasks and
lets no socket message, timer or key in. Not `setTimeout(0)`, which is
clamped to 4 ms once nested (HTML 8.6) and which a browser slows to one a
second or less in a hidden tab, where files the remote desktop pulls would
crawl. One slice a breath, with no clock: a slice costs under a
millisecond to frame and encrypt here, and a megabyte is 17 of them.

## 8. A cheaper offer

Section 4's first two thirds, in the order they were found.

- **Core's encoder** (`cliprdr/text.rs`). The text was made CF_UNICODETEXT
  by an iterator of bytes over an iterator of units over an iterator of
  characters. It is now counted off its UTF-8 bytes in one pass
  (`wire_unit_count`: the bytes that begin a character, the four-byte leads
  once more, and an LF whose byte before is not a CR), and written into a
  buffer of that size a run of plain ASCII at a time, in a loop the
  compiler makes many bytes an instruction of (`widen`). The offer counts
  once, where it counted twice. The rule as first written is kept in the
  tests, and a property holds the count and the encoder to it unit for unit
  for any text.
- **The text measured without being copied** (`clipboardOfferSize`,
  `input.mjs`). The page measured a text by handing it to the wasm, which
  copied it in, and then handed it over again to be offered. The page had a
  lower bound on core's size already, `2 x (length + 1)`. An upper bound is
  as cheap, `2 x (length + its LFs + 1)`, since an LF made CR-LF is the
  only thing that adds to a text. A text within the upper bound fits and is
  not measured. Only one between the two is, within the cap but for its
  line breaks.
- **Loops that run once.** A loop of JavaScript over a megabyte, run once
  a paste, runs in the browser's unoptimised tier for much of it. Two were
  in the paste's task. wasm-bindgen's glue copies a `String` argument into
  the wasm a byte at a time while it is ASCII: 14.5 ms for the megabyte's
  text. The page's own count of the text's characters, for the clipboard's
  record, walked it a character at a time: 15 ms in a fresh process. The
  first is now the browser's own `TextEncoder` and one copy
  (`input::string_of`, the wasm's `share_clipboard_text` taking the page's
  string as it is), the second the regular expression engine counting
  surrogate pairs (`characters`). Each is held to what it replaced: the
  first in a browser (`tests/text_browser.rs`), the second by the walk for
  any text.

## 9. After

Section 5's three, 2026-11-23, the same day and machines.

| | before | after |
|---|---|---|
| core, the offer at the cap | 9.99 ms | 1.98 ms |
| core, the answer at the cap (not in slices) | 350 µs | 358 µs |
| the answer's framing and encryption | 710 µs | 713 µs |

The page, live, a paste at the cap (the tone ten seconds, the paste two
seconds in):

| Server | CPU | main thread held, before | after | the tone, before | after |
|---|---|---|---|---|---|
| GNOME Remote Desktop 51.0 (ASCII) | as it is | 77 ms | 35 to 37 ms | whole | whole |
| GNOME Remote Desktop 51.0 (ASCII) | 4 times slower | 176 ms | 66 to 68 ms | a gap of 201 ms | whole |
| Windows 11 | as it is | 68 ms | 42 ms | whole | whole |
| Windows 11 | 4 times slower | 154 ms | 74 ms | a gap of 105 ms | whole |

The check passes at full speed on both. At a quarter of the speed the tone
is whole and the one task is still over the check's 50 ms: whether that
run is held to 50 ms or to the suite's 100 ms for a key to its picture is
the maintainer's to say.

Where the megabyte's one task goes now, by moments on the page's clock
(GNOME Remote Desktop, full speed, milliseconds from the paste event):
the browser's `getData` to 8; the page's own code to 12; the text into the
wasm to 18; the wasm's offer, the keys and the page's hearing of it to 35.
The last is 17 ms on a session's first paste and 8.5 ms on every later one
(four pastes in one session: 17.3, 8.4, 8.4, 8.7): WebAssembly code runs
in the browser's baseline tier until it has been compiled again, and a
loop entered once does not leave that tier before it ends.

## 10. What a larger paste costs, measured

A throwaway build of sections 7 and 8 with the limit at 32 MiB, the same
check, GNOME Remote Desktop 51.0, ASCII, 2026-11-23:

| Paste | CPU | main thread held | of it in `getData` | the tone | crossed in |
|---|---|---|---|---|---|
| 2 MiB | as it is | 62 ms | 16 ms | whole | 0.15 s |
| 2 MiB | 4 times slower | 116 ms | 19 ms | a gap of 136 ms | 0.25 s |
| 8 MiB | as it is | 173 ms | 59 ms | a gap of 159 ms | 0.43 s |
| 8 MiB | 4 times slower | 443 ms | 74 ms | a gap of 503 ms | 0.89 s |
| 32 MiB | as it is | 521 ms | 166 ms | a gap of 565 ms | 1.51 s |
| 32 MiB | 4 times slower | 1,698 ms | 243 ms | a gap of 1,908 ms | 2.71 s, and the guest got nothing |

Two things follow.

**The offer's one task is what is left.** The answer is in slices, so what
holds the thread is the paste event's task: the browser's `getData` and,
after it, the text into the wasm, its count and its encoding. The second
part is what plan 3, the offer in pieces, spreads over tasks. With it the
task would be `getData` and a first piece: under 20 ms at 2 MiB, about 60
to 75 ms at 8 MiB, and 166 to 243 ms at 32 MiB, where the sound still
drops for a moment for as long as the text is taken from the paste event
(section 11 measures the other way to take it). Without it 2 MiB holds on this
computer and drops on one a quarter as fast, and 8 MiB drops on this one.

**A paste that takes long to cross can arrive as nothing.** The page sends
the paste chord's keys straight after its offer. GNOME Remote Desktop asks
for an offered text as its list arrives, and the application pasted into
then waits for the whole of it. At 32 MiB on the slowed computer the answer
took 2.7 s to leave, and the guest's browser pasted an empty text: its
patience ran out first. The same would happen over a slow path, where
32 MiB takes far longer to cross than to prepare. A second paste, once the
text has crossed, pastes it. Holding the V until the answer has left, for
a server that asked for it at once, is what would make the first one
right. Not built, and not measured on a Windows server, which asks only
when an application pastes.

## 11. The browser's own hand-over, and the ways round it

What section 10 leaves at 32 MiB is one call the page cannot cut into
pieces: `getData`, by which the paste event hands the text over, the whole
of it, before it returns. A spike of 2026-11-23 measured that call beside
the other ways a page has to the same text: a page of its own on
localhost, headless Chrome 159, the clipboard permission granted, an ASCII
text of each size put on the clipboard, three runs of each, the longest
stretch the main thread ran no task while each way read it. Nothing of
remo was in it.

| Text on the wire | CPU | `getData` in a paste event | `navigator.clipboard.readText()` | `clipboard.read()`, its Blob read in a worker | the text posted to a worker |
|---|---|---|---|---|---|
| 2 MiB | as it is | 7 to 14 ms | 2 to 4 ms | 2 to 6 ms | 1 to 6 ms |
| 8 MiB | as it is | 28 to 51 ms | 8 ms | 7 ms | 2 to 6 ms |
| 32 MiB | as it is | 121 to 153 ms | 36 ms | 31 ms | 10 ms |
| 2 MiB | 4 times slower | 20 ms | 8 ms | 7 to 11 ms | 3 to 11 ms |
| 8 MiB | 4 times slower | 52 to 78 ms | 32 ms | 28 ms | 10 ms |
| 32 MiB | 4 times slower | 216 to 258 ms | 131 ms | 109 ms | 42 ms |

So, against the 150 ms of sound the page keeps scheduled:

- **To 8 MiB the paste event is enough.** `getData` and the text's copy to
  a worker are 88 ms together on the slowed computer, where the offer's
  count, digest and encoding done in the paste event's task were 443. The
  rest has to leave that task: in pieces (plan 3) or in a worker.
- **At 32 MiB the paste event is at the bound by itself**, 121 to 153 ms
  here and past it on a slower computer. The asynchronous read holds the
  thread a quarter as long, 31 to 36 ms, and 109 to 131 ms slowed, and its
  Blob goes to a worker with no copy on the main thread. It needs the
  permission to read the clipboard, which the page has only where Sync
  automatically was allowed; without it the page has the paste event alone.
- **Nothing here is of a real desktop's clipboard**: headless Chrome keeps
  a clipboard of its own, in its own process. A system clipboard that
  fetches the text from another application as it is read may hold
  `getData` for longer. Not measured, nor is Chrome on Windows or a Mac.

The other way round is to take the sound off the thread a paste holds: the
session's socket, TLS and core in a worker, and the sound played from an
AudioWorklet that worker feeds. Then no task of the page's, a paste's, a
pane's layout or a collection of garbage, is heard, at any size. It is a
change to where the whole session runs, and a design of its own.

Its one premise was measured the same day, in a page of its own again: a
worker makes a tone 20 ms a block at the pace sound arrives, and hands
each block both to the page's thread, which schedules it as the page does
now (150 ms ahead, `audioSlot`'s rule), and straight to an AudioWorklet
through a port, which plays once it has 150 ms in hand; then the page's
thread is held in one task.

| The page's thread held for | silence, scheduled from the page's thread | silence, fed from the worker to the worklet |
|---|---|---|
| 100 ms | none | none |
| 200 ms | 184 ms | none |
| 500 ms | 493 ms | none |
| 1700 ms | 1688 ms | none |

The same with the page's thread four times slower. What it does not say:
the worker here does nothing but make the tone. In a session the worker
would run core, so a task of core's that holds *it* is heard instead: an
offer counted, digested and encoded in one go is such a task, and a screen
of tiles decoded is another. The offer in pieces (plan 3) is needed there
as here, and so is the V held until the answer has left, which is no
matter of threads.

## 12. The offer in pieces

Decided 2026-11-23, the maintainer's word on sections 10 and 11: to 8 MiB
a paste should not be heard, and past it some loss is expected.

What section 10 left in the paste event's task, beside the browser's own
`getData`, was the text made UTF-8 and copied into the wasm, counted, and
written as CF_UNICODETEXT. All of it now runs after that task has ended, a
piece of the text in a task of its own.

**Core** (`cliprdr/text.rs`, `ClipboardTextPieces`). An offer's text is
taken as pieces: any cut of it at characters' boundaries. Each piece is
counted and written as it comes, with what the rule needs carried from the
piece before, whether its last byte was a CR, since an LF that follows one
brings no CR of its own, and whether a U+0000 has ended the text. The
pieces make what the text whole makes, byte for byte, which a property
holds for any text and any cut. `RdpSession::share_clipboard_pieces`
offers them; `share_clipboard_text` is the same path with one piece, so
there is one encoder and one count, and the bench measures both. A text
past its cap is counted to its end, for the refusal's size, and no longer
kept.

The echo rule compared an offer with the text last delivered by the
SHA-256 of its normal form, made of the text whole. An offer in pieces has
no text whole, and a digest kept up as the pieces come would be a pass over
every offer where most are compared with nothing. So what was delivered is
kept as its digest and its normal form's length, an offer's length is
counted as its pieces come, and its digest is made, read back off the
units kept, only for an offer of the delivered text's length: for an echo,
and for nothing else in practice.

**The wasm** (`paste.rs`). A text of a slice or more on the wire, 32,000
UTF-16 units, is not taken in the call. Its offer is made by a task of its
own: a turn of the event loop (`timer::next_task`), then 128 Ki units of
the page's string (`String.prototype.slice`, which copies nothing) encoded
by the browser's `TextEncoder` and handed to core's pieces, and so on to
the text's end, when the offer is queued. A piece never ends between the
halves of a surrogate pair, each of which alone would be U+FFFD. A newer
offer of any kind gives up a text still being read. A smaller text is
queued whole in the call, as before. `share_clipboard_text` answers which,
since the page's keys can no longer follow the call (section 13).

After, a megabyte pasted under the tone, 2026-11-23 (section 9's "after"
is this table's "before"):

| Server | CPU | the paste event's task, before | after | of it the browser's `getData` |
|---|---|---|---|---|
| GNOME Remote Desktop 51.0 (ASCII) | as it is | 34.9 ms | 12.6 ms | 8.1 ms |
| GNOME Remote Desktop 51.0 (ASCII) | 4 times slower | 61.5 to 62.0 ms | 18.8 ms | 10.4 ms |
| Windows 11 | as it is | 42.4 ms | 15.2 ms | 11.1 ms |

No task of 50 ms or more in any of them, where the slowed run had one of
66 to 68 ms. The tone whole and the text arrived whole in each. The larger
sizes are measured with the setting (section 14).

## 13. The paste follows the text

Section 10's second finding: the page sent the paste chord's keys straight
after its offer, GNOME Remote Desktop asked for the text as the list
arrived, and the keys reached the application before the text had crossed.
An application waits for a paste's data only so long: at 2.7 s the guest's
browser pasted nothing. With the offer made a piece a task the keys could
not follow the call at all, the offer not being on the queue yet.

So for a text the wasm takes in pieces the page holds the chord's keys
(`pasteHold`, which held them for the paste event already) and lets them
go by what the wasm says of the offer (`pasteHold`'s `clipboard`, fed
every clipboard report):

- **Not sent** (already there, not shared, not ready, no channel): the
  keys go, as after any offer that was not. Too large by core's measure,
  which only a text within the page's bounds but for its line ends can be:
  V is kept back, as for the page's own refusal.
- **Sent**: they wait for the server's answer to the list
  (`offer-answered`), and then `PASTE_ASKED_MS`, 150 ms, for the server to
  ask for the text.
- **Asked for** (`leaving`, the answer waiting in slices): they wait until
  the last slice has gone (`left`). The keys and the text cross in one
  stream, so keys sent after the last slice arrive after the text, however
  slow the path and however long the slices wait in the socket.
- **Not asked for within the wait**: they go. A Windows server asks only
  when an application pastes, which is at these keys.

`leaving` and `left` are the session loop's, said off the session's count
of slices waiting whichever arm of the loop changed it, a request read, a
slice sent, or an offer that sent an older message's slices ahead of its
list; a `left` with no request of the text before it is that older
message's and holds nothing. Each wait is bounded by `PASTE_LEFT_MS`,
10 s, past which the keys go whatever has come, as they do past an image's
decode. A text within a slice is queued whole in the call and its keys
follow at once, as before: its answer is one send.

The wait for the request, measured on the lab, the time from the list
sent to the request read, by the page's log: GNOME Remote Desktop 51.0
6 ms, 46.3 5 ms, so 150 ms is some 25 times what it takes there; a request
lost on the way and sent again would come after it, and the paste would
then race the text as every paste did before. Windows 11 asked 159 ms
after the list, at the keys, and the megabyte arrived whole 0.3 s after
the paste, where it took 0.14 s before: the wait is what a large paste to
a Windows server costs.

What it costs the person: after the paste chord nothing appears on the
remote desktop until the text has crossed, where before the remote
desktop pasted at once and, past a second or two of crossing, pasted
nothing. Keys typed meanwhile wait behind the chord, in order.

## 14. The setting, and what each size costs

The maintainer's ask of 2026-11-23: let the person decide, under
Clipboard, with 2 MiB unless chosen and up to 32 MiB.

**Core.** `LoginOptions::clipboard_text_limit`, in bytes on the wire:
`DEFAULT_CLIPBOARD_TEXT_BYTES`, 2 MiB, unless the login says otherwise,
held to `MAX_CLIPBOARD_TEXT_BYTES`, 32 MiB, which is the image's cap and
what section 2 measured the servers taking. Kept by a redirected login,
and changed mid-session by `RdpSession::set_clipboard_text_limit`, since no
PDU carries it: the next offer and the next remote text, an answer already
asked for included, are held to the new one. The channel's reassembly took
a text-sized message at all times; with a limit of up to 32 MiB it takes
one only while a text's answer is in flight or owed, and a chain nothing
asked for is still dropped at its first chunk past a megabyte, so the
setting does not let a server have 32 MiB buffered by announcing it.

**The wasm.** `connect()`'s `clipboardTextLimit`, optional, a whole number
of bytes from 1 to the ceiling, and `RdpController.set_clipboard_text_limit`,
which throws for any other. The controller keeps the limit for the texts it
takes in pieces, so one past it is counted to its end and not kept.

**The page.** `clipboardLimit` in the connection's entry, in MiB: 2, 8 or
32 (`CLIPBOARD_LIMITS`), anything else 2, so an entry from before the
setting has the default. Largest text is a row of the Sharing box, a
segmented choice of the three, in the card window's Clipboard while Share
clipboard is on and in the session window's, where a choice goes to core
at once and is stored in the connection, as the direction and the mode
are. Statistics' Clipboard says it. The Sharing ? says what it is, that a
large text takes a moment to cross and the paste waits for it, and that
more than 8 MiB at once can interrupt the sound.

**What was left of the page's own in the paste's task.** With the offer in
pieces, the first measurement at 8 MiB still had 20 ms of the page's own
code beside `getData`, 36 ms on the slowed computer, and the tone there
had a gap of 119 ms: the page counted the text's line breaks for its upper
bound (6 ms by the profile) and its characters for the record of what was
offered (7 ms, the regular expression over a string the browser hands over
as two bytes a unit). Neither is needed for a text the wasm takes in
pieces: core measures it as the pieces come and the page hears a refusal,
and the record takes the size from the offer's own report, in bytes, which
is also what the setting is counted in. A large text a newer offer
replaced before its pieces were in is said by the wasm as an offer not
sent (`given-up`), ahead of the newer one, so the page's record of its
offers stays in step.

After, 2026-11-23, GNOME Remote Desktop 51.0, ASCII, the tone ten seconds
and the paste two seconds in; section 10's table is the same runs before
sections 12 to 14:

| Paste | CPU | the paste event's task, before | after | of it `getData` | the tone, before | after | arrived, before | after |
|---|---|---|---|---|---|---|---|---|
| 2 MiB | as it is | 62 ms | 12.3 ms | 9.8 ms | whole | whole | 0.15 s | 0.12 s |
| 2 MiB | 4 times slower | 116 ms | 24.7 ms | 20 ms | a gap of 136 ms | whole | 0.25 s | 0.19 s |
| 8 MiB | as it is | 173 ms | 61.2 ms | 58 ms | a gap of 159 ms | whole | 0.43 s | 0.40 s |
| 8 MiB | 4 times slower | 443 ms | 81.5 ms | 74.2 ms | a gap of 503 ms | whole | 0.89 s | 0.75 s |
| 32 MiB | as it is | 521 ms | 169.3 ms | 166.9 ms | a gap of 565 ms | a gap of 159 ms | 1.51 s | 1.33 s |
| 32 MiB | 4 times slower | 1,698 ms | 245.6 ms | 238.5 ms | a gap of 1,908 ms | gaps of 245, 101 and 112 ms | nothing | 2.78 s, whole |

Windows 11, the same day: 2 MiB 20.8 ms, 18.7 of it `getData`, the tone
whole, there 0.36 s after the paste; 8 MiB 70.4 ms (67.4), whole, 0.71 s;
8 MiB four times slower 87.9 ms (81.2), whole, 1.78 s.

So to 8 MiB the tone is whole on a computer a quarter as fast, and what
the paste event's task holds is the browser's hand-over and 3 to 7 ms. At
32 MiB the hand-over alone is past what the sound has buffered, and the
tone drops for as long (section 11 says what would take that away); on
the slowed computer two more gaps follow it, not looked into, and the
text now arrives whole where it arrived as nothing.

The check also holds the setting itself in a session: the session window
shows the size Connect was given, and another chosen there reaches core
(8 MiB to 2 MiB on the lab: the control, Statistics and the wasm's own
line agree).

The check's 50 ms for a task is the length from which a browser calls a
task long, and from about 6 MiB the browser's `getData` passes it by
itself. A larger paste is run with the budget it is to be held to
(`--task-budget-ms`); what is held at every size is the tone and the text.

Core's bench pastes a megabyte whatever the limit, so its numbers go on
(`paste_text/offer_1m` and `answer_1m`, named `at_the_cap` until this):
1.68 ms the offer, 349 us the answer.

Not measured: a text coming here from the remote desktop, at any size
past the megabyte it always could be. It is decoded, cleaned and handed to
the page in one task, as it always was, and an 8 MiB copy on the remote
desktop is likely to be heard here the way an 8 MiB paste was.

## 15. What a guest adds itself

On the lab's GNOME Remote Desktop 46.3 (Ubuntu 24.04) the check fails with
the tone no longer the tone: 64 % of what sounded at 440 Hz with 256 KiB
pasted, 25 % with a megabyte, where 2 KiB leaves it whole. The page's
blocks have no gap and its main thread no long task, and the same megabyte
with the page as it was before section 12 gives the same, 21 %. What the
page plays is what the server sent, so the sound is broken where it is
made or sent: in the guest, while its browser takes a megabyte into a text
field, or in the server's handling of it. Which of the two was not looked
into, and nothing in this client changes it. GNOME Remote Desktop 51.0 on
Fedora 45 does not do it.

It matters for what set this work off. The maintainer's sound stuttered
at a paste of under a megabyte into a terminal on the remote desktop, and
that session was not measured: the page's Statistics, Sound, Ran dry
counts the gaps the page itself makes, and stays where it is through a
stutter that comes with the sound. This document's changes take away the
first kind. The second is the remote desktop's own.
