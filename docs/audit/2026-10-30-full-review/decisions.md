# Decisions — full review, fix and optimisation pass, 2026-10-30

One entry per substantive decision, written when it was taken, in the layout
of `docs/audit/2026-10-22-overnight/decisions.md`. Ids are `DEC-nnn` for the
review's own decisions; the decision items the review writes for
the maintainer (context, options, recommendation, effort, risk) are `D-n`,
below. Questions parked on the way are `Q-n`.

## DEC-001 — Where the records live and in which layout
- When: 2026-10-30, Phase 3.
- Problem: the review asked for one file per lens, or the overnight audit's layout if it differs; the overnight audit keeps one register (`backlog.md`), `decisions.md`, `changes.md`, `verification.md`, `summary.md` and a closing report.
- Decision: both. `backlog.md` is the register (one row per finding, lens ids and severities as the review defines them); the full text of each finding and each lens's "checked and clean" list is in `findings-<LENS>.md`; `decisions.md`, `changes.md` (Phase 5) and `verification.md` (Phase 6) follow the overnight files; the review's own files keep their names, and `readme.md` is the overnight's `summary.md`.
- Alternatives: lens files alone (no register to triage from); a generated file for the full text, as the overnight audit kept (nothing here generates one).
- Consequence: a finding appears twice, as a row and as a section; the row carries the status.

## DEC-002 — The area reviewers' candidates are verified by reading and, where a run settles it, by a run
- When: 2026-10-30, Phase 3.
- Problem: six readers produced 63 candidates; a candidate becomes a finding only once it has been verified.
- Decision: every medium or higher is read at its file:line by the lead reviewer and, where a headless run can show it, run (COR-002's and COR-004's paths, SEC-021's code); lows and nits are spot-checked by grep or `sed` of the cited lines; a candidate the lead reviewer cannot confirm goes to `leads.md` with the reason (a working file, not kept).
- Consequence: the register says "verified" (a command or a test showed it), "traced" (read end to end) or "lead".

## Parked questions

- **Q-1 (Phase 1):** the test account (`RDP_TEST_USER`) has a session left behind on 2026-10-30 by a harness run that typed into GNOME's Activities search and never signed out. `make live_clipboard` refuses to run while one exists, and `docs/test-server.md` says to stop and ask rather than log it out. The maintainer was asked to log it out (`loginctl terminate-user "$RDP_TEST_USER"` on testhost) or to let the review do so, so that the check could run for the baseline (or in Phase 6). **Answered itself** (2026-10-31): the session was gone, after the host's OOM of 2026-10-30 took the handover daemon with it; `make live_clipboard` ran in Phase 6 and passed.

## Decision items for the maintainer (Phase 4)

Each: context, options, recommendation, effort, risk. The rows they attach to are in backlog.md. Every item was put to the maintainer on 2026-10-31 and answered; the answers are the "Decision" lines, and the work they ask for follows the review's own fixes, each on its own through the gate, with one `make ci` and one deploy at the end of the batch (the maintainer's choices of the same day). D-3's and D-6's are recorded with no code; the rest are work.

### D-1 — Lints worth enforcing (RUST, 3F)
- Context: the pedantic and nursery triage (findings-rust.md) finds a handful of high-signal lints with few occurrences: `redundant_clone` (19), `implicit_clone` (23), `cast_lossless` (26), `needless_pass_by_value` (5), `large_stack_arrays` (3), `ref_option` (4), `checked_conversions` (2), `manual_let_else` (1), `float_cmp` (3), `option_option` (2).
- Options: (a) fix the occurrences and add the ten to `[workspace.lints.clippy]` as `warn` (with `-D warnings` they bind); (b) fix without adding; (c) leave.
- Recommendation: (a). Effort: S for the lints, the fixes are mechanical (one commit per lint or two). Risk: low; `float_cmp` and `option_option` may need `#[expect]` with a reason where the code means it.
- Decision (2026-10-31, the maintainer, asked item by item): (a): fix the occurrences and enforce the ten lints.
- Done (2026-10-31): the ten lints in `[workspace.lints.clippy]` and the fuzz crate's copy, the occurrences rewritten (37, 49, 11 and 10 sites; two `#[expect(clippy::float_cmp)]` where a proptest compares floats it made itself; three `Option<Option<_>>`s made enums).

### D-2 — A hashed Content-Security-Policy for the page (WEB-001)
- Context: the proxy sends `frame-ancestors 'none'` alone; the page has an inline first-paint script, a style block, a module script and two `style` attributes.
- Options: (a) `build.rs` computes the SHA-256 of the inline blocks of the embedded `index.html` and the proxy sends `script-src 'self' 'sha256-…' 'wasm-unsafe-eval'; style-src 'self' 'sha256-…' 'unsafe-hashes' 'sha256-…'; …` per build, with a proxy test holding the hashes to the file; (b) move the first-paint script and the two attributes into files or classes so the policy needs no hashes; (c) leave, with the reason recorded (the proxy serves only its own files).
- Recommendation: (b) where it is cheap (the two `style` attributes are classes; the first-paint script has to stay inline to beat the first paint, so one hash) then (a) for that one hash and the module script; a reload-proof policy. Effort: M. Risk: medium (Use all screens' `about:blank` window inherits the policy; the worker and the service worker must still load; a desk check on every browser).
- Decision (2026-10-31, the maintainer, asked item by item): (b) then (a): the two style attributes become classes, the first-paint script and the module script are hashed by build.rs.
- Done (2026-10-31): `build.rs` hashes the inline script and style blocks, the proxy sends the policy on `/` and a test holds it to the body; the page had no `style` attribute left to make a class (the last went with the preference rows of 2026-10-18), so (b) was already the case. Verified in Chrome 157 (a headless login under the policy, no violation); Firefox and Safari at the deploy.

### D-3 — `String` errors in the proxy library's API (RUST-004)
- Context: `Args::server_tls`, `load_identity`, `resolve_tls`, the `parse_*` helpers and `TargetPolicy::check` return `Result<_, String>`; the binary prints them. 3F asks for typed errors in libraries.
- Options: (a) one `ProxyError` enum with `Display` and sources; (b) leave: the library serves its binary and its tests, and the strings are what the person reads.
- Recommendation: (b), recorded; the proxy's "library" is an internal seam, not an API. Effort: M if (a). Risk: low either way.
- Decision (2026-10-31, the maintainer, asked item by item): (b): the strings stay; recorded.
- Done (2026-10-31): nothing to do; RUST-004 recorded as left.

### D-4 — One reader of `host:port` (ARCH-001)
- Context: `policy.rs:522` and `origin.rs:158` each have a `split_host_port`, already different on an unbracketed multi-colon host; `check_frame_name` and the page's `parseTarget` read the same shape.
- Options: (a) one function in the proxy for both; (b) a guard test that holds the two to each other on a fixture list; (c) leave.
- Recommendation: (a) with a fixture test shared by the proxy and, as a doctest copy, by `parseTarget`'s tests. Effort: S. Risk: low.
- Decision (2026-10-31, the maintainer, asked item by item): (a): one reader in the proxy with a fixture test shared with parseTarget's.
- Done (2026-10-31): one `split_host_port` in the proxy for the target and the Origin, held with the page's `parseTarget` to one list of fixtures.

### D-5 — `indexing_slicing`, `arithmetic_side_effects`, `overflow-checks` in release (3A)
- Context: 613 indexing and 665 arithmetic sites in production code, each read by the areas and found checked (findings-rust.md's table, the areas' per-file verdicts); the 2026-09 audit named `indexing_slicing` as a follow-up.
- Options: (a) `overflow-checks = true` in the release profile, at a measured cost (the criterion benches, the wasm per-message time); (b) `indexing_slicing` as `warn` with `#[expect]` on every checked index (hundreds); (c) `arithmetic_side_effects` likewise; (d) none, the reading being the check.
- Recommendation: (a) if the benches show under 3 %; not (b) or (c), whose `expect`s would outnumber the code. Effort: S for (a). Risk: a measured slowdown.
- Decision (2026-10-31, the maintainer, asked item by item): (a): measure with the checks on; enable them in the release profile if the cost is under 3 %, record the numbers either way.
- Done (2026-10-31): measured and not adopted: criterion shows the checks cost over 3 % where the bytes go (`zgfx_decompress/lz77_64k` +7.3 %, `zgfx_decompress/literals_64k` +4.2 %, `rle_decompress/32bpp_64x64_planar` +28.0 %, `surface_to_surface_1080p` +6.3 %), the 4K session leans the same way (medians 62.0 → 69.7 µs a message, inside an 18 to 24 % spread, so no result on its own) and the bundle grows 1.1 %; the whole table is in findings-perf.md. The whole profile is unchanged. Revised the same day after the maintainer's question: the checks per package for `remo-proxy`, `remo-tls` and `remo-spki`, whose arithmetic over the network's bytes runs once a connection and which cover the one class the x86_64 fuzz targets cannot see, a sum that wraps only at the browser's 32-bit usize; measured relay +0.2 % (inside its intervals), `tls_read_exact/16KiB_pdus` +1.6 %, `tls_send` +0.1 %, bundle +0.14 %; `remo-proxy/tests/release_profile.rs` holds the three on and core and the wasm crate off.

### D-6 — Splitting the page's script into modules (architecture.md, proposal 1)
- Context: `static/index.html` is 12,522 lines, 432 functions in one script.
- Options: as architecture.md says. Recommendation: a plan first, in its own design note, not this pass. Effort: L. Risk: medium.
- Decision (2026-10-31, the maintainer, asked item by item): a design note first, no code in this batch.
- Done (2026-10-31): `docs/design/2026-10-31-page-modules.md`, no code.

### D-7 — A structured end status across the wasm-JS boundary (architecture.md, proposal 2; COR-006)
- Context: a session's end is text the page parses back; COR-006 wants the server's reason carried too.
- Recommendation: do both together: `onStatus('closed', text, { kind, code, reason })`, the page reading the kind, the text kept for the card. Effort: M. Risk: low with the guard kept.
- Decision (2026-10-31, the maintainer, asked item by item): both with D-11, additive: `onStatus('closed', text, { kind, code, reason })`.
- Done (2026-10-31): `EndStatus { kind, code, reason }`, classified where the text is written; the page reads the kind and falls back to the text for an end with none.

### D-8 — `[workspace.dependencies]` and `[workspace.package]` (architecture.md, proposal 6)
- Recommendation: yes, in this pass if time allows (S, low risk); the manifest guards read `cargo metadata`.
- Decision (2026-10-31, the maintainer, asked item by item): yes.
- Done (2026-10-31): `[workspace.package]` and `[workspace.dependencies]`, inherited by the members; `Cargo.lock` unchanged.

### D-9 — The fuzz targets to add (TEST-003)
- Context: eight of about twenty parsers have a target.
- Options: (a) in this pass: the policy frame reader, X.224 Connection Confirm, the GCC response, fast-path updates, redirection, autodetect, rdpedisp caps, RDSTLS PDUs, and a `recv_event` sequence target over the `testing` transport; (b) all, including round-trip targets; (c) the cheap ones only.
- Recommendation: (a), each with seeds from the tree's builders (`make fuzz_seed`). Effort: M. Risk: none to the product; each new target needs its 900 s baseline.
- Decision (2026-10-31, the maintainer, asked item by item): (a) completed: the remaining targets (X.224 confirm, the GCC response, fast-path updates, autodetect, rdpedisp caps, RDSTLS PDUs, a recv_event sequence target), each with seeds and its 900 s baseline under the cap.
- Done (2026-10-31): the seven targets and their seeds; each ran its 900 s baseline under the cap with no artifact (findings-test.md).

### D-10 — The tools' logging shape (DOC-015, 3I)
- Context: the review's rubric (3I) asks for `logging` at INFO plus a DEBUG level in every tool; the tools print `harness:` lines on purpose, which the headless loop's logs and `tools/browser_repro.py`'s doctests read.
- Options: (a) `logging` with a handler that writes the same lines (the prefix kept); (b) leave the prints, fix the rest of 3I (ruff, docstrings, dead flags).
- Recommendation: (b) in this pass; (a) is a tooling rewrite with little to gain. Effort: S for (b).
- Decision (2026-10-31, the maintainer, asked item by item): (a): the tools move to `logging` with a handler that writes the same `harness:` lines, INFO plus DEBUG (the maintainer chose this over the recommendation).
- Done (2026-10-31): ruff clean, then `tools/harness_log.py`: the harnesses and the relay through `logging`, the `harness:` lines as before, `-v` for DEBUG.

### D-11 — The server's reason on a session's end (COR-006)
- See D-7; the core half (keep the last errorInfo, carry it in `Closed`) changes `RdpError`'s shape, which every frontend matches on. Recommendation: additive (a new variant or a field with a default), in this pass if D-7 is taken. Effort: M.
- Decision (2026-10-31, the maintainer, asked item by item): with D-7: the last errorInfo kept and carried in `Closed` additively.
- Done (2026-10-31): `protocol::pdu::error_info` (2.2.5.1.1's codes, one table), `RdpError::Disconnected(ErrorInfo)` beside `Closed`, additive; the page says the reason and does not reconnect.

### D-12 — `desktopResizeFlag` and the Confirm Active after a reactivation (COR-007)
- Options: (a) echo the server's size in the Confirm Active; (b) advertise 0; (c) leave (no server in reach reactivates at another size; GNOME Remote Desktop uses RDPGFX).
- Recommendation: (a), small and spec-shaped, once the spec's text (3.2.5.3.13.2) is read. Effort: S.
- Decision (2026-10-31, the maintainer, asked item by item): (a): the Confirm Active echoes the server's size, after 3.2.5.3.13.2 is read.
- Done (2026-10-31): the Confirm Active echoes the Demand Active's desktop size, after 1.3.1.3 and 2.2.7.1.2 were read (3.2.5.3.13.2 has no text on the size; the Demand Active's Bitmap Capability Set names it).

### D-13 — `RDPGFX_CAPS_FLAG_SCALEDMAP_DISABLE` (COR-010)
- Options: (a) advertise the flag (GNOME Remote Desktop then maps unscaled, which is what the code does); (b) honour `MapSurfaceToScaledOutput`'s target size. Recommendation: (a), after reading 2.2.3.6–2.2.3.10. Effort: S.
- Decision (2026-10-31, the maintainer, asked item by item): (a): advertise the flag, after 2.2.3.6 to 2.2.3.10 are read.
- Done (2026-10-31): the flag advertised, after 2.2.3.6 to 2.2.3.10 were read: the 10.7 set alone carries the flag.

### D-14 — Narrowing core's `pub` items that only its tests reach (DEAD-014)
- Context: area 1's list; `tests/core_client_protocol.rs:17-34` pins the reachability of several modules on purpose.
- Options: (a) narrow to `pub(crate)` what no other crate, test, bench or fuzz target uses, keeping that test's list; (b) leave.
- Recommendation: (a) for the items outside that test's list. Effort: S–M. Risk: low (the compiler finds every user).
- Decision (2026-10-31, the maintainer, asked item by item): (a): narrow what is outside the pinned list.
- Done (2026-10-31): 86 items; four types and eleven constants kept public.

### D-15 — Advertise `AVC_THINCLIENT` while AVC444's auxiliary view is dropped (CH-13)
- Context: the client advertises AVC444 and drops the chroma view; `RDPGFX_CAPS_FLAG_AVC_THINCLIENT` tells a server to prefer AVC420.
- Options: (a) set it until CH-13 is built; (b) leave (GNOME Remote Desktop sends AVC420 regardless; a Windows server would send AVC444 and get 4:2:0).
- Recommendation: (a), one flag, after reading 2.2.3.6+. Effort: S.
- Decision (2026-10-31, the maintainer, asked item by item): (a): set the flag until CH-13 is built.
- Done (2026-10-31): not done, on the specification's text: MS-RDPEGFX 2.2.3.6 says the flag "indicates that the client prefers the MPEG-4 AVC/H.264 Codec in YUV444 mode", the opposite of the premise above (a preference for AVC420), so setting it would ask for more of the view CH-13 drops. The reason stands beside the flags and in CH-13's row.

### D-16 — A stable-toolchain check of the fuzz crate in `make check` (TEST-005, TEST-002)
- Context: the fuzz crate is excluded from the workspace on purpose (its libFuzzer targets fail test, clippy and doc), so a change to core's `testing` harness can break a fuzz target and nothing says so until someone runs `make fuzz_all`: two targets had not built for a week. The sanitizer flags need nightly, but `cargo check --manifest-path fuzz/Cargo.toml` does not: 6 s warm on testhost (measured 2026-10-30; the first build compiles libFuzzer's C++, about a minute).
- Options: (a) `make check` runs that check (a `check_fuzz` step, `REMO_ALLOW_MISSING_ASSETS` not needed); (b) the fuzz targets build their `Scripted` through a constructor core's `testing` keeps for them, so a new field has a default (does not catch the next kind of break); (c) both; (d) leave, and run `make fuzz_all` after every change to `testing`.
- Recommendation: (c): (a) is what catches the class, (b) is good hygiene. With (a) in place, the artifact replay TEST-002 asks for can be a `#[test]` in the fuzz crate over `fuzz/artifacts/*/*` through the targets' own drivers, run by the same step (`cargo test --manifest-path fuzz/Cargo.toml` on stable), which is the one place those drivers exist. Effort: S for (a), S for (b), M for the replay test. Risk: the gate grows by the check's time; the first run on a fresh clone builds libFuzzer.
- Decision (2026-10-31, the maintainer, asked item by item): (c) with the replay test: the stable check in the gate, a constructor for `Scripted`, the artifacts replayed by a test in the fuzz crate under the same step.
- Done (2026-10-31): `check_fuzz` in `make check` (clippy and the fuzz crate's tests on stable, its own target directory), the drivers in `fuzz/src/`, the replay test over `fuzz/artifacts/*/*`, `Scripted::new`/`over`/`hung_up`/`with_pub_key`. The fuzz crate's `Cargo.lock` is committed since the maintainer's answer of 2026-10-31: the gate and `make ci` build the crate, so an ignored lock made their result depend on crates.io's day.

### D-17 — `DOMAIN\user` typed into Connect to (COR-001)
- Context: `parseTarget` keeps everything before the last `@` as the user, and its own test says so in words (`store.test.mjs`: "a domain\user is the user", with the one-field card of 2026-10-19), while core's `Credentials::user` doc asks for the domain in `domain`, never as a prefix; a Windows domain refuses the uppercased whole under the generic text, so the person reads a wrong password. The card has a Domain field of its own under Sign-in.
- Options: (a) split a leading `DOMAIN\` off into the domain for that Connect (the Domain field's value yielding to it), the test rewritten to say so; (b) refuse it in the parser's words, pointing at the Domain field; (c) leave, and let the Connect to placeholder or Sign-in's subtitle say the domain goes in Domain.
- Recommendation: (a): it is what the Windows spelling means, and a UPN keeps its own `@` as today. Not done in this pass because the parser's test states the present behaviour as a choice, which a review leaves to its author. Effort: S. Risk: none against GNOME Remote Desktop, which takes no domain.
- Decision (2026-10-31, the maintainer, asked item by item): (a): a leading `DOMAIN\` goes into the domain for that Connect.
- Done (2026-10-31): a leading `DOMAIN\` is the domain for that Connect, the Domain field yielding to it; the parser's test says so.

