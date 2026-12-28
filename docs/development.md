# Developing remo

This page shows you how to build remo, run its tests, measure its
performance and fuzz its parsers.

The [architecture](architecture.md) page explains how the code is put
together and why, and describes each of the seven crates. The
[testing guides](testing/readme.md) cover the GNOME Remote Desktop server
the work is checked against, and the checks that need a real server or
browser. The working rules are in `CLAUDE.md`, with the
reasons behind them in `docs/design/` and `docs/audit/`.

## Prerequisites

| Tool | Needed for |
|---|---|
| Rust 1.99 or newer, with `rustfmt` and `clippy` | Everything. A distribution's packaged Rust works as well as rustup's. |
| The `wasm32-unknown-unknown` standard library | remo-client, and `make check_wasm`, which is part of the gate. |
| [wasm-pack](https://crates.io/crates/wasm-pack) 0.15 | Building remo-client. |
| A clang that targets wasm32 | ring's C code, which remo-client's TLS compiles for wasm32. |
| `lld`, on x86_64 Linux | Linking. `.cargo/config.toml` uses it there, which roughly halves an incremental test build. |
| `node` or `deno` | The page's JavaScript tests (`make test_js`). |
| Python 3 | The tools' tests (`make test_tools`). |
| shellcheck and ruff | Checking shell scripts and Python, as [code style for scripts](#code-style-for-scripts) describes. |
| Headless Firefox | Only the browser tests, which are run by hand. |

No system library is needed. Without `node` or `deno`, Python, shellcheck or
ruff, the gate fails rather than skipping those checks.

On Fedora 44 or 45:

```bash
# The compilers, Rust and its wasm32 standard library, the test runtimes
# and the scripts' checkers
$ > sudo dnf install git make gcc gcc-c++ clang lld cargo rustc rustfmt clippy \
                     rust-std-static-wasm32-unknown-unknown nodejs python3 \
                     ShellCheck ruff

# wasm-pack, into ~/.cargo/bin
$ > cargo install --locked wasm-pack --version 0.15.0

# Check the compiler and linker the build needs
$ > make preflight
```

On a Mac, with [rustup](https://rustup.rs/) and [Homebrew](https://brew.sh/):

```bash
# Rust's wasm32 standard library
$ > rustup target add wasm32-unknown-unknown

# A clang that targets wasm32, the test runtimes and the scripts' checkers
$ > brew install llvm node python shellcheck ruff

# wasm-pack, into ~/.cargo/bin
$ > cargo install --locked wasm-pack --version 0.15.0

# Check the compiler and linker the build needs
$ > make preflight
```

A few things to know about these tools:

- `make preflight` checks the two things a build needs beyond cargo: a clang
  that targets wasm32 and, on x86_64 Linux, `lld`.
- `cargo install` puts wasm-pack in `~/.cargo/bin`, which a distribution's
  Rust does not add to `PATH`. The Makefile looks there itself, so its
  targets need nothing more. Only a `wasm-pack` you run by hand, such as for
  the browser tests, needs `~/.cargo/bin` on your `PATH`.
- Install wasm-pack with `cargo install` as above. The installer script on
  wasm-pack's website still gives an older version.
- Apple's own clang cannot target wasm32, which is why a Mac needs
  Homebrew's llvm. The Makefile finds it in `/opt/homebrew/opt/llvm/bin` or
  `/usr/local/opt/llvm/bin` and uses it for its own wasm32 builds. A `cargo`
  or `wasm-pack` you run by hand for wasm32 on a Mac needs
  `CC_wasm32_unknown_unknown=$(brew --prefix llvm)/bin/clang` in front of it.
- `cargo build -p remo-core --target wasm32-unknown-unknown` checks that the
  wasm32 standard library is there.
- gjs cannot run the JavaScript tests: it lacks the web APIs they use.

## Building

```bash
# Build remo-client, into static/pkg/
$ > make wasm

# Build the proxy, with remo-client built into it, into target/release/remo-proxy
$ > make proxy
```

> [!IMPORTANT]
> Always build the proxy through the Makefile. A plain
> `cargo build -p remo-proxy` fails on a clean tree.

The proxy's build script (`remo-proxy/build.rs`) stops unless every file it
embeds is in `remo-proxy/assets/`: the page, its scripts, both workers, the
images, the third-party notices, the build's `version.json` and remo-client's
two WebAssembly files. The Makefile puts them there, copying them from
`static/` and `static/pkg/`, and writes `version.json` from git.

- If the copy ever looks wrong, `ls static/pkg` after `make wasm` is the
  first thing to check.
- For builds that do not need the real page, such as lint, tests and
  benchmarks, `REMO_ALLOW_MISSING_ASSETS=1` makes the build script use empty
  stand-ins. `make lint` and `make test` set it themselves; real builds never
  do.
- `make clean` removes every build output, `static/pkg` and
  `remo-proxy/assets` included.

### Keeping target/ small

`target/` grows with every toolchain, profile and set of features it builds.
`make check` ends by sweeping away build files that nothing has used for
three days, with `cargo-sweep` when it is installed. Besides that:

- To rebuild only this project's crates and keep the dependencies:

  ```bash
  $ > cargo clean -p remo-core -p remo-wasm -p remo-proxy -p remo-tls \
                  -p remo-spki -p remo-log -p remo-live
  ```

- To put the build somewhere else, such as another disk, set
  `CARGO_TARGET_DIR`. The Makefile names its outputs under `target/`, so its
  build and serve targets do not follow it.
- `make check_timed` shows which step of the gate the time goes to.

## Code style for scripts

Scripts follow a style guide, and a change to one is not done until its
checker passes:

- Shell scripts follow
  [Google's Shell Style Guide](https://google.github.io/styleguide/shellguide.html):
  Bash, two-space indents, lines within 80 columns, a comment block over
  each function, `[[ ]]` for tests, `local` variables, and a `main` function
  called last.
- Python follows [pep 8](https://peps.python.org/pep-0008/), through ruff's
  formatter and linter as `ruff.toml` sets them: 79 columns, with long
  string literals left as they are.
- A Containerfile keeps to 80 columns with one command a line, ends each of
  a `RUN`'s commands with `&&\`, starts every `RUN` with
  `set -euo pipefail`, keeps versions and checksums in `ARG`s at the top,
  pins base images by digest, and has a comment with a blank line above it
  over each step. CLAUDE.md lists the rule in full.

```bash
# Check every shell script and the Python, as the gate does
$ > make lint_scripts

# Format the Python
$ > ruff format
```

- `make lint`, and so `make check`, runs `make lint_scripts` first, and
  fails if shellcheck or ruff is not installed.
- A new shell script goes into `SHELL_SCRIPTS` in the Makefile. A test finds
  every script by its first line and fails if one is missing from the list.

## A development server

```bash
# Build everything and serve it on http://localhost:8081, allowing one RDP server
$ > make serve RDP_ALLOW=rdp.example:3389
```

- `RDP_ALLOW` takes several targets separated by spaces, each passed to the
  proxy as `--allow`, and `RDP_ALLOW_CIDR` does the same for `--allow-cidr`.
- `make serve_debug` is the same with a debug build of the proxy.
- The server listens on loopback by default. `make serve LISTEN=0.0.0.0`
  opens it to other computers on purpose.
- `make serve_tls LISTEN=<address>` serves HTTPS on port 9000, with a
  self-signed certificate `make cert` makes, for browsers on other
  computers.
- Every serve target first stops whatever listens on its port.

The proxy's flags, the allowlist and the certificate policy are described in
the [configuration guide](configuration.md), and in full
in the [proxy reference](proxy.md).

## Tests

### The gate

`make check` is the gate, and it is what "done" means for a change:

```bash
$ > make check
```

It runs:

1. shellcheck and ruff over the scripts, `cargo fmt --check`, clippy over
   every target with `-D warnings`, and `cargo doc` with
   `RUSTDOCFLAGS=-D warnings`;
2. the Rust tests, the JavaScript tests, the tools' tests and the Makefile's
   own recipe tests;
3. the two `wasm32-unknown-unknown` builds;
4. the fuzz crate's lint and tests (`make check_fuzz`);
5. a check that the third-party notices match `Cargo.lock`;
6. last, once everything else is done, a sweep of build files nothing has
   used for three days (`make sweep`).

### Running one part

```bash
# The scripts' checkers, formatting, clippy and the doc build
$ > make lint

# The Rust, JavaScript and tools' tests
$ > make test

# Every static/*.test.mjs, in node or deno
$ > make test_js

# The tools' tests and the Makefile's recipe tests, in Python
$ > make test_tools

# Core and the browser crate, built for wasm32
$ > make check_wasm

# Apply rustfmt
$ > make fmt

# The Rust tests alone
$ > REMO_ALLOW_MISSING_ASSETS=1 cargo test --workspace

# Only the tests whose names contain zgfx
$ > cargo test -p remo-core zgfx
```

### Checks against a real server

Three checks need a real RDP server, so they are not part of the gate. All
three are ignored tests in `remo-live`, which connects through `remo-tls`'s
`native` handshake and decodes no video.

```bash
# Sign in to a real server
$ > make live_login

# Run core's clipboard against gnome-remote-desktop, as a test account
$ > make live_clipboard

# Record a real server's graphics channel, for the decoder checks
$ > make live_capture
```

`make live_login` and `make live_capture` read these variables:

| Variable | What it is |
|---|---|
| `RDP_HOST`, `RDP_PORT` | The server. |
| `RDP_USER`, `RDP_PASSWORD` | The credentials. |
| `RDP_DOMAIN` | The domain, if any. |
| `RDP_WINDOW_SIZE` | The desktop size to ask for. |
| `RDP_SERVER_PIN`, `RDP_SERVER_CA` or `RDP_INSECURE_SERVER_TLS` | How to check the server's certificate. A GNOME Remote Desktop server needs `RDP_SERVER_PIN`. |

The [test server guide](testing/test-server.md) describes the server, and
the [clipboard guide](testing/clipboard.md) the variables `live_clipboard`
reads.

### The test suite

The test suite holds what the page draws, plays and takes as input to
something that knows the answer, on recordings of real servers and live
against them. Its design is [the test suite](design/2026-11-17-the-test-suite.md).

None of it is part of the gate, since a recording holds the remote screen
and none is kept in the repository. Recordings live under `recordings/`,
which git ignores. The replays need podman and Chrome.

```bash
# Record a real server's whole session (live_login's variables, and SESSION_RECORD_OUT)
$ > make suite_record

# Replay every recording to the page as it ships, and compare its picture with FreeRDP's
$ > make suite_replay

# Compare each recording's ClearCodec, Planar and Progressive streams with FreeRDP's decoders
$ > make suite_decoders

# Compare every picture the page shows while a scene moves with FreeRDP's frames
$ > make suite_motion

# Check how long the page takes to show each picture
$ > make suite_lag

# Play one recording in your own browser
$ > make suite_view CAPTURE=<file>
```

`tools/suite/live.py` is the live half: the page signs in to a real server,
and each click, key, sound, desktop size, clipboard copy, reconnect, shared
device, print and shared folder is checked against what the remote computer's
own side says. `live.py --help` names its checks, and the
[testing guides](testing/readme.md) cover the ones that need something set
up.

### Browser tests

`remo-wasm`'s browser glue, such as `WsTransport`, the callbacks into
JavaScript, the browser's clock and the `connect` entry point, cannot be
reached from `cargo test`, which runs natively with no JavaScript to call
into. Those tests are `wasm-bindgen-test` suites that need a real headless
browser:

```bash
# Run the browser tests in headless Firefox
$ > PATH=$HOME/.cargo/bin:$PATH REMO_ALLOW_MISSING_ASSETS=1 \
        wasm-pack test --headless --firefox remo-wasm
```

On a Mac, put `CC_wasm32_unknown_unknown=$(brew --prefix llvm)/bin/clang` in
front as well, since the build compiles ring's C code for wasm32 and this
runs outside the Makefile.

- They are the ten `*_browser.rs` suites under `remo-wasm/tests`: cancel,
  canvas, deliver, desk, logger, options, text, timer, transport and
  webcrypto.
- They are not part of `make check`, which only compiles them, so that the
  gate keeps working on a computer with no browser. Run them by hand when
  you change what they cover: `remo-wasm/src/{deliver,transport,timer,options,canvas}.rs`
  or the `Desk` class in `lib.rs`.
- Use `--firefox`. `--chrome` does not work here, because wasm-pack's
  bundled chromedriver lags behind the installed Chrome.
- `cargo llvm-cov` cannot measure coverage of wasm32 code, so these tests do
  not move the coverage number.

## Benchmarks

The benchmarks use `criterion`, with each crate's benchmarks under its
`benches/` directory:

```bash
# Every benchmark of core: annexb, bitmap, cliprdr, gfx_codecs, input, legacy_bitmap, ntlm, rdpgfx, rle, tpkt, zgfx
$ > REMO_ALLOW_MISSING_ASSETS=1 cargo bench -p remo-core

# The proxy's relay
$ > REMO_ALLOW_MISSING_ASSETS=1 cargo bench -p remo-proxy

# The browser crate's: avc, transport
$ > cargo bench -p remo-wasm

# One group of benchmarks
$ > cargo bench -p remo-core --bench bitmap

# One benchmark
$ > cargo bench -p remo-core --bench bitmap -- 32bpp_1280x800

# A quick sanity run
$ > cargo bench -p remo-core --bench tpkt -- --quick
```

Criterion keeps its own baselines under `target/criterion/`, which is not in
git: the run just finished is `new/` and the one before it `base/`, so a
second run reports the change against the first.

> [!IMPORTANT]
> A change on a hot path needs a benchmark run before and after it. Commit
> the benchmark first, against the unchanged code, then the change, with
> both numbers in its commit message, and run both on the same computer,
> one straight after the other. A number measured afterwards has nothing to
> be compared with.

## Fuzzing

The fuzz targets feed random input to the parsers that read the most data a
server or a client controls:

- the graphics channel: ZGFX, the command dispatcher, each bitmap codec on
  its own, a command at a time, and the H.264 parameter set's rewrite;
- the bitmap RLE decoder;
- the whole sign-in: the X.224 confirm, the GCC response, CredSSP, RDSTLS
  and the full login;
- a session's whole stream: fast-path updates, auto-detect, display control,
  sound, dynamic channels, the clipboard, device redirection with a printer
  and with a folder, and a session with every channel the browser names;
- the certificate key reader, the proxy's certificate policy message, a
  server redirection, and the proxy's rule for a target's name.

There are 27 targets, which `make fuzz_list` names.

They live in `fuzz/`, which is not a workspace member, because libFuzzer
needs nightly Rust's `-Z sanitizer=address` and the rest of the project
builds on stable. So the fuzzing toolchain runs in a container, and podman is
all you need installed. Each target is a thin libFuzzer entry to a driver in
`fuzz/src/`, which stable Rust can compile, so `make check` lints the crate
and runs its tests (`make check_fuzz`) without podman.

```bash
# Fuzz zgfx for 60 seconds
$ > make fuzz

# Fuzz one target for five minutes
$ > make fuzz TARGET=rle TIME=300

# Fuzz every target in turn
$ > make fuzz_all TIME=300

# A smaller container (podman's --memory, 16g unless set)
$ > make fuzz FUZZ_MEMORY=8g

# What all fuzz containers share (a quarter of the memory and half the processors unless set)
$ > make fuzz FUZZ_MEMORY_TOTAL=32G FUZZ_CPUS=8

# Write fuzz/seeds/ again from the project's own fixtures
$ > make fuzz_seed

# List the targets
$ > make fuzz_list

# Rebuild the image after editing fuzz/Containerfile
$ > make fuzz_image_rebuild

# Remove the image and its two named volumes
$ > make fuzz_clean
```

The image builds itself on first use, which takes a minute or two, mostly to
download the base image.

### Where the inputs live

- `fuzz/corpus/` is the corpus each run adds to. It stays on your computer,
  and git ignores it.
- `fuzz/seeds/` is committed, and passed as a second, read-only corpus, so a
  run never changes it.
- `fuzz/artifacts/<target>/` is passed as a third, so every run first replays
  every crash found so far.

### Memory limits

- Each container runs under podman's `--memory` (`FUZZ_MEMORY`, 16g unless
  set), so a target or a build that allocates without limit ends alone,
  rather than taking the computer with it. libFuzzer's own 2 GiB
  `-rss_limit_mb` applies inside it.
- Every container of fuzz work is started by `tools/fuzz_run.sh`, which is
  `podman run` under one total for all of them. Where podman runs on your
  own computer, it puts the container in `remo-fuzz.slice` of your systemd
  user manager, limited to `FUZZ_MEMORY_TOTAL` with no swap and to
  `FUZZ_CPUS` processors, and marks it the first to go when the whole
  computer runs short of memory. If that total cannot be set, it starts
  nothing.
- Several runs at once, or a script of your own that starts many, share that
  total, so use the script wherever you would use `podman run` for fuzz
  work, including for a program you feed a fuzzer's output to.
- On a Mac, the podman machine's own memory is the limit.

### When a fuzzer finds a crash

A crash writes its reproducer to `fuzz/artifacts/<target>/`, which is
tracked, because that file is the finding:

1. Shrink it with `cargo fuzz tmin`.
2. Record it as a finding in `docs/audit/`.
3. Fix it in a commit of its own, with the reproducer as the regression
   test, which `make check` runs from then on.

The fuzz runs themselves are not part of `make check`: the gate has to keep
working on a computer without podman, and a fuzzer has no natural end. The
crate's lint and tests are part of it (`make check_fuzz`): every target's
driver under the project's lint rules, and every tracked crash replayed
through its target.
