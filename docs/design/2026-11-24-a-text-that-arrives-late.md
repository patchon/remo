# A text that arrives late

2026-11-24. **This is a workaround for a deadline in gnome-remote-desktop,
not a rule of RDP's.** The maintainer's word, after the fault and an
experiment were shown them: "we can definitely do [the workaround], but it
must be clearly commented and documented why we are making this
workaround." So every piece of it, in core, in the wasm and here, says
that it is one, for which server, and why. If gnome-remote-desktop changes
its deadline, section 9 says what to take out.

## 1. What was found

SC-35 of `docs/audit/2026-11-16-server-compatibility.md`. While looking for
something else (a paste of 2.5 MB and the sound), the same paste was run
with the upload held to 10 Mbit/s, where the text, 5.2 MB as
CF_UNICODETEXT, takes 4.2 s to cross:

- nothing was pasted;
- the browser sent the whole text twice;
- gnome-remote-desktop logged `[RDP.CLIPRDR] Possible protocol violation:
  Client did not send format data response (Timeout reached)`.

At 20 Mbit/s, 2.1 s, the paste was whole. So a text of 2.5 MB cannot be
pasted over an uplink of 10 Mbit/s, and one of 8 MiB, which Largest text
offers, needs 33 Mbit/s.

## 2. Why: the server waits four seconds

Read in gnome-remote-desktop 51.0, `src/grd-clipboard-rdp.c` (the line
numbers are that version's):

- `#define MAX_WAIT_TIME_MS 4000` (31).
- `send_mime_type_content_request` (649) sends the Format Data Request
  (MS-RDPECLIP 2.2.5.1), makes it the one `current_client_request`, and
  sets a timer of `MAX_WAIT_TIME_MS` on `abort_current_client_request`
  (700).
- That timer (625) forgets the request, logs the line above and tells
  whoever asked that there is no content.
- `cliprdr_client_format_data_response` (2150) is called by FreeRDP once
  the answer's last chunk has come: a channel message is handed on whole,
  so the server sees nothing of an answer that is still arriving. With no
  `current_client_request` the answer is dropped without a word (2156).
- An answer in time is kept (`format_data_cache`, 2059) until the client's
  next Format List, and whoever asks again is served from it (722) with
  nothing asked of the client.

And who asks: the desktop reads an offered text as soon as it is offered
(the request comes 5 to 6 ms behind our Format List, section 13 of
`2026-11-23-a-paste-in-slices.md`), and the application pasted into asks
when the keys reach it.

So with an upload over 4 s: the first request dies at 4 s; the text lands
after it and is dropped; the keys, which the page holds until the text has
left, arrive behind it; the application asks; the server sends a second
request; the browser uploads the text again; that dies at 4 s too.

**MS-RDPECLIP sets no deadline for a Format Data Response**, and a client
has no way to ask for more time, nor to say that an answer is under way.
The four seconds are gnome-remote-desktop's own number. The proper fix is
theirs: to wait while the answer is arriving, or longer. It has not been
reported to them (nothing public goes out without the maintainer's word).

## 3. What a client can do

Nothing makes the text cross faster: the channel has no compression a
FreeRDP server takes from a client, and CF_UNICODETEXT is the one text
format every server reads the same way.

But two things in how the answer is taken leave room:

1. **An answer names no request.** MS-RDPECLIP 2.2.5.2 has no request id,
   and gnome-remote-desktop takes the next answer that completes as the
   answer to whichever request is current then.
2. **A channel message completes at its last chunk** (MS-RDPBCGR
   3.1.5.2.1), and the chunks before it wait in the server's reassembly
   for as long as it takes.

So if every chunk of the answer but the last is already at the server when
the application's request is made, the last chunk, 1,600 bytes at most,
completes the answer to *that* request within a round trip, whatever the
upload took.

## 4. The experiment

2026-11-24, testhost's gnome-remote-desktop 51.0, the test account, a tone
playing, 2,499,973 characters pasted into `cat` in a terminal, the upload
held by `tools/netem_relay.py --kbit`. A throwaway change to core kept
back the last chunk of a Format Data Response past one slice, said the
slices had left so that the page sent its keys, and sent the last chunk
when the server's next Format Data Request came, giving that request no
answer of its own. Reverted the same day.

| Upload | The text takes | The server's timeout logged | Pasted | Browser to server |
|---|---|---|---|---|
| 10 Mbit/s | 4.2 s | yes | 2,499,973 of 2,499,973 bytes | 5,391,696 bytes |
| 2 Mbit/s | 21 s | yes | 2,499,973 of 2,499,973 bytes | 5,461,562 bytes |

Whole, sent once, the sound with no gap. Before, at 10 Mbit/s: nothing,
sent twice.

## 5. The workaround

Three rules, the first two core's and the third the browser's.

**Core keeps a text's answer's last chunk back for a frontend that asks**
(`LoginOptions::clipboard_end_held`, off by default, kept by `follow()`,
meaning something only with `clipboard_in_slices`; the wasm's session loop
sets it with the slices, the live harness does not). Of a Format Data
Response carrying CF_UNICODETEXT that leaves in slices, `send_clipboard_slice`
sends every chunk but the last, `clipboard_slices_waiting` then counts
nothing, and `RdpSession::clipboard_end_held` says that the end is held
and when the request it answers was read, on the session's clock. The end
leaves by `RdpSession::send_clipboard_end`, the frontend's word, or by
core's own when the channel has anything else to send, which goes behind
it: a channel's messages may not share their chunks (MS-RDPBCGR
3.1.5.2.1), and an offer sends what waits first as it did. A text's
answer was the first built; an image's followed the same day (section 10),
and with it the rule's one condition, the format.

**A request for the text that comes while its answer is under way gets no
answer of its own**: the one under way is its answer, and a held end goes
at once. This is the stated departure from MS-RDPECLIP, which has one
response a request: a server that asks again before it has its answer has
stopped waiting for the first request, as gnome-remote-desktop has after
its four seconds, and answering both would upload the text twice, the
second time for nothing, holding everything else the browser sends behind
it for as long again. Section 7 says what was looked at for a server that
would send two requests and wait for both.

**The browser lets the end go by when the text has arrived**
(`remo-wasm/src/late.rs`, the session loop). `WebSocket.send` takes every
slice within a fraction of a second, so "sent" says nothing of where the
text is; the proxy's echo does (`PING: `, answered in order with what the
proxy relays, `2026-11-17-a-round-trip-of-our-own.md`): the answer to a
ping sent behind the text's last slice says the text has reached the
proxy, which in a deployment stands beside the server.

- The body gone, the loop pings, and at that ping's answer reads the
  answer's age: the time since its request was read.
- **In time**, the age and one more round trip to the proxy under
  `GNOME_REMOTE_DESKTOP_WAIT` (4 s): the end goes at once. The server
  still waits for the first request, and everything is as it was before
  this workaround but for that one round trip. The round trip is the
  path's, as it was known when the text left: the answer that says the text
  has arrived came through the upload's own backlog, and its round trip is
  the upload's time (the first build added it, and at 12 Mbit/s took a text
  3.4 s old for late).
- **Late**: the end stays. The page is told the text has left, so it lets
  the paste chord's keys go; the loop pings again behind them, and
  `END_SETTLE` (150 ms) after that ping's answer the end goes, unless
  the server has asked again meanwhile, which sent it. On
  gnome-remote-desktop the keys reach an application whose request is a
  new one, the first having died, and the end completes its answer. On a
  server that still waits for the first request the end is 150 ms and two
  round trips late, and nothing else changes.
- A session whose proxy has answered no ping yet has no echo to go by, and
  its end goes at once, as before.

The decision is a pure function (`late::is_late`) and the loop's states
are few (`late::End`): arriving, settling, last call. When the text is
found late the loop writes one line at `info`, which Logs shows: how long
the text took, and that its last part follows the paste's keys.

## 6. What it costs

- One round trip to the proxy on every pasted text past one slice (64,000
  bytes on the wire), on every server: under a millisecond on a LAN, tens
  of milliseconds over the internet, after an upload that took longer.
- 150 ms and two round trips more on a server that waits longer than four
  seconds, for a text that took four seconds or more to cross.

## 7. What it leaves, and other servers

- **A text that takes almost exactly four seconds** may still be lost: the
  age is measured at the browser, and the server's timer, the path's
  jitter and the application's own speed decide within some tens of
  milliseconds.
- **A text offered with no paste behind it**, and **images**, were left
  out of the first build and are covered since the same day: sections 11
  and 10.
- **An image asked for under another format than the first time**: the
  held end goes to no one and the request is answered whole, as before the
  workaround (section 10). gnome-remote-desktop asks for the PNG both
  times.
- **A deployment whose proxy is far from the server**: the echo says the
  proxy has the text, and the age is short by that leg.
- **A server that sends a second request while it still waits for the
  first, and waits for both answers.** None is known: gnome-remote-desktop
  keeps one request current and queues the rest (its source), and with a
  late text on Windows 11, where the end waited the settle for a request
  that did not come, the paste was whole (section 8).
- **A slow upload on Windows and on xrdp** is not this fault and is not
  mended by this: SC-36 and SC-37, section 8.
- **A small answer straight behind the end** would be read by
  gnome-remote-desktop in place of it: its callback keeps one answer until
  its main loop takes it (2162). Core sends none there: a request for the
  text is the end's, and nothing else the channel sends is a Format Data
  Response but for a request for a format the offer does not list, which
  no server here makes.

## 8. Checked

2026-11-24, the build with the workaround.

**testhost's gnome-remote-desktop 51.0**, the test account, a tone playing,
2,499,973 characters (5.2 MB on the wire) pasted into `cat` in a terminal,
the upload held between the browser and the proxy
(`tools/netem_relay.py`, in front of a proxy of the tree):

| Upload | The page read | The server's timeout | Pasted | Browser to server |
|---|---|---|---|---|
| no cap | in time | not logged | 2,499,973 bytes | 5,379,442 bytes |
| 12 Mbit/s | in time | not logged | 2,499,973 bytes | 5,393,154 bytes |
| 10.4 Mbit/s | in time | not logged | 2,499,973 bytes | 5,391,578 bytes |
| 10 Mbit/s | late, 4,135 ms | logged | 2,499,973 bytes | 5,391,526 bytes |
| 2 Mbit/s | late, 20,661 ms | logged | 2,499,973 bytes | 5,457,280 bytes |

Whole and sent once at every speed. Late, Logs carried the loop's line and
core's, that the server asked again before it had its answer.

And with a path of its own in the relay, 40 ms each way with 8 ms of
jitter, so that the round trip the decision adds is not nothing: at
10 Mbit/s late (4,172 ms), the server's timeout logged, and at
11.5 Mbit/s in time, none logged; both whole, 2,499,973 bytes, and sent
once (5,406,703 and 5,406,722 bytes).

**The lab, `live.py sound --paste-bytes`** (the stage's `sound-paste`
scene, the guest's own word of what it pasted, by length and CRC-32).
`--up-kbit 10000` is the slow upload, 5,200,000 bytes taking over 4 s.

| Guest | Upload | Workaround | Paste | Crossed in | The tone |
|---|---|---|---|---|---|
| Fedora 45, gnome-remote-desktop 51.0 | no cap | on | whole | 0.25 s | whole |
| Fedora 45, gnome-remote-desktop 51.0 | 10 Mbit/s | on | whole, found late | 4.48 s | whole |
| Windows 11 | no cap (4 MB) | on | whole | 0.47 s | whole |
| Windows 11 | 10 Mbit/s | on | whole, found late | 4.74 s | 6.3 s of 10, gaps of 2.4 and 1.1 s |
| Windows 11 | 10 Mbit/s | off | whole | 4.58 s | 6.5 s of 10, gaps of 1.8 and 1.6 s |
| Debian 13, xrdp 0.10.1 | no cap (4 MB) | on | whole | 0.46 s | whole |
| Debian 13, xrdp 0.10.1 | 10 Mbit/s | on | nothing | (1.28 s) | 9.2 s of 10, seven gaps over 100 ms |
| Debian 13, xrdp 0.10.1 | 10 Mbit/s | off | nothing | (1.28 s) | 9.1 s of 10, seven gaps over 100 ms |

"Off" is the same tree with the wasm not asking core for the held end,
built for the comparison and put back. So:

- On gnome-remote-desktop the late paste is whole, where before it was
  nothing.
- On Windows 11 the workaround costs what section 6 says, 0.16 s here, and
  changes nothing else. The tone breaking for seconds while a text uploads
  slowly is there without it (SC-36): what Windows paces its sound by waits
  behind the text in the one stream the browser sends.
- On xrdp a text that takes this long is pasted as nothing with and
  without it (SC-37): the guest's paste gave up after 1.28 s, long before
  the text had crossed. The workaround neither mends nor worsens it.

Not checked: a browser on another computer over a real slow path (the
relay is a delay line on loopback); Windows Server; a text within tens of
milliseconds of four seconds, beyond the one run at 10.4 Mbit/s.

## 9. When gnome-remote-desktop no longer needs it

Take out, together: `LoginOptions::clipboard_end_held` and what reads it
(`Outbox`'s held end, `RdpSession::clipboard_end_held` and
`send_clipboard_end`, the request rule in `clipboard_output`),
`remo-wasm/src/late.rs` and the loop's `End`, the handler's `Output::answer`
and `input_since_offer`, `SessionHost::ask_path`, `path_seen`,
`path_answer` and `sleep`, the probe's `answered_sent_ms`, this document's
rule in `CLAUDE.md`, and the slow-upload cases of the paste checks. What
stays is the paste in slices as section 13 of
`2026-11-23-a-paste-in-slices.md` left it, and two things found with this
work that are no part of the workaround: a large image's paste keys held
until it has left (section 10), and no ping before a connection's
handshake (section 12).

## 10. Images

The maintainer's word of 2026-11-24, the same evening: cover them. A 4K
screenshot is 2 to 10 MB as PNG, more than most texts, so a picture meets
the four seconds sooner.

What gnome-remote-desktop asks for was read off the lab's Fedora guest
(51.0): one request as the picture is offered, for `image/png` (the id this
client lists it under, 0xD011), 3 ms behind the Format List, and the paste
is served from it with nothing more asked. So a picture that takes over
four seconds dies as a text does, and the application's request at the
paste is for the same format.

- **Core marks an image's answer as it marks a text's** (`Output::answer`
  in the handler: the message, its format, and whether its request came
  early, section 11), and the `Outbox` keeps the format with the answer. A
  file list's answer is not marked: it is names and sizes, and the files
  go by ranges of their own.
- **A held end answers a request for its own format alone.** An answer
  names no request, so one taken for a request for another format would be
  read as that format: PNG bytes as a bitmap. A request for another format
  while an end is held sends the end first, as anything else the channel
  sends does, and gets its own answer whole.
- **The page holds a large image's paste keys until it has left**
  (`pasteHold`'s `pasteImage`): until now they went with the offer, and
  reached the application while the picture was still crossing, the fault
  section 13 of `2026-11-23-a-paste-in-slices.md` mended for a text. An
  image whose PNG is past one slice (`PASTE_SLICE_BYTES`, core's
  `CLIPBOARD_SLICE_BYTES`, held to it by a test) waits for what the wasm
  says of it, as a text taken in pieces does; a smaller one crosses with
  its request's answer, and its keys go with the offer as before.

## 11. Nothing pasted behind it

Section 7's second gap: a text or picture offered with no paste of the
page's behind it, as Sync automatically offers every copy made here, and
pasted later from the remote desktop's own menu, or read by a program
there. The first build let a late end go 150 ms after its second ping, to
a request long dead, and the later paste asked again and died too.

What tells the two cases apart is when the request came. **A request read
before any key or button event has gone out since the offer's Format List
is the remote desktop's own early read** (`ClipboardEndHeld::early`; the
handler counts input since the offer, `input_since_offer`):
gnome-remote-desktop's, 3 to 6 ms behind the list. No application the
person watches waits on it. A request that comes behind a key may be a
paste's, as every request of a Windows server's is.

- **Late and early: the end is kept until the server asks again**
  (`late::End::Kept`), with no ping and no timer. The page is told the
  message has left, so a paste's keys go if there are any; the request the
  paste makes, whenever and however it is made, sends the end. Anything
  else the channel sends first sends it too, to no one: a newer offer, the
  answer to the server's own copy.
- **Late and behind a key**: as section 5 has it, the end 150 ms after the
  ping behind the keys.

What this risks is a server that asks early and then waits for ever: it
would be left without its answer until the channel next sends something.
None is known. A Windows server does not ask early, and xrdp was not read.

## 12. A ping the proxy never answered

Found while section 10 was checked: of two runs of a slow picture, one
sent the end at once and pasted nothing. The watch had nothing to go by:
the proxy had answered no ping on that connection.

The proxy answers a ping only once the server's first byte has passed, and
drops one that comes sooner without a word
(`2026-11-17-a-round-trip-of-our-own.md`). The page pings on its
half-second tick from the moment a socket is open, and the probe keeps one
ping waiting at a time. So a ping sent in the some hundred milliseconds
between a redirected login's socket opening and its server's first byte
waited for ever, and no other was sent on that connection: no round trip
to the proxy for the session's life, which Typing's Automatic and the watch
for a silent connection read too. gnome-remote-desktop's remote login is
two redirects, each with that window.

`Link::ping` now sends none before the connection's handshake has run
(`Link::handshake_done`), which follows the server's first bytes. After it,
four runs of four had the proxy's answers (11 or 12 by the paste) and
pasted the picture.

## 13. Checked, sections 10 to 12

2026-11-24, the lab's `live.py images` with `--big-picture` (512 x 384 of
computed noise, a PNG of 677,134 bytes as the browser wrote it and 592,569
as the page sends it) and `--up-kbit`, the guest's own word of what it
pasted, pixel for pixel by SHA-256; and on testhost's gnome-remote-desktop
the text of section 8.

| Guest | What | Upload | Result |
|---|---|---|---|
| Fedora 45, gnome-remote-desktop 51.0 | the large picture | no cap | pasted, 0.09 s |
| Fedora 45, gnome-remote-desktop 51.0 | the large picture | 1 Mbit/s | pasted, found late at 4.8 s and kept for the paste: 4 runs of 4, after section 12 |
| Fedora 45, gnome-remote-desktop 51.0 | the small picture | no cap | pasted |
| Fedora 45, gnome-remote-desktop 51.0 | a text of 5.2 MB | no cap, 10 Mbit/s | whole, 0.26 s and 4.52 s, the tone whole |
| Windows 11 | the large picture | no cap, 1 Mbit/s | pasted both |
| Windows 11 | a text of 4 MB | 8 Mbit/s | whole, 4.56 s (the tone as SC-36 has it) |
| Debian 13, xrdp 0.10.1 | both pictures | no cap | as before: sent, and the guest pastes no BMP (SC-29) |
| testhost, gnome-remote-desktop 51.0 | a text of 2.5 MB offered by Sync automatically, no key | 10 Mbit/s | found late at 4,135 ms and kept; read whole, 2,499,973 bytes, by `wl-paste` there 8 s later; sent once, 5,208,290 bytes |

Not checked: a picture asked for under two formats (no guest here does);
a picture's paste from the remote desktop's own menu; an early request on
a server other than gnome-remote-desktop.
