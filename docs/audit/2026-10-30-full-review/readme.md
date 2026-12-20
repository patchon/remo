# Full review, fix and optimisation pass — 2026-10-30

The summary (the overnight audit's `summary.md`, by DEC-001). `backlog.md` has every finding and its status, `changes.md` every change, `decisions.md` the calls made on the way and the decision items waiting. The review's working files (`verification.md`, the checks at its end and the before/after table; `findings-<LENS>.md`, each lens's full text; `leads.md`, what did not become a finding; `01-baseline.md`; `prior-findings.md`, the earlier audits' open rows; and the review's plan) were not kept: where this page or the others name one, what it held is said beside the name.

## Scope and method

- Worked in a worktree from BASE, the tree as it stood on 2026-10-30; CI out of scope (the review's plan).
- Mode audit-and-fix: every in-scope file read (574 files) by six area readers whose candidates the lead reviewer verified by reading at file:line and, for the mediums and highs, by a run (DEC-002); the tool runs of Phase 1 (`01-baseline.md`); the review's lenses (COR, SEC, DEAD, PERF, ARCH, RUST, WEB, TEST, DOC).
- Every fix test-first, one logical change at a time, `make check` green before each (the batches' gates are in changes.md's order); the audit's own records written between fixes.
- What could not run and why: `cargo udeps` and Miri (no nightly on the host); `make live_clipboard` (the test account's session left behind by a harness run, Q-1); the hardware-decoder half of the browser (headless Chrome decodes in software here); `tools/perf_session.py` runs with the window's bytes under 10 MB measured GNOME's Activities search and were discarded, as the benchmark rule says.

## Counts

Found in this review (backlog.md's second table, 47 rows; the 13 rows of earlier audits re-verified in 3J stand above them, 4 of them fixed here and the rest as they were decided):

| lens | found | fixed | part | decision | open |
|---|---|---|---|---|---|
| COR | 10 | 6 | 0 | 4 (D-7/D-11, D-12, D-13, D-17) | 0 |
| SEC | 5 | 5 | 0 | 0 | 0 |
| DEAD | 8 | 7 | 0 | 1 (D-14) | 0 |
| PERF | 0 (its candidates wait on an experiment each, findings-perf.md) | | | | |
| ARCH | 1 | 0 | 0 | 1 (D-4) | 0 |
| RUST | 4 | 3 | 0 | 1 (D-3) | 0 |
| WEB | 2 | 1 | 0 | 1 (D-2) | 0 |
| TEST | 7 | 6 | 1 (TEST-003: three targets added, the rest D-9) | 0 | 0 |
| DOC | 10 | 9 | 1 (DOC-015: ruff's fixes done, the logging shape D-10) | 0 | 0 |
| **all** | **47** | **37** | **2** | **8** | **0** |

By severity: high 3, all fixed (COR-004, SEC-019, SEC-021); medium 5, four fixed (SEC-020, COR-002, TEST-005, TEST-007) and one part (TEST-003); low 27; nit 12. Won't fix: none. Out of scope: CI (DC-10). Deferred: the earlier audits' rows that stay as they were decided (BR-20, CH-13, CH-14, CL-27/PROTO-011, DC-24).

## Before and after

The checks at the review's end, in short, from BASE to then: tests 3,143 → 3,205 passed (3 ignored both); `cargo audit` 2 advisories → 0; `rdp_wasm_bg.wasm` 1,640,881 → 1,650,332 bytes raw (465,328 → 468,595 brotli); the proxy binary 14,610,448 → 14,584,760; unique native dependencies 194 → 188; clippy pedantic+nursery 3,677 → 3,705 over 72 lints; non-test / test lines by one definition 31,976 / 67,553 → 32,748 / 68,525; `#[allow]` in non-test code 24 → 24; the gate warm 60.4 → 57.7 s and cold 198 → 198 s; `cargo test --workspace` warm 38.3 → 37.3 s; the CRC-32 bench 1,412 → 1,421 MiB/s; criterion's 34 benches within ±3.3 % but two (−5.1 % and −9.0 %, neither claimed); the browser session at 4K 61.5 → 62.9 µs of wasm main-thread time a WebSocket message, two valid runs inside BASE's spread, and 1280×800 still without a valid run (the harness's focus flake); coverage 95.75 → 96.10 % of lines over the workspace (spki 94.1 → 99.7, the proxy 95.5 → 96.6, tls 95.6 → 96.6, the wasm 81.1 → 82.5, core 99.1 with the parsers changed).

## The most important fixes

1. **COR-004 (high)**: after the decoder fallback on the worker path the old video's frames were never acknowledged, and GNOME Remote Desktop, which paces by acknowledgements, stopped: one picture after the fallback, then none. The page routes the worker's reports to the video of their generation; measured 1 → 31 pictures.
2. **SEC-021 (high)**: a dial's slot rode through TCP connects with no deadline, so an allowed address that swallows SYNs held it for the kernel's two minutes an address; 64 requests refused every later dial. The connects keep the session's deadline.
3. **SEC-019/SEC-020**: two RustSec advisories in the lock (rustls-webpki, ctutils), updated.
4. **COR-002 (medium)**: Cancel, or a newer Connect, now ends the attempt in flight through an `AbortSignal` the wasm races the open and the first login against; the socket closes and the proxy's slot is freed at once.
5. **TEST-005 (medium)**: two fuzz targets had not built since 2026-10-23 and the sweep reported them as crashes; repaired and run, with D-16 for the gate; every run now replays the tracked artifacts first; three targets added for the policy frame, the redirection and the whole login (TEST-003).
6. The unsafe policy: the workspace denies `unsafe_code`, the crates forbid it, the three real blocks and the tests' allocators carry their reasons.
7. The wipes: the redirection's one-time credential and the live harness's write buffer.
8. The small correctness rows: the HTTPS identity read under the start-up deadline, the horizontal wheel gated and advertised, the Color Pointer update read, an AVC picture with an empty destRect handed on, a same-size resize dropping the decoders, the beeps flag no longer claimed.
9. **3H's mutation testing**: cargo-mutants over spki, the verifiers, the proxy's checks and core's parsers, 3,011 mutants; every survivor that was a path got its test (among them the proxy's `--allowed-origin` matching on scheme, host and port together, the pin-expiry boundary, the frame writer's cap, and in core the reassembly caps' exact bounds, the headers alone, the chunk past the PER determinant) and every equivalent one is named with its reason (findings-test.md). The uncapped core run took the host down (TEST-007): every mutation run and fuzz sweep now goes under a memory cap.

## Decisions waiting (decisions.md)

D-1 lints to enforce; D-2 a hashed CSP (WEB-001); D-3 typed proxy errors (RUST-004); D-4 one `host:port` reader (ARCH-001); D-5 overflow-checks in release; D-6 splitting the page's script; D-7/D-11 a structured end status with the server's reason (COR-006); D-8 workspace dependency inheritance; D-9 the remaining fuzz targets (TEST-003); D-10 the tools' logging shape (DOC-015); D-12 desktopResizeFlag (COR-007); D-13 SCALEDMAP_DISABLE (COR-010); D-14 narrowing core's test-only `pub` items (DEAD-014); D-15 AVC_THINCLIENT (CH-13); D-16 a stable check of the fuzz crate in the gate (TEST-005, TEST-002); D-17 `DOMAIN\user` in Connect to (COR-001). Q-1 answered itself: the test account's leftover session was gone by 2026-10-31 (the host's OOM of 2026-10-30 took the handover daemon with it), and `make live_clipboard` passed.

## Risks that remain

- The mutants that survive after the tests: 64 of 3,011, every one named with its reason in findings-test.md (31 `|` read as `^` over bit ranges that do not overlap, capacity hints, guards against the client's own bugs, fixture internals, a stub compiled out under `testing`, two answers tokio-rustls and `feed` fix), none a path (verification.md's Mutants table). What a timeout catches, it catches by hanging: the readers made constant and the loops inverted are "caught" so, not by an assertion.
- The native functions no test runs (TEST-006, fixed): what stays unrun is read and not dead, the 32-bit-only arms of BER and the DIB reader, which wasm32's browser suites could reach, and the arms that guard against a bug of the client's own.
- The browser paths no headless run reaches: the hardware decoder (headless Chrome decodes in software here), Use all screens' companion window, the phone's touch paths; the browser suites and the live checks cover the rest.
- The decisions with a security face still open: D-2 (no `script-src` in the page's CSP), D-4 (four readers of `host:port` that already disagree on one input), D-7/D-11 (the server's reason on a session's end never reaches the person).
- The mutation and fuzz runs' own safety: every run goes under a memory cap now (TEST-007); the rule is a CLAUDE.md rule and a Makefile default, not a guard the tools enforce on their own.
- Operational, not this tree's: testhost carries 21 `gdm-greeter-N` users with sessions (the greeter-session leak todo.md records), and the OOM of 2026-10-30 restarted its gnome-remote-desktop-handover service.
- The desk checks below are the maintainer's to run after a deploy.

## Desk checks for the maintainer after a deploy

1. Cancel during a login (COR-002): press Connect, then Cancel within the first second; the proxy's journal shows the session closed at once and the card is back; Connect again logs in.
2. Horizontal scrolling on GNOME Remote Desktop still scrolls (COR-005: GNOME Remote Desktop advertises the flag; nothing should change).
3. A redirect's login at the same size as before shows the picture after the handover (WEB-002: the decoders are dropped and come back with the next keyframe).
4. A large cursor still shows (COR-009 touches the pointer reader's allow-list).

After the batch's deploy (2026-10-31):

5. The page loads and a session runs in Firefox and in Safari with nothing in the console about the Content-Security-Policy (D-2; measured in Chrome 157 alone).
6. `DOMAIN\\user@host` typed into Connect to signs in with the domain taken from the user part (D-17; GNOME Remote Desktop takes no domain, so against GNOME Remote Desktop the check is only that the login still works).
7. A drop of the network still reconnects and rejoins, and Disconnect still does not (D-7: the end's kind now decides, where the text did).
8. Keys, the phone keyboard and the clipboard as before: the lint and visibility passes (D-1, D-14) changed no behaviour, and this is the check that they did not.
