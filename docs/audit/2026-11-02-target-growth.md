# Audit 2026-11-02: the build directory's growth

Scope: `target/` on testhost, the project checkout, as it stood
after six weeks of `make check` without a `cargo clean`. Prompted by a
shell prompt taking seconds to enter the directory.

Method: `find`, `du` and `ls` over `target/`, the fingerprint JSON files read
with a script (each names the toolchain, profile, features, rustflags and
dependency hashes its unit was built with), `git log` over `Cargo.toml`,
`Cargo.lock` and `.cargo/config.toml`, and `rpm` for the toolchain's install
date. Nothing was changed until the decision at the end.

## What the directory held

| Tree | Size | Directories | Files |
|---|---|---|---|
| `target/debug` | 132 GB | 19,983 | 366,183 |
| `target/llvm-cov-target` | 6.6 GB | 845 | 12,495 |
| `target/wasm32-unknown-unknown` | 4.5 GB | 1,937 | 23,348 |
| `target/release` | 4.2 GB | 2,257 | 13,499 |
| `target/fuzz_check` | 0.6 GB | 275 | 2,464 |
| whole of `target/` | 148 GB | 25,857 | ~445,000 entries |

The repository itself is 680 tracked files in 132 directories.

Inside `target/debug`:

| Directory | Size | Directories | What |
|---|---|---|---|
| `deps` | 77 GB | 1 | 17,426 files; 64 GB of them test and binary executables, 17.5 GB rlibs |
| `incremental` | 52 GB | 10,234 | 3,941 unit flavours, 6,292 session directories |
| `build` | 5.1 GB | 1,211 | build-script outputs: 52 flavours of rustls's, 36 of ffmpeg-sys-next's, 28 of the proxy's |
| `.fingerprint` | 135 MB | 8,535 | one directory per unit flavour |

A core test binary is about 170 MB with its debug information, and the
workspace has 92 integration test files, each its own binary.

## Why it grows

cargo never deletes an artifact. A compile unit's directory name is a hash of
its inputs: the toolchain, the dependency graph (each dependency's own hash),
the profile, the features, the rustflags. When any of those changes, the unit
is built again under a new hash and the old build stays, dead, since nothing
will ask for that hash again. cargo has no collector for `target/`; its
garbage collection (1.78 and later) covers the global registry cache alone.

`remo-core` alone had 1,561 fingerprint directories, from 46 compile units
(the library, its docs, 34 integration tests and the rest) in up to 38
flavours each. The inputs that varied since September:

| Input | Distinct values seen for core |
|---|---|
| rustc version | 3 |
| dependency graph (`Cargo.lock` had 25 commits in October) | 16 |
| profile hash | 33 |
| feature set (`testing` on or off) | 2 |
| rustflags (the lld line of 2026-10-18, before and after) | 2 |
| distinct combinations that ever built core | 90 |

The three events that make a set dead:

1. **A toolchain upgrade.** rustc 1.99.1 was installed on 2026-10-23;
   12,762 of the 17,426 files in `deps` (60 of 77 GB) and 2,778 of the 3,941
   incremental flavours (34 of 52 GB) predate it and can never be reused.
2. **A `Cargo.lock` change.** Everything downstream of the changed crate is
   re-hashed; the old set stays.
3. **A crate, profile or rustflags removed or changed.** The desktop client
   removed on 2026-10-18 had left 1,010 fingerprints and 26 GB (sdl2, ffmpeg)
   two weeks later.

Between those events the set is live and reused, so cleaning "after a
feature" would only force the next full rebuild for nothing.

## The side effect that surfaced it

The global git configuration had `core.fsmonitor = true`. With it, the
first `git status` in a repository with no daemon running starts one, and
git's Linux daemon (`register_inotify` in `fsm-listen-linux.c`) walks every
directory of the worktree before it opens its socket, ignored directories
included, with no setting to leave one out: an `lstat` per entry and an
inotify watch per directory, 26,159 watches here. Measured with a warm cache:

| What | Time |
|---|---|
| shell prompt, daemon running | 0.035 s |
| shell prompt, no daemon (3 runs) | 2.00 to 2.05 s |
| `git fsmonitor--daemon start` alone | 1.98 s |
| `git status` with fsmonitor off | 0.00 s |

After a boot the cache is cold, so the stall is longer. No repository on that
machine is near the size (100,000 tracked files or so) where the daemon
pays that back; the global setting is off since 2026-11-02.

## Decision

- `make check` ends with `make sweep`, which runs `cargo-sweep --time 3` over
  the project's own `target/`: cargo rewrites a unit's `invoked.timestamp` on
  every build that uses it, so the sweep deletes exactly what no build has
  used for three days and never touches a live artifact. A dead set goes by
  itself three days after the event that killed it, and nothing has to be
  remembered. The maintainer chose three days over seven, and the Makefile
  over a systemd timer (tried the same day and taken out): everything about
  the project stays in its folder.

  Corrected 2026-11-06 (R1-18, `docs/audit/2026-11-06-release-review/`): the
  premise above is wrong. cargo writes a unit's fingerprint files,
  `invoked.timestamp` among them, only when it builds the unit again, and
  cargo-sweep 0.8.0 dates a unit by the newest access time of the files in
  its fingerprint directory (`fingerprint.rs`, `last_used_time`), which every
  build that uses the unit reads. So liveness rests on access times: Linux's
  relatime moves one at a read at least once a day, which keeps a live
  artifact safe while `SWEEP_DAYS` is more than one, but on a noatime mount
  every unit looks as old as its last build. The step now asks the target
  directory first whether a read moves an access time and stands aside with
  one line where it does not. And the sweep now runs last in `check`'s own
  recipe, a sub-make started once every other step is done: as a prerequisite
  beside the others it set no order, so `make -j check` could sweep what a
  build beside it was reusing.
- `cargo-sweep` (0.8.0, `cargo install cargo-sweep`) is a soft dependency:
  without it the step prints one line and the gate passes, so `make ci`'s
  container is unchanged.
- `cargo clean` was run on 2026-11-02 (cargo reported 420,045 files and
  161 GiB removed, in 32 s) and `make check_timed` run from scratch, to put
  the price of three days away from the project beside the rule: 221 s wall
  and 1,145 s of CPU on testhost. The gate's one live set is 9.1 GB
  in 2,128 directories.
- Not done, and left for a measured commit of their own: line tables only in
  the test profile (the 170 MB test binaries) and no incremental cache under
  `make check` (the 52 GB), both trading build speed or backtrace detail.
- Not swept: `make ci`'s named target volume (`remo-ci-target`), which
  grows the same way at the pace CI runs and has no cargo-sweep in its
  image; `make ci_clean` drops it when it matters. The other clones on testhost
  (`remo-review` and others) run no gate and are swept by hand.
