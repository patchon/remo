# Audit 2026-11-21: a check before the first release

Scope: master as it stood on the evening of 2026-11-21 (`ff26901`), held to
what a release needs (CLAUDE.md, Releases and Working rules): the release
documents against the code, and everything that can be tested without a
person. Asked for by the maintainer for the night ("is there anything you
can do over the night to get us closer to our first release").

Status: **RC-1 to RC-5 are corrected, in the commits this file came with
(2026-11-22); RC-6 and RC-7 are corrected since (2026-11-22); RC-8's cause is
found, the guest's own, and the lab's guest is corrected (its section below);
RC-9, found 2026-11-22, is corrected but for the registry's image, which waits
for the release.**
The results are of the runs named beside them. A line that is a reading and
not a measurement says so.

Every log is under `recordings/runs/release-check-2026-11-21/`, which git
ignores; the scripts that made them are beside them.

## Findings

| ID | What | Where | State |
|---|---|---|---|
| RC-1 | The gate fails on Fedora 45 as it is today. Fedora 45's updates carry Rust 1.100.0 since 2026-11-09, where testhost and `make ci`'s cached image have 1.99. Under 1.100, `cargo fmt --check` wants one expression inside a macro's closure on one line, which 1.99's rustfmt leaves as written, and clippy's `redundant_clone` names three clones in test code. | `remo-tls/tests/refusals.rs`, `remo-wasm/tests/session_loop.rs`, `remo-core/src/protocol/cliprdr/handler.rs` and `pdu.rs` | Corrected: the line written as 1.100 wants it, which 1.99 accepts, and the three clones removed. `make check_timed` passes in a fresh Fedora 45 container with 1.100.0 and on testhost with 1.99. |
| RC-2 | The changelog's Known limits said that Progressive, ClearCodec and Planar are not decoded, that a GNOME Remote Desktop without a hardware encoder shows no picture, and that Windows servers are not tested. All three have been untrue since 2026-11-16. | `changelog.md` | Corrected, with a Tested with section. Its heading's date is RC-9's. |
| RC-3 | The README sent a reader to Logs through "the connection's name on the session bar", which has opened nothing since 2026-11-12; said 18 fuzz targets where there are 25; named, for a server that sends no video, the legacy path's codecs alone; and said Fedora 45 packages Rust 1.99. | `readme.md` | Corrected. |
| RC-4 | The development guide listed seven browser suites (there are eight, `webcrypto_browser`), nine benches of core's (ten, `gfx_codecs`), eighteen fuzz targets (25), and said nothing of the test suite. | `docs/development.md` | Corrected, with a section on the suite's targets. |
| RC-5 | The proxy's README said the relay ignores every text message. It acts on three of the page's: the note on how the session before ended, the debug lines under `--log-browser-debug`, and the ping it answers. | `remo-proxy/readme.md`, How a session ends | Corrected. |
| RC-6 | `rustix` 1.1.5 has an advisory, RUSTSEC-2026-0486 (unsound, its xattr functions). It is in the lock through `proptest`'s `tempfile` alone, a dev-dependency: nothing that ships compiles it in. `cargo audit` finds no vulnerability in either lock (1555 advisories, 266 and 71 crates). | `Cargo.lock` | Corrected 2026-11-22: `cargo update -p rustix`, to 1.1.6, the advisory's patched version. cargo 1.99 also moved four Windows-only entries from `windows-sys` 0.61.2 to 0.52.0, both already in the lock; nothing built here or shipped compiles either. |
| RC-7 | The README's sample of one whole session's log was of 2026-11-07. The page has since come to fetch more files (the robot's pictures), so a session today writes more `http` lines than the sample showed. | `readme.md`, Logging | Corrected 2026-11-22: recorded again against testhost's own server with the command the README gives, a proxy of `ff26901` and `tools/perf_session.py` signing the test account in and out. Six more `http` lines, and the WebSocket layer's `start_send error` line at a browser's close is gone; every other line has the shape it had. |
| RC-8 | The sound check fails on GNOME Remote Desktop on Fedora in about half its runs: 7 of the 13 runs that played, the night of 2026-11-21, where the same check passed 7 of 7 on GNOME Remote Desktop on Ubuntu and once each on Windows 10, 11, Server 2025 and xrdp. The tone has holes of 256 samples of silence, which are in the Opus packets the server sent and in the guest's own sound output before GNOME Remote Desktop captures it. | The lab's Fedora guest (GRD-SW) | Cause found 2026-11-22, below: GNOME Remote Desktop makes the guest's audio run in cycles of 256 samples, a remote session's audio threads get no real-time priority, and on this guest they miss cycles. Not remo's to correct; the check stays as it is. The lab's guest is given that priority since 2026-11-22 (the lab's template), and the check passes there: 7 of the 7 runs that played. Open: whether to report it upstream. |
| RC-9 | A tag `v0.1.0` exists already, here and on origin: a tag of 2026-11-09 on `5fe5e0f`, which master was 219 commits past on 2026-11-22. The changelog describes master (the bitmap codecs, the Windows servers, the test suite, the browser's own AES-GCM), not that commit, and `make image_push` gives an image `:0.1.0` only from the tagged commit. The registry holds an image of that commit too, pushed 2026-11-09 as `:c3d31d15` (the commit's name before the history was rewritten on 2026-12-21), `:0.1.0` and `:latest`, its package private as the repository is; no GitHub release exists. This check did not look at the tags or the registry on the night, and its Not checked said the image is not pushed. Found 2026-11-22, when the maintainer asked what the changelog's date was about. | `git tag`, `changelog.md`, ghcr.io | Corrected 2026-11-22, the maintainer's choice (the other was a first release named 0.2.0): the changelog's heading gives 2026-11-22, and the tag is moved to the merge this row came with, the old tag deleted here and on origin; nobody outside had the tag, the repository being private. Open: the registry's `:0.1.0` and `:latest` are still the image of `5fe5e0f` until `make image_push` runs from the tagged commit, which waits for the maintainer's word with the rest of the release; a commit after the tag moves it again. |

## RC-8: holes in the sound from GNOME on Fedora

Looked into on 2026-11-22 at the maintainer's word. Every run named here is
one `sound` check on the lab's guest through the lab's own script, with a
copy of the harness that keeps the Opus packets and the samples, and, in the
guest, the default sink recorded off its monitor by a stream of its own
(`pw-record`) and `pw-top`'s table read as fast as it comes; the scripts and
every log are in the run's directory under `rc8/`. The recorder and the
table are load of their own in the guest: with them the check failed 11 of
12 times as the guest is, without them 7 of 13 at night and 3 of 8 by day.

**What a failing run has.** The tone has one to five holes, each 256 samples
of silence (5.3 ms). After most of them it goes on where it stopped: the
phase of both sides steps as 256 samples put in would make it (-125 degrees
at 440 Hz and +110 at 880, measured -122 to -127 and +108 to +113), and the
tone ends 256 samples late a hole. The night's "jump of a third of a cycle"
was this. The holes are in the guest's own recording of its sink at the same
places, so they are there before GNOME Remote Desktop captures anything: the
page plays what it is sent, and GNOME Remote Desktop sends what the guest
played. A few holes differ between the two recordings of one run (silence in
the tone's place with no step, or 256 samples lost): each capture misses
cycles of its own too.

**Where 256 comes from.** GNOME Remote Desktop's capture stream sets
`node.force-quantum` to 256 (`src/grd-rdp-audio-output-stream.c`, line 274
in 51.0, the same line in 46.3; read off the running node too), so while a
client takes sound the guest's whole audio graph runs in cycles of 256
samples, where PipeWire's own setting in a virtual machine is a minimum of
1024 (`clock.min-quantum`, read off both guests). A node that does not
finish inside a cycle misses it, and `pw-top` counts that as an error: in
the 12 runs as the guest is, Firefox's stream counted 1 to 17 errors during
the 3 s tone, GNOME Remote Desktop's and the recorder's 2 to 10 each.

**No real-time priority in a remote session.** Every audio thread of the
account's desktop is an ordinary thread (`TS`), on both GNOME guests. The
real-time kit's journal has grants for the sign-in window's account alone;
the desktop a remote login makes is `Remote=yes` to logind, and polkit's
defaults for the real-time kit's two actions are `allow_any` no. PipeWire
says nothing about it. The group whose members get the priority by their
limits (`pipewire`, `25-pw-rlimits.conf`) has no members. That polkit is why
is a reading of its defaults, not a refusal seen.

**What changes it**, on the Fedora guest, the conditions alternated. With
the probe's recorder and table running in the guest:

| Condition | Runs | Errors Firefox's stream counted | Holes in the guest's own recording |
|---|---|---|---|
| As the guest is | 12 | 1 to 17 a run | 11 runs of 12, up to 5 a run |
| 1024-sample cycles forced (`clock.force-quantum`) | 6 | 0 in every run | none in 6 |
| GNOME's file indexer kept stopped | 4 | 0, 6, 7, 0 | 0, 1, 1, 1 |
| The tone 45 s after the scene began | 4 | 2, 4, 0, 0 | 1, 2, 0, 0 |
| Real-time priority by hand (`chrt`, round robin 20, PipeWire's data loops) | 4 | 0, 0, 2, 0 | 0, 0, 0, 1 |

And without them, nothing running in the guest but the priority's own loop,
eight pairs, read off what the page was sent:

| Condition | Runs | The tone not whole (a hole, or samples lost) | The check failed |
|---|---|---|---|
| As the guest is | 8 | 5 | 3 |
| Real-time priority by hand | 8 | 1 | 1 |

While the tone plays as the guest is, its four processors are 42 to 97 %
busy, 75 at the middle of 40 readings (Firefox starting, the file indexer,
GNOME's own start, and the probe's tools); with the indexer stopped 47, and
45 s on 52. The four runs with the priority by hand and the tools read 39,
so that row is also a quieter guest's; the eight pairs without the tools
were alternated for that reason, and their load was not read. On the Ubuntu
guest, under the same 256-sample cycles and with no real-time priority
either, the processors were 41 % busy at the middle, no node counted an
error in 4 runs and the tone was whole.

**So:** the cause is the three together, a cycle of 256 samples asked for by
GNOME Remote Desktop, audio threads that are given no real-time priority in
a remote session, and a guest too busy to run them in time without it. The
cycle made 1024 removed the holes; the other two, each taken away, thinned
them.

**Not found, and not measured:**

- Why the Ubuntu guest keeps to 256 samples where the Fedora guest, settled
  and half idle, still misses a cycle now and then: the kernel (6.8 against
  7.2), PipeWire (1.0.5 against 1.6.11) and a third desktop left running on
  the Fedora guest by another account all differ, and none was tested.
- Whether a person hears it. 5 ms of silence in a tone is a click; in speech
  or music it was not listened to.
- testhost's own GNOME Remote Desktop, which runs the same line on hardware:
  not measured.
- With 1024 forced against GNOME Remote Desktop's own 256, what it sent was
  wrong in another way (142 packets, and in the run looked at the tone 4.7 %
  low from 0.64 s on, the same bytes in two runs). The forcing's own doing, not looked into: it
  showed that the sink is whole at 1024, and is no remedy as made.
- The by-hand priority reached a thread within 0.4 s of its start, so a
  stream's first cycles ran without it, and Firefox's own audio thread was
  not seen to take it; the holes left under it may be that, or not.

**What was done** (2026-11-22, the maintainer's word): the lab's Fedora
guest has its account in the `pipewire` group, by the lab's template, and the sign-in account the lab's password script makes gets
the same there. PipeWire's own limits give that group real-time priority
(`25-pw-rlimits.conf`, rtprio 70), so the session's data loops run `FF` at 55
and 60 without the real-time kit. Tried by hand on the running guest first: 8
checks of 8 passed, the tone whole in each. Then the guest rebuilt from the
template: of 8 checks, the first on the fresh guest ended before any sound
(`the press did not reach it`, as one did the night before, not looked
into), and the 7 that played passed, the tone whole in each. The Ubuntu
guest is left as it is.

**Still open**, the maintainer's to decide: whether to report to
GNOME Remote Desktop that a forced quantum of 256 leaves holes where the
session's PipeWire has no real-time priority, which a remote session has
not unless its account is given it as above.

## What was checked and held

- **The README's flag table** against `remo-proxy -h`: the same twenty
  flags with the same defaults, and `--help`, `-V` and `--version`.
- **The README's Standalone steps**, as written, in a fresh Fedora 45
  container: the packages, `cargo install --locked wasm-pack`, `make
  preflight`, `make all` from an archive of HEAD (rustc 1.100.0), the
  install, the certificate's two commands, and the proxy started on it,
  which served `version.json` and the page over HTTPS. The container's
  image has no `hostname` command, which an installed Fedora has.
- **The container image**, `make image` of HEAD (87.9 MB): it starts from
  `REMO_TARGET` and `REMO_SERVER_PIN`, makes its certificate, names its
  commit in `version.json` and `--version`, serves the page and the
  third-party notices, prints its Quadlet unit, carries both licence texts
  and runs as uid 1001; and the page it serves signed in to the lab's
  Windows Server 2019 through it, as the lab's own account, and showed the
  desktop (24 pictures, ClearCodec and Progressive).
- **The wasm crate's browser tests** (`wasm-pack test --headless
  --firefox`): the eight suites pass.
- **The loading view's Windows words** (`todo.md`): read off the suite's
  recordings of five Windows servers, an ordinary sign-in sends Save
  Session Info alone, `logged-on` and, but for Windows 11,
  LOGON_MSG_SESSION_CONTINUE, read as the specification has them. None
  sent a Status Info PDU or another logon error, which stay unchecked.

## The suite's replays

Every recording at hand, 27 of them from eight servers (GNOME Remote Desktop
on Fedora and on Ubuntu, xrdp, Windows 10 and 11, Windows Server 2016, 2019
and 2025), through the page and the proxy of `ff26901`, one run each
(`suite.sh`, its lines in `summary.txt`, a log a recording):

| Check | What it holds | Result |
|---|---|---|
| `replay.py run` | The page's canvas to FreeRDP's desktop at every hold | 27 of 27 recordings pass: 675 holds, none failed |
| `make suite_decoders` | Core's ClearCodec, Planar and Progressive to FreeRDP's decoders, stream for stream | Passes: 33924 streams in 37 captures |
| `replay.py motion` | Every picture the page shows while a scene moves to FreeRDP's frames | 14 of 14 recordings with no H.264 pass: 2715 pictures, each a frame's end. The other 13 have H.264 and the check leaves them out, as it says |
| `replay.py lag` | What the page takes to show each count of the stage's clock, 95 in 100 within 100 ms | 15 of 16 recordings with a clock pass. `ws2025/fullvideo-60` fails |

The lag by recording, at 95 in 100: 16.4 to 29.0 ms for the thirteen that
scroll or play a video in a window; Windows Server 2025's video filling the
screen 94.6 ms (`fullvideo`) and 98.1 ms (`fullvideo-30`), within the
budget by little; and the same at 60 frames a second (`fullvideo-60`)
176.3 ms, 32 of its 129 counts over 100 ms, none never shown. That last one
failing is what `docs/design/2026-11-20-tiles-in-time-on-windows.md`
recorded (146.5 ms at 95 in 100, 18 counts over): its first seconds are
tiles in passes that ask twice the decoding. Tonight's number is higher
than that day's; each is one run, and how much one run differs from the
next was not measured for this recording (the same scene at 30 frames read
92.9 to 104.4 ms over seven runs on 2026-11-20), so the difference is no
result.

## The live checks

Every live check of the suite (`tools/suite/live.py`, through the lab's own
script, as the lab's account on a desktop of its own) on six guests: Windows
Server 2025, Windows 11, Windows 10, xrdp, and GNOME Remote Desktop on
Fedora and on Ubuntu. One run each, 52 runs, between 00:54 and 01:25 on
2026-11-22 (`live.sh`, its lines in `live-summary.txt`, a log a run). The
two GNOME guests have no `shot`: GNOME on Wayland gives a script no
screenshot. Windows Server 2016 and 2019 were not run: by the lab's notes
neither has the browser a scene is shown in, and remo refuses the lab's
Server 2016 at sign-in (unpatched, SC-8). The session through the container
image, above, was to Server 2019.

**49 of 52 pass.**

| Check | Passes on | What it read |
|---|---|---|
| `input` | all six | 10 presses and 15 keys each, every one where and what it was made; the wheel the way it was turned |
| `sizes` | all six | 1024 x 768, 1440 x 900, 1920 x 1080, Fit to browser window and 1280 x 800, each the guest's, the canvas's and the size asked |
| `latency` | all six | 50 keys and presses each, shown at 95 in 100 after 31 ms (Server 2025), 32 (Windows 11), 47 (Windows 10), 57 (GNOME on Fedora), 64 (GNOME on Ubuntu) and 72 ms (xrdp), the budget 100 |
| `shot` | the four that give a screenshot | the canvas at rest within the bounds of the guest's own screenshot: worst pixel 74 levels on Windows, 40 on xrdp |
| `reconnect` | all six | back in the same session 3.1 to 3.2 s after the cut, and 8.2 s on Windows 11 (below) |
| `images` | all six | a picture each way by its pixels' hash; on xrdp the way there held to the page sending it (SC-29) |
| `files` | all six | two files each way, byte for byte |
| `clipboard` | Windows and xrdp | six texts each way. Fails on both GNOME guests (below) |
| `sound` | all but GNOME on Fedora | each side its own tone for three seconds with no gap. Fails on GNOME on Fedora (RC-8) |

The three that fail, and one that passes late:

- **`clipboard` on both GNOME guests** fails by the two texts with
  characters beyond ASCII on their way to the remote desktop, which arrive
  as `\u` escapes; the other four texts that way and all six back are
  whole. This is SC-24 of `docs/audit/2026-11-16-server-compatibility.md`,
  GNOME Remote Desktop's conversion through WinPR since FreeRDP 3.32.2,
  which that audit says fails the check on both guests until it is fixed
  upstream. Nothing new, and nothing of remo's.
- **`sound` on GNOME on Fedora** is RC-8, with what was measured of it.
- **`reconnect` on Windows 11** passes, 8.2 s after the cut where the
  others took 3.1 to 3.2. The page's and the proxy's lines say why: the
  check starts its proxy again 3 s after the cut, the page's second
  attempt came 3.0 s after it and was refused, the proxy listening
  milliseconds later, and the third attempt, 5 s on, went through. The
  check's own timing, not a fault.

One run of the fourteen made of `sound` on GNOME on Fedora (RC-8) ended
before any sound: `the scene did not say it played: the press did not reach
it`. It did not happen again and was not looked into.

## Not checked

- Nothing a person has to do: the deployed page with real input, a
  session in Safari, a phone. The maintainer's word of 2026-11-22: the
  deployed page is what they work in every day, which is test enough for
  this release, and no release waits for a check in Safari or Firefox
  (CLAUDE.md, Browser page).
- The macOS gate, which is a Mac's own `make check`. Run since, on
  2026-11-22, on `9edaf79` in a scratch copy of the commit: `make
  preflight`, the locked fetches of the workspace and the fuzz crate and
  `make check_timed` pass on macOS 26.7.1 on Apple Silicon with Rust
  1.99.1, no suite failing. The Mac's own default toolchain was 1.98.1,
  under the manifests' `rust-version`, so 1.99.1 was installed beside it.
- GitHub's workflow, which runs only when started by hand.
- The README's Container steps against the registry: the image there is
  of `5fe5e0f` (RC-9), not of master, so `podman run … ghcr.io/patchon/remo`
  was run on the image built here.
- Fedora 44: its packages were read (Rust 1.99.1 in its updates), nothing
  was built there.
