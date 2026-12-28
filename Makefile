.PHONY: image image_push check_timed all wasm proxy serve serve_debug serve_tls cert live_login live_capture gfx_oracle gfx_replay suite_replay suite_decoders suite_lag suite_motion suite_record suite_view live_clipboard clean fmt lint lint_scripts test test_rust test_js test_tools wasm_cc check_wasm check_fuzz notices check_notices sweep check preflight install uninstall fuzz fuzz_all fuzz_seed fuzz_list fuzz_image fuzz_image_rebuild fuzz_clean ci ci_image ci_image_rebuild ci_clean

# cargo installs into $CARGO_HOME/bin; wasm-pack usually lives there too but
# that directory is often not on PATH, which is the one manual step this
# Makefile can remove by looking for it itself.
CARGO_BIN        := $(or $(CARGO_HOME),$(HOME)/.cargo)/bin
WASM_PACK        := $(or $(shell command -v wasm-pack 2>/dev/null),$(wildcard $(CARGO_BIN)/wasm-pack))
CARGO_SWEEP      := $(or $(shell command -v cargo-sweep 2>/dev/null),$(wildcard $(CARGO_BIN)/cargo-sweep))
SWEEP_DAYS       ?= 3
INSTALL_ROOT     ?= $(or $(CARGO_HOME),$(HOME)/.cargo)

WASM_OUT         := static/pkg/rdp_wasm_bg.wasm
PROXY_OUT        := target/release/remo-proxy
PROXY_DEBUG_OUT  := target/debug/remo-proxy

# Self-signed certificate for `make serve_tls`. TLS_PORT is the HTTPS port and
# CERT_SANS the extra IPs/hostnames to put in the certificate; both can be
# overridden on the command line. The default SANs cover every address
# `hostname -I` reports, so the cert matches this host on the LAN.
CERT_DIR   := remo-proxy/certs
CERT_CRT   := $(CERT_DIR)/cert.pem
CERT_KEY   := $(CERT_DIR)/key.pem
TLS_PORT   ?= 9000
CERT_SANS  ?= $(shell hostname -I 2>/dev/null)

# Address the serve targets bind. The relay is meant to sit behind an auth
# gateway on the same host, so `serve` and `serve_debug` default to loopback
# (`make serve LISTEN=0.0.0.0` exposes it on purpose). `serve_tls` exists to be
# reached from another machine, which is exactly the exposure, so it takes no
# default: name the address explicitly, e.g. `make serve_tls LISTEN=192.0.2.10`.
serve serve_debug: LISTEN ?= 127.0.0.1
# Refuse at parse time, before any prerequisite is built: the wasm bundle, the
# release proxy and the certificate take minutes, and a recipe-line check
# would only run after all of them.
ifeq ($(filter serve_tls,$(MAKECMDGOALS)),serve_tls)
ifeq ($(strip $(LISTEN)),)
$(error serve_tls: set LISTEN to the address other machines reach this host on, e.g. make serve_tls LISTEN=192.0.2.10 (0.0.0.0 for every interface))
endif
endif

# Targets the browser may connect to through the relay (PRX-02). The proxy
# refuses every target unless told otherwise, so name the RDP servers:
# `make serve RDP_ALLOW="rdp.example:3389 192.0.2.10:3389"` passes each word
# as --allow, `RDP_ALLOW_CIDR="10.0.0.0/8:3389"` each word as --allow-cidr.
# Name the port: a rule without one is every port of its hosts, which the
# proxy warns about at start-up. Both empty means the page serves but no
# session can open (the proxy warns).
RDP_ALLOW      ?=
RDP_ALLOW_CIDR ?=
ALLOW_FLAGS := $(foreach h,$(RDP_ALLOW),--allow $(h)) $(foreach c,$(RDP_ALLOW_CIDR),--allow-cidr $(c))

# Anything else to pass the proxy, appended to every serve target. The RDP
# server's certificate is verified in the browser (PRX-09), by the policy these
# flags set and the proxy hands the page at connect. A test box with a
# self-signed certificate fails the default check, so trust such a box by its
# key with `make serve PROXY_FLAGS=--server-pin=/path/to/server.pem`, or with
# the `sha256//...` pin the page shows when it refuses the box: in the last
# line of its Logs, which the Details button under the card opens.
# --server-ca is for a private CA, or a self-signed certificate that is
# CA:FALSE and names the server in a subjectAltName; gnome-remote-desktop's is
# neither, and --server-ca refuses it by name and by address alike. Where the
# certificate is not worth naming, `PROXY_FLAGS=--insecure-server-tls`.
PROXY_FLAGS ?=

PROXY_ASSETS_DIR := remo-proxy/assets
PROXY_ASSETS     := $(PROXY_ASSETS_DIR)/index.html \
                    $(PROXY_ASSETS_DIR)/input.mjs \
                    $(PROXY_ASSETS_DIR)/store.mjs \
                    $(PROXY_ASSETS_DIR)/sw.js \
                    $(PROXY_ASSETS_DIR)/video-worker.mjs \
                    $(PROXY_ASSETS_DIR)/devices.mjs \
                    $(PROXY_ASSETS_DIR)/mic-worklet.mjs \
                    $(PROXY_ASSETS_DIR)/version.json \
                    $(PROXY_ASSETS_DIR)/favicon.ico \
                    $(PROXY_ASSETS_DIR)/robot-at-laptop.webp \
                    $(PROXY_ASSETS_DIR)/robot-flying.webp \
                    $(PROXY_ASSETS_DIR)/robot-reconnecting.webp \
                    $(PROXY_ASSETS_DIR)/robot-saved.webp \
                    $(PROXY_ASSETS_DIR)/robot-error.webp \
                    $(PROXY_ASSETS_DIR)/robot-peeking.webp \
                    $(PROXY_ASSETS_DIR)/third-party-notices.txt \
                    $(PROXY_ASSETS_DIR)/pkg/rdp_wasm.js \
                    $(PROXY_ASSETS_DIR)/pkg/rdp_wasm_bg.wasm

# Every workspace crate a binary links, not only the one it is built from: a
# list that left remo-tls out let `make wasm` and `make proxy` say "up to
# date" after a change there and serve a stale bundle or proxy against new
# code. cargo would rebuild, but make never asks it. The root Cargo.toml too,
# whose profiles and lints shape every build (BT-D11).
WASM_SRCS  := $(shell find remo-wasm/src remo-core/src remo-tls/src remo-spki/src -name '*.rs') \
               remo-wasm/Cargo.toml remo-core/Cargo.toml remo-tls/Cargo.toml remo-spki/Cargo.toml Cargo.toml Cargo.lock

# The build scripts live beside src/, so find never sees them; named here,
# since a change to one is a change to the binary it builds. The proxy links
# no remo-core (the browser speaks RDP, it only relays), so core is not
# listed: an edit there would only rebuild the release proxy for nothing.
PROXY_SRCS := $(shell find remo-proxy/src remo-tls/src remo-spki/src remo-log/src -name '*.rs') \
               remo-proxy/build.rs \
               remo-proxy/Cargo.toml remo-tls/Cargo.toml remo-spki/Cargo.toml remo-log/Cargo.toml Cargo.toml Cargo.lock

# ring's C (remo-tls's `web` feature) is compiled for wasm32 by every wasm32
# build: check_wasm, wasm-pack build and wasm-pack test. cc-rs defaults to `clang`
# there; Fedora's targets wasm32, Apple's does not. Homebrew's llvm does, so point
# cc-rs at it when it is installed, unless the caller chose a compiler already:
# `?=` leaves a CC_wasm32_unknown_unknown from the environment or the command
# line as it is, and cc-rs reads that variable before any other.
WASM_LLVM := $(firstword $(wildcard /opt/homebrew/opt/llvm/bin /usr/local/opt/llvm/bin))
ifneq ($(WASM_LLVM),)
CC_wasm32_unknown_unknown ?= $(WASM_LLVM)/clang
export CC_wasm32_unknown_unknown
endif
WASM_CC := $(or $(CC_wasm32_unknown_unknown),clang)

# The probe and its hint are spelled once, for wasm_cc and preflight alike:
# the same compile that cc-rs will ask for, and the package that gives a
# clang with the wasm32 target on each system this tree is built on.
WASM_CC_PROBE := echo 'int x;' | $(WASM_CC) --target=wasm32-unknown-unknown -nostdlibinc -x c -c - -o /dev/null 2>/dev/null
WASM_CC_HINT  := case "$$(. /etc/os-release 2>/dev/null; echo $$ID $$ID_LIKE) $$(uname -s | tr A-Z a-z)" in \
                   *fedora*|*rhel*) echo "  sudo dnf install clang llvm" ;; \
                   *darwin*) echo "  brew install llvm   (keg-only; this Makefile finds it)" ;; \
                   *debian*|*ubuntu*) echo "  sudo apt install clang lld" ;; \
                   *arch*) echo "  sudo pacman -S clang" ;; \
                   *) echo "  install a clang that targets wasm32, with llvm-ar beside it" ;; \
                 esac

# The bundle names no build machine (RD-7 of docs/audit/2026-11-06-release-
# review/, P-19): rustc writes a crate's panic
# locations with the path cargo hands it, which for a crate from the
# registry is under the builder's cargo home, so the bundle named
# /home/<user>/.cargo/registry/src 86 times, and two builders' bundles
# differed in those bytes alone. So the registry's sources and the workspace
# are remapped: the workspace's own crates come to rustc relative to it
# already, and its remap keeps any absolute path under it from naming the
# checkout; the registry's comes last, since rustc applies the last rule
# that matches and a cargo home may lie inside the checkout. They go to
# cargo as a --config of the wasm target's rustflags, TOML strings, so that
# a path with a space in it reaches rustc whole: cargo splits
# CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS at white space, with no
# quoting (T1-09 of the same review). That variable is
# left as a person set it, and cargo merges the two, theirs first, so
# neither those nor a RUSTFLAGS of their own is dropped. cargo uses
# build.rustflags only when no target's rustflags apply, so the remap would
# drop a CARGO_BUILD_RUSTFLAGS unseen, which check_wasm keeps: the recipe
# gives its words to the wasm target ahead of the remap while that
# variable is empty, as cargo would have used them (T1-15). A config
# file's [build] rustflags cannot be read from here, and so does not reach
# the bundle: such flags belong under [target.wasm32-unknown-unknown]. But
# cargo takes RUSTFLAGS or CARGO_ENCODED_RUSTFLAGS, set in the environment,
# in place of every target's rustflags, these with them, so such a build
# names the paths again, which the recipe says. The paths are the shell's
# (`pwd -P`, the cargo home made absolute as cargo makes it, from the
# tree), since make's own functions split a path at its spaces.
# tools/wasm_size.py's by-hand recipe gives the same flags, and
# tools/makefile_test.py holds both to this.
#
# The bundle is built with wasm's 128-bit vector instructions (simd128;
# decided 2026-11-18, SC-22 of docs/audit/2026-11-16-server-compatibility.md,
# docs/design/2026-11-18-a-screen-of-tiles-in-time.md): core's decoders of a
# screen of tiles are loops the compiler makes eight samples an instruction
# of where the target has them, and without them the page fell 1.7 s behind
# a server that sends no H.264 while a page scrolled. Every browser the page
# runs in has them (Chrome 91, Firefox 89, Safari 16.4); one that does not
# cannot compile the bundle, and the page says it could not start. The flag
# goes ahead of the remaps, whose order is theirs. check_wasm and the
# browser tests build without it, which is the same code a sample at a time.
WASM_SIMD := -Ctarget-feature=+simd128
WASM_RUSTFLAGS_KEY := target.wasm32-unknown-unknown.rustflags
WASM_TOML_STRING := toml() { printf '"%s"' "$$(printf '%s' "$$1" | sed 's/[\\"]/\\&/g')"; }
WASM_RUSTFLAGS   := set -f; $(WASM_TOML_STRING); \
                    tree="$$(pwd -P)"; home="$${CARGO_HOME:-$$HOME/.cargo}"; \
                    case "$$home" in /*) ;; *) home="$$tree/$$home" ;; esac; \
                    flags=""; \
                    if [ -z "$$CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS" ]; then \
                        for f in $$CARGO_BUILD_RUSTFLAGS; do flags="$$flags$$(toml "$$f"), "; done; \
                    fi; \
                    flags="$$flags$$(toml "$(WASM_SIMD)"), $$(toml "--remap-path-prefix=$$tree=."), $$(toml "--remap-path-prefix=$${home%/}/registry/src=/cargo/registry/src")"

# wasm_cc is order-only so that a compiler found again does not rebuild the
# bundle; the sources alone decide that.
$(WASM_OUT): $(WASM_SRCS) | wasm_cc
	@test -n "$(WASM_PACK)" || { \
	    echo "wasm-pack not found on PATH or in $(CARGO_BIN)."; \
	    echo "install it with: cargo install wasm-pack --locked --version 0.15.0"; \
	    exit 1; \
	}
	@if [ -n "$$RUSTFLAGS$$CARGO_ENCODED_RUSTFLAGS" ]; then \
	    echo "note: RUSTFLAGS or CARGO_ENCODED_RUSTFLAGS is set, and cargo takes it in place of the wasm target's rustflags, their remap and vector instructions with them: this bundle names the paths it was built from, and decodes a sample at a time unless those flags say $(WASM_SIMD)"; \
	fi
	@$(WASM_RUSTFLAGS); \
	echo "$(WASM_PACK) build remo-wasm --target web --out-dir ../static/pkg --out-name rdp_wasm -- --config '$(WASM_RUSTFLAGS_KEY)=[$$flags]'"; \
	$(WASM_PACK) build remo-wasm --target web --out-dir ../static/pkg --out-name rdp_wasm \
	    -- --config "$(WASM_RUSTFLAGS_KEY)=[$$flags]"

# Below the bundle's rule on purpose: the first target in the file is the
# default goal, and a bare `make` builds the bundle today.
wasm_cc:
	@$(WASM_CC_PROBE) || { \
	    echo "wasm_cc: $(WASM_CC) cannot compile C for wasm32, which ring's C needs"; \
	    $(WASM_CC_HINT); exit 1; }

$(PROXY_ASSETS_DIR)/index.html: static/index.html
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

$(PROXY_ASSETS_DIR)/input.mjs: static/input.mjs
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

$(PROXY_ASSETS_DIR)/store.mjs: static/store.mjs
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

$(PROXY_ASSETS_DIR)/sw.js: static/sw.js
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

$(PROXY_ASSETS_DIR)/video-worker.mjs: static/video-worker.mjs
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

# The engines for a camera, a microphone and USB devices of the person's
# computer, and the microphone's AudioWorklet
# (docs/design/2026-12-03-camera-microphone-and-usb.md).
$(PROXY_ASSETS_DIR)/devices.mjs: static/devices.mjs
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

$(PROXY_ASSETS_DIR)/mic-worklet.mjs: static/mic-worklet.mjs
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

$(PROXY_ASSETS_DIR)/favicon.ico: static/favicon.ico
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

# remo peeking over the login card (docs/design/2026-11-11-robot-on-the-card.md),
# made by docs/images/src/robot-at-laptop/make.py.
$(PROXY_ASSETS_DIR)/robot-at-laptop.webp: static/robot-at-laptop.webp
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

# remo flying in the loading view (docs/design/2026-11-11-remo-flying-while-connecting.md),
# made by docs/images/src/robot-flying/make.py.
$(PROXY_ASSETS_DIR)/robot-flying.webp: static/robot-flying.webp
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

# remo standing by while a reconnect is under way (the same design),
# made by docs/images/src/robot-reconnecting/make.py.
$(PROXY_ASSETS_DIR)/robot-reconnecting.webp: static/robot-reconnecting.webp
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

# remo with nothing saved, by a page that cannot start, and peeking over the
# one window's corner (docs/design/2026-11-12-remo-saved-error-head.md),
# each made by its make.py under docs/images/src/.
$(PROXY_ASSETS_DIR)/robot-saved.webp: static/robot-saved.webp
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

$(PROXY_ASSETS_DIR)/robot-error.webp: static/robot-error.webp
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

$(PROXY_ASSETS_DIR)/robot-peeking.webp: static/robot-peeking.webp
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

# The notices of every crate the proxy and the bundle compile in (RD-1 of
# docs/audit/2026-11-06-release-review/), written by
# tools/third_party_notices.py and committed; check_notices holds them to
# Cargo.lock.
$(PROXY_ASSETS_DIR)/third-party-notices.txt: static/third-party-notices.txt
	@mkdir -p $(PROXY_ASSETS_DIR)
	cp $< $@

# What the page is (CLAUDE.md, Browser page): the commit the build comes
# from, its date and whether the tree had changes, asked of git at every
# build (FORCE) and written only when it differs, so the file keeps its time
# and nothing rebuilds for an unchanged one. core.fsmonitor stays off: the
# deploy builds in a checkout where it must start no daemon. Outside a git
# checkout the commit is null, and so it is in a tree that is not its
# repository's top level: git looks for a repository in every directory
# above, so a tree unpacked without its .git inside another repository took
# that one's commit and changes (R1-77, docs/audit/2026-11-06-release-review/).
# A build with no .git, the container image's, is given the commit and its
# date as REMO_COMMIT and REMO_COMMIT_DATE (make image passes them), which
# take git's place, the commit checked to be a full hash.
$(PROXY_ASSETS_DIR)/version.json: FORCE
	@mkdir -p $(PROXY_ASSETS_DIR)
	@g='git -c core.fsmonitor=false'; \
	c='$(subst ','\'',$(REMO_COMMIT))'; d='$(subst ','\'',$(REMO_COMMIT_DATE))'; \
	if [ -n "$$c" ]; then \
	    case "$$c" in *[!0-9a-f]*) c=bad;; esac; \
	    if [ $${#c} -ne 40 ]; then echo "REMO_COMMIT must be a full commit hash (git rev-parse HEAD)" >&2; exit 1; fi; \
	    case "$$d" in ''|*[!0-9T:+Z.-]*) echo "REMO_COMMIT_DATE must be the commit's date (git log -1 --format=%cI)" >&2; exit 1;; esac; \
	    printf '{"commit":"%s","date":"%s","dirty":false}\n' "$$c" "$$d"; \
	elif [ "$$($$g rev-parse --show-toplevel 2>/dev/null)" = "$(CURDIR)" ] \
	    && sha=$$($$g rev-parse --verify --quiet HEAD 2>/dev/null); then \
	    date=$$($$g log -1 --format=%cI HEAD); \
	    if [ -n "$$($$g status --porcelain --untracked-files=no 2>/dev/null)" ]; then dirty=true; else dirty=false; fi; \
	    printf '{"commit":"%s","date":"%s","dirty":%s}\n' "$$sha" "$$date" "$$dirty"; \
	else printf '{"commit":null,"date":null,"dirty":false}\n'; fi > $@.tmp; \
	if cmp -s $@.tmp $@; then rm -f $@.tmp; else mv $@.tmp $@; fi

FORCE:

# Both files come out of the one wasm-pack run that produces $(WASM_OUT), so
# they depend on it (a rule with no recipe never counts as remade and would
# leave a stale copy behind).
$(PROXY_ASSETS_DIR)/pkg/rdp_wasm.js: $(WASM_OUT)
	@mkdir -p $(PROXY_ASSETS_DIR)/pkg
	cp static/pkg/rdp_wasm.js $@

$(PROXY_ASSETS_DIR)/pkg/rdp_wasm_bg.wasm: $(WASM_OUT)
	@mkdir -p $(PROXY_ASSETS_DIR)/pkg
	cp $< $@

$(PROXY_OUT): $(PROXY_SRCS) $(PROXY_ASSETS)
	cargo build -p remo-proxy --release

$(PROXY_DEBUG_OUT): $(PROXY_SRCS) $(PROXY_ASSETS)
	cargo build -p remo-proxy

wasm: $(WASM_OUT)

proxy: $(PROXY_OUT)

all: wasm proxy

# Stop whatever listens on TCP port $(1), so a serve target can bind it, and
# nothing else: `lsof -i :PORT` alone also names every process with a
# connection to or from that port, so stopping by it would kill a browser
# connected to the page, or the sshd carrying a tunnel to it, with the old
# proxy (R1-13, docs/audit/2026-11-06-release-review/). TERM first, which ends
# remo-proxy at once (its handler exits with status 0); then STOP_LOOKS looks a
# tenth of a second apart for the port to come free, which the new --listen
# would otherwise race; then KILL for a listener still there. Nothing
# listening, or no lsof, goes straight on. tools/makefile_test.py asks for one
# look where it holds a listener that ignores TERM, since each look is an
# lsof over every process (Q2-06 of the same review).
STOP_LOOKS := 10
STOP_LISTENER = pids=$$(lsof -nP -t -iTCP:$(1) -sTCP:LISTEN 2>/dev/null); \
	if [ -n "$$pids" ]; then \
	    echo "stopping what listens on port $(1): pid" $$pids; \
	    kill $$pids 2>/dev/null; \
	    i=0; while [ $$i -lt $(STOP_LOOKS) ]; do \
	        lsof -nP -t -iTCP:$(1) -sTCP:LISTEN >/dev/null 2>&1 || break; \
	        sleep 0.1; i=$$((i + 1)); \
	    done; \
	    pids=$$(lsof -nP -t -iTCP:$(1) -sTCP:LISTEN 2>/dev/null); \
	    if [ -n "$$pids" ]; then kill -9 $$pids 2>/dev/null; fi; \
	fi; true

serve: $(WASM_OUT) $(PROXY_OUT)
	-@$(call STOP_LISTENER,8081)
	$(PROXY_OUT) --listen $(LISTEN):8081 $(ALLOW_FLAGS) $(PROXY_FLAGS)

serve_debug: $(WASM_OUT) $(PROXY_DEBUG_OUT)
	-@$(call STOP_LISTENER,8081)
	$(PROXY_DEBUG_OUT) --listen $(LISTEN):8081 $(ALLOW_FLAGS) $(PROXY_FLAGS)

# Generate a self-signed certificate so the proxy can serve HTTPS. The browser
# then reaches the page on a secure origin directly (no http://localhost SSH
# tunnel), which is what WebCodecs H.264 needs. Self-signed means a one-time
# "not private" click in the browser; that still counts as a secure context.
$(CERT_CRT) $(CERT_KEY):
	@mkdir -p $(CERT_DIR)
	@sans="DNS:localhost,IP:127.0.0.1,DNS:$$(hostname)"; \
	for ip in $(CERT_SANS); do \
	  case $$ip in *:*) sans="$$sans,IP:$$ip";; [0-9]*.[0-9]*) sans="$$sans,IP:$$ip";; esac; \
	done; \
	openssl req -x509 -newkey rsa:2048 -nodes -days 825 \
	  -keyout $(CERT_KEY) -out $(CERT_CRT) \
	  -subj "/CN=remo-proxy" -addext "subjectAltName=$$sans" 2>/dev/null; \
	echo "wrote $(CERT_CRT) and $(CERT_KEY) (SANs: $$sans)"

cert: $(CERT_CRT)

serve_tls: $(WASM_OUT) $(PROXY_OUT) $(CERT_CRT)
	-@$(call STOP_LISTENER,$(TLS_PORT))
	$(PROXY_OUT) --listen $(LISTEN):$(TLS_PORT) --tls-cert $(CERT_CRT) --tls-key $(CERT_KEY) $(ALLOW_FLAGS) $(PROXY_FLAGS)

# A login against a real server, the one check make check cannot make
# (docs/audit/2026-09-21-nla-mic-regression.md). Reads the RDP_* variables
# (remo-live's LiveConfig), the certificate policy included; not part of check.
live_login:
	RUST_LOG=$${RUST_LOG:-info} cargo test -p remo-live --test live_login -- --ignored --nocapture

# FreeRDP's decoders as a second opinion on core's (docs/design/2026-11-16-a-picture-from-every-server.md):
# for every recording make live_capture left in GFX_CAPTURES, write beside it what each of its
# ClearCodec, Planar and Progressive streams decodes to in FreeRDP (tools/gfx_oracle, in podman, on
# tools/freerdp's FreeRDP: Fedora's with the one change core makes to its arithmetic, SC-31).
# Its reader of a capture is a release build, as gfx_replay's is and for its reason.
GFX_CAPTURES ?= $(HOME)/.cache/remo/gfx-captures
gfx_oracle:
	podman build -q -t localhost/remo-freerdp tools/freerdp >/dev/null
	podman build -q -t localhost/remo-gfx-oracle tools/gfx_oracle >/dev/null
	cargo build -q --release -p remo-live --example gfx_oracle_input
	@set -e; for f in $(GFX_CAPTURES)/*.gfx; do \
		./target/release/examples/gfx_oracle_input "$$f" | podman run --rm -i localhost/remo-gfx-oracle > "$$f.expected.part"; \
		mv "$$f.expected.part" "$$f.expected"; \
		echo "$$(basename "$$f"): $$(wc -l < "$$f.expected") streams"; \
	done

# Core's decoders over the same recordings, hash for hash against what gfx_oracle wrote
# (remo-core/src/protocol/rdpgfx/replay.rs). Not part of check: a recording is the remote
# screen, and none is in the tree. A release build, the arithmetic that ships: a scene's capture
# from a server that sends no H.264 is 100 MB of tiles, which a debug build had not read through
# in a quarter of an hour (2026-11-18) and a release build reads in seconds.
gfx_replay:
	REMO_GFX_CAPTURES=$(GFX_CAPTURES) cargo test --release -p remo-core --lib recordings_decode_as_freerdp_decodes_them -- --ignored --nocapture

# Record what a real server sends on the graphics channel (remo-live/tests/live_capture.rs):
# live_login's variables, and LIVE_CAPTURE_OUT, a file outside this tree, since it holds what
# was on the remote screen. Not part of check.
live_capture:
	RUST_LOG=$${RUST_LOG:-info} cargo test -p remo-live --test live_capture -- --ignored --nocapture

# The test suite's replay (docs/design/2026-11-17-the-test-suite.md): every session recording
# under recordings/ played back to the page as it ships, through the proxy as it ships, and its
# canvas held to FreeRDP's desktop of the same bytes at every hold (tools/suite/replay.py, with
# remo-live's session_replay and picture_compare and, in podman, tools/suite/oracle). Not part of
# check: a recording is the remote screen, and none is in the tree. SUITE_RECORDINGS names the
# ones to run where not all of them.
SUITE_RECORDINGS ?=
suite_replay: proxy
	@set -e; list="$(SUITE_RECORDINGS)"; \
	[ -n "$$list" ] || list=$$(find recordings -name '*.rcap' 2>/dev/null | sort); \
	[ -n "$$list" ] || { echo 'suite_replay: no recording under recordings/ (make suite_record)' >&2; exit 1; }; \
	python3 tools/suite/replay.py run $$list

# Record a real server's whole session for the suite (remo-live/examples/session_record.rs):
# live_login's variables, and SESSION_RECORD_OUT, a file under recordings/, which git ignores,
# since it holds everything the server sent. A recording for the picture is made without sound.
# The decoders of the suite's recordings: each session recording's graphics channel written as
# a capture under recordings/gfx/ (session_replay --graphics-out) and held to FreeRDP's decoders
# stream for stream, as gfx_oracle and gfx_replay hold any capture. Where suite_replay says a
# picture differs, this says whether a decoder does, and at which stream. Not part of check.
suite_decoders:
	cargo build -q --release -p remo-live --example session_replay
	@set -e; list="$(SUITE_RECORDINGS)"; \
	[ -n "$$list" ] || list=$$(find recordings -name '*.rcap' 2>/dev/null | sort); \
	[ -n "$$list" ] || { echo 'suite_decoders: no recording under recordings/ (make suite_record)' >&2; exit 1; }; \
	for f in $$list; do ./target/release/examples/session_replay "$$f" --graphics-out recordings/gfx | grep '^graphics'; done
	$(MAKE) gfx_oracle gfx_replay GFX_CAPTURES=$(CURDIR)/recordings/gfx

# What the page takes to show a picture: every recording whose scene drew the stage's clock
# replayed at its recorded pace, the page's canvas asked the clock at every animation frame, and
# each count's time from the moment the replay server sent it held to the budget
# (tools/suite/replay.py lag; SUITE_DELAY_MS adds a path's delay, which the times then hold too).
# A recording without a clock is said and left out. Not part of check.
SUITE_DELAY_MS ?= 0
suite_lag: proxy
	@set -e; list="$(SUITE_RECORDINGS)"; \
	[ -n "$$list" ] || list=$$(for f in $$(find recordings -name '*.rcap' 2>/dev/null | sort); do \
		grep -qs '"clock"' "$${f%.rcap}.scene.json" && echo "$$f"; done); \
	[ -n "$$list" ] || { echo 'suite_lag: no recording under recordings/ whose scene drew a clock (make suite_record)' >&2; exit 1; }; \
	python3 tools/suite/replay.py lag --delay-ms $(SUITE_DELAY_MS) $$list

# What the page shows while a scene moves: every recording replayed at its recorded pace with no
# holds, the page's whole canvas read at every animation frame, and every picture it shows from
# the scene's first frame on held to FreeRDP's pictures at each frame's end, which it makes as
# `replay.py run --every-ms 0` does (tools/suite/replay.py motion; the suite's design, 24). A
# recording with H.264 is said and left out: two correct clients draw it alike only within a
# bound, where this needs equal. Not part of check.
suite_motion: proxy
	@set -e; list="$(SUITE_RECORDINGS)"; \
	[ -n "$$list" ] || list=$$(find recordings -name '*.rcap' 2>/dev/null | sort); \
	[ -n "$$list" ] || { echo 'suite_motion: no recording under recordings/ (make suite_record)' >&2; exit 1; }; \
	python3 tools/suite/replay.py motion $$list

suite_record:
	cargo build -q --release -p remo-live --example session_record
	RUST_LOG=$${RUST_LOG:-warn} ./target/release/examples/session_record

# Play one recording for a person's own browser, in remo itself: CAPTURE names it.
suite_view: proxy
	@[ -n "$(CAPTURE)" ] || { echo 'suite_view: CAPTURE=<a recording under recordings/>' >&2; exit 1; }
	python3 tools/suite/replay.py view "$(CAPTURE)"

# Clipboard sharing against a real server, the automated desk check of
# docs/design/2026-09-28-clipboard.md. It takes live_login's variables and
# RDP_TEST_USER, RDP_TEST_PASSWORD and LIVE_CLIPBOARD_NOT_LISTED
# (remo-live/tests/live_clipboard.rs says what each is), logs that test
# account in and out and types into its session: never part of check.
live_clipboard:
	RUST_LOG=$${RUST_LOG:-info} cargo test -p remo-live --test live_clipboard -- --ignored --nocapture

# ── Install ───────────────────────────────────────────────────────────────

# What the build needs beyond cargo: a C compiler for wasm32, which ring's C
# needs, and lld on x86_64 Linux. Probed in the recipe rather than through
# wasm_cc, so that one run reports everything that is missing: a prerequisite
# that fails stops make before the recipe's own checks.
preflight:
	@failed=""; \
	$(WASM_CC_PROBE) || { \
	    failed=1; \
	    echo "preflight: $(WASM_CC) cannot compile C for wasm32, which ring's C needs"; \
	    $(WASM_CC_HINT); \
	}; \
	if [ "$$(uname -sm)" = "Linux x86_64" ] && ! command -v ld.lld >/dev/null 2>&1; then \
	    failed=1; \
	    echo "preflight: no ld.lld, which .cargo/config.toml links x86_64 Linux with"; \
	    echo "  Fedora: sudo dnf install lld; Debian/Ubuntu: sudo apt install lld"; \
	fi; \
	test -z "$$failed" || exit 1; \
	echo "preflight: ok (wasm32 C by $(WASM_CC))"

# Everything a working install needs, in order, with nothing to do by hand:
# check the build's tools and the committed Cargo.lock, build the browser
# bundle, stage it where the proxy's build script insists on finding it, then
# hand the proxy to `cargo install`, which is what records it for `cargo
# uninstall`. --locked, since `cargo install` otherwise ignores the committed
# Cargo.lock and resolves every dependency again to whatever is newest that
# day, which is not what make check tested (R1-14,
# docs/audit/2026-11-06-release-review/). A lock out of step with the
# manifests stops the install, as it should, and before anything is built:
# wasm-pack has no --locked, and a cargo run without it writes a new lock over
# a stale one, so the bundle built first left `cargo install --locked` a lock
# in step and the dependencies of the day (Q1-13). So a locked `cargo fetch`
# asks first, and the bundle and the assets are made after it, by a sub-make
# in this recipe, an order -j cannot change.
install: preflight
	cargo fetch --locked
	$(MAKE) --no-print-directory $(WASM_OUT) $(PROXY_ASSETS)
	cargo install --locked --path remo-proxy --root $(INSTALL_ROOT) --force
	@echo
	@echo "installed into $(INSTALL_ROOT)/bin"
	@case ":$$PATH:" in \
	  *":$(INSTALL_ROOT)/bin:"*) ;; \
	  *) echo "note: $(INSTALL_ROOT)/bin is not on PATH; add it to run it by name"; \
	     echo "      export PATH=\"$(INSTALL_ROOT)/bin:\$$PATH\"" ;; \
	esac

uninstall:
	-cargo uninstall --root $(INSTALL_ROOT) remo-proxy

# ── Fuzzing ───────────────────────────────────────────────────────────────
# `make fuzz` runs one cargo-fuzz target for a bounded time in a container.
#
# It is containerised because cargo-fuzz builds every target with
# `-Z sanitizer=address` and a stable rustc rejects `-Z` outright; this host
# has Fedora's packaged rustc with no rustup, and installing a second
# toolchain on it is not wanted. Everything below therefore needs nothing
# installed but podman. See fuzz/Containerfile.
#
#   make fuzz                          zgfx, the default target, for 60 seconds
#   make fuzz TARGET=rle TIME=300      one named target, five minutes
#   make fuzz_all TIME=120             every target in turn
#   make fuzz_seed                     rewrite fuzz/seeds/ from the fixtures
#   make fuzz_list                     what cargo-fuzz sees
#   make fuzz_image_rebuild            after editing fuzz/Containerfile
#   make fuzz_clean                    drop the image and the two named volumes
#   make fuzz FUZZ_MEMORY_TOTAL=32G FUZZ_CPUS=8   the total every fuzz container shares
FUZZ_IMAGE   ?= remo-fuzz
FUZZ_TARGETS := zgfx rle rdpgfx_dispatch ts_request spki cliprdr rdpsnd drdynvc policy_frame redirection login x224_confirm gcc_response fastpath session autodetect rdpedisp rdstls gfx_ops gfx_clear gfx_planar gfx_progressive avc_sps session_all frame_name rdpdr folder program
# ZGFX is docs/audit/inventory.md section 4's first entry and the first thing
# a byte off the graphics channel touches, so a bare `make fuzz` runs that one.
TARGET       ?= zgfx
# Bounded by default: a fuzzer that runs until it is killed cannot be part of
# a command someone types between two other commands.
TIME         ?= 60

# The container's target/ directory is a named volume mounted at /fuzz-target,
# outside the bind-mounted tree entirely. It must not be the host's ./target:
# these artifacts come from a nightly rustc with ASan instrumentation and the
# host's from Fedora's stable one, and sharing a directory makes both sides
# rebuild the world every time they are used in turn. A named volume rather
# than another host directory so nothing has to be gitignored and `podman
# volume rm` is the whole cleanup. The registry cache is a second volume so a
# run does not re-download crates.io every time.
FUZZ_VOL_TARGET ?= remo-fuzz-target
FUZZ_VOL_CARGO  ?= remo-fuzz-cargo

# Every workspace member, because each one's Cargo.toml says `[lints]
# workspace = true` and cargo cannot load remo-core's manifest without the
# root manifest, which in turn will not load unless every directory it names
# as a member is there. Adding a member to the root Cargo.toml means adding it
# here too; the failure if you forget is loud and names the missing path.
#
# The whole tree is not mounted instead, for one reason: ./target. It holds
# this host's stable-toolchain build and is the largest thing in the
# repository, and :Z relabels recursively with a category pair private to
# each container, so mounting it would mean a full relabel of it on every
# single `make fuzz`.
FUZZ_CRATES := remo-core remo-spki remo-tls remo-log remo-wasm remo-proxy remo-live

# SELinux is Enforcing on this host, so every bind mount carries :Z. The
# sources are read-only; only fuzz/ is writable, which is where the corpus and
# any crash artifact land.
FUZZ_MOUNTS := \
  -v $(CURDIR)/Cargo.toml:/work/Cargo.toml:Z,ro \
  $(foreach c,$(FUZZ_CRATES),-v $(CURDIR)/$(c):/work/$(c):Z,ro) \
  -v $(CURDIR)/fuzz:/work/fuzz:Z \
  -v $(FUZZ_VOL_TARGET):/fuzz-target \
  -v $(FUZZ_VOL_CARGO):/usr/local/cargo/registry

# Each container's memory (podman's --memory): a target or a build that
# allocates without bound dies alone, not with the host (TEST-007, the core
# mutation run of 2026-10-30). libFuzzer's own -rss_limit_mb (2 GiB) stands
# inside it.
FUZZ_MEMORY ?= 16g
# And all of them together: tools/fuzz_run.sh is `podman run` under the one
# total everything a fuzz run starts shares, FUZZ_MEMORY_TOTAL (a quarter of
# the machine's memory unless set) and FUZZ_CPUS (half its processors), which
# it reads from the environment, where make puts a variable given on its
# command line. A cap a container did not hold their sum, and a container
# started without one had none (docs/audit/2026-11-21-fuzz-campaign-oom.md).
# Never `podman run` itself for fuzz work, here or in a campaign's script.
FUZZ_RUN := tools/fuzz_run.sh --rm --memory=$(FUZZ_MEMORY) $(FUZZ_MOUNTS) -w /work/fuzz $(FUZZ_IMAGE)

# Refuse an unknown target at parse time rather than after the image build.
ifneq ($(filter fuzz,$(MAKECMDGOALS)),)
ifeq ($(filter $(TARGET),$(FUZZ_TARGETS)),)
$(error fuzz: TARGET=$(TARGET) is not one of: $(FUZZ_TARGETS))
endif
endif

fuzz_image:
	@command -v podman >/dev/null 2>&1 || { \
	    echo "fuzz: podman not found. It is the only thing this needs:"; \
	    echo "  sudo dnf install podman   (rootless is enough)"; \
	    exit 1; \
	}
	@podman image exists $(FUZZ_IMAGE) || { \
	    echo "building $(FUZZ_IMAGE); this happens once and takes a few minutes"; \
	    podman build -t $(FUZZ_IMAGE) -f fuzz/Containerfile fuzz; \
	}

fuzz_image_rebuild:
	podman build --pull -t $(FUZZ_IMAGE) -f fuzz/Containerfile fuzz

# The corpus directory is the one libFuzzer writes to and it is on the host
# bind mount, so runs accumulate. seeds/ is passed as a second, read-only
# corpus: libFuzzer reads every directory it is given but only ever writes to
# the first, which keeps the committed seeds exactly as they were generated.
# The tracked artifacts are a third corpus, so a run replays every crash
# found so far before it mutates anything: a fix that came undone fails the
# run at its first input (TEST-002, docs/audit/2026-10-30-full-review/).
fuzz: fuzz_image
	@mkdir -p fuzz/corpus/$(TARGET) fuzz/seeds/$(TARGET) fuzz/artifacts/$(TARGET)
	$(FUZZ_RUN) cargo fuzz run --target-dir /fuzz-target $(TARGET) \
	    corpus/$(TARGET) seeds/$(TARGET) artifacts/$(TARGET) \
	    -- -max_total_time=$(TIME) -timeout=10 -print_final_stats=1

# Every target in turn, each for $(TIME). A crash does not stop the sweep --
# one target that found something must not hide what the others would have
# found -- but the whole target still fails, and names what crashed.
fuzz_all:
	@failed=""; \
	for t in $(FUZZ_TARGETS); do \
	    echo; echo "=== $$t ==="; \
	    $(MAKE) --no-print-directory fuzz TARGET=$$t TIME=$(TIME) || failed="$$failed $$t"; \
	done; \
	if [ -n "$$failed" ]; then echo; echo "fuzz_all: crashed:$$failed"; exit 1; fi

fuzz_seed: fuzz_image
	$(FUZZ_RUN) cargo run --target-dir /fuzz-target --bin seed

fuzz_list: fuzz_image
	$(FUZZ_RUN) cargo fuzz list

# The corpus is deliberately left alone: it is the accumulated work of every
# run so far. This drops only what can be rebuilt from this tree.
fuzz_clean:
	-podman volume rm $(FUZZ_VOL_TARGET) $(FUZZ_VOL_CARGO)
	-podman rmi $(FUZZ_IMAGE)

# ── CI here ───────────────────────────────────────────────────────────────
# `make ci` is the Fedora job of .github/workflows/check.yml, run in rootless
# podman while the GitHub minutes are spent (CLAUDE.md, Quality gates):
# `make preflight` then `make check_timed` in the job's image
# (tools/ci/Containerfile), on a clean checkout of one commit, so it shows
# what a push carries and never the working tree.
#
#   make ci                       HEAD
#   make ci CI_REV=<rev>          any commit this clone has
#   make ci_image_rebuild         after editing tools/ci/Containerfile (a newer Fedora is a new digest there)
#   make ci_clean                 drop the image and the two named volumes
#
# The repository goes in read-only and is cloned inside; cargo's registry and
# the target directory are named volumes, so a run downloads no crate it has
# and reuses the dependencies it built before. Every workspace crate is built
# again all the same: cargo dates a path crate's sources by their times,
# which the fresh clone makes new, and the image sets CARGO_INCREMENTAL=0
# (S-3 of docs/audit/2026-11-06-release-review/). --pids-limit=-1: on a host
# with many cores the parallel proxy tests exceed podman's default pid limit,
# which a 4-core runner does not. Before the gate a locked `cargo fetch` asks whether the commit's
# Cargo.lock is in step with its manifests, as install does: every cargo run
# of the gate is unlocked, and on the fresh clone it resolved a stale lock
# again and wrote it back unseen, so a commit that had left its lock behind
# passed (Q1-13, docs/audit/2026-11-06-release-review/). The fuzz crate's
# lock is asked the same, since check_fuzz builds it unlocked too and the
# workspace's fetch never reads it (the crate is outside the workspace).
CI_IMAGE      ?= remo-ci
CI_REV        ?= HEAD
CI_VOL_TARGET ?= remo-ci-target
CI_VOL_CARGO  ?= remo-ci-cargo

ci_image:
	@command -v podman >/dev/null 2>&1 || { echo "ci: podman not found (sudo dnf install podman; rootless is enough)"; exit 1; }
	@podman image exists $(CI_IMAGE) || { \
	    echo "building $(CI_IMAGE); this happens once and takes a few minutes"; \
	    podman build -t $(CI_IMAGE) -f tools/ci/Containerfile tools/ci; \
	}

ci_image_rebuild:
	podman build --pull -t $(CI_IMAGE) -f tools/ci/Containerfile tools/ci

ci: ci_image
	@sha=$$(git rev-parse --verify --quiet '$(CI_REV)^{commit}') || { echo "ci: $(CI_REV) is not a commit here"; exit 1; }; \
	echo "ci: $$(git log -1 --format='%h %s' $$sha)"; \
	podman run --rm --pids-limit=-1 \
	    -v $(abspath $(shell git rev-parse --git-common-dir)):/repo.git:Z,ro \
	    -v $(CI_VOL_TARGET):/target \
	    -v $(CI_VOL_CARGO):/root/.cargo/registry \
	    -e CARGO_TARGET_DIR=/target \
	    $(CI_IMAGE) sh -euc ' \
	        git clone -q /repo.git /src; \
	        cd /src; \
	        git checkout -q --detach '"$$sha"'; \
	        rustc --version; clang --version | head -1; \
	        make preflight; \
	        cargo fetch --locked; \
	        cargo fetch --locked --manifest-path fuzz/Cargo.toml; \
	        make check_timed'

ci_clean:
	-podman volume rm $(CI_VOL_TARGET) $(CI_VOL_CARGO)
	-podman rmi $(CI_IMAGE)

# ── The container image ───────────────────────────────────────────────────
# The proxy's image (CLAUDE.md, The container; docs/container.md), built from
# a git archive of HEAD, never the working tree, so it holds what a push
# carries; the commit and its date go into version.json. Tagged with the
# commit's first eight characters and latest, and with the version when HEAD
# carries its release tag (v<version>, CLAUDE.md, Releases). image_push
# publishes them.
IMAGE ?= ghcr.io/patchon/remo

image:
	@command -v podman >/dev/null 2>&1 || { echo "image: podman not found"; exit 1; }
	@sha=$$(git rev-parse --verify HEAD) || exit 1; \
	short=$$(git rev-parse --short=8 HEAD); date=$$(git log -1 --format=%cI HEAD); \
	if [ -n "$$(git status --porcelain --untracked-files=no)" ]; then \
	    echo "image: the tree has uncommitted changes; the image is built from HEAD ($$short) without them"; \
	fi; \
	version=$$(sed -n 's/^version = "\(.*\)"$$/\1/p' Cargo.toml | head -1); \
	tags="-t $(IMAGE):$$short -t $(IMAGE):latest"; \
	if git tag --points-at HEAD | grep -qx "v$$version"; then tags="$$tags -t $(IMAGE):$$version"; fi; \
	ctx=$$(mktemp -d) && trap 'rm -rf "$$ctx"' EXIT && \
	git archive --format=tar HEAD | tar -x -C "$$ctx" && \
	podman build --build-arg REMO_COMMIT=$$sha --build-arg REMO_COMMIT_DATE=$$date \
	    $$tags -f "$$ctx/Containerfile" "$$ctx"

image_push:
	@short=$$(git rev-parse --short=8 HEAD); \
	podman image exists $(IMAGE):$$short || { echo "image_push: no $(IMAGE):$$short; run make image first"; exit 1; }; \
	version=$$(sed -n 's/^version = "\(.*\)"$$/\1/p' Cargo.toml | head -1); \
	podman push $(IMAGE):$$short && \
	if git tag --points-at HEAD | grep -qx "v$$version"; then podman push $(IMAGE):$$version; fi && \
	podman push $(IMAGE):latest

# ── Quality gates ─────────────────────────────────────────────────────────
# REMO_ALLOW_MISSING_ASSETS lets the proxy build script substitute empty
# placeholder assets so lint/test do not require wasm-pack. Real builds never
# set it.
fmt:
	cargo fmt --all

# The scripts' style (CLAUDE.md, Working rules): every shell script under
# Google's Shell Style Guide, held by shellcheck with every optional check on,
# and the Python under PEP 8, held by ruff as ruff.toml sets it, which names
# its rules in full so that every release of ruff gives the same answer.
# Either tool missing fails the gate rather than skipping it, as a missing
# JavaScript runtime fails test_js.
SHELL_SCRIPTS := .githooks/commit-msg .githooks/pre-commit .githooks/pre-push \
	container/entrypoint.sh \
	remo-proxy/tests/fixtures/make-certs.sh tools/fuzz_run.sh \
	tools/suite/folder_guest.sh

lint_scripts:
	@for tool in shellcheck ruff; do \
	  command -v $$tool >/dev/null 2>&1 || { echo "lint_scripts: $$tool not found (dnf install ShellCheck ruff, or brew install shellcheck ruff)" >&2; exit 1; }; \
	done
	$(STEP) shellcheck --enable=all $(SHELL_SCRIPTS)
	$(STEP) ruff format --check --quiet
	$(STEP) ruff check --quiet

lint: lint_scripts
	$(STEP) cargo fmt --all --check
	REMO_ALLOW_MISSING_ASSETS=1 $(STEP) cargo clippy --workspace --all-targets -- -D warnings
# remo-tls and the proxy each with the features it ships with: one
# workspace build unifies features across its members, so proxy code naming
# a `native` item lints clean above and fails only in `make proxy` or `make
# install` (BT-D4).
	$(STEP) cargo clippy -p remo-tls --no-default-features -- -D warnings
	REMO_ALLOW_MISSING_ASSETS=1 $(STEP) cargo clippy -p remo-proxy -- -D warnings
# Neither clippy nor rustc builds the docs, so a broken intra-doc link is
# invisible to them. One survived weeks of changes before a reviewer ran
# cargo doc by hand; that is why this is a gate and not a suggestion.
	REMO_ALLOW_MISSING_ASSETS=1 RUSTDOCFLAGS="-D warnings" $(STEP) cargo doc --workspace --no-deps --quiet

test: test_rust test_js test_tools

test_rust:
	REMO_ALLOW_MISSING_ASSETS=1 $(STEP) cargo test --workspace

# The browser helpers in static/*.mjs are plain ES modules; their tests run in
# node or deno, whichever is installed, both of which have the web APIs the
# tests use (Event, crypto, structuredClone, web streams). gjs lacks them and
# is not offered (dropped 2026-10-29: 18 page tests and the service worker's
# failed under it, unseen, since the gate prefers node). Neither runtime fails
# the gate rather than skipping it. Every static/*.test.mjs runs, so a new
# module needs no rule here, and every file runs before the target fails on
# any. Each has five minutes where `timeout` exists (gtimeout on a Mac with
# coreutils), so a test that never settles cannot hold the gate. deno may read
# static/, since input.test.mjs reads index.html for its page guards and runs,
# and docs/design, for the guard on the settings sweep's inventory. A runtime
# that cannot read the page fails unless REMO_JS_ALLOW_SKIP=1; one that
# cannot read the inventory fails that guard.
JS_TESTS := $(wildcard static/*.test.mjs)

test_js:
	@if   command -v node >/dev/null 2>&1; then rt='node'; \
	elif  command -v deno >/dev/null 2>&1; then rt='deno run --allow-read=static,docs/design'; \
	else  echo 'test_js: no JavaScript runtime found (install node or deno)' >&2; exit 1; fi; \
	if    command -v timeout  >/dev/null 2>&1; then rt="timeout 300 $$rt"; \
	elif  command -v gtimeout >/dev/null 2>&1; then rt="gtimeout 300 $$rt"; fi; \
	failed=''; \
	for t in $(JS_TESTS); do echo "$$rt $$t"; $(STEP) $$rt $$t || failed="$$failed $$t"; done; \
	if [ -n "$$failed" ]; then echo "test_js: failed:$$failed" >&2; exit 1; fi

# tools/browser_repro.py's doctests: the harness's rules that need no
# browser, and its copies of the page's strings, which it reads from static/
# and holds to the page's. They drifted unseen until 2026-10-29, while nothing
# ran them. python3 is required, as node or deno is for test_js: without it
# the gate fails rather than skipping them. Then this Makefile's own recipes
# that no build runs, each in a scratch copy with stubs for what it calls
# (tools/makefile_test.py, since 2026-11-06).
test_tools:
	@command -v python3 >/dev/null 2>&1 || { echo 'test_tools: python3 not found' >&2; exit 1; }
	$(STEP) python3 -m doctest tools/browser_repro.py
	$(STEP) python3 -m doctest tools/harness_log.py
	$(STEP) python3 -m doctest tools/perf_session.py
	$(STEP) python3 -m doctest tools/page_load.py
	$(STEP) python3 -m doctest tools/third_party_notices.py
	$(STEP) python3 -m doctest tools/netem_relay.py
	$(STEP) python3 -m doctest tools/suite/replay.py
	$(STEP) python3 -m doctest tools/suite/record.py
	$(STEP) python3 -m doctest tools/suite/live.py
	$(STEP) python3 -m doctest tools/suite/devices.py
	$(STEP) python3 -m doctest tools/suite/live_print.py
	$(STEP) python3 -m doctest tools/suite/live_folder.py
	$(STEP) python3 -m doctest tools/suite/live_license.py
	$(STEP) python3 -m doctest tools/suite/live_program.py
	$(STEP) python3 -m doctest tools/suite/live_usb.py
	$(STEP) python3 -m doctest tools/usb_gadget.py
	$(STEP) python3 -m doctest .githooks/private_terms.py
	$(STEP) python3 -m doctest .githooks/commit_refs.py
	$(STEP) python3 .githooks/commit_refs.py tree
	$(STEP) python3 tools/makefile_test.py
	$(STEP) python3 tools/container_test.py

# The core and the browser crate must keep compiling for wasm32 even on a
# machine without wasm-pack: a std::net, thread or tokio dependency slipping
# into core only shows up on this target. wasm_cc first, because both builds
# of the wasm crate below run ring's build script, whose failure with a clang
# that cannot target wasm32 is one clang line deep in cc-rs's output.
check_wasm: wasm_cc
	$(STEP) cargo build -p remo-core --target wasm32-unknown-unknown
	$(STEP) cargo build -p remo-wasm --target wasm32-unknown-unknown
# The browser tests are not run here -- that needs a browser and the gate must
# work without one -- but they are COMPILED here, which needs nothing. They
# had gone stale twice by 2026-09-22, both times a signature that moved under
# a call no build ever looked at, and both times nobody noticed until someone
# ran wasm-pack by hand. A stale call is a compile error, so this catches it
# on the next `make check` instead of months later.
	REMO_ALLOW_MISSING_ASSETS=1 $(STEP) cargo check -p remo-wasm --target wasm32-unknown-unknown --tests
# The bench feature (tools/wasm_zgfx_bench.mjs) is off the shipped bundle, so
# build it here too or it rots unseen, as the fuzz crate would (D-16).
	$(STEP) cargo check -p remo-wasm --target wasm32-unknown-unknown --features bench

# The fuzz crate is outside the workspace (its targets link libFuzzer, which
# only nightly's sanitizer builds: fuzz/Containerfile), so the workspace's
# lint, test and doc never see it, and a change to core's `testing` harness
# left two targets unbuildable for a week before a fuzz run said so
# (TEST-005, D-16 in docs/audit/2026-10-30-full-review/). Its sources need no
# nightly: each target is a thin libFuzzer entry to a driver in fuzz/src/,
# which this host's stable toolchain lints here under the workspace's policy
# (the crate's [lints] table is a held copy of the root's), and whose tests
# replay every tracked crash under fuzz/artifacts/ through its target
# (TEST-002), so a fix that came undone fails the gate, not the next fuzz
# run. Its own target directory, since its profiles differ from the
# workspace's, under the workspace's (the CI job's CARGO_TARGET_DIR, else
# target/) so `make clean` and the CI volume cover it. The crate's lock is
# committed (D-16's open question; CLAUDE.md, Working rules), so
# the step builds with the lock the tree carries, which make ci checks is
# in step with the crate's manifest.
FUZZ_CHECK_DIR := $(or $(CARGO_TARGET_DIR),target)/fuzz_check
check_fuzz:
	$(STEP) cargo clippy --manifest-path fuzz/Cargo.toml --target-dir $(FUZZ_CHECK_DIR) --all-targets -- -D warnings
	$(STEP) cargo test --manifest-path fuzz/Cargo.toml --target-dir $(FUZZ_CHECK_DIR)

# The third-party notices the proxy serves (static/third-party-notices.txt,
# RD-1 of docs/audit/2026-11-06-release-review/) are what Cargo.lock and the
# crates' own files make: check_notices has tools/third_party_notices.py make
# them again and compare, so a dependency added, dropped or moved, by the lock
# or by a feature, fails the gate until `make notices` writes the file again
# and it is committed. The tool reads every crate's source, which cargo
# fetches where it is missing and can; make ci's locked fetch has them all,
# and without the network the tool says which command brings them.
notices:
	python3 tools/third_party_notices.py

check_notices:
	@command -v python3 >/dev/null 2>&1 || { echo 'check_notices: python3 not found' >&2; exit 1; }
	$(STEP) python3 tools/third_party_notices.py --check

# Cargo never deletes a build artifact: a unit's hash takes in the toolchain,
# the dependency graph, the profile, the features and the rustflags, and when
# one changes the unit is built again beside the old one. Six weeks of that
# left target/ at 148 GB and 25,857 directories, 125 GB of it dead
# (docs/audit/2026-11-02-target-growth.md). cargo-sweep deletes what no build
# has used for SWEEP_DAYS days, dating a unit by the newest access time of
# the files in its fingerprint directory, which every build that uses the
# unit reads; cargo writes them, invoked.timestamp among them, only when it
# builds the unit again (R1-18, docs/audit/2026-11-06-release-review/).
# Linux's relatime moves an access time at a read at least once a day, so
# while SWEEP_DAYS is more than one a live artifact is never touched, a dead
# set goes by itself, and the price of staying away longer is one full
# rebuild (221 s on testhost, 2026-11-02).
# Where a read moves no access time (a noatime mount)
# every unit would look as old as its last build and the sweep would delete
# what the gate had just used, so the step asks the target directory first,
# a probe file's access time set back to 2000 and then read
# (SWEEP_ATIME_MOVES), and stands aside with one line if it did not move. It
# runs from check's own recipe, after every other step, so `make -j check`
# cannot sweep what a step beside it is using, and what the gate just used is
# fresh. A soft dependency: without cargo-sweep (cargo install cargo-sweep)
# the step says so and the gate passes, which keeps make ci's container as it
# is.
#
# The probe goes in the directory cargo-sweep sweeps: the target directory
# `cargo metadata --no-deps` names, asked in the recipe as cargo-sweep asks
# it, which CARGO_TARGET_DIR, CARGO_BUILD_TARGET_DIR or a cargo
# configuration's [build] target-dir (a user's ~/.cargo/config.toml
# included) moves away from ./target. A probe of ./target's mount whatever
# they said would miss the directory the sweep deletes from (Q1-17,
# docs/audit/2026-11-06-release-review/). Where that answer cannot be read,
# the probe asks the directory CARGO_TARGET_DIR or the default names
# instead: if cargo itself fails, cargo-sweep fails too and deletes nothing,
# and python3, which reads the answer, is one of the gate's own requirements.
SWEEP_DIR = $$(cargo metadata --no-deps --format-version 1 2>/dev/null \
	| python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])' 2>/dev/null \
	|| echo '$(or $(CARGO_TARGET_DIR),target)')
SWEEP_ATIME_MOVES = mkdir -p "$(1)" && p="$(1)/.sweep-atime-probe" \
	&& echo x > "$$p" && touch -a -t 200001010000 "$$p" && cat "$$p" >/dev/null \
	&& [ -n "$$(find "$$p" -amin -1440)" ]
sweep:
ifeq ($(CARGO_SWEEP),)
	@echo "sweep: cargo-sweep not found on PATH or in $(CARGO_BIN); target/ is not swept (cargo install cargo-sweep)"
else
	@d=$(SWEEP_DIR); \
	if $(call SWEEP_ATIME_MOVES,$$d); then \
	    echo "$(CARGO_SWEEP) sweep --time $(SWEEP_DAYS) ."; \
	    $(STEP) $(CARGO_SWEEP) sweep --time $(SWEEP_DAYS) .; \
	else \
	    echo "sweep: a read moves no access time in $$d (a noatime mount?), which cargo-sweep dates artifacts by; $$d is not swept"; \
	fi
endif

check: lint test check_wasm check_fuzz check_notices
	@$(MAKE) --no-print-directory sweep STEP='$(STEP)'

# The same gate with each step's wall time printed after it, as POSIX
# `time -p` writes it (real, user, sys in seconds; GNU and BSD time alike), so
# the next person can see where the time goes. make runs a simple line without
# a shell, so this needs the `time` utility itself (macOS has it; on Fedora it
# is the `time` package). Measured on testhost, 2026-10-18,
# after `cargo clean -p` of our crates: the test build ~29 s and the
# workspace clippy ~12 s are the compiling; warm, `cargo test --workspace`
# running its binaries one after another was ~58 s of a ~65 s gate (16 s of
# it a test binary since removed, cliprdr_allocs 9 s, proxy_relay 6 s). The
# steps share little: clippy lints our crates under its own driver and checks
# dependencies without code, while the test build generates code for both,
# and the two per-crate clippy runs differ from the workspace's only in
# features (BT-D4).
STEP :=
check_timed:
	@$(MAKE) --no-print-directory check STEP='time -p'

clean:
	cargo clean
	rm -rf static/pkg $(PROXY_ASSETS_DIR)
