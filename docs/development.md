# Developing remo

How to build, test, measure and fuzz the tree. The [README](../readme.md) is
what remo does and how to deploy it; [architecture.md](architecture.md)
explains the design and the trade-offs behind it; [test-server.md](test-server.md)
is the gnome-remote-desktop server the work is checked against; and
`CLAUDE.md` holds the working rules, with the reasons in `docs/design/` and
`docs/audit/`.

## Crates

- `remo-core`: the RDP protocol library. No I/O, no codec, no rendering;
  compiles for native and for `wasm32-unknown-unknown`.
- `remo-wasm`: the browser frontend (`cdylib` + `rlib`, built with
  wasm-pack).
- `remo-proxy`: WebSocket-to-TCP relay and static web server; embeds the
  page and the WASM bundle.
- `remo-log`: the shared `env_logger` setup for the proxy, which the live
  checks install too.
- `remo-spki`: the one checked X.509 `subjectPublicKey` walk, with no
  dependencies of its own.
- `remo-tls`: the one check of the RDP server's certificate, for every
  client: the browser through its `web::Client` (rustls on ring), the live
  checks through its `native` handshake (rustls on aws-lc-rs), and the proxy
  takes only its base, the policy it sends the browser.
- `remo-live`: the checks against a real server (`make live_login`,
  `make live_clipboard`), with a TCP/TLS transport of their own. A test
  harness, not a client.

## Prerequisites

The Rust side needs nothing unusual: this tree builds with a distribution
`cargo`/`rustc` (1.99.0 here), with `rustfmt` and `clippy` installed
alongside it. No system library is needed. The rest is what actually bites
on a fresh machine; `make preflight` checks the two that a build needs beyond
cargo, a clang that targets wasm32 and, on x86_64 Linux, `lld`.

**wasm-pack** 0.15 builds the browser bundle (`make wasm`, `make serve*`,
`make install`). `cargo install` puts it in `~/.cargo/bin`, which a
distribution Rust does not add to `PATH`; the Makefile looks there itself,
so its targets need no prefix. Only a `wasm-pack` run by hand (the browser
tests below) needs `~/.cargo/bin` on `PATH`. Install the version the tree is
built and gated with if you do not have it (the installer script on
rustwasm.github.io still gives 0.13.1):

```sh
cargo install wasm-pack --locked --version 0.15.0
```

**The `wasm32-unknown-unknown` standard library** is needed for
`make check_wasm`, which is part of the gate, and for the browser bundle.
With rustup that is `rustup target add wasm32-unknown-unknown`; with a
distribution toolchain it is a package —
`rust-std-static-wasm32-unknown-unknown` on Fedora. Either way,
`cargo build -p remo-core --target wasm32-unknown-unknown` is the check
that it is there.

**A clang that targets wasm32**, for the browser crate's wasm32 builds
(`make check_wasm`, `make wasm`, the browser tests): the browser does the RDP
server's TLS with rustls on ring, and ring has C that is compiled for wasm32.
Fedora's `clang` targets wasm32 with no setting. Apple's cannot ("No
available targets are compatible with triple wasm32-unknown-unknown"), so on
a Mac `brew install llvm`, which is keg-only: the Makefile finds it in
`/opt/homebrew/opt/llvm/bin` (or `/usr/local/opt/llvm/bin`) and points
`CC_wasm32_unknown_unknown` at its `clang` for its own wasm32 targets. A
`cargo` or `wasm-pack` run by hand for wasm32 on a Mac needs
`CC_wasm32_unknown_unknown=$(brew --prefix llvm)/bin/clang` in the
environment. `make preflight` reports a clang that cannot do it.

**lld**, on x86_64 Linux only: `.cargo/config.toml` links that target with
it, which roughly halves an incremental test build (`lld` on Fedora, Debian
and Ubuntu alike; `make preflight` says when it is missing). macOS keeps
Apple's linker.

**A JavaScript runtime** — `node` or `deno`, whichever is installed — runs
the browser input-helper tests (`make test_js`). Neither fails the gate
rather than skipping it. gjs is not enough: it lacks the web APIs the tests
use (`Event`, `crypto`, `structuredClone`, web streams).

**Python 3** runs the browser harness's doctests (`make test_tools`): its
rules and its copies of the page's strings. It also runs the Makefile's own
recipes that no build runs, each in a scratch copy with stubs for what it
calls (`tools/makefile_test.py`). Without it the gate fails rather than
skipping them.

**Headless Firefox** is needed only for the browser tests, which are opt-in;
see [Tests](#tests).

## Building

The browser bundle and the proxy that serves it, in the way that actually works:

```sh
make wasm                                # -> static/pkg/rdp_wasm.js, rdp_wasm_bg.wasm
make proxy                               # -> target/release/remo-proxy
```

`make proxy` is not a convenience wrapper. `remo-proxy/build.rs` panics unless
every file of its `ASSETS` list is in `remo-proxy/assets/` (the page, its
modules, both workers, the favicon, the third-party notices, the build's
`version.json` and the two WASM files), and the Makefile is what puts them
there: it copies them from `static/` and `static/pkg/`, and writes
`version.json` from git. The build writes them as served under its `OUT_DIR`,
the page's and the scripts' comment lines blanked, and `remo-proxy/src/lib.rs`
embeds those copies with `include_bytes!`. A plain `cargo build -p remo-proxy`
on a clean tree therefore fails. If the copy ever looks wrong, `ls static/pkg`
after `make wasm` is the first thing to check. `make clean` removes every
build output, `static/pkg` and `remo-proxy/assets` included.

For builds that do not need the real page — lint, tests, benchmarks —
`REMO_ALLOW_MISSING_ASSETS=1` makes the build script substitute empty
placeholders in `OUT_DIR`. `make lint` and `make test` set it themselves. Real
builds never do.

`target/` grows with every toolchain, profile and feature set it has built
(tens of gigabytes after a few weeks). To rebuild only this tree's crates and
keep the dependencies, `cargo clean -p remo-core -p remo-wasm -p
remo-proxy -p remo-tls -p remo-spki -p remo-log -p remo-live`;
to put the build somewhere else (another disk, or one directory shared by
several checkouts, which then build one at a time), set `CARGO_TARGET_DIR`.
The Makefile names its outputs under `target/`, so its build and serve
targets do not follow it. `make check_timed` shows which step
of the gate the time goes to.

## A development server

```sh
make serve RDP_ALLOW=rdp.example:3389
```

`make serve_debug` is the same with a debug build of the proxy. Open
http://localhost:8081 in a browser. The proxy binds loopback by default
because it is meant to sit behind an auth gateway; `make serve LISTEN=0.0.0.0`
exposes it on purpose, and `make serve_tls` (HTTPS for other machines) needs an
explicit `LISTEN=<address>`.

The proxy flags, the allowlist and the certificate policy are described in
the [README](../readme.md#configuration) and, in full, in the
[proxy README](../remo-proxy/readme.md).

## Tests

`make check` is the gate, and it is what "done" means for a change. It runs
`cargo fmt --check`, clippy over every target with `-D warnings`, `cargo doc`
with `RUSTDOCFLAGS=-D warnings`, the Rust tests, the JavaScript tests, the
browser harness's doctests and the Makefile's recipe tests, the two
`wasm32-unknown-unknown` builds, the fuzz crate's lint and tests
(`make check_fuzz`), and last, once every other step is done, a sweep of
build artifacts nothing has used for three days (`make sweep`, with
`cargo-sweep` when it is installed and where a read moves a file's access
time, which it dates artifacts by):

```sh
make check
```

Its parts, when you want one of them on its own:

```sh
make lint                                        # fmt + clippy + doc build
make test                                        # Rust tests + JS tests + test_tools
make test_js                                     # every static/*.test.mjs, in node or deno
make test_tools                                  # the tools' doctests and the Makefile's recipe tests, in python3
make fmt                                         # apply rustfmt
make check_wasm                                  # core + wasm crate for wasm32
REMO_ALLOW_MISSING_ASSETS=1 cargo test --workspace
cargo test -p remo-core zgfx                  # one filter
```

Two checks need a real RDP server and are not part of the gate:
`make live_login` logs in with the `RDP_*` variables (`RDP_HOST`,
`RDP_PORT`, `RDP_USER`, `RDP_PASSWORD`, optionally `RDP_DOMAIN`,
`RDP_WINDOW_SIZE` and the certificate policy: `RDP_SERVER_PIN`, which a
gnome-remote-desktop host needs, `RDP_SERVER_CA` or
`RDP_INSECURE_SERVER_TLS`), and `make live_clipboard` runs core's clipboard
against gnome-remote-desktop as a test account. Both are ignored tests in
`remo-live`, which dials through `remo-tls`'s `native` handshake and
decodes no video. [docs/test-server.md](test-server.md) has the server
and the variables each one reads.

### The test suite

What the page draws, plays and takes as input is held to something that knows
the answer, on recordings of real servers and live against them
([docs/design/2026-11-17-the-test-suite.md](design/2026-11-17-the-test-suite.md)).
None of it is part of the gate, since a recording is the remote screen and
none is in the tree: recordings live under `recordings/`, which git ignores.
The replays need podman and Chrome.

```sh
make suite_record                # record a real server's whole session (live_login's variables, SESSION_RECORD_OUT)
make suite_replay                # every recording replayed to the page as it ships, its canvas held to FreeRDP's picture
make suite_decoders              # each recording's ClearCodec, Planar and Progressive streams held to FreeRDP's decoders
make suite_motion                # every picture the page shows while a scene moves, held to FreeRDP's frames
make suite_lag                   # what the page takes to show each picture, held to the budget
make suite_view CAPTURE=<file>   # play one recording in your own browser
```

`tools/suite/live.py` is the live half: the page signs in to a real server
and each press, key, sound, desktop size, clipboard copy and reconnect is held
to what the guest's own side says.

### Browser tests

`remo-wasm`'s glue — `WsTransport`, the callbacks into JS, the browser
clock, the `connect` entry point — cannot be reached from `cargo test`, which
runs natively, where there is no JS to call into. Those are
`wasm-bindgen-test` suites that need a real headless browser:

```sh
PATH=$HOME/.cargo/bin:$PATH REMO_ALLOW_MISSING_ASSETS=1 \
    wasm-pack test --headless --firefox remo-wasm
```

On a Mac, put `CC_wasm32_unknown_unknown=$(brew --prefix llvm)/bin/clang` in
front as well: the build compiles ring's C for wasm32, and this runs outside
the Makefile, which would set it (Prerequisites).

They are the eight `*_browser.rs` suites under `remo-wasm/tests` (cancel,
canvas, deliver, desk, logger, options, transport, webcrypto). They are deliberately **not** part of
`make check`, which only compiles them: the gate has to keep working on a
machine with no browser installed, so run them by hand when you touch what
they exercise, `remo-wasm/src/{deliver,transport,timer,options,canvas}.rs`
or the `Desk` class in `lib.rs` (CLAUDE.md, Working rules).
Use `--firefox`; `--chrome` is not used here, because the bundled chromedriver
trails the installed Chrome.

Note also that `cargo llvm-cov` cannot instrument wasm32 on this host, so
these tests raise confidence without moving the coverage number.

## Benchmarks

`criterion`, with the benches under each crate's `benches/`. A change's
before and after numbers go in its commit message (CLAUDE.md, Working
rules); run both on the same machine, back to back.

```sh
REMO_ALLOW_MISSING_ASSETS=1 cargo bench -p remo-core     # annexb, bitmap, gfx_codecs, input, legacy_bitmap, ntlm, rdpgfx, rle, tpkt, zgfx
REMO_ALLOW_MISSING_ASSETS=1 cargo bench -p remo-proxy    # relay
cargo bench -p remo-wasm                                    # avc, transport

cargo bench -p remo-core --bench bitmap                     # one group
cargo bench -p remo-core --bench bitmap -- 32bpp_1280x800   # one benchmark
cargo bench -p remo-core --bench tpkt -- --quick            # a fast sanity run
```

Criterion stores its own baselines under `target/criterion/`, which is not in
git: the run just finished is `new/`, the one before it `base/`, so a second
run reports the change against the first.

The rule for changing anything on a hot path is in `CLAUDE.md`: commit the
benchmark first, against unchanged code, then the change, with both numbers in
its commit message. A number produced afterwards has nothing to be compared
against.

## Fuzzing

`cargo-fuzz` targets for the parsers that read the most attacker-controlled
structure: the ZGFX decompressor, the bitmap RLE decoder, the RDPGFX command
dispatcher, the CredSSP TSRequest exchange, the X.509 `subjectPublicKey`
walker, the clipboard handler (`cliprdr`, whose input's first byte picks
the control-character mode), and since 2026-10-31 every parser of the
connection sequence and the session (the X.224 confirm, the GCC response,
the whole login, RDSTLS, fast-path updates, auto-detect, display control
and a ready session's whole stream), and since 2026-11-21 the graphics
channel a command at a time and each of its bitmap codecs alone, the H.264
parameter set's rewrite, the proxy's rule for a target's name, and a session
with every channel the browser names. They live in `fuzz/`, which is **not** a workspace member, because
libFuzzer needs a nightly `-Z sanitizer=address` and this tree builds on
stable. The toolchain is therefore containerised and podman is the only thing
you need installed. Each target is a thin libFuzzer entry to a driver in
`fuzz/src/`, which the stable toolchain can compile, so `make check` lints the
crate and runs its tests (`make check_fuzz`) without podman.

```sh
make fuzz                        # zgfx, 60 seconds
make fuzz TARGET=rle TIME=300    # one target, five minutes
make fuzz_all TIME=300           # every target in turn
make fuzz FUZZ_MEMORY=8g         # a smaller container (podman's --memory, 16g unless set)
make fuzz FUZZ_MEMORY_TOTAL=32G FUZZ_CPUS=8   # what every fuzz container shares (a quarter of the memory, half the processors unless set)
make fuzz_seed                   # rewrite fuzz/seeds/ from the tree's own fixtures
make fuzz_list                   # what cargo-fuzz sees
make fuzz_image_rebuild          # rebuild the image after editing fuzz/Containerfile
make fuzz_clean                  # drop the image and the two named volumes
```

The image builds itself on first use, a minute or two, mostly the base image
download. The corpus accumulates on the host in `fuzz/corpus/`, which is
gitignored; `fuzz/seeds/` is committed and passed as a read-only second
corpus, so a run never edits it; `fuzz/artifacts/<target>/` is a third, so a
run replays every crash found so far before it mutates anything. Each
container runs under podman's `--memory` (`FUZZ_MEMORY`, 16g unless set), so a
target or a build that allocates without bound ends alone rather than with the
host; libFuzzer's own 2 GiB `-rss_limit_mb` stands inside it.

Every container of fuzz work is started by `tools/fuzz_run.sh`, which is
`podman run` under one total for all of them: on a computer whose podman is
local it puts the container in `remo-fuzz.slice` of your systemd user
manager, held to `FUZZ_MEMORY_TOTAL` with no swap and to `FUZZ_CPUS`
processors, and marks it the first to go when the whole computer runs short
(`--oom-score-adj=1000`). Several runs at once, or a script of your own that
starts many, share that total, so call the script wherever you would call
`podman run` for fuzz work, for a program you feed a fuzzer's output too. A
total that cannot be set starts nothing. On a Mac the `podman machine`'s own
memory is the bound.

A crash writes its reproducer to `fuzz/artifacts/<target>/`, which **is**
tracked, because that file is the finding. Shrink it with `cargo fuzz tmin`,
then fix it in its own commit with the artifact as the regression test,
which `make check` runs from then on.

The fuzz runs are not part of `make check`: the gate has to keep working on a
machine without podman, and a fuzzer has no natural end. The crate's lint and
its tests are (`make check_fuzz`): every target's driver under the workspace's
lint policy, and every tracked crash replayed through its target. Section 4 of
[docs/audit/inventory.md](audit/inventory.md) specifies sixteen
cargo-fuzz targets, with the entry point and corpus source for each (two of
them since gone with the code they named), plus property tests for the page's
JS helpers. Twenty-five targets exist today, which `make fuzz_list` names and
`CLAUDE.md`'s Fuzzing section describes: the table's, less the two gone with
their code, and `cliprdr`, `rdpsnd`, `drdynvc`, `policy_frame`, `redirection`,
`login`, `x224_confirm`, `gcc_response`, `fastpath`, `session`, `autodetect`,
`rdpedisp`, `rdstls`, `gfx_ops`, `gfx_clear`, `gfx_planar`, `gfx_progressive`,
`avc_sps`, `session_all` and `frame_name`, which came after it.

