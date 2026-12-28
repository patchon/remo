#!/usr/bin/env bash
#
# remo's folder check, the guest's side on xrdp (tools/suite/live_folder.py):
# folder_guest.ps1's part, saying the same lines on standard output. Run in
# the guest as the account whose session has the folder, by whatever the
# caller has for that (the lab: its own lab_suite.sh folder-guest).
#
# Arguments: SHARE BIG PROBE [gone]

set -euo pipefail

readonly WAIT_SECONDS=30

#######################################
# Say a line with the time that has gone since a time date gave.
# Arguments:
#   The line's beginning, then a time in milliseconds
# Outputs:
#   Writes WHAT|MS to stdout
#######################################
say_since() {
  local now
  now=$(date +%s%3N)
  echo "$1|$((now - $2))"
}

#######################################
# Try to change something of the folder, and say whether it was refused.
# Arguments:
#   What it is called, then the command
# Outputs:
#   Writes kept|WHAT, changed|WHAT or error|WHAT to stdout
#######################################
try_change() {
  local what=$1 said
  shift
  if said=$(LC_ALL=C "$@" 2>&1); then
    echo "changed|${what}"
  elif [[ "${said}" == *'ermission denied'* ]]; then
    echo "kept|${what}"
  else
    echo "error|${what}: ${said}"
  fi
}

#######################################
# Say each file under a folder with its size and hash.
# Arguments:
#   The folder
# Outputs:
#   Writes a line a file to stdout
#######################################
say_files() {
  local path name size sum
  cd "$1"
  while IFS= read -r -d '' path; do
    name=$(printf '%s' "${path#./}" | base64 -w0)
    size=$(stat -c %s "${path}")
    sum=$(sha256sum < "${path}")
    echo "file|${name}|${size}|${sum%% *}"
  done < <(find . -type f -print0 || true)
}

main() {
  local -r share=$1 big=$2 probe=$3 gone=${4:-}
  local -r there="${HOME}/thinclient_drives/${share}"
  local began copy count
  began=$(date +%s%3N)
  if [[ -n "${gone}" ]]; then
    until [[ ! -e "${there}/${probe}" ]] || ((SECONDS >= WAIT_SECONDS)); do
      sleep 0.25
    done
    if [[ -e "${there}/${probe}" ]]; then
      echo 'error|the folder is still there'
    else
      echo "gone|${SECONDS}"
    fi
    return
  fi
  until [[ -e "${there}/${probe}" ]]; do
    if ((SECONDS >= WAIT_SECONDS)); then
      echo "error|no folder of the page's is in this session"
      return
    fi
    sleep 0.1
  done
  say_since there "${began}"
  copy=$(mktemp -d)
  # shellcheck disable=SC2064  # the folder made now, not one named later
  trap "rm -rf -- '${copy}'" EXIT
  began=$(date +%s%3N)
  count=$(find "${there}" -mindepth 1 | wc -l)
  say_since "listed|${count}" "${began}"
  began=$(date +%s%3N)
  cp -- "${there}/${big}" "${copy}/"
  say_since big "${began}"
  began=$(date +%s%3N)
  find "${there}" -mindepth 1 -maxdepth 1 ! -name "${big}" \
    -exec cp -r -t "${copy}" -- {} +
  say_since copied "${began}"
  (say_files "${copy}")
  try_change new touch "${there}/new.txt"
  try_change append dd if=/dev/zero of="${there}/${probe}" bs=1 count=1 \
    oflag=append conv=notrunc status=none
  try_change rename mv "${there}/${probe}" "${there}/other.bin"
  try_change delete rm -f "${there}/${probe}"
  if [[ -e "${there}/not-there.txt" ]]; then
    echo 'missing|no'
  else
    echo 'missing|yes'
  fi
}

main "$@"
