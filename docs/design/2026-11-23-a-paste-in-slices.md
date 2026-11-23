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
with no cancel (gnome-remote-desktop fetches an offered text at once). And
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
| gnome-remote-desktop 51.0, Fedora 45 | 0.13, 0.19, 0.60, 2.21 | 0.78, 0.70, 0.81, 2.14 |
| gnome-remote-desktop 46.3, Ubuntu 24.04 | 0.15, 0.22, 0.60, 2.21 | 0.71, 0.73, 0.79, 2.14 |
| Windows Server 2025 | 0.14, 0.24, 0.69, 2.61 | 0.71, 0.73, 1.30, 3.46 |
| Windows 11 | 0.16, 0.22, 0.73, 2.62 | 0.72, 0.73, 1.48, 4.95 |

xrdp was not measured: its guest answered on neither ssh nor RDP that day.
The lab's network adds nothing, so these are the page's and the servers' own
times.

The wasm's memory after each paste to the remote desktop, in MiB (it never
shrinks, so each is the most so far):

| Server | at the start | after 2 MiB | after 8 MiB | after 32 MiB |
|---|---|---|---|---|
| gnome-remote-desktop 51.0 | 25.7 | 25.7 | 49.8 | 145.8 |
| Windows Server 2025 | 14.8 | 20.9 | 43.1 | 139.1 |
| Windows 11 | 14.6 | 18.6 | 42.8 | 138.8 |

About three times the text's size on the wire: the text is held encoded,
copied into its response, cut into chunks that are the response again, and
framed and encrypted a send at a time. On one of the gnome-remote-desktop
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
17 websocket messages. On ring's native assembly here, where the browser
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
| gnome-remote-desktop 51.0 (ASCII) | as it is | 77 ms | whole |
| gnome-remote-desktop 51.0 (ASCII) | 4 times slower | 176 ms | a gap of 201 ms |
| Windows 11 | as it is | 68 ms | whole |
| Windows 11 | 4 times slower | 154 ms | a gap of 105 ms |

So the check sees the fault as the page stands: it fails on the task's
length at full speed, and on the tone as well at a quarter of the speed.

## 6. The plan

In this order, each measured by section 5's three before the next.

1. **The answer leaves in slices.** A clipboard message too large for one
   send is queued in the session and leaves a slice at a time, the frontend
   deciding when, so that the page's other work (sound, input, the picture)
   runs between slices. A static channel's message must not have another
   message of that channel among its chunks (MS-RDPBCGR 3.1.5.2.1), so
   while one is leaving every other message of the clipboard's waits behind
   it, in order. Input and the other channels go between slices: a paste no
   longer holds typing.
2. **A cheaper offer.** The text goes into the wasm once. It is measured,
   made its normal form and encoded without a pass a byte at a time and
   without a second measuring.
3. **The offer in pieces**, only if 1 and 2 leave a task over the budget at
   a size the setting allows: the page hands a large text to the wasm a
   piece a task, and core builds the offer as the pieces come.
4. **The setting**: the largest text, the connection's, under Clipboard,
   2 MiB unless chosen, 8 and 32 MiB the other choices, 32 MiB the bound a
   server's message is held to whatever is chosen.

What no step here changes: the browser's own `getData`, which hands the
page a pasted text whole in one task (about 6 ms a MiB here), and whatever
a server or a path adds.
