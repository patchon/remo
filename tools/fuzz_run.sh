#!/bin/bash
#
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
#   FUZZ_CPUS           how many processors they share; half of them unless
#                       set
#
# A container's own --memory, among the arguments, is one container's bound
# inside the total. It is not enough alone: 25 containers' caps added up to
# more than the host had, and one started without a cap took the rest.
#
# Written to Google's Shell Style Guide, and held to shellcheck.

set -euo pipefail

readonly SLICE=remo-fuzz.slice

# In a shortage of the whole host's the kernel picks by oom_score_adj, where
# a desktop's processes run at 100 to 300 and a container's at 0: the fuzzers
# were the last to go. At 1000 they are the first.
readonly FIRST_TO_GO=--oom-score-adj=1000

#######################################
# Writes each line of a message to STDERR, and exits.
# Arguments:
#   The exit status, then the message's lines.
#######################################
die() {
  local status="$1"
  local line
  shift
  for line in "$@"; do
    printf 'fuzz_run: %s\n' "${line}" >&2
  done
  exit "${status}"
}

#######################################
# The processors the fuzz containers share: FUZZ_CPUS, else half of this
# computer's, at least one.
# Globals:
#   FUZZ_CPUS
# Outputs:
#   Writes the count to STDOUT.
#######################################
processors() {
  local cpus="${FUZZ_CPUS:-}"
  local online
  if [[ -z "${cpus}" ]]; then
    online="$(getconf _NPROCESSORS_ONLN)"
    cpus=$(( online / 2 ))
    (( cpus >= 1 )) || cpus=1
  fi
  case "${cpus}" in
    *[!0-9]* | 0)
      die 2 "FUZZ_CPUS=${cpus} is not a count of processors"
      ;;
    *)
      printf '%s' "${cpus}"
      ;;
  esac
}

main() {
  local total cpus remote
  if (( $# == 0 )); then
    echo "usage: tools/fuzz_run.sh PODMAN-RUN-ARGUMENTS..." >&2
    exit 2
  fi

  # A remote podman (a Mac's podman machine) runs its containers in a machine
  # whose memory is the bound on them all, and a slice of this computer's
  # would not be theirs.
  remote="$(podman info --format '{{.Host.ServiceIsRemote}}' 2>/dev/null \
    || true)"
  if [[ "${remote}" == true ]]; then
    exec podman run "${FIRST_TO_GO}" "$@"
  fi

  total="${FUZZ_MEMORY_TOTAL:-25%}"
  cpus="$(set -e; processors)"

  # The slice needs no unit file: systemd makes one of the name, and
  # --runtime keeps the limits until the user manager ends, so each start
  # sets them again. Rootless podman's containers are scopes of the user
  # manager, so the slice is the user manager's.
  if ! systemctl --user set-property --runtime "${SLICE}" \
    "MemoryMax=${total}" MemorySwapMax=0 "CPUQuota=$(( cpus * 100 ))%"; then
    die 1 \
      "the limits of ${SLICE} could not be set" \
      "(systemctl --user set-property)," \
      "so nothing is started: fuzz work runs under its total or not at all"
  fi

  exec podman run --cgroup-parent="${SLICE}" "${FIRST_TO_GO}" "$@"
}

main "$@"
