# Audit 2026-11-21: a fuzzing campaign took testhost's memory

Scope: the out-of-memory kills on testhost on 2026-11-21 between 13:04 and
13:08 CET, which ended the maintainer's desktop, the session that ran the
campaign and the deployed proxy.

Method: the kernel's log of the boot (`journalctl -k`: every `invoked
oom-killer` dump with its task list, every `Killed process` line), `podman
inspect` of the containers the campaign left behind, the campaign's own
scripts, and one experiment for the fix (the last section). Nothing here is
inferred from how the host felt.

## What ran

A campaign of the day, started by scripts outside the Makefile:

- 25 fuzz containers, one a target, libFuzzer in fork mode, each with a
  `--memory` of its own (7 to 24 GiB, by its workers). The caps add up to
  289 GiB. testhost has 251 GiB.
- From 13:03:03, one more container: FreeRDP's decoders (`tools/gfx_oracle`'s
  program) over the record files made from the graphics targets' corpora,
  twelve at a time (`xargs -P 12`), started with a plain `podman run`: no
  `--memory`.
- Beside them, as every day: nine lab guests under qemu.

## What held the memory

The first dump (13:04:06, 63 seconds after the oracle's container started),
resident memory by program:

| Program | Processes | Resident |
|---|---|---|
| `gfx-oracle` | 11 | 136.1 GiB |
| qemu, the lab's guests | 9 | 52.4 GiB |
| the fuzz targets, all 25 containers | 98 | 28.9 GiB |
| everything else | | 14.0 GiB |

The fuzz targets were far inside their caps. The oracle was not built for
what it was fed: a record file may name up to 65,536 surfaces of up to
16,384 x 16,384 pixels, each allocated whole, which no recording of a real
server does and a fuzzer's input does at once. The one oracle the kernel
killed held 23.5 GiB.

## What the kernel killed

37 processes in four rounds (13:04:06, 13:04:18, 13:07:36, 13:08:01). 36 of
them were not the campaign's: a browser's two processes, the terminal the
session ran in and the session itself, GNOME Remote Desktop's handover,
three GNOME shells, the user managers of five accounts, and the conmon of
the deployed proxy's container, after which nginx answered 502. The 37th, in the last round, was one `gfx-oracle`.

The order is the kernel's rule, not chance. With no cgroup limit reached, the
whole host was short (`constraint=CONSTRAINT_NONE`, `global_oom`), and the
kernel picks by size and `oom_score_adj`: systemd runs a user manager's and a
desktop's processes at 100 to 300, podman starts a container's at 0. An
adjustment of 200 is worth a fifth of the machine's memory, 50 GiB here, so a
terminal of 0.3 GiB outranked an oracle of 23 GiB.

## Findings

1. **A cap a container is no cap on their sum.** The rule of 2026-10-31
   (TEST-007) put `--memory` on `make fuzz`'s one container. A campaign runs
   many, and nothing bounded them together: 289 GiB of caps on 251.
2. **A container started without a cap has none, and nothing notices.** The
   oracle's `podman run` was written by hand in a script, as a campaign's are.
   A rule that every launch line must carry its own limit is kept only as
   long as nobody forgets it once.
3. **Under a shortage of the whole host's, the fuzzers went last.** The
   processes that could be lost at no cost had the kernel's lowest badness.
4. **The swap was full before the run** (8 GiB, used by the lab's guests), so
   nothing softened the shortage. Not the project's to change.

## What was done on the host

The deployed proxy's user manager, which the kernel had killed, was started
again (`systemctl start user@<uid>.service`; the account lingers, and its
Quadlet unit came up with it). nginx had not stopped. No fuzz process
outlived the kills; podman still lists the campaign's containers as running,
their conmon having been killed, until they are removed.

## Decision

One cap for everything a fuzz run starts, set where no launch line can leave
it out, and the kernel's order turned round (CLAUDE.md, Fuzzing):

- `tools/fuzz_run.sh` is the one way a container of fuzz work is started. It
  sets `remo-fuzz.slice` of the user's systemd manager to a total
  (`FUZZ_MEMORY_TOTAL`, a quarter of the machine's memory unless set), no
  swap, and a share of the processors (`FUZZ_CPUS`, half unless set), starts
  the container in that slice with `--oom-score-adj=1000`, and starts nothing
  where the slice cannot be set.
- The Makefile's `FUZZ_RUN` is that script, so `make fuzz`, `fuzz_all`,
  `fuzz_seed` and `fuzz_list` run under it, and a campaign's script calls it
  where it would have called `podman run`.

Shown to see the fault, on testhost, through the script with
`FUZZ_MEMORY_TOTAL=300M`: one container holding 120 MB under a `--memory` of
250 MiB ran to its end; three of the same at once, each inside its own cap
and 360 MB between them, met the total, and the kernel killed two of them
inside the slice (`constraint=CONSTRAINT_MEMCG`,
`oom_memcg=…/remo-fuzz.slice`, each at `oom_score_adj` 1000) and nothing
outside it. `make fuzz TIME=20` ran as before, its container in the slice
under a quarter of the memory (62.9 GiB) and 64 processors.

What this does not cover: a container started by `podman run` itself, by a
script that does not know the rule. That needs a limit the host gives every
container of the account whether asked or not, which is the machine's
configuration and not this tree's.
