#!/bin/bash
#
# The container's entrypoint (CLAUDE.md, The container; docs/container.md).
#
# With no arguments it runs remo-proxy from the environment:
#   REMO_TARGET      the RDP server, host[:port] (3389 when no port is given),
#                    the one target the proxy allows; a name is also allowed
#                    by each address it resolves to at the start, since an
#                    --allow name reaches public addresses alone
#   REMO_SERVER_PIN  the server's certificate pin, sha256//<base64>; several
#                    may be given, separated by commas
#   REMO_LISTEN      where the proxy listens (0.0.0.0:8443)
#   REMO_HOSTNAMES   names and addresses for the page's certificate, separated
#                    by commas (the host's name and addresses by default)
# and serves HTTPS with the certificate kept in $REMO_DATA (/var/lib/remo),
# made self-signed at the first start, valid 825 days and made again within
# 30 days of its end (one it made alone): the page needs a secure origin.
#
# `quadlet` prints a Quadlet unit carrying that environment, for systemd to
# start the proxy at boot. Arguments starting with - go to remo-proxy as
# given, in place of all of the above (remo-proxy --help lists them).
#
# Bash, coreutils and glibc's getent only: that is what ubi-micro has.
# Written to Google's Shell Style Guide, and held to shellcheck.

set -euo pipefail

readonly DATA="${REMO_DATA:-/var/lib/remo}"
readonly LISTEN="${REMO_LISTEN:-0.0.0.0:8443}"
readonly IMAGE="${REMO_IMAGE:-ghcr.io/patchon/remo:latest}"
readonly DEFAULT_PORT=3389

#######################################
# Writes a message to STDERR, prefixed with remo.
# Arguments:
#   The message, its words joined by spaces.
# Outputs:
#   Writes the message to STDERR.
#######################################
say() {
  printf 'remo: %s\n' "$*" >&2
}

#######################################
# Writes a message to STDERR and exits with status 2.
# Arguments:
#   The message, its words joined by spaces.
#######################################
fail() {
  say "$@"
  exit 2
}

#######################################
# Writes how the entrypoint is called to STDERR, and exits with status 2.
#######################################
usage() {
  cat >&2 <<'EOF'
usage: (no arguments)  run the proxy from REMO_TARGET and REMO_SERVER_PIN
       quadlet         print a Quadlet unit for systemd, from the same
                       variables
       --<flag> ...    run remo-proxy with exactly these flags
                       (--help lists them)
EOF
  exit 2
}

#######################################
# Prints the target with its port: 3389 when none is given, and an IPv6
# address in brackets.
# Globals:
#   REMO_TARGET
# Outputs:
#   Writes the target to STDOUT.
#######################################
target() {
  local t="${REMO_TARGET:-}"
  [[ -n "${t}" ]] \
    || fail "REMO_TARGET is not set: the RDP server's host[:port]," \
      "127.0.0.1 for a server on this machine"
  if [[ "${t}" =~ ^\[[0-9A-Fa-f:.]+\]$ ]]; then
    printf '%s:%s' "${t}" "${DEFAULT_PORT}"
  elif [[ "${t}" =~ ^\[[0-9A-Fa-f:.]+\]:[0-9]+$ ]]; then
    printf '%s' "${t}"
  elif [[ "${t}" == *:*:* ]]; then
    fail "REMO_TARGET '${t}': write an IPv6 address in brackets," \
      "[addr] or [addr]:port"
  elif [[ "${t}" =~ ^[^:]+:[0-9]+$ ]]; then
    printf '%s' "${t}"
  elif [[ "${t}" != *:* ]]; then
    printf '%s:%s' "${t}" "${DEFAULT_PORT}"
  else
    fail "REMO_TARGET '${t}' is not host[:port]"
  fi
}

#######################################
# Prints the pins, each checked: sha256// and a SHA-256 in base64
# (RFC 7469 2.4).
# Globals:
#   REMO_SERVER_PIN
# Outputs:
#   Writes each pin to STDOUT, one a line.
#######################################
pins() {
  local p="${REMO_SERVER_PIN:-}"
  local one
  local -a list
  [[ -n "${p}" ]] \
    || fail "REMO_SERVER_PIN is not set: run the command in step 2 of" \
      "docs/container.md on the machine that runs gnome-remote-desktop," \
      "and give the pin it prints"
  IFS=, read -r -a list <<<"${p}"
  for one in "${list[@]}"; do
    one="${one// /}"
    [[ "${one}" =~ ^sha256//[A-Za-z0-9+/]{43}=$ ]] \
      || fail "REMO_SERVER_PIN '${one}' is not a pin:" \
        "sha256// and 44 characters of base64"
    printf '%s\n' "${one}"
  done
}

#######################################
# Prints the subjectAltName the page's certificate carries: REMO_HOSTNAMES,
# else the host's name, localhost and every address the container sees (the
# host's under --network host).
# Globals:
#   REMO_HOSTNAMES
#   HOSTNAME
# Outputs:
#   Writes subjectAltName=<names> to STDOUT.
#######################################
san() {
  local -a out=()
  local -a names
  local item addr line hex scope host
  local prev=''
  if [[ -n "${REMO_HOSTNAMES:-}" ]]; then
    IFS=, read -r -a names <<<"${REMO_HOSTNAMES}"
    for item in "${names[@]}"; do
      item="${item// /}"
      [[ -n "${item}" ]] || continue
      if [[ "${item}" =~ ^[0-9.]+$ || "${item}" == *:* ]]; then
        out+=("IP:${item}")
      else
        out+=("DNS:${item}")
      fi
    done
  else
    host="${HOSTNAME:-}"
    if [[ -z "${host}" ]]; then
      host="$(cat /proc/sys/kernel/hostname 2>/dev/null || true)"
    fi
    if [[ -n "${host}" && "${host}" != localhost ]]; then
      out+=("DNS:${host}")
    fi
    out+=("DNS:localhost" "IP:127.0.0.1" "IP:::1")
    # IPv4: fib_trie names each local address on the line before its
    # '/32 host LOCAL' line.
    if [[ -r /proc/net/fib_trie ]]; then
      while read -r line; do
        if [[ "${line}" == "/32 host LOCAL" \
          && "${prev}" =~ ^\|--\ ([0-9.]+)$ ]]; then
          addr="${BASH_REMATCH[1]}"
          if [[ "${addr}" != 127.* \
            && " ${out[*]} " != *" IP:${addr} "* ]]; then
            out+=("IP:${addr}")
          fi
        fi
        prev="${line}"
      done </proc/net/fib_trie
    fi
    # IPv6: if_inet6 gives each address as 32 hex digits; global scope (00).
    if [[ -r /proc/net/if_inet6 ]]; then
      while read -r hex _ _ scope _ _; do
        [[ "${scope}" == 00 ]] || continue
        addr="${hex:0:4}:${hex:4:4}:${hex:8:4}:${hex:12:4}"
        addr+=":${hex:16:4}:${hex:20:4}:${hex:24:4}:${hex:28:4}"
        if [[ " ${out[*]} " != *" IP:${addr} "* ]]; then
          out+=("IP:${addr}")
        fi
      done </proc/net/if_inet6
    fi
  fi
  local IFS=,
  printf 'subjectAltName=%s' "${out[*]}"
}

#######################################
# Makes the page's certificate, unless one is there to keep. A certificate
# is kept unless this entrypoint made it (tls.made-by-remo beside it) and it
# has 30 days or less left, so an operator's own is never replaced. 825 days
# is the most Apple's platforms take for a TLS server certificate.
# Globals:
#   DATA
# Outputs:
#   Writes what it made to STDERR.
#######################################
certificate() {
  local crt="${DATA}/tls.crt"
  local key="${DATA}/tls.key"
  local mark="${DATA}/tls.made-by-remo"
  local names
  if [[ -e "${crt}" && -e "${key}" ]]; then
    [[ -e "${mark}" ]] || return 0
    if openssl x509 -checkend $((30 * 86400)) -noout -in "${crt}" \
      >/dev/null 2>&1; then
      return 0
    fi
    say "the page's certificate ends within 30 days; making a new one"
  fi
  names="$(set -e; san)"
  mkdir -p "${DATA}"
  (
    umask 077 &&
      openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
        -days 825 -keyout "${key}" -out "${crt}" -subj /CN=remo \
        -addext "${names}" -addext extendedKeyUsage=serverAuth 2>/dev/null
  ) || fail "could not make the page's certificate in ${DATA}"
  : >"${mark}"
  say "made a self-signed certificate for the page, ${crt}" \
    "(${names#subjectAltName=}); the browser asks once to trust it"
}

#######################################
# Sets the rules for the target: --allow for it as given, and for a name also
# --allow-cidr for each address it resolves to now. An --allow name reaches
# public addresses alone (remo-proxy's policy), so a name on the LAN would be
# refused at connect without them.
# Globals:
#   rules (set)
# Arguments:
#   The target, host:port.
# Outputs:
#   Writes the addresses a name resolved to to STDERR.
#######################################
allow_rules() {
  local t="$1"
  local port="${t##*:}"
  local host="${t%:*}"
  local addr
  local seen=' '
  rules=(--allow "${t}")
  if [[ "${host}" == \[*\] \
    || "${host}" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    return 0
  fi
  while read -r addr _; do
    [[ "${seen}" == *" ${addr} "* ]] && continue
    seen+="${addr} "
    if [[ "${addr}" == *:* ]]; then
      rules+=(--allow-cidr "[${addr}/128]:${port}")
    else
      rules+=(--allow-cidr "${addr}/32:${port}")
    fi
  done < <(getent ahosts "${host}" || true)
  [[ "${seen}" != ' ' ]] \
    || fail "REMO_TARGET '${host}' does not resolve here:" \
      "give the RDP server's IP address"
  say "REMO_TARGET ${host} resolves to${seen% };" \
    "those addresses are allowed (a new address needs a restart)"
}

#######################################
# Prints a Quadlet unit carrying the environment given.
# Globals:
#   IMAGE
#   REMO_TARGET
#   REMO_SERVER_PIN
#   REMO_LISTEN
#   REMO_HOSTNAMES
# Outputs:
#   Writes the unit to STDOUT.
#######################################
quadlet() {
  local t
  t="$(set -e; target)"
  pins >/dev/null
  cat <<EOF
# remo, RDP in the browser. Save as
# ~/.config/containers/systemd/remo.container, then:
#   systemctl --user daemon-reload && systemctl --user start remo
# and, to start it at boot without a login: loginctl enable-linger "\$USER"
[Unit]
Description=remo, RDP in the browser

[Container]
ContainerName=remo
Image=${IMAGE}
Network=host
Volume=remo:/var/lib/remo:Z
Environment=REMO_TARGET=${REMO_TARGET}
Environment=REMO_SERVER_PIN=${REMO_SERVER_PIN}
EOF
  if [[ -n "${REMO_LISTEN:-}" ]]; then
    printf 'Environment=REMO_LISTEN=%s\n' "${REMO_LISTEN}"
  fi
  if [[ -n "${REMO_HOSTNAMES:-}" ]]; then
    printf 'Environment=REMO_HOSTNAMES=%s\n' "${REMO_HOSTNAMES}"
  fi
  cat <<'EOF'
AutoUpdate=registry

[Service]
Restart=always

[Install]
WantedBy=default.target
EOF
}

#######################################
# Runs remo-proxy from the environment, with HTTPS and the target's rules.
# Globals:
#   DATA
#   LISTEN
#######################################
run() {
  local t p pin_lines
  local -a pinlist
  local -a args
  local -a rules=()
  t="$(set -e; target)"
  pin_lines="$(set -e; pins)"
  mapfile -t pinlist <<<"${pin_lines}"
  allow_rules "${t}"
  certificate
  args=(--listen "${LISTEN}" --tls-cert "${DATA}/tls.crt"
    --tls-key "${DATA}/tls.key" "${rules[@]}")
  for p in "${pinlist[@]}"; do
    args+=(--server-pin "${p}")
  done
  exec remo-proxy "${args[@]}"
}

main() {
  case "${1:-}" in
    '') run ;;
    quadlet) quadlet ;;
    -*) exec remo-proxy "$@" ;;
    *) usage ;;
  esac
}

main "$@"
