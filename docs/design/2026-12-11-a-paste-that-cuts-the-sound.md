# A paste that cuts the sound

Decided 2026-12-11, the maintainer's ask after the sound cut out hard each
time they pasted about 100 lines of logs into a terminal on testhost's desktop:
"yes, please start building that, and do the appropriate tests to verify
your suggested fix, we do absolutely not allow any screen freezing, then we
need to live with the sound-freezing/cutting". It adds a fade into every gap
in the sound, a line in Logs for each gap, a paste offered once where
Chrome's automatic mode has offered it already, and a lab check that
reproduces the cut; and it settles whether frame acknowledgements may be held
back to make room for the sound (section 5). Section 7, of 2026-12-12, says
what other clients and servers do about sound that waits behind pictures, and
why the page was left as it is.

## 1. What was measured

The maintainer's sessions of the morning (09:16 to 09:48), through
Cloudflare's tunnel to testhost: a desktop of 2996 × 1350, GNOME Remote Desktop
51.0 with NVIDIA's encoder, Opus sound playing, Keep sound whole on, Chrome's
automatic clipboard mode. Statistics' stream, a line every 5 s in testhost's
journal:

- Of the 9 gaps on record, 8 fell in three 5 s windows that also carried a
  burst of large pictures: 6 MiB in 35 pictures at 09:28:49 (3 gaps), 1.6 MiB
  in 15 at 09:45:36 (1), 6 MiB in 20 at 09:46:21 (4). Two of the three came
  right after a paste. The maintainer's own test that morning put the cut at
  the paste into the terminal, not at the upload before it.
- The text crossing alone, about 165 KiB on the wire, cut nothing, twice.
- The sound came late, never lost: the stream delivered 49.99 blocks of
  20 ms a second over 11 minutes, and blocks reached the page up to 401 ms
  late at 09:45:36 and at least 930 ms late at 09:46:21, where the target
  rose to its ceiling of 1000 ms and took about 105 s to come back.
- The page's inbound queue read empty at every tick, and its ticks came on
  time.

## 2. Why it cuts

- **One ordered stream**: GNOME Remote Desktop hands every channel's PDUs to
  FreeRDP's one queue (FreeRDP's server.c, MessageQueue.c), the proxy relays
  in order, and one TLS stream reaches the browser. GNOME Remote Desktop 51
  has multitransport off (grd-session-rdp.c:1693), and a page has no UDP. So
  the sound waits behind every picture sent before it.
- **The pictures are large**: GNOME Remote Desktop encodes with NVENC at a
  fixed quality and no bitrate cap (VBR, averageBitRate 0, maxBitRate 0,
  targetQuality 22: grd-hwaccel-nvidia.c:412-416), and nothing configures it
  (its gschema). A paste that makes a terminal scroll changes most of the
  window, and each picture of it was 100 to 300 KiB.
- **Several are on their way at once**: its frame controller lets
  max(2, min(RTT × 60 + 2, 60)) pictures go unacknowledged
  (grd-rdp-gfx-frame-controller.c:110-128), RTT a 500 ms mean of its own
  measurements through the same stream: 4 at 44 ms, 7 at 86 ms, and more as
  the queue they wait in grows.
- **The page's queue runs dry**: after a calm spell the page keeps about
  150 ms of sound queued; a block 0.4 to 1 s late finds it empty. Until this
  change the last block then stopped mid-wave (a click), silence followed,
  and the late blocks came in over a second rather than at once, so one
  burst made 3 or 4 gaps.
- **Then the lag**: Keep sound whole holds the sound as late as it came for
  20 s, and lowers that 10 ms a second (docs/design/2026-12-03-sound-whole-on-
  a-shaky-connection.md), so a late second is a lag of about two minutes.
- **And automatic mode sent the text twice**: once as the tab got the focus
  back (Chrome's `clipboardchange`), and again at the paste chord, since
  core's echo rule compares an offer with the remote's last delivery and
  never with its own offer still held. GNOME Remote Desktop drops its copy
  at every Format List (grd-clipboard-rdp.c:1015-1022) and fetches the text
  again, and the paste's keys wait for it.

Where on the path the pictures wait is not measured: testhost's send buffers,
cloudflared, Cloudflare or the maintainer's own downlink. On 2026-12-03 a
capture on testhost's legs found GNOME Remote Desktop sending sound on pace and no leg silent
for more than 23 ms.

## 3. What changes in the page

### 3.1 A fade into every gap

With Keep sound whole on, each block plays through a gain of its own that
fades it out over its last `AUDIO_FADE_OUT_MS` (10 ms, `fadeOutAt`), and the
block after it cancels that fade (`fadeOutCancelled`) when it joins straight
on (`soundPlan`'s `joins`). So the sound fades into a gap where it used to
stop mid-wave, fades out and back in around a block dropped to catch up, and
is untouched where it goes on.

- A block joins only with `AUDIO_DRY_MS` (50 ms) or more queued, so the fade
  it cancels begins 40 ms or more after the cancel, past what Chrome renders
  ahead of the clock the page reads (about 21 ms under the `playback` hint).
- A block after a gap, a drop or a start does not join: the fade before it
  stays, and it fades in (`fadeIn`, 5 ms, as before).
- Off, nothing fades: the fixed lead is what it was.
- The fade-out is a GainNode a block, let go when the block ends
  (`onended`), not samples written into the block: whether a block is the
  last is known only when the next one comes, after the first has been
  handed to the browser.

### 3.2 A line a gap

Each gap is a `warn` line in Logs (`soundGapLine`): how long, how late its
block came, what was still queued, and the target, so a gap can be laid
against the picture's bytes in Monitor without a stream to the server's
log. A queue that ran out because the remote desktop played nothing for
over `AUDIO_PAUSE_MS` is a stream started over, and is neither counted nor
said. Statistics' Ran dry says the silence in all beside the longest
(`1, 440 ms of silence`; `3, 260 ms of silence, the longest 120 ms`), and
the stream's line carries it.

### 3.3 A paste offered once

Built: `docs/design/2026-12-11-an-offer-sent-once.md`. With Sync
automatically on, the copy automatic mode offered as it was made is not
offered again at the paste: the paste event's offer, made while automatic
mode reads this computer's clipboard, of the very text (or image) core still
holds, which the remote clipboard has not moved on from, sends no Format List
and is answered `still-offered`, and the paste's keys go once that offer's
answer has left, or once the server has asked for it. A copy made here is
always sent, since the remote clipboard may hold a copy the server never
announced. So with Sync automatically on, a paste's text now crosses once.

## 4. The lab check

`tools/suite/live.py sound --burst [--down-kbit KBIT]` (the lab's `lab_suite.sh sound GUEST --burst …`): the stage's `sound-burst` scene plays
the ten seconds' tone, and three seconds in its window, a terminal's screen
of log lines, scrolls 100 lines two a frame, as a terminal printing a paste
does; a clock strip over it counts the scroll's frames. The relay in front
of the proxy holds what the browser is sent to `--down-kbit`, so the burst
fills it as the maintainer's downlink was filled.

- **The picture**: the page's canvas is read at every animation frame for
  the strip (`window.remoPixels`), and the picture has to come to the
  scroll's last frame within 10 s of its end (`BURST_CAUGHT_UP_S`); the
  report says when its first and last frames showed and the longest it
  stood between two.
- **The sound at the browser's output**: every sound check now puts a
  ScriptProcessorNode in front of each AudioContext's destination and keeps
  the loudest sample of every 32 frames, so a gap that ends or starts hard,
  or a dip where the sound goes on (a fade cancelled too late), is a fault
  by what the browser played, not by what the page asked for. A fade out to
  silence and back in, around a dropped block, is told apart by its shape.
  With `--down-kbit` the gaps themselves are counted, not faults.
- `--fixed-lead` (Keep sound whole off, whose gaps are not faded) and
  `--proxy BINARY` (the build before the change) have to fail it.

Runs of 2026-12-11 on lab-grd-fedora (GNOME Remote Desktop 51.0, software
encoder, 1280 × 800); "faded" is the level in the browser's output just
before and just after each gap, as a share of the tone's:

| Build, path | Gaps | Silence | Late up to | Ends, starts | Picture: first frame, caught up after the end, longest stand | Frames shown | Verdict |
|---|---|---|---|---|---|---|---|
| this, LAN | 0 | 0 | 105 ms | none | 129, 150, 59 ms | 31 of 50 | pass |
| this, 20 Mbit/s | 15 | 2091 ms | 1940 ms | 0.10-0.15, 0.09-0.13 | 225, 2086, 155 ms | 23 of 50 | (the check's first form) |
| this, 20 Mbit/s | 8 | 1194 ms | 1207 ms | 0.08-0.13, 0.09-0.13 | 234, 1043, 135 ms | 15 of 50 | (tone judged whole, below) |
| this, 20 Mbit/s | 7 | 1129 ms | 1141 ms | 0.10-0.13, 0.09-0.13 | 214, 928, 141 ms | 14 of 50 | pass |
| this, 20 Mbit/s, a later run | 16 | 2289 ms | 2113 ms | 0.09-0.14, 0.08-0.13 | 232, 2291, 156 ms | 25 of 50 | pass |
| master, 20 Mbit/s | 7 | (not counted before this change) | 1132 ms | 0.99-1.01, 0.09-0.13 | 244, 928, 132 ms | 14 of 50 | fails: every gap ends hard |
| this, 20 Mbit/s, `--fixed-lead` | 12 | 1653 ms | 1717 ms | 1.00, 1.00 | 235, 1667, 138 ms | 20 of 50 | fails: ends and starts hard |

- The burst is the cut: on the LAN the same scroll leaves the sound whole;
  through 20 Mbit/s the sound comes one to two seconds late and runs dry 7
  to 16 times, and the picture comes to the scroll's end 0.9 to 2.3 s after
  it. Runs of one build differ from one another: the spike's five runs
  without a hold (section 6), nothing changed between them, gave 7 to 12
  gaps.
- Two forms of the check were changed by what these runs showed: a fade
  around a dropped block is told from a cut by the way out as well as the
  way back in, and each side's tone is judged a tenth of a second at a
  time, since over ten seconds as one bin 0.1 Hz wide a few dropped blocks
  scattered its phase and failed it by where they fell.
- `--stall-ms 400` (three stalls between the proxy and the server): this
  build passes on lab-grd-fedora (one gap, 407 ms, ends 0.13, starts 0.09)
  and on lab-w11 (Windows' blocks of 186 ms at 44.1 kHz: one gap, 259 ms,
  ends 0.14, starts 0.04). At 1500 ms stalls the check fails as it did
  before this change: a stall past Keep sound whole's ceiling of 1000 ms is
  outside what it keeps whole.

## 5. Frame acknowledgements are not held for the sound

The idea weighed: delay the frame acknowledgements while the sound is late,
so that GNOME Remote Desktop's frame controller stops encoding and the
pictures already on their way drain ahead of the sound.

- **The maintainer's rule**: no picture may freeze, and the sound has to
  live with its gaps where nothing else helps.
- **GNOME Remote Desktop has no timeout for an acknowledgement that does
  not come** (grd-rdp-gfx-frame-controller.c, 51.0): a frame held back
  stops new pictures for as long as it is held, and a hold with no bound in
  time is a picture that never moves again.
- **A hold acts late**: by the time the page sees its sound late, the burst
  it is late behind is already on the path; holding acknowledgements stops
  only the pictures after it, and releasing a batch lets the controller go
  unlimited again until its window is full.

The rule a spike is held to, written before any run: a hold is tried only
as a spike, reverted after, on lab-grd-fedora through `--down-kbit 20000`,
five runs with it and five without, alternated, the builds the same but for
the hold, and the hold released by a timer within a bound nothing extends.
It is kept only if all of these hold:

1. on every run with the hold the picture comes to the scroll's last frame;
2. on every run with the hold the longest stand is no longer than the
   longest stand of the runs without, and the median time to catch up is no
   later than theirs;
3. the median silence with the hold is at most half the median without.

Any other outcome, and the acknowledgements go as they do now: when the
picture is decoded (docs/design/2026-09-23-frame-acks.md).

(Outcome: section 6.)

## 6. Outcome

### The hold: not kept

The spike of section 5, run on 2026-12-11 on lab-grd-fedora through
20 Mbit/s: five runs with the hold and five without, alternated, one build,
the hold switched on from the page's address. Acknowledgements were held
while the sound came 60 ms late or more, until it came under 30 ms late,
each for at most 300 ms, a time fixed when it was held (the longest held
was 304 ms, the timer's own slack; 9 to 17 held a run, in two holds).

| Arm | Caught up after the end | Longest stand | Silence at the output | Gaps |
|---|---|---|---|---|
| without | 926, 1013, 1387, 924, 1716 ms | 146, 131, 145, 144, 152 ms | 1149, 1235, 1533, 1128, 1609 ms | 8, 7, 10, 8, 12 |
| with | 1264, 1538, 1665, 644, 1674 ms | 181, 195, 197, 188, 205 ms | 1289, 1411, 1593, 548, 1594 ms | 10, 10, 12, 3, 11 |

By the rule written before the runs:

1. holds: every run with the hold came to the scroll's last frame;
2. fails on every run: each longest stand was 181 to 205 ms, against 152 ms
   at most without, and the median catch-up was later, 1538 ms against
   1013 ms;
3. fails: the median silence was longer, 1411 ms against 1235 ms, not half.

So the acknowledgements go as they did, when each picture is decoded, and
the spike is reverted; its diff is not in the tree. Why it could not work,
read in GNOME Remote Desktop 51.0's code:

- **The threshold outgrows any short hold.** The controller lets
  `MAX(2, MIN(rtt × refresh rate + 2, refresh rate))` frames be on their way
  unacknowledged (grd-rdp-gfx-frame-controller.c:110-128), and the round
  trip it reads is the average of its RTT measures, which hold the server's
  own backlog (grd-rdp-network-autodetection.c:536-565): a measure runs
  from the moment the server stamps its request, before the request waits
  for the transport's write lock and behind what the socket already holds
  (162, 172), to the moment the server's socket thread handles the answer
  (400, 512), and that thread reads only between drains of its own output
  queue. (Corrected 2026-12-12: this said the measures wait in the same
  queue as the pictures. They do not pass the channel queue; what they
  measure is the same.) At
  20 Mbit/s a screen of tiles takes about 126 ms to cross, eight a second,
  so each frame queued raises the threshold by seven and a half frames at a
  refresh rate of 60. A hold bounded at 300 ms keeps back two or three
  acknowledgements, which the threshold outgrows at once.
- **A shut gate opens only at an acknowledgement.** Once the controller has
  set its slots to 0, nothing but an acknowledgement raises them again: no
  timer, no ageing of its rates and no new round trip
  (grd-rdp-gfx-frame-controller.c:130-344, grd-rdp-surface-renderer.c:141-158).
  Every acknowledgement held while the gate is shut is the picture standing
  still for as long, which is the longer stands measured.
- **A hazard derived from the code, not reproduced**: with two monitors or
  more, a layout change deletes every graphics surface and its controller
  without restoring the slots (`maybe_reset_graphics`,
  grd-rdp-renderer.c:404-449), so a monitor whose gate was shut at that
  moment gets no new controller and stays still for the rest of the session
  (grd-rdp-dvc-graphics-pipeline.c:1912-1922). A hold makes that window
  longer. Nothing in this tree has hit it; it is recorded here as read.

The fix that would help is GNOME Remote Desktop's: a threshold that does not
grow with the queue its own pictures make, or a bitrate bound on what it
encodes (the NVIDIA encoder runs at a fixed quality with no bitrate cap,
section 1). Reporting it upstream is the maintainer's to decide.

## 7. What other clients do, and what stays as it is

Asked by the maintainer once the fade was deployed (2026-12-11): "so is this
the best we can do to avoid this sort of issues? is this how other clients
implement it?" Answered by reading, the same evening: GNOME Remote Desktop
51.0 and FreeRDP 3.34.1 and 3.34.2, Apache Guacamole's client and server,
IronRDP and its gateway, xrdp, Sunshine, Moonlight and Selkies in source,
and Microsoft's specifications and documentation. **Nothing was run or
measured for this section**: every statement in it is read in source or in a
specification, and what is inferred is said to be. A second pass held the 83
findings read from GNOME Remote Desktop's, FreeRDP's and the gateways' source
to the lines they cite: 75 stood as written, 8 were corrected in a detail,
none was refuted. What is said of Microsoft's design and of the other
remoting systems had no second pass.

### 7.1 No client does it in its player

- **FreeRDP's client** has no playout delay that follows lateness, no fade
  and no time-stretch. A late block finds the device empty, and its pulse,
  winmm and SDL backends then put a fixed 100 ms of silence in front of the
  next block. Its one bound on lag is a drop of whole blocks once more than
  two blocks and max(latency, 200 ms) are queued, for the PCM family alone,
  never Opus or AAC. Its browser build (Emscripten with Web Audio and
  WebCodecs behind a WebSocket-to-TCP bridge, the design nearest this one)
  starts 120 ms ahead after running dry and, with more than 500 ms queued,
  stops everything scheduled and starts again.
- **Apache Guacamole's** player schedules packets back to back with no
  lookahead and pulls its schedule back to 0.3 s at each display sync.
- **IronRDP's** web client has no player: it hands PCM to the page that
  embeds it. Its native one keeps 100 ms, corrects by 0.5 % and cuts the
  queue back past 325 ms.

So every other player bounds how far sound may lag, at 300 to 500 ms, by
dropping it, which is this page's own behaviour with Keep sound whole off.
None fades, and none has a target that follows the lateness it measures.

### 7.2 Where sound does not wait, the sender sees to it

- **Pictures bounded, in flight or in bytes.** xrdp keeps a fixed number of
  frames unacknowledged, 2 in the source read
  (`DEFAULT_XRDP_GFX_FRAMES_IN_FLIGHT`). FreeRDP's own server keeps 8, codes
  H.264 at 10 Mbit/s and sends sound from a thread of its own, its comment
  naming this very fault: "on a slow link the frames queued up in TCP for
  seconds: the client showed old pictures, the sound and the pointer came
  late" (server/shadow/shadow_client.c:3271-3275 in 3.34.1); from 3.34.2 it
  also sends no new frame while its socket has not taken the last. Sunshine
  runs NVIDIA's encoder at a constant bitrate with a buffer of one frame's
  bits. Windows is documented to lower quality, then the frame rate, when
  it detects congestion.
- **Sound first in the sender's queue.** Selkies, on one WebSocket for
  pictures and sound, sends sound ahead of queued video and keeps its
  backlog in the application, not in the kernel's send buffer. MS-RDPEDYC
  lets a server declare priority classes for its dynamic channels: Windows
  declares them (read off this project's recordings, none of which has
  sound, so the class of its sound channel is not known), and FreeRDP's
  server library, which GNOME Remote Desktop is built on, speaks version 1,
  which has none.
- **A stream of its own for the sound.** SPICE (a TCP connection a channel),
  Sunshine and the WebRTC systems (UDP), and Windows' native clients (UDP
  side transports, which Microsoft's own table marks unavailable in a web
  browser).
- **A gateway that ends the RDP session.** Guacamole's guacd holds pictures
  back by the lag the browser reports. It reads the session, which this
  proxy by design cannot (CLAUDE.md, Proxy deployment model).

### 7.3 GNOME Remote Desktop 51.0 has none of these

- **No bound on a picture's bytes**: NVIDIA's encoder runs VBR with an
  average and a maximum bit rate of 0 at target quality 22
  (grd-hwaccel-nvidia.c:413-416), VA-API at a constant QP of 22, and the
  software path is RemoteFX progressive in one pass, at a constant 60
  pictures a second.
- **One queue, no priority**: every channel's data goes into one
  first-in-first-out queue in FreeRDP's channel manager, in PDUs of at most
  1600 bytes; multitransport is off (grd-session-rdp.c:1693).
- **A window that grows with its own backlog**: section 6.
- **No setting**: no gsettings key, `grdctl` option, environment variable
  or build option names a bitrate, a quality, a frame rate, a codec or
  anything of the sound.

### 7.4 What a client has toward this server, and why none of it is taken

- **Frame acknowledgements held**: rejected by measurement (section 6).
- **The acknowledgement's queueDepth**: read only for
  `SUSPEND_FRAME_ACKNOWLEDGEMENT`, which takes the server's one brake away.
- **A Wave Confirm that says how late the page plays**: the server drops the
  sound it has not yet encoded while such reports average over 300 ms, so
  with a target of up to 1000 ms it would drop sound, and nothing would
  arrive sooner (inferred). The page goes on echoing the server's time stamp.
- **No auto-detect**: the window then stays at 2 frames, and the server
  turns sound off for that client (grd-session-rdp.c:1415-1421).
- **Suppress Output**: stops the pictures, which is a freeze.
- **UDP**: off in this server, and no browser has it.
- **Fewer pixels**: Use full resolution off, or a smaller Desktop size, makes
  each picture smaller, by about its share of the pixels (an estimate from
  the pixel count, not measured). It is a setting the person has today.
- **The server's RTT Measure Requests left unanswered**: the window's round
  trip is written only when an answer comes, so by the code it would stay at
  its floor of 2 frames a surface (inferred, never run). MS-RDPBCGR 3.2.5.14
  says how a client SHOULD respond to one: "Immediately send an RTT Measure
  Response". What it would cost, read in the code: about two pictures a
  round trip and a decode while anything moves (40 a second at 50 ms, 18 at
  110 ms); a warning in the server's journal, "Protocol violation: Client
  leaves requests unanswered", each time 16384 are outstanding
  (grd-rdp-network-autodetection.c:130-135); and no Network Characteristics
  Result (468-469), which is the round trip this page shows, and Typing's
  Automatic goes by, for a server that measures on a clock of its own. **Not
  taken and not spiked: the maintainer's word of 2026-12-12, "i dont want to
  depart from the spec".**

### 7.5 What is the page's own: the lag after a burst

With Keep sound whole on, the target stays up for its window of 20 s and
then falls 10 ms a second: from the ceiling of 1000 ms to the lookahead of
150 ms that is 20 s and 85 s more, the 105 s of section 1. It is a choice,
not a fault: sound kept late is what a second burst does not cut. With Keep
sound whole off there is no lag to come back from and more is lost (the
replay of 2026-12-03's trace: 15 gaps and 86 blocks dropped, against 3 and
none). What could bring the sound back sooner, and what each would cost, is
in `ideas.md` (Browser page); none of it is built.

### 7.6 Decided

Left as it is (2026-12-12, the maintainer: "if we are already doing more and
beyond what others do, i think we should leave it like it is"). The remedy
for the cause is GNOME Remote Desktop's: a bitrate bound on what it encodes,
a window that does not grow with its own backlog, or no new frame while its
socket has not taken the last, as FreeRDP's own server does. Reporting it
upstream is the maintainer's to decide.

## Checks

- `make check`.
- `live.py sound --burst --down-kbit 20000` on lab-grd-fedora: every gap
  faded both ways, no dip, the picture caught up; with `--fixed-lead` and
  with `--proxy` of the build before, it fails.
- `live.py sound --stall-ms 400` on lab-grd-fedora and lab-w11: the stall's
  gap faded both ways.
- `live.py sound --paste-bytes` and `live.py images --big-picture`, each with
  `--up-kbit`, and `live.py clipboard --away --delay-ms 40`, for the paste
  offered once.
