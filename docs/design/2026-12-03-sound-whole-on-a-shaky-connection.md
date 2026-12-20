# Sound kept whole on a shaky connection

Decided 2026-12-03, the maintainer's ask after a sound that broke up while
the picture moved, traced live that day on testhost's deployment; "go ahead
with 1 and 2, but i want an option to turn the remediation on/off from
settings". It changes where a block of sound starts (what `audioSlot` of
`docs/design/2026-11-01-sound-settings.md`, Playback, decided, now
`soundPlan`) for a connection that keeps it on, and adds what the trace
lacked to Statistics and its stream.

## 1. What was measured

The maintainer's session went through Cloudflare's tunnel to testhost, a
desktop of 2880 × 1400 with a video or a page moving now and then, and sound
playing on the remote desktop. Each time the picture moved, 2 to 6 MiB a
second for 10 to 20 s, the page's sound ran dry 11 to 23 times and dropped
65 to 174 blocks to catch up, 1.3 to 3.5 s of sound a burst: 549 blocks,
11 s, in a quarter of an hour. Between bursts nothing was dropped.

- **testhost sent it whole**: a capture of packet times and sizes (headers
  alone) on each of testhost's legs, GNOME Remote Desktop to the proxy, the proxy to nginx and
  cloudflared to Cloudflare's edge, found GNOME Remote Desktop sending sound at the pace it
  sends it on a still desktop throughout each burst, and no leg silent for
  more than 23 ms.
- **The page's own thread was free**: a probe in the maintainer's browser
  (a `longtask` observer and a timer of 10 ms) found no task of 50 ms or
  more and no timer late by more than 60 ms through a burst in which the
  sound ran dry 11 times.
- **The blocks reached the page in clumps**: a second probe there wrote
  down the moment each decoded block reached the page's player (the
  AudioContext's clock at each `createBuffer`, nothing of the sound),
  through one burst: 2822 blocks in 56 s, none lost. Outside the burst each
  came within 20 to 80 ms of its time. In its 15 s blocks came up to 380 ms
  late among blocks on time, with silences of 100 to 221 ms between
  arrivals, and every second some block was on time again: clumps, not a
  queue that grew and drained.
- So the path between Cloudflare and the browser delivered the stream in
  clumps while it carried the picture, the sound waiting behind the
  picture's bytes in the one stream. The same afternoon that leg also cut
  the connection once (1006 in the page while testhost's side stayed open
  until GNOME Remote Desktop ended it).

The page then made it worse. Its lead is a fixed 150 ms, so any clump over
about 100 ms empties the queue (a gap heard), and when the late blocks come
together a moment later, a lead past 300 ms is shed back to 150 ms (what
they held, thrown away). One clump costs a gap and a skip.

## 2. The rule, when it is on

`soundPlan` in `input.mjs`, one pure rule, decides for each decoded block
where it starts, at what rate, or that it is dropped, from the context's
clock, what is queued and the block's own length and loudness:

- **A target as late as sound has come.** Each block's delay is taken
  against the stream's own time (the blocks before it end to end, played
  or not) and kept a second at a time for `AUDIO_LATE_WINDOW_MS` (20 s);
  the target is the latest of them over the least late, and
  `AUDIO_DRY_MS` and `AUDIO_TARGET_MARGIN_MS` (20 ms) more, or the block's
  own length where that is longer, never under `AUDIO_LOOKAHEAD_MS`
  (150 ms) nor over `AUDIO_TARGET_MAX_MS` (1000 ms). It rises at once with
  a later block, and falls `AUDIO_TARGET_FALL_MS` (10 ms) a second once the
  window holds up less. On a steady connection it is the lookahead. A
  block's margin, because how late a block came is read once a block, so a
  stall can be up to a block longer than what was read: Windows sends its
  sound in blocks of 186 ms (section 5).
- **The queue as a block on time finds it.** A block that came late finds
  less queued, and the blocks behind it that come at once find more, so the
  queue as each block finds it swings by as much as the sound comes late.
  Everything below judges the queue by a block's lead and how late it came
  itself together, which a clump does not move: judged by the lead alone, a
  queue right for the clumps was filled while they came and shed when they
  ended.
- **After a gap, where the target puts the block.** The block that finds
  less than `AUDIO_DRY_MS` (50 ms) queued, or none, starts as far ahead as
  the target less how late it came itself, and at least the lookahead
  ahead: the latest of a clump starts the lookahead ahead, the late blocks
  behind it filling the queue up to the target, and one that came on time
  after a gap starts a whole target ahead, so the next clump finds its
  queue.
- **Late sound is kept.** A queue is shed, as before, only past the target
  and `AUDIO_SHED_MS` less the lookahead (150 ms) more, back down to the
  target, and nothing is ever scheduled over what is queued.
- **It fills gently.** A queue under a target that late sound raised (the
  window's latest over its least late, with the dry margin and 20 ms, past
  the lookahead, so a long block's margin alone fills nothing) is filled a
  block at a time, each played `AUDIO_FASTER` (2 %) slower, until it is at
  the target: a later stall than any before raises the target with no gap,
  and leaves the queue where it was, short for the next one. The target is
  the least the queue keeps.
- **It catches up gently.** A queue more than `AUDIO_CATCH_UP_MS` (30 ms)
  over the target is brought down to it: a block quieter than
  `SOUND_QUIET_PEAK` (-60 dBFS, the level Sound already calls nothing
  playing) is dropped, which nobody hears; and once the lead has been over
  for `AUDIO_QUIET_WAIT_MS` (3 s) without such a block, each block plays
  `AUDIO_FASTER` (2 %) faster, 0.4 ms less a 20 ms block, until it is back.
- **A gap or a cut starts softly.** The first block after a dry queue or a
  drop is faded in over `AUDIO_FADE_MS` (5 ms), so a restart does not
  click.
- **A silence past `AUDIO_PAUSE_MS` (2 s) starts the stream over**, and no
  gap is counted for it: it is the remote desktop playing nothing (a
  Windows server sends no sound while none plays), not a block that came
  late. Until a block comes after its time, one that comes before it is
  the stream's time, so what a stall that long held back, handed over at
  once, is not taken for blocks that came early: a stall past what the
  target could hold is shed as before.

Replayed over the traced burst's own arrival times (the same 2822
moments, every block taken as loud):

| | gaps | silence heard | blocks dropped | most queued |
|---|---|---|---|---|
| The fixed lead (off) | 15 | 1760 ms | 86 | 311 ms |
| A target that each gap raised by what it lacked, first written | 8 | 959 ms | 36 | 410 ms |
| The target as late as sound has come, the lead alone judged | 3 | 320 ms | 0 | 491 ms |
| This rule | 3 | 357 ms | 0 | 530 ms |

The gaps left are the burst's first clumps, before the window has seen how
late they come. The first version raised its target only by what each gap
had lacked, and restarted the lookahead ahead, so in clumps its target
stayed a step behind; it was replaced the same day. The third line had no
fill and a margin of 20 ms whatever the block, which the lab's Windows
blocks found wanting (section 5). A window of 30 s held its target for
longer than the burst, and one of 10 s let the target fall while clumps
still came; 20 s is a start, set from this one trace.

What it costs: after a clumpy stretch the sound is late by up to what the
clumps were, a second at most, until it has caught up, which at 2 % is
20 ms a second, and while a raised target is filled, blocks play 2 %
slower; on a steady connection nothing changes, the target staying at the
lookahead. This undoes nothing R2-13 fixed (the Playback section of
the sound design): a lead is never left at the worst stall for the rest of
a session, since the target falls back once the window holds less and the
lead follows it, and the most queued is 1150 ms, never a second stream over
the first. A server whose clock runs a little fast, whose lead grows with
no clump, is now caught up by quiet blocks and the 2 % rather than by a cut
each time it has drifted 150 ms.

## 3. Off

**Keep sound whole on a shaky connection** is the connection's (the
entry's `soundWhole`, on unless stored `false`; carried to a new entry by
`newEntrySettings` as every setting of the entry), in Settings, Sound, its
own group, Playback, with the connection's chip: a row whose subtitle says
in one line what it does when on. It is a setting that acts during a
session (`docs/design/2026-10-25-settings-exposed-in-session.md`), so it
shows in the session window's Sound too, while the session asked for
sound, and a change there is the session's at once and its connection's,
as Reconnect automatically and Typing are (`holdCardControls`,
`changeSession`). Before connecting it shows while Play remote audio is on.

Off, `soundPlan` is the fixed lead exactly, as `audioSlot` was: a target of
the lookahead, no catch-up and no fade, a lead past 300 ms shed back to
150 ms. How late blocks come is measured whatever the setting, so
Statistics says it either way. Turning it off mid-session brings a grown
target back to the lookahead at once, and the next block sheds whatever is
past 300 ms.

## 4. What Statistics says

The trace needed the cause as well as the result. Statistics' Sound says,
beside what it said:
- **Played faster** and **Played slower**: how many blocks the catch-up
  played 2 % faster, and the fill 2 % slower.
- **Ran dry**: the count and the longest gap heard (`3, the longest
  120 ms`), the silence from the end of what was queued to the block that
  started again; a pause past 2 s is no gap.
- **Blocks dropped**: shed blocks are said `to catch up` as before, those
  dropped while quiet `in quiet stretches`.
- **Target**: the lead the queue aims for, `150 ms`, and while grown
  `450 ms, grown by late sound`; `150 ms, fixed` with the setting off.
- **Arriving late**: how late blocks came over the last 20 s, over the
  least late, `up to 380 ms in the last 20 s`, or `On time`, whatever the
  setting.

The stream's line (`streamLine`) also carries the round trip to the proxy,
which crosses in the same stream as the picture and so says how far behind
the connection is, and the sound's blocks played faster and slower, longest gap,
target and lateness; held within the proxy's 300 bytes as before, the
dropped blocks' reasons giving way first, then what this adds to the
sound, then the round trip.

## 5. Windows' blocks, found by the lab

The suite's live sound check through stalls (Checks) found on the lab's
Windows 11 that its sound comes as PCM blocks of 186 ms, one every 192,
192, 192 and 171 ms, where GNOME Remote Desktop's Opus blocks are 20 ms.
The rule as it stood then (the table's third line) left a second gap in 1
of 6 runs: how late the first stall's held block came depends on where
in a block the stall ended, so it could read up to a block less than the
stall, and a later stall could raise the target with no gap, the queue
left short. Swept over every way three stalls of 400 ms fall among blocks
of that rhythm (3610), it left a second gap in 901; with a block's
margin, 28; with the fill, but the queue judged by its lead alone, 0, but
then a clumpy stream was filled and shed (a test of the traced burst's
shape found it); judged as a block on time finds it, with a fill from 30 ms
under, 12; with the target the least the queue keeps, 0, and the traced
burst's replay at 3 gaps and no block dropped.

## 6. Sound that never comes (2026-12-16)

The maintainer's sound chopped for seconds at a time while a Facebook
video played on testhost, from the Mac on the LAN, the picture whole and the
network quiet. Their Statistics, sent to the proxy's journal as it
happened, said what the page did: in 4 s it got about 4 s of sound, on
time, played 27 blocks, each after the queue had run dry, and shed 160 to
catch up, the target at its ceiling of a second and sound arriving late up
to 1071 ms. Nothing in the connection was late: the round trip to the
proxy was 3 ms and nothing was queued.

What it was: a hole in the sound, a stretch the remote desktop's side
never sent and never made up, read as sound that came late. How late a
block came is its delay against the stream's own time, the blocks before
it end to end, over the least late of the window; after a hole every block
comes as late as the hole was long, for the window's 20 s, though each
comes at its pace. The queue was judged as a block on time finds it, its
lead and how late it came together (section 2), so a queue of 170 ms after
a hole of 1.1 s was taken for 1.27 s, over a target of a second: shed,
block after block, until it ran dry; the next block started the lookahead
ahead, and the six after it were shed again. Run over arrival times with a
hole and nothing else, the rule as it stood (blocks of 20 ms, `Keep sound
whole` on):

| Hole | Gaps in the 30 s after | Shed | Played 2 % faster |
|---|---|---|---|
| 0.3 to 0.9 s | 1 | 0 | 204 |
| 0.95 s | 3 (18 with a quiet block in ten, 2.7 s of silence) | 0 | 510 |
| 1.0 s | 80 | 414 | 255 |
| 1.05 to 1.9 s | 136 to 142, about 16 s of silence | 719 to 755 | 0 |
| past 2 s | a pause, no gap | 0 | 0 |

With the setting off each costs one gap. A stall, its sound handed over
in a clump when it ends, is what section 2 was made for and costs what it
did.

The rule: **nothing is shed or caught up while what is queued is itself
under the target.** Judged as a block on time finds it, a queue over its
target is shed or caught up only while its lead alone is over the target
too. Behind a stall the clump fills what is queued, and what is over the
target is then shed as before, the same amount, at the clump's newest
end rather than its oldest; after a hole nothing comes to fill it, and the
blocks play at their pace from the gap's end. Every hole above, of 0.1 to
1.9 s, then costs one gap, the hole itself, and nothing shed, dropped in
quiet stretches or played faster, with or without quiet blocks; every run
of section 2 and section 5 as before. What it leaves: for the window's
20 s after a hole, Statistics says sound arrives as late as the hole was
long and a target grown to it, which the queue is not filled to, since a
block on time finds it over the target.

Where the holes come from, read in GNOME Remote Desktop 51.0's
`grd-rdp-dvc-audio-playback.c` and not measured on testhost: it sends nothing
for captured sound that is all zeros or whose stream's volume mutes it
(`is_audio_data_empty`, `does_volume_mute_audio`), past what finishes a
block already begun, and nothing makes the stretch up later; after
`MAX_IDLING_TIME_US_OPUS` (10 s) of it the stream is let go. So a video
whose sound is digital silence for a second or two, between clips or in a
quiet moment, is a hole of that length on the wire, and one under 2 s is
no pause to the page. It also drops what it captured that waited over
50 ms to be encoded (`MAX_LOCAL_FRAMES_LIFETIME_US`), a hole as well;
testhost's PipeWire showed no error for its capture or for Chrome while the
maintainer's sound chopped. The page has to keep its sound whole through a
hole whatever made it, and the lab's check makes one the first way: the
stage's `sound-hole` scene suspends its own AudioContext for 1.5 s three
seconds into its tone, which GNOME Remote Desktop then has nothing but
zeros of to send.

Measured on the lab's GNOME Remote Desktop 51.0 guest the same evening
(`live.py sound --hole`, four runs): the guest's silence of 1.5 s was a
hole of 1520 to 1563 ms in what the page got, its Statistics saying sound
arriving late by up to 1545 to 1561 ms, as the maintainer's had said
1071. With the build before this change the page played 204 of the 504
blocks that came, 4.1 s of the ten seconds' tone, with the hole and then
55 gaps of 108 ms, one block played between each: the maintainer's chop.
With it, every block that came played (504 of 504, 500 of 500), one gap,
none dropped and none played at another speed; and the stall check of
section 2 (`--stall-ms 400`) and the burst of
`docs/design/2026-12-11-a-paste-that-cuts-the-sound.md` pass as before,
the stall's `--fixed-lead` failing as it has to.

## Checks

- `make test_js`: `soundPlan` with the setting off is the fixed lead value
  for value over a grid of clocks, queues and states, whatever a grown
  target the state holds; on: the target follows how late blocks came over
  20 s and falls at its rate after; a gap starts where the target puts the
  block; a silence past 2 s is a pause; the catch-up drops a quiet block
  and not a loud one, plays 2 % faster after 3 s over, and stops at the
  target; a stall costs one gap and the next like it none; clumps of the
  traced burst's shape cost gaps only while the target learns them, and no
  block; Windows' blocks of 186 ms through three stalls of 400 ms leave
  one gap wherever the stalls fall among them, and the fixed lead more;
  a queue under a raised target is filled 2 % slower, and not for a long
  block's margin alone; a stall past a second is shed back to the target and one past 2 s
  as before; a server clock 100 ppm fast is caught up with no cut;
  nothing is shed or caught up while what is queued is under the target,
  and a hole of 0.3 to 1.9 s, loud or with a quiet block in ten, costs one
  gap of its length and nothing shed, dropped or played faster (section
  6; both failed on the rule before it). The fade's ramp. The entry's
  `soundWhole`; the row's group, a session's switch acting at once and
  stored; the page playing the late blocks, the first faded in,
  Statistics' rows and the stream's line within 300 bytes.
- The replay of section 2 over the traced burst, a script outside the
  tree over the maintainer's own arrival times (times alone, no sound).
- The suite's live sound check through the relay's stalls (`live.py sound
  --stall-ms 400`, `tools/netem_relay.py --control` between the proxy and
  the server): a tone of ten seconds, three stalls of 400 ms, every block
  of the tone played and a gap at the first stall alone; with
  `--fixed-lead`, the setting turned off from the session window, it has
  to fail.
- The same check over a hole (`live.py sound --hole`, the stage's
  `sound-hole` scene, section 6): a tone of ten seconds whose guest stops
  its sound for 1.5 s three seconds in, played as one gap of about its
  length, every block that came played, none at another speed; with
  `--proxy` the build before 2026-12-16's change, it has to fail.
- On testhost's deployment, the maintainer's session through Cloudflare with
  the picture moving: Ran dry and Blocks dropped barely move after a
  burst's first seconds, the Target and Arriving late say what the
  connection needed.
