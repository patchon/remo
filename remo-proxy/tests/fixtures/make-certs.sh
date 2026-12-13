#!/bin/bash
#
# Remakes the server certificates the relay and listener tests serve, and the
# other encodings of their keys, from the keys beside them, which stay as
# they are: the pins in proxy_relay.rs, tests/common and src/tests.rs, and
# rsa-pubkey.der (RSA_PUBKEY_DER), are the keys', so a new key would be a new
# pin. Needs OpenSSL 3.4 or later (-not_before). The serial numbers are fixed,
# an RSA PKCS#1 v1.5 signature is deterministic and so is a key's conversion
# to another encoding, so running it again writes the committed files byte
# for byte, which is how to check that they came from here. The one exception
# is the encrypted key, whose salt and IV are random: it is written only when
# it is not there.
#
# Every certificate starts on 2019-06-30. Apple's TLS policy refuses a server
# certificate whose notBefore is on or after 2019-07-01 when its validity is
# over 825 days (errSecCertificateValidityPeriodTooLong, -67901) or it has no
# serverAuth extendedKeyUsage (errSecInvalidExtendedKeyUsage, -67609):
# "Requirements for trusted certificates in iOS 13 and macOS 10.15", Apple
# support HT210176. These are test certificates meant to outlast the tests,
# so they start before the rule does rather than expire under them; the rule
# made a Mac refuse them for a reason no test is about (MAC-04 in
# docs/audit/2026-09-23-proxy-on-macos.md). OpenSSL applies neither rule.
#
# A server certificate the relay is to verify as its own --server-ca is
# CA:FALSE: webpki, which checks the server for every client through
# remo-tls, never takes a CA:TRUE certificate as the server's own
# (CaUsedAsEndEntity), and takes a name from the subjectAltName alone
# (docs/design/2026-09-30-proxy-tls.md).

set -euo pipefail

readonly NOT_BEFORE='20190630000000Z'

#######################################
# Writes one certificate for a key, signed by that key.
# Globals:
#   ext
# Arguments:
#   The key file, the certificate file to write, its serial number, its
#   subject and its notAfter, then each line of its extensions.
#######################################
cert() {
  local key="$1"
  local out="$2"
  local serial="$3"
  local subject="$4"
  local not_after="$5"
  shift 5
  printf '%s\n' "$@" >"${ext}"
  openssl x509 -new -key "${key}" -set_serial "${serial}" \
    -subj "${subject}" -not_before "${NOT_BEFORE}" \
    -not_after "${not_after}" -extfile "${ext}" -out "${out}"
}

main() {
  cd "$(dirname "$0")"
  ext="$(mktemp)"
  trap 'rm -f "${ext}"' EXIT

  # The relay's verified server for 127.0.0.1 and localhost, and the HTTPS
  # listener's identity; rsa-cert.der is the same certificate in DER, which
  # load_identity must refuse (MAC-02).
  cert rsa-key.pem rsa-cert.pem 0x4F451AC376101B70341FB51B0D94F4DF57912A \
    /CN=remo-proxy-test 21260827122642Z \
    'subjectKeyIdentifier = hash' \
    'authorityKeyIdentifier = none' \
    'basicConstraints = critical, CA:FALSE' \
    'subjectAltName = DNS:localhost, IP:127.0.0.1'
  openssl x509 -in rsa-cert.pem -outform der -out rsa-cert.der

  # The server of a bracketed target, [::1]:port, named by that address
  # alone (PRX-09).
  cert v6-key.pem v6-cert.pem 0x78D85A83911203AF8CD35297A74F3D94C1BB782C \
    /CN=remo-proxy-test-v6 21260827190205Z \
    'subjectKeyIdentifier = hash' \
    'authorityKeyIdentifier = none' \
    'basicConstraints = critical, CA:FALSE' \
    'subjectAltName = IP:::1'

  # The shape of the certificate gnome-remote-desktop makes for itself:
  # CA:TRUE and no subjectAltName, so no address can match it (RFC 2818
  # section 3.1). With a notBefore after the rule's, a Mac refused it for its
  # validity, and the test that says it fails by address passed there for
  # that reason (MAC-08).
  cert grd-key.pem grd-cert.pem 0x3A91160E0E4B20B5A7FE39AB73B7A635EB490FC6 \
    /CN=grd-like 21260830100608Z \
    'subjectKeyIdentifier = hash' \
    'authorityKeyIdentifier = keyid:always' \
    'basicConstraints = critical, CA:TRUE'

  # A server named in its CN alone: CA:FALSE, CN=localhost and no
  # subjectAltName, from the RSA key, so its pin is RSA_PIN. OpenSSL takes
  # the CN when there is no subjectAltName; webpki does not (RFC 9525 section
  # 2, "The Common Name RDN MUST NOT be used to identify a service", and
  # appendix A).
  cert rsa-key.pem cn-only-cert.pem \
    0x640A310A511DB1E724CB2789A90FCF42920A4475 \
    /CN=localhost 21260827122642Z \
    'subjectKeyIdentifier = hash' \
    'authorityKeyIdentifier = none' \
    'basicConstraints = critical, CA:FALSE'

  # rsa-cert.pem's names and key with a notAfter a year after its notBefore,
  # so expired since 2020-06-30: a pinned server still presenting an expired
  # certificate, which the pin authenticates whatever its dates (RFC 7671
  # section 5.1) and the relay warns about. Its pin is RSA_PIN.
  cert rsa-key.pem expired-cert.pem \
    0x1B5E07A4C92F3D6E8A0B4C1D2E3F405162738495 \
    /CN=remo-proxy-test 20200630000000Z \
    'subjectKeyIdentifier = hash' \
    'authorityKeyIdentifier = none' \
    'basicConstraints = critical, CA:FALSE' \
    'subjectAltName = DNS:localhost, IP:127.0.0.1'

  # The listener's keys in the other encodings it reads or refuses (decision
  # 8 of the proxy TLS design): PKCS#1 and SEC1, which it serves, and an
  # encrypted PKCS#8 key and a DER one, which it refuses naming the file.
  openssl pkey -in rsa-key.pem -traditional -out rsa-key-pkcs1.pem
  openssl pkey -in ec-key.pem -traditional -out ec-key-sec1.pem
  openssl pkey -in rsa-key.pem -outform DER -out rsa-key.der
  if [[ ! -e rsa-key-encrypted.pem ]]; then
    openssl pkcs8 -topk8 -in rsa-key.pem -v2 aes-256-cbc \
      -passout pass:remo-proxy-test -out rsa-key-encrypted.pem
  fi
}

main "$@"
