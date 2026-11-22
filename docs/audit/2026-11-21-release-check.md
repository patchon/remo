# Audit 2026-11-21: a check before the first release

Scope: master as it stood on the evening of 2026-11-21 (`d0253cb`), held to
what a release needs (CLAUDE.md, Releases and Working rules): the release
documents against the code, and everything that can be tested without a
person. Asked for by the maintainer for the night ("is there anything you
can do over the night to get us closer to our first release").

Status: **RC-1 to RC-5 are corrected, in the commits this file came with
(2026-11-22); RC-6 to RC-8 are open.**
The results are of the runs named beside them. A line that is a reading and
not a measurement says so.

Every log is under `recordings/runs/release-check-2026-11-21/`, which git
ignores; the scripts that made them are beside them.

## Findings

| ID | What | Where | State |
|---|---|---|---|
| RC-1 | The gate fails on Fedora 45 as it is today. Fedora 45's updates carry Rust 1.100.0 since 2026-11-09, where testhost and `make ci`'s cached image have 1.99. Under 1.100, `cargo fmt --check` wants one expression inside a macro's closure on one line, which 1.99's rustfmt leaves as written, and clippy's `redundant_clone` names three clones in test code. | `remo-tls/tests/refusals.rs`, `remo-wasm/tests/session_loop.rs`, `remo-core/src/protocol/cliprdr/handler.rs` and `pdu.rs` | Corrected: the line written as 1.100 wants it, which 1.99 accepts, and the three clones removed. `make check_timed` passes in a fresh Fedora 45 container with 1.100.0 and on testhost with 1.99. |
| RC-2 | The changelog's Known limits said that Progressive, ClearCodec and Planar are not decoded, that a gnome-remote-desktop without a hardware encoder shows no picture, and that Windows servers are not tested. All three have been untrue since 2026-11-16. | `changelog.md` | Corrected, with a Tested with section. Its heading still gives 2026-11-08: the day of the release is the maintainer's to write. |
| RC-3 | The README sent a reader to Logs through "the connection's name on the session bar", which has opened nothing since 2026-11-12; said 18 fuzz targets where there are 25; named, for a server that sends no video, the legacy path's codecs alone; and said Fedora 45 packages Rust 1.99. | `readme.md` | Corrected. |
| RC-4 | The development guide listed seven browser suites (there are eight, `webcrypto_browser`), nine benches of core's (ten, `gfx_codecs`), eighteen fuzz targets (25), and said nothing of the test suite. | `docs/development.md` | Corrected, with a section on the suite's targets. |
| RC-5 | The proxy's README said the relay ignores every text message. It acts on three of the page's: the note on how the session before ended, the debug lines under `--log-browser-debug`, and the ping it answers. | `remo-proxy/readme.md`, How a session ends | Corrected. |
| RC-6 | `rustix` 1.1.5 has an advisory, RUSTSEC-2026-0486 (unsound, its xattr functions). It is in the lock through `proptest`'s `tempfile` alone, a dev-dependency: nothing that ships compiles it in. `cargo audit` finds no vulnerability in either lock (1555 advisories, 266 and 71 crates). | `Cargo.lock` | Open, and no hurry: `cargo update -p rustix` in a commit of its own. |
| RC-7 | The README's sample of one whole session's log is of 2026-11-07. The page has since come to fetch more files (the robot's pictures), so a session today writes more `http` lines than the sample shows. Its lines' shapes were not compared with today's. | `readme.md`, Logging | Open: recorded again against testhost's own server at the next desk check, or left as an example. |
| RC-8 | The sound check fails on gnome-remote-desktop on Fedora in about half its runs: 7 of the 13 runs that played, the night of 2026-11-21, where the same check passed 7 of 7 on gnome-remote-desktop on Ubuntu and once each on Windows 10, 11, Server 2025 and xrdp. In a failing run the tone jumps about a third of a cycle once, somewhere in its three seconds, on both sides at once and by the same time, so 13 to 79 % of a side's power is at its frequency where the check asks 90. **The jump is in the Opus packets the server sent**: the 152 packets the page handed its decoder, kept by a copy of the harness and decoded by ffmpeg, have the same jump at the same 20 ms block as what the page played, in each of three failing runs, and none in a passing one; every run has 152 packets 20 ms apart, 36872 bytes, nothing dropped and no gap. So the page plays what it is sent, and the fault is on the guest's side of the encoder: its browser's playing, its PipeWire or gnome-remote-desktop's capture. Which of those was not looked for, nor whether a person hears it (a click once in three seconds would be the guess, not measured). | The lab's Fedora guest; `sound-dump-*.json`, `analyse_sound.py` and `probe-tree/` in the run's directory | Open, and not remo's to correct: the check stays as it is, and fails there about every other run until the guest's side is looked at. |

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

Every recording at hand, 27 of them from eight servers (gnome-remote-desktop
on Fedora and on Ubuntu, xrdp, Windows 10 and 11, Windows Server 2016, 2019
and 2025), through the page and the proxy of `d0253cb`, one run each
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
Server 2025, Windows 11, Windows 10, xrdp, and gnome-remote-desktop on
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
  gnome-remote-desktop's conversion through WinPR since FreeRDP 3.32.2,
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
  session in Safari, a phone.
- The macOS gate, which is a Mac's own `make check`.
- GitHub's workflow, which runs only when started by hand.
- The README's Container steps against the registry: the image is not
  pushed, so `podman run … ghcr.io/patchon/remo` was run on the image
  built here.
- Fedora 44: its packages were read (Rust 1.99.1 in its updates), nothing
  was built there.
