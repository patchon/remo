# Decisions: release review 2026-11-06

What the maintainer decides, each with what the pass found and a recommended answer. Calls the
pass made on its own way are listed after them, so they can be revisited.

## Waiting for the maintainer

### RD-1 Third-party licence notices in what ships (R1-78)
The proxy binary embeds, and every browser receives, compiled third-party code (rustls, ring,
webpki, ml-kem, tokio, axum, hyper and their dependencies) whose MIT, Apache-2.0, ISC and BSD
licences ask that their notices go with a binary distribution; nothing in the binary, the bundle,
the page or the repository carries them today.
Recommended: before the release, a notices file generated from `cargo metadata` over the proxy's
and the wasm's normal dependencies (crate, version, licence expression, licence text from the
crate's own files), checked by a test against the lock, embedded and served, and linked from the
page's About.
**Decided by the maintainer, 2026-11-06:** yes, before the release (all recommendations accepted).
**Built:** tools/third_party_notices.py, `make notices` and `make check_notices`, static/third-party-notices.txt served at /third-party-notices.txt, and About's link; 138 crates, 106 distinct texts; the README's line is the maintainer's.

### RD-2 Comment stripping of the served page and the worker's own module (P-17, P-20, R1-53)
Stripping whole comment lines at build time (line numbers kept; a lexer that refuses rather than
guesses) takes 208 to 223 KB of brotli off every visit (a Chrome revisit 880 to 656 KB); a module
of its own for the video worker takes 79 to 81 KB more (input.mjs is downloaded twice today).
Both touch build.rs, the CSP hashing and the tests that read the source.
Recommended: after the release, decided together, with a committed page-load probe first.
**Decided by the maintainer, 2026-11-06:** strip the comments at build time for the release: before the release, in build.rs for every build, so what is tested is what ships, the page-load probe committed first. The worker's own module (P-20) stays after the release.
**Built:** the page-load probe first (tools/page_load.py), then the stripping in build.rs: a first visit 921,194 → 682,481 bytes (−25.9 %), the card at slow4g 4.70 → 3.77 s.

### RD-3 Caching (P-22)
Content-hashed asset names with immutable caching, the page itself staying no-store, would save
624 KB on a revisit within a build; it narrows CLAUDE.md's no-store rule of 2026-10-20.
Recommended: keep no-store for the release; record the scheme in ideas.md.
**Decided by the maintainer, 2026-11-06:** not for the release: no-store stays, and the scheme, with the favicon's lifetime, is an entry in ideas.md.

### RD-4 The page icon's large frames, and its caching (P-18)
favicon.ico's 128 and 256 px frames are 54 KB of its 64 KB, fetched on every first visit and,
under no-store, at reloads and session ends in Chrome and every browser start in Firefox.
Recommended: your icon, your call; dropping only the 128 px frame is lossless (13.4 KB); a
`private, max-age=86400` lifetime for the icon alone stops the refetches.
**Decided by the maintainer, 2026-11-06:** drop the 128 and 256 px frames; the icon's lifetime went to ideas.md with RD-3.
**Built:** 63,879 → 9,961 bytes.

### RD-5 env_logger without regex (P-13)
1.39 MB off the proxy binary (9.2 %); RUST_LOG's `/pattern` becomes a substring match, and an
invalid regex no longer warns.
Recommended: yes, once the README rewrite is committed (the README names the filter syntax).
**Decided by the maintainer, 2026-11-06:** yes; the README's line on the filter syntax is theirs, in the rewrite.
**Built:** the release binary −1.38 MB, four regex crates out of the proxy (the notices written again).

### RD-6 The relay's idle-timeout test at 1.4 times the timeout (P-14b)
proxy_relay's test of PRX-06 sends twenty gaps (twice the timeout); fourteen catch the same
mutant at the same gap and save 1.8 s of every gate.
Recommended: yes.
**Decided by the maintainer, 2026-11-06:** yes.
**Built:** the test sends fourteen gaps.

### RD-7 The builder's home directory in the bundle (P-19)
The wasm names 86 paths under `/home/<user>/.cargo/registry`; a remap in the Makefile's wasm
build removes them and makes bundles from two checkouts byte-identical.
Recommended: yes, before the release.
**Decided by the maintainer, 2026-11-06:** yes, before the release.
**Built:** the Makefile's WASM_REMAP: two checkouts build a byte-identical bundle naming no home path.

### RD-8 One codegen unit for the browser's crates but core (P-21)
24.4 KB brotli off the wasm (5.1 %), the TLS read path unchanged to 1 % faster, reopening a lever
declined on 2026-10-30 for a new reason.
Recommended: after the release, and only after a perf_session A/B.
**Decided by the maintainer, 2026-11-06:** after the release, with a perf_session A/B.

### RD-9 The gate's own parallelism (P-23, P-24, P-25)
A pool for the Rust test binaries, shards or `make -j3 test` for the JS, a persistent clone for
`make ci`: a warm gate of about 25 s instead of about 58.
Recommended: after the release.
**Decided by the maintainer, 2026-11-06:** after the release.

### RD-10 The TLS stack's dead code in the bundle (P-28, P-29)
ring's client-signing key provider and webpki's CRL code: 13.5 and 9.2 KB brotli, at the cost of
owning a copy of rustls's signature table and composing the CA check from public functions.
Recommended: after the release; ask upstream to make the table public first.
**Decided by the maintainer, 2026-11-06:** after the release; upstream first.

### RD-11 The float formatter kept by error messages (P-32)
Recommended: no.
**Decided by the maintainer, 2026-11-06:** no.

### RD-12 Suppress Output while the tab is hidden (R2-20, P-34)
Decoding and network drop to nothing in a hidden tab, but GNOME Remote Desktop's round-trip pings stop with the
pictures and the proxy's idle timeout then ends a session hidden longer than it.
Recommended: after the release, a spike first.
**Decided by the maintainer, 2026-11-06:** after the release, a spike first.

### RD-13 The tag `desktop-client-final` (R1-75)
CLAUDE.md, the README, docs/architecture.md, the clipboard design (twice) and the 2026-10-30
review's plan say the removed desktop client's last state is the tag `desktop-client-final`. No
such tag exists, and none ever did as far as the records go. The state it should name is the
tree as it stood on 2026-10-18, just before the desktop client was removed.
Recommended: put an annotated tag on that state (local; pushing it is the maintainer's call),
which makes the six references true; or name that state in them instead of a tag.
**Decided by the maintainer, 2026-11-06:** no tag. The references go, with everything else about
the desktop client: CLAUDE.md, the code's comments, the living docs (ARCHITECTURE, DEVELOPMENT,
TODO, BENCHMARKS, INVENTORY's sections) and the design docs are cleaned, the two audit files wholly
about it (sdl2-client.md, 2026-10-17-inventory-sdl2.md) are deleted, and the dated audit records
keep their passing mentions as history. The earlier "delete nothing" for the benchmarks (DC-37)
yields to this decision for the desktop client's benches.

### RD-14 The speaker when no audio channel was agreed (R3-11)
The page draws the speaker on whenever audio was asked for, even when the server never agreed a
format; knowing needs core and the wasm to report the agreement.
Recommended: after the core and wasm tracks land, as a cross-crate change of its own.
**Decided by the maintainer, 2026-11-06:** yes: core and the wasm report the agreement now that their tracks are in; the page's half with the page track's leftovers.
**Built:** in core, the wasm and the page (the speaker waits for `onStatus('audio', 'agreed')`).

### RD-15 The README (the maintainer's rewrite in progress)
Findings against readme.md that the pass leaves to the maintainer's rewrite of it: R1-20 (Steady
typing is now four modes, Automatic the default), R1-73 (an X.509 v1 certificate is refused under
every policy), R1-62 (client licensing is not supported: a licensed RD Session Host is refused
at login), R1-17 (the wasm-pack install line gives 0.13.1), R1-16 (the
openssl pin recipe prints bare base64; `--server-pin` wants `sha256//`), R1-75 (the tag), R2-22
(Firefox 159 pops out into Document Picture-in-Picture), R1-78 (notices), and the known R1-21
(About's "Not published yet" until the repository is public).

### RD-16 Desk checks
- Safari: sound after an automatic reconnect (R2-12's fix resumes the context at the next press).
- WHEEL_STEP_PX (R1-51, known): one notch's deltaY in Chrome and Firefox on Windows, Linux and
  macOS, before the step is changed.

### RD-17 `form-action 'none'` in the page's CSP (R1-22's second layer, Q3-02)
`method="dialog"` stops the early submission in every browser that knows it; Safari before 15.4
and Firefox before 98 do not, and there the card's form still sends the password in a GET. A
`form-action 'none'` directive (CSP 2, known to far older browsers) refuses that navigation and
leaves a dialog submission alone. It extends D-2's policy (remo-proxy/build.rs, the policy tests,
CLAUDE.md's CSP sentence).
Recommended: yes, before the release, with a check in Chrome and Firefox that Connect still works.
**Decided by the maintainer, 2026-11-06:** yes, before the release.
**Built:** in Chrome and Firefox Connect and Enter work as before, and in Chrome a form switched to GET has its navigation refused with a form-action violation.

## Calls the pass made (revisitable; the maintainer let them stand on 2026-11-06)

- The page track runs as one serial chain: its files (index.html, input.mjs, input.test.mjs) are
  shared by nearly every page finding, and CLAUDE.md asks parallel agents for disjoint files.
- CLAUDE.md is edited only on the review branch, by the lead reviewer, before the track whose
  work it describes is merged; the tracks report the rule text they need.
- **DEC-011's unit moved from the Update PDU to the message** (Q2-08): every slow-path Update PDU
  of one I/O channel indication now shares one `UpdateBudget`, so the decoded-bytes bound and the
  line bound hold for the message as they do for a fast-path PDU; one budget a PDU let a message of
  many PDUs decode and write that many times over. The maintainer may take it back.
- **A session keeps one graphics channel, the newest** (Q1-03): a graphics channel opened on a new
  id closes the one before it rather than being refused, so a server that opens its new pipeline
  before closing the old keeps its picture.

