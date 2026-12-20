# Inventory 2026-10-17: documentation and project hygiene

Scope: every document and piece of prose that is not Rust or JS source:
`readme.md`, `CLAUDE.md`, `todo.md`, `docs/architecture.md`,
`docs/test-server.md`, `docs/design/*.md`, `docs/audit/*.md` and
the audit's tool output, the implementation plan, both
crate READMEs (`remo-proxy`, `remo-sdl2`; no other crate has one), every
`Cargo.toml`'s `[package]` metadata, `fuzz/` comments and its Containerfile,
`tools/*` docstrings, the Makefile's comments and `.PHONY`,
`.githooks/pre-commit`, `.claude/settings.json`, `.gitignore`, `fuzz/.gitignore`,
`LICENSE`, and the crate-level `//!` docs of every `lib.rs`/`main.rs`.

Method: the backticked tokens of `CLAUDE.md`, `readme.md`,
`docs/architecture.md`, `docs/test-server.md` and the crate READMEs were checked
by the script below (two passes: the token exists; a `Type::item` or `item()`
is *defined*); every miss was read in context, and those naming something
outside the tree (Chrome, GNOME, macOS, GNOME Remote Desktop, nginx) or a relative
path inside a named crate were dropped. Every `--test`/`--bench` and `-p` named
in those docs was checked to exist (all do), and every commit hash cited in
them, in `todo.md` and in the designs resolved. Both binaries were built
(`REMO_ALLOW_MISSING_ASSETS=1 cargo build -p remo-proxy`, `cargo build -p
remo-sdl2`) and their `--help` compared with every doc. `cargo package
--list` was run for the five crates still to be published, `cargo search
remo` for what crates.io has. `todo.md`, each design's Status, the older
audits' open/"at HEAD" claims, `inventory.md` sections 4 and 5, the fuzz
targets' comments and the crate docs were read against the tree with grep. The
designs and older audits are historical records: only a stale claim presented
as current is reported. No code was changed.

Note for whoever reruns any of this: an interactive shell may make
`grep` a wrapper that skips files it takes as binary, and
`remo-core/src/protocol/nla/fake_server.rs` holds a raw NUL (DC-9), so a
plain `grep` misses it; use `command grep` (the script below calls
`/usr/bin/grep` through `subprocess`, unaffected).

No High finding. The Medium ones: the root README's Mac install line pulls the
FFmpeg the client cannot build against (DC-1); crates.io still serves 0.1.0 of
the proxy and the desktop client, the one that terminated TLS itself, while the
READMEs say `cargo install` (DC-2); `CLAUDE.md` allows `make sdl2` as
"build only", which runs the client (DC-3); `CLAUDE.md`'s "a flag beats its
variable" is wrong for the certificate lists, which add (DC-4); the fmt hook
fires on Bash commands and never on a manifest (DC-5); the pre-commit hook
claims `make lint`'s gates and runs two of five (DC-6); the asset list in four
documents misses `store.mjs` (DC-7); no crate ships its licence text and the
SPDX id is the deprecated `GPL-3.0` (DC-8); a NUL byte hides a source file from
grep (DC-9); and there is no CI (DC-10).

| id | severity | kind | where | finding | evidence | proposed fix | status |
|---|---|---|---|---|---|---|---|
| DC-1 | Medium | contradiction | `readme.md:58` | The macOS install line is `brew install sdl2-compat ffmpeg pkgconf`; Homebrew's `ffmpeg` is not FFmpeg 9, so `ffmpeg-next` fails to compile, as CLAUDE.md warns. | `remo-sdl2/README.md:64,76` insist on "`ffmpeg@9`, not `ffmpeg`"; `make preflight` (`Makefile:256`) prints `brew install sdl2 pkgconf ffmpeg@9`. | `ffmpeg@9`, and the `PKG_CONFIG_PATH` note the sdl2 README gives. | fixed |
| DC-2 | Medium | stale | `readme.md:232-240, 260-267`; `remo-proxy/readme.md:14-18` | Both READMEs give `cargo install remo-proxy` / `remo-sdl2`, which installs 0.1.0: the proxy that terminated the server's TLS and the client without `remo-tls`, not what the files describe. | `cargo search remo`: proxy, sdl2 and core at 0.1.0 only; manifests at 0.2.0. | Say "crates.io has 0.1.0; build from this tree (`make install`) until the 0.2.0 publish". | fixed (root README and remo-proxy/readme.md) |
| DC-3 | Medium | contradiction | `CLAUDE.md:58` | "Run freely" lists `make sdl2` as "(build only)", but the target runs the client against `RDP_HOST`. | `Makefile:214-215`: `sdl2: $(SDL2_OUT)` then `$(SDL2_OUT)`. | List `cargo build -p remo-sdl2 --release` (or a build-only target) there; move `make sdl2` to "ask first". | fixed |
| DC-4 | Medium | contradiction | `CLAUDE.md:110, 118` | "A flag beats its variable, and a variable never cancels a flag" is stated for every option; for `--server-ca` and `--server-pin` the flag and `RDP_SERVER_CA`/`RDP_SERVER_PIN` are added together. | `remo-sdl2/src/config.rs:370-371`; `remo-sdl2/README.md:125-126`; the `--server-ca` help says its variable "is added to". (SD-1 is the bug where a variable *does* cancel a flag.) | Say the certificate lists combine, and the precedence rule covers switches and the clipboard settings. | fixed |
| DC-5 | Medium | contradiction | `.claude/settings.json`; `CLAUDE.md:105` | CLAUDE.md says the hook runs `cargo fmt --all` "after every edit Claude makes". It runs after any Edit, Write *or Bash* call whose path or command text contains `.rs` (a read-only `grep foo.rs` included, so it can rewrite files someone else is editing), and never after a `Cargo.toml` edit. | Matcher `Edit\|Write\|Bash`, then `grep -q '\.rs'` over the command or path. | Matcher `Edit\|Write`, test the path for `\.rs$`; or reword CLAUDE.md to what it does. | fixed |
| DC-6 | Medium | contradiction | `.githooks/pre-commit:4` | "Runs the same gates as `make lint`"; it runs fmt and the workspace clippy, not the three per-crate clippy passes (BT-D4) nor `cargo doc -D warnings`. | `Makefile:421-435` vs the hook body. | Say "fmt and the workspace clippy, a subset of `make lint`", or run `make lint`. | fixed |
| DC-7 | Medium | stale | `CLAUDE.md:18, 125`; `readme.md:116`; `docs/architecture.md:26`; `Makefile:223`; `remo-proxy/build.rs:22-23` | The embedded assets are given as four (index.html, input.mjs, the two wasm files); there are five, `store.mjs` included. `build.rs`'s own doc sends a new asset's route to `src/main.rs`; routes are in `src/lib.rs`, as CLAUDE.md's "four edits" says. | `build.rs:24` `ASSETS: [&str; 5]`; `/store.mjs` route in `remo-proxy/src/lib.rs`. | Add `store.mjs`; "five"; `src/lib.rs`. | fixed |
| DC-8 | Medium | hygiene | every published `Cargo.toml`; `LICENSE` | `license = "GPL-3.0"` is a deprecated SPDX id (crates.io wants `GPL-3.0-only` or `GPL-3.0-or-later`, and nothing in the tree says which was meant), and no crate's package carries the licence text: `LICENSE` is at the root only, outside every package. | `cargo package --list` for core, log, spki, tls, sdl2: no `LICENSE`; `ls remo-*/LICENSE*`: none. | Maintainer decides only/or-later; set it in `[workspace.package]` and inherit; add `license-file` or a `LICENSE` symlink per crate. | fixed (each package ships a copy of LICENSE); deferred: only or or-later, the maintainer's choice |
| DC-9 | Medium | hygiene | `remo-core/src/protocol/nla/fake_server.rs:117` | A literal NUL byte in `b"NTLMSSP<NUL>"` makes `file` call the source "data", so grep wrappers and tools that skip binary files never search it (`verify_mic`, `message_in` come back empty). | Python: one `\0` at byte 5484, the only one in a tracked non-fixture file. | `b"NTLMSSP\0"`. | fixed (with CL-52) |
| DC-10 | Medium | hygiene | repository root | No CI: `make check` runs only by hand. See "CI" below for what a workflow needs and which half runs without SDL2/FFmpeg. | `ls .github`: none. | Add a GitHub Actions workflow (below). | deferred: the work was not yet on a public host, so a workflow could be neither run nor checked here; the CI section below is the plan (todo.md, Project) |
| DC-11 | Low | stale | `CLAUDE.md:218, 237` | "driven through `client.rs`" and "`rdpgfx` (the largest file) in `protocol/rdpgfx.rs`": both are directories (`client/`, `protocol/rdpgfx/`, largest file `rdpgfx/mod.rs`). | `ls remo-core/src/client remo-core/src/protocol/rdpgfx`. | `client/`, `protocol/rdpgfx/`. | fixed |
| DC-12 | Low | stale | `readme.md:63-69, 110-111` | Says wasm-pack must be on `PATH` and prefixes `PATH=$HOME/.cargo/bin:$PATH` to make targets; the Makefile finds it itself. | `Makefile:6-7`; CLAUDE.md (Toolchains); `remo-proxy/readme.md:866`. | Keep the prefix only for a by-hand `wasm-pack test`. | fixed |
| DC-13 | Low | contradiction | `readme.md:285, 319, 323` | `make test_js` "runs `static/input.test.mjs`" (it runs every `static/*.test.mjs`); "73 browser cases" (74 `#[wasm_bindgen_test]`); run the browser tests after touching `{transport,deliver,timer,session}.rs` (CLAUDE.md lists deliver, transport, timer, options and `Desk`; the suites are canvas, deliver, desk, options, transport). | `Makefile:449`; grep of `remo-wasm/tests/*_browser.rs`. | Align with CLAUDE.md; drop the count. | fixed |
| DC-14 | Low | stale | `remo-sdl2/README.md:283-284` | "the pointer … is as soft as it was before High-DPI"; under sdl2-compat over SDL3 the cursor carries a 2x image. | `remo-sdl2/src/sdl3_cursor.rs` (`SDL_AddSurfaceAlternateImage`); CLAUDE.md, SDL2 window section. | Sharp under SDL3, shrunk with a real libSDL2. | fixed |
| DC-15 | Low | contradiction | `remo-sdl2/src/config.rs:56` (`--help`) | `--multimon`'s help says "the display the client started on is the primary"; the code makes SDL display 0 the primary. | `main.rs:651-655` (`open_windows`); `remo-sdl2/README.md:289` says it right. | Correct the help text. | fixed |
| DC-16 | Low | missing | `remo-proxy/src/lib.rs:211, 226, 290` (`--help`); `remo-proxy/readme.md` Options | `--idle-timeout`, `--connect-timeout` and `--max-session-duration` refuse values over 7 days, 5 minutes and 30 days; neither the help nor the README says so. `--max-connections` shows no default (README: 8 × `--max-sessions`). `--server-pin`'s sdl2 help omits that `RDP_SERVER_PIN` adds (`config.rs:132`). | value parsers at `lib.rs:391, 409, 416`. | State the bounds and the default. | fixed (both --help texts and the README's option list) |
| DC-17 | Low | quality | `remo-proxy/src/lib.rs:94-98`; `remo-sdl2/src/config.rs` (same) | A developer note ("An ordinary flag rather than clap's help action, which would print and exit before …") is a doc comment, so it prints under `-h, --help`. | `remo-proxy --help`. | Make it a `//` comment or set `help` explicitly. | fixed |
| DC-18 | Low | missing | `readme.md:250` | The desktop client's optional variables stop at `RDP_SWAP_ALT_META`; `RDP_SERVER_PIN` (which GNOME Remote Desktop needs), `RDP_SERVER_CA`, `RDP_INSECURE_SERVER_TLS`, `RDP_NO_HIGH_DPI`, `RDP_MULTIMON`, `RDP_CLIPBOARD`, `RDP_CLIPBOARD_CONTROLS` are missing and the sdl2 README is linked only for keys. | `remo-sdl2/README.md:107-136`. | Link the sdl2 README's configuration table. | fixed |
| DC-19 | Low | missing | `readme.md` | No user-facing doc names `?debug=1` (only CLAUDE.md and test-server.md) or `?log=` (only the proxy README:849), the two `localStorage` keys and the promise that no password or clipboard text is stored, or the page's keys (Cmd+W passes through, Esc to leave fullscreen, the macOS Command gate, Cmd→Ctrl chords when sharing). | `remo-wasm/src/query.rs:29`; `static/store.mjs`; grep of the READMEs. | A short "Using the page" section in `readme.md`. | fixed |
| DC-20 | Low | missing | `Makefile` | `wasm_cc`, `test_rust`, `all`, `fuzz_image`, `fuzz_image_rebuild` are in no doc (the last is needed after editing `fuzz/Containerfile`, said only in a Makefile comment); the root README omits `install`, `uninstall`, `serve_debug`, `live_*`, `fmt`, `clean`. `wasm` and `proxy` are not in `.PHONY`. No target is duplicated. | `grep -E '^[a-z_]+:' Makefile`; `Makefile:1`. | Name `fuzz_image_rebuild` and `make install` in the README; add the two to `.PHONY`. | fixed |
| DC-21 | Low | stale | `Makefile:314` | The comment says `fuzz_clean` drops "the build volume"; it drops two. | `Makefile:411`. | "the two named volumes". | fixed |
| DC-22 | Low | hygiene | `Makefile:76-87` | `PROXY_SRCS` names `remo-core/src` and its manifest, which the proxy no longer links, so a core edit rebuilds the release proxy. (CLAUDE.md's rule is about missing crates; an extra one is only waste.) | `remo-proxy/Cargo.toml` names `remo-log` and `remo-tls` only. | Drop core from `PROXY_SRCS`. | fixed |
| DC-23 | Low | hygiene | `remo-sdl2/Cargo.toml:17` | `remo-core = { version = "0.1.0" }`: when core moves to 0.2.0 at the publish this must move in the same change, or sdl2 0.2.0 resolves the published 0.1.0 core, which lacks `remo-tls`'s API. | CLAUDE.md, Publishing. | Move both in one commit; add it to todo.md's release entry. | fixed (todo.md's Release entry) |
| DC-24 | Low | hygiene | `remo-{core,log,spki,tls,sdl2,proxy}/Cargo.toml` | Missing for publishing: `readme` (and a README) for core, log, spki, tls; `keywords`, `categories` and `rust-version` for all six; `include` for all but the proxy. `repository` names `github.com/nakagami/rustrdp`, upstream's repository; whether that is the intended public home is the maintainer's call. | `[package]` tables. | `[workspace.package]` with license, repository, edition, rust-version; per-crate description, keywords, categories, readme. | fixed ([workspace.package], keywords, categories, readme, include); deferred: rust-version and the public repository (todo.md, Release) |
| DC-25 | Low | hygiene | `remo-sdl2/tests/sdl2_one_verifier.rs:24` | The packaged crate ships this test, which `#[path]`s `../../remo-tls/tests/support/manifests.rs`, outside the package, so the published crate's tests do not compile. | `cargo package -p remo-sdl2 --list` includes `tests/`. | `exclude = ["tests/sdl2_one_verifier.rs"]` or an `include` list without tests. | fixed (sdl2's include list ships no tests) |
| DC-26 | Low | stale | `todo.md:43, 59, 70, 83` | A test named as holding a fix (`a_desktop_size_refused_at_the_greeter_is_what_…`) was renamed (`a_desktop_size_held_at_the_greeter_…`, `remo-wasm/tests/session_loop.rs:2358`); a closed entry says the desk check "follows" and then that it was done; `rdpgfx/mod.rs:610` no longer is `on_end_frame` (`:1394`); "`canvasCoords` is gone" then "remains … stays". | grep; `canvasCoords` only in `RETIRED_GEOMETRY` (`static/input.test.mjs`). | Fix the name, drop the line number, past-tense the rest. | fixed |
| DC-27 | Low | quality | `todo.md:43, 47, 50` | Closed `[x]` entries carry open follow-ups nothing tracks: "not yet checked against GNOME Remote Desktop", "not yet rerun at the desk" (§ and `<` on an ISO Mac keyboard), "whether GNOME Remote Desktop's NVENC stream declares a reorder is unmeasured". | — | File each as an open item or say it is dropped. | fixed (filed as three open items) |
| DC-28 | Low | stale | `docs/design/2026-09-28-clipboard.md:4-8`; `2026-09-22-web-client-ui.md:119-123` | Status still "wave 6 fixes, with the desk checks and master to come"; web-client-ui says the clipboard is "to be built" and its schema line gains fields "when the build reaches master" (they are already listed). | Merged on 2026-10-02 (todo.md:22). | Status: merged on 2026-10-02. | fixed |
| DC-29 | Low | dead | `docs/design/2026-09-25-browser-multi-monitor.md:7, 1011, 1037, 1300`; `2026-09-28-use-all-screens-window.md:64-67, 496-498` | Superseded without a note: the first says the page's geometry copies (`cursorFit`, `canvasCoords`) stay, which `2026-10-02-page-geometry-onto-core.md` retired; the second's "Settled 1" (the layout stays as sent at login; a larger monitor needs a reconnect), which item 7 (`2026-09-29-use-all-screens-follow.md`) replaced. | Both names in `RETIRED_GEOMETRY`; `desk.follow`; no link to the later doc in either. | One "Superseded in part by …" line in each Status. | fixed |
| DC-30 | Low | quality | `docs/design/2026-09-22-web-client-ui.md`; `2026-09-22-display-control.md:15` | No Status line, so "Today the Display choice applies once, at login" reads as current. | `rdpedisp.rs`, `request_desktop_size` exist. | "Status: built". | fixed |
| DC-31 | Low | stale | `docs/design/2026-09-23-server-pinning.md:77, 119` | The superseded note names `remo-spki::pin_matches`, which never existed under that name; the API is `spki::Pin` (`from_sha256`, `of_certificate`, `sha256`). | No version of the tree ever defined `fn pin_matches` (searched 2026-10-17). | Name `spki::Pin`. | fixed |
| DC-32 | Low | dead | the implementation plan | Done without a note: 100 unticked boxes, while its task list has all 11 tasks completed and the design records its merge on 2026-10-16. | its task list (last updated 2026-10-11). | Status line at the top. | fixed |
| DC-33 | Low | stale | `docs/architecture.md:442` | "the eight `js_sys::Function`s the page passes": nine since `on_clipboard`. | `remo-wasm/src/session.rs:6` says nine. | "nine". | fixed |
| DC-34 | Low | missing | `docs/architecture.md:534-556` | The guard table lacks guards CLAUDE.md names: `sdl2_one_annexb`, `wasm_one_annexb`, `sdl2_one_geometry`, `wasm_one_geometry`, `remo-log/tests/log_cap.rs`, `remo-proxy/tests/proxy_logging.rs`, the `input.test.mjs` guards. | CLAUDE.md "One copy of each rule". | Add the rows, or point at CLAUDE.md's table. | fixed |
| DC-35 | Low | stale | `docs/audit/inventory.md` §4 (`fuzz_extract_rsa_pubkey` row, "Built" paragraph, intro ~483), §5 (wasm paragraph), §7 heading | §4 cites proptests in `remo-spki/tests/certificates.rs` (none; they are in `tests/pinning.rs` and `src/lib.rs`), says "the table below" for the table above, and still advises a `fuzzing` feature or `#[doc(hidden)] pub`, which CLAUDE.md's Fuzzing rule now forbids; §5 says wasm-pack is not installed and no run can close the browser gap (it is, and the suites exist); §7's heading names `clippy-pedantic.txt`, which was not kept, and promises a command its table lacks. | `command grep -c proptest remo-spki/tests/certificates.rs`: 0; `~/.cargo/bin/wasm-pack`. | Dated corrections. | fixed |
| DC-36 | Low | dead | the final coverage report and its `.json` | Nothing references them, though §5's 2026-09-21 numbers (26,123 lines, 1,171 missed) are theirs; every other file there is referenced. | `command grep -rn llvm-cov-final`: no hit. | Cite them in §5 and §7. | fixed |
| DC-37 | Low | stale | `docs/audit/2026-09-30-clip-main-review.md:15`; `core-protocol.md:51-53, 116-118`; `core-security.md:162-168, 256, 332`; `sdl2-client.md:70-72, 119-121`; `wasm-client.md:34-37, 66-68`; `2026-09-campaign.md:57-64, 294-304`; `2026-09-23-proxy-on-macos.md` (MAC-01, -03, -04, -06, -08); `benchmarks.md:35-38, 265-266` | "Now"/"at HEAD"/present-tense claims gone stale: "nothing here is fixed yet" over all-ticked boxes; `rdpgfx.rs` and `client.rs` "still single files"; the proxy depending on `remo-spki`; `cursor.rs` listed beside its removal; eight wasm modules (17); sdl2 still installing `NoCertVerifier` (fixed 2026-09-21); "no `fuzz/` crate"; a publish order without `remo-tls`; macOS tests that "pass" but were deleted on 2026-10-10, when the browser took the server's TLS over, and `split_pem_certificates`; SDL-06 open (fixed 2026-09-20); a bench list without `input`, `annexb` and the wasm `avc`. | Sampled with `command grep` and `ls`. | A dated "since" note at each; the publish order points at CLAUDE.md. | fixed |
| DC-38 | Low | stale | `readme.md:390-393` | "seventeen intended targets … six of them exist": §4 has 16 rows plus a JS row, two marked gone, and `cliprdr` is not a row. | `docs/audit/inventory.md` §4; `fuzz/fuzz_targets/`. | Restate the counts. | fixed |
| DC-39 | Low | stale | `fuzz/fuzz_targets/spki.rs:6-8`; `rdpgfx_dispatch.rs:13`; `remo-core/Cargo.toml:18-19` | The walk "runs in remo-proxy" and spki is its own crate "so that remo-proxy takes the same one": the proxy no longer depends on it (core and `remo-tls` do). RDPGFX cmdIds given as `0x0001..=0x0013`: they run to `0x0018` (the conclusion holds). | `remo-proxy/Cargo.toml`; `rdpgfx/pdu.rs:32-35`. | Name `remo-tls` and the browser; `..=0x0018`. | fixed |
| DC-40 | Low | stale | `remo-core/src/lib.rs:12-18`; `remo-log/src/lib.rs:8`; `CLAUDE.md:24` | Core's docs say the browser "is to" take `display` (it does, through `login_scale`, `Desk`, `OneCanvas`) and its spec list omits MS-RDPEDISP; remo-log's example line shows the proxy on `0.0.0.0:8081` (the default is `127.0.0.1`); CLAUDE.md calls remo-log `env_logger` setup only, though both binaries use its `cli::help_page`. | `remo-proxy/src/lib.rs:107`; `remo-proxy/src/main.rs:25`, `remo-sdl2/src/config.rs:352`. | Fix the three sentences. | fixed |
| DC-41 | Low | missing | `remo-sdl2/src/main.rs:1`; `remo-sdl2/src/lib.rs:44-59`; `remo-wasm/src/lib.rs:8-26` | The desktop client's `main.rs` has no `//!` (the proxy's does); sdl2's "Where things are" omits `foreground`, the wasm's module map omits `options`. | `pub mod foreground` (`sdl2/src/lib.rs:113`), `pub mod options` (`wasm/src/lib.rs:69`). | Add them. | fixed |
| DC-42 | Nit | quality | `CLAUDE.md` Commands (`make lint` line) | Describes `make lint` as fmt + clippy; it also runs `cargo doc -D warnings` (said later under Quality gates only). | `Makefile:435`. | Add "+ cargo doc". | fixed |
| DC-43 | Nit | quality | `tools/wasm_size.py:309` | `--help` prints its description cut mid-sentence ("… by crate and by"), from `__doc__.split("\n")[0]`. | `python3 tools/wasm_size.py --help`. | Use the first paragraph. | fixed |
| DC-45 | Nit | quality | `CLAUDE.md` | Places a new contributor would stumble: "Secure origin is required" is page behaviour filed under Quality gates; "Proxy deployment model" and "The proxy is a pipe after its checks" each state the first-bytes rule and the timeouts; the asset list is in three places (DC-7 is the cost). | — | Keep each rule once, link from the other. | fixed (secure origin moved to Browser page; the deployment model links the pipe section for the first-bytes rule and timeouts; the asset list is build.rs's ASSETS, named in the gotcha) |

## CI (DC-10)

What `make check` needs, measured by what each step builds:

- **Without SDL2 or FFmpeg** (any Linux runner with Rust stable, a C compiler
  for aws-lc-sys and ring, clang that targets wasm32, the
  `wasm32-unknown-unknown` target, and node): `cargo fmt --all --check`;
  `cargo clippy --workspace --exclude remo-sdl2 --all-targets -D warnings`;
  `cargo clippy -p remo-tls --no-default-features` and `-p remo-proxy`;
  `cargo doc --workspace --exclude remo-sdl2 --no-deps` with
  `RUSTDOCFLAGS=-D warnings`; `cargo test --workspace --exclude remo-sdl2`
  (with `REMO_ALLOW_MISSING_ASSETS=1` on every proxy step); `make test_js`;
  `make check_wasm`. The Makefile has no target for this split; a CI job runs
  the commands, or the Makefile grows a `check_no_sdl2`.
- **With SDL2 and FFmpeg 9**: the rest (`remo-sdl2`'s clippy, doc and
  tests, among them `sdl2_one_verifier`, `sdl2_one_annexb`, `sdl2_one_geometry`
  and the `h264.rs` tests). Ubuntu's runners ship FFmpeg 6, so this job runs in
  a `fedora:45` container (`SDL2-devel ffmpeg-free-devel clang-libs`, giving
  libopenh264) or on `macos-latest` with `brew install sdl2 pkgconf ffmpeg@9`
  and Homebrew's llvm for wasm32; the `h264.rs` tests must pass on both builds
  (CLAUDE.md), so both jobs are worth having.
- Not in CI by design: `wasm-pack test --headless --firefox` (could be a third
  job with Firefox and geckodriver), `make fuzz` (podman, nightly; a nightly
  scheduled job could run `make fuzz_all TIME=60`), `make live_*` (need GNOME Remote Desktop).

## Clean

- Stale-reference script over `CLAUDE.md`, `readme.md`, `docs/architecture.md`,
  `docs/test-server.md` and both crate READMEs: every miss other than DC-11 is
  an external name (Chrome, GNOME, macOS, Windows, nginx), a path
  relative to a named crate, or a name stated as removed (`plugin::Plugin`).
  Every `--test`, `--bench` and `-p` in those files resolves, as every commit
  hash they cited then did.
- `docs/architecture.md`: crate list matches the workspace members; core's 13
  dependencies; every path and symbol it names exists, the
  `relay/server_to_browser_plain` bench included; every guard file in its table
  exists.
- Both binaries' `--help` against the READMEs: all 15 proxy flags and their
  defaults (127.0.0.1:8081, 64, 600, 10, 0) and all 8 sdl2 flags with their 11
  variables are documented; every `RDP_*` variable the code reads is in a doc;
  `LIVE_CLIPBOARD_*`/`RDP_TEST_*` are in test-server.md.
- Numbers across CLAUDE.md, the READMEs and the code: proxy caps (64 pins,
  1,024 anchors, 1 MiB frame, 65,715, 128 dials and builds, 30 s header and
  handshake timeouts), core's `CONNECT_TIMEOUT`, clipboard 5 s / 2 s / 1 s / 1
  MiB, redirect budget 3, sdl2's 300 ms / 250 ms / 5 s / 10 s / 30 s.
- The proxy's check order and close codes agree across CLAUDE.md, its README
  and the code. The "Behind an auth gateway" section in
  `remo-proxy/readme.md`, then being written, names routes and strings that
  exist.
- Publishing: the order (spki and log, tls and core, proxy and sdl2) fits every
  sibling dependency; `remo-wasm` is `publish = false`; log, spki and tls are
  not on crates.io; both binaries are 0.2.0; `exclude = ["fuzz"]` and fuzz's
  empty `[workspace]` are in place.
- Fuzzing: `FUZZ_TARGETS`, `fuzz/Cargo.toml`'s bins, `fuzz/fuzz_targets/` and
  `fuzz/seeds/` name the same six targets; the Containerfile, `fuzz/.gitignore`
  and `fuzz/Cargo.toml` comments hold; the entry points INVENTORY §4 names
  exist.
- `.gitignore`: every entry names something that exists here (`__pycache__/`
  covers `tools/__pycache__`); the audit tools' output directory is referenced but for
  DC-36; `tools/browser_repro.py --help` and its doctests,
  `tools/wasm_size.py --self-test`.
- `todo.md`: the one open entry (Release) is open; every other current name it
  gives exists but DC-26's. Design Status lines of frame-acks, multi-monitor,
  use-all-screens-follow, page-geometry-onto-core, browser-tls, proxy-tls and
  server-pinning hold (but DC-31).
- Older audits sampled and holding: `2026-09-20-rules-adoption.md`,
  `2026-09-29-proxy-trace-logs-payloads.md`, the `[x]` items of
  `2026-09-21-nla-mic-regression.md` and `2026-09-23-extended-client-data.md`,
  PRX-03's two open residuals (still open in the code), sampled rows of
  `2026-09-30-server-tls.md` and `2026-10-10-browser-tls.md`.
- Crate docs of `remo-tls`, `remo-spki`, `remo-proxy` (`lib.rs` and
  `main.rs`) agree with CLAUDE.md; every crate but the sdl2 binary has `//!`
  docs.

## Not covered

- The design docs were read for their Status and for names presented as
  current, not line by line; names inside their step-by-step build sections
  that were renamed later (`DESK_CALLS`, `the_desk_takes_its_geometry_from_core`,
  three `a_room_…` tests, `avc.rs`) are history and left out.
- Older audits were sampled, not read in full; DC-37 lists what was found, not
  everything that went stale.
- The implementation plan itself and
  `docs/design/2026-10-17-login-settings-mockups/` (untracked at the time).
- Whether `GPL-3.0` was meant as only or or-later (DC-8) and whether
  `nakagami/rustrdp` is the intended public repository (DC-24): maintainer
  decisions.
- The MSRV: `rust-version` is absent and only rustc 1.99 is on this host; no
  older toolchain was tried.
- A CI workflow was described, not written or run.

## The stale-reference script

Run from the repository root; it prints `doc:line: kind token` for every token
not found, and the second script every `Type::item` or `item()` not defined.

```sh
python3 -I stale_refs.py CLAUDE.md readme.md docs/architecture.md \
    docs/test-server.md remo-*/readme.md
python3 -I stale_defs.py CLAUDE.md readme.md docs/architecture.md \
    docs/test-server.md remo-*/readme.md
```

`stale_refs.py`:

```python
#!/usr/bin/env python3
"""Check every backticked token in the given docs against the tree."""
import os, re, subprocess, sys

SEARCH = [d for d in os.listdir('.') if d.startswith('remo-')]
ROOTS = [f'{d}/{s}' for d in SEARCH for s in ('src', 'tests', 'benches', 'build.rs', 'Cargo.toml')]
ROOTS += ['static', 'Makefile', 'fuzz/fuzz_targets', 'fuzz/Cargo.toml', 'Cargo.toml', 'tools', '.githooks']
ROOTS = [r for r in ROOTS if os.path.exists(r)]
cache = {}

def grep(word):
    if word not in cache:
        cache[word] = subprocess.run(['grep', '-rqwF', '--', word] + ROOTS).returncode == 0
    return cache[word]

def path_exists(tok, doc):
    tok = tok.rstrip('/').split(':')[0].split('#')[0]
    for base in ('.', os.path.dirname(doc)):
        p = os.path.join(base, tok)
        if os.path.exists(p) or subprocess.run(['sh', '-c', f'ls -d {p} >/dev/null 2>&1']).returncode == 0:
            return True
    return bool(subprocess.run(['git', 'ls-files', f'*{tok}'], capture_output=True, text=True).stdout.strip())

def check(tok, doc):
    t = tok.strip()
    if len(t) < 3:
        return None
    m = re.fullmatch(r'make ([a-z_0-9]+).*', t)
    if m:
        return None if subprocess.run(['grep', '-qE', f'^{m.group(1)}:', 'Makefile']).returncode == 0 else 'make-target'
    if re.fullmatch(r'[0-9a-f]{7,40}', t) and re.search(r'[a-f]', t) and re.search(r'[0-9]', t):
        ok = subprocess.run(['git', 'cat-file', '-e', t + '^{commit}'], capture_output=True).returncode == 0
        return None if ok else 'commit'
    if t.startswith('--'):
        flag = re.match(r'--[a-z0-9-]+', t)
        return None if flag and grep(flag.group(0)[2:]) else 'flag'
    if ' ' in t or t.startswith(('http', '<', '0x', '$')) or re.search(r'[=(){}\[\],"\'|]', t.split('(')[0]):
        return None  # a command, value or snippet, not a name
    if '/' in t or re.search(r'\.(rs|md|mjs|js|html|toml|py|json|sh|wasm|pem|lock|yml)$', t):
        return None if t.startswith(('/', '~')) or path_exists(t, doc) else 'path'
    if re.fullmatch(r'[A-Z][A-Z0-9_]{2,}', t):
        return None if grep(t) else 'const/env'
    parts = [n for n in re.split(r'::|\.', t.rstrip('()')) if n]
    if not parts:
        return None
    last = parts[-1].rstrip('()!')
    if not re.fullmatch(r'[A-Za-z_][A-Za-z0-9_-]*', last) or len(last) < 3:
        return None
    return None if grep(last) else 'ident'

for doc in sys.argv[1:]:
    fence = False
    for n, line in enumerate(open(doc), 1):
        if line.lstrip().startswith('```'):
            fence = not fence
            continue
        if not fence:
            for tok in re.findall(r'`([^`]+)`', line):
                kind = check(tok, doc)
                if kind:
                    print(f'{doc}:{n}: {kind} `{tok}`')
```

`stale_defs.py`:

```python
"""A name written as `Type::item`, `module::item` or `item()` must be defined
somewhere (fn/struct/enum/trait/type/mod/const/static/function/class/let/def,
a JS method or key), not merely mentioned."""
import os, re, subprocess, sys
ROOTS = [r for r in ['static', 'Makefile', 'fuzz/fuzz_targets', 'tools', '.githooks']
         + [f'{d}/{s}' for d in os.listdir('.') if d.startswith('remo-')
            for s in ('src', 'tests', 'benches', 'build.rs')] if os.path.exists(r)]

def defined(n):
    e = re.escape(n)
    pat = (rf'(fn|struct|enum|trait|type|mod|const|static|function|class|let|def|macro_rules!)\s+{e}\b'
           rf'|\b{e}\s*(\(|:|=)[^=]|^\s*{e}\s*[,(]|\b{e}\s*\{{')
    return subprocess.run(['grep', '-rqE', pat] + ROOTS).returncode == 0

for doc in sys.argv[1:]:
    fence = False
    for n, line in enumerate(open(doc), 1):
        if line.lstrip().startswith('```'):
            fence = not fence
            continue
        if fence:
            continue
        for tok in re.findall(r'`([^`]+)`', line):
            if ' ' in tok or '/' in tok or not ('::' in tok or tok.endswith('()')):
                continue
            parts = [p for p in re.split(r'::|\.', tok.rstrip('()')) if p]
            last = re.sub(r'[^A-Za-z0-9_]', '', parts[-1].split('(')[0].split('<')[0]) if parts else ''
            if len(last) >= 3 and re.match(r'[A-Za-z_]', last) and not defined(last):
                print(f'{doc}:{n}: undefined `{tok}`')
```

Output on 2026-10-17, after dropping external names: CLAUDE.md:237
`protocol/rdpgfx.rs` (DC-11). The `client.rs` half of DC-11 is not caught (the
bare file name matches `remo-tls/tests/web_client.rs` through `git
ls-files '*client.rs'`); it was found by reading.
