#!/bin/sh
# tools/fuzz_run.sh PODMAN-RUN-ARGUMENTS...
#
# The one way a container of fuzz work is started: `podman run` with the
# arguments given, under the one cap everything a fuzz run starts shares
# (CLAUDE.md, Fuzzing; docs/audit/2026-11-21-fuzz-campaign-oom.md). The
# Makefile's FUZZ_RUN is this script, and a campaign's own script calls it
# wherever it would have called `podman run`, whatever the image: a fuzz
# target, a build, a program given what a fuzzer made.
#
#   FUZZ_MEMORY_TOTAL   what all of them hold together, as systemd's MemoryMax
#                       takes it (64G, 25%); a quarter of the machine's memory
#                       unless set
#   FUZZ_CPUS           how many processors they share; half of them unless set
#
# A container's own --memory, among the arguments, is one container's bound
# inside the total. It is not enough alone: 25 containers' caps added up to
# more than the host had, and one started without a cap took the rest.
set -eu

SLICE=remo-fuzz.slice

if [ $# -eq 0 ]; then
    echo "usage: tools/fuzz_run.sh PODMAN-RUN-ARGUMENTS..." >&2
    exit 2
fi

# In a shortage of the whole host's the kernel picks by oom_score_adj, where
# a desktop's processes run at 100 to 300 and a container's at 0: the fuzzers
# were the last to go. At 1000 they are the first.
FIRST_TO_GO=--oom-score-adj=1000

# A remote podman (a Mac's podman machine) runs its containers in a machine
# whose memory is the bound on them all, and a slice of this computer's
# would not be theirs.
if [ "$(podman info --format '{{.Host.ServiceIsRemote}}' 2>/dev/null)" = true ]; then
    exec podman run "$FIRST_TO_GO" "$@"
fi

total=${FUZZ_MEMORY_TOTAL:-25%}
cpus=${FUZZ_CPUS:-}
if [ -z "$cpus" ]; then
    cpus=$(( $(getconf _NPROCESSORS_ONLN) / 2 ))
    [ "$cpus" -ge 1 ] || cpus=1
fi
case $cpus in
    *[!0-9]* | 0)
        echo "fuzz_run: FUZZ_CPUS=$cpus is not a count of processors" >&2
        exit 2
        ;;
esac

# The slice needs no unit file: systemd makes one of the name, and --runtime
# keeps the limits until the user manager ends, so each start sets them
# again. Rootless podman's containers are scopes of the user manager, so the
# slice is the user manager's.
if ! systemctl --user set-property --runtime "$SLICE" \
    "MemoryMax=$total" MemorySwapMax=0 "CPUQuota=$((cpus * 100))%"; then
    echo "fuzz_run: the limits of $SLICE could not be set (systemctl --user set-property)," >&2
    echo "fuzz_run: so nothing is started: fuzz work runs under its total or not at all" >&2
    exit 1
fi

exec podman run --cgroup-parent="$SLICE" "$FIRST_TO_GO" "$@"
