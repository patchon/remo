# Audit: remo-proxy on macOS

Date: 2026-09-23
Scope: `cargo test -p remo-proxy` on a Mac (macOS 26, rustc 1.98.1),
the first time the proxy was built anywhere but Fedora x86-64. Found while bringing up
`remo-sdl2` on a Mac; nothing here touches that crate or core, whose tests all pass
there.

Each finding is fixed in its own commit; tick it here when it lands. Every box is ticked
since 2026-10-01, and a Mac's `make check` gates the proxy as testhost's does (`CLAUDE.md`,
Quality gates); until then testhost's was the gate for anything that touched the proxy. After the fixes of 2026-09-30 to the tests and fixtures
alone (MAC-04 to MAC-08), a Mac failed seven tests on every run, MAC-01's five,
MAC-02's and MAC-03's, all of them Security.framework's and left to the TLS backend
change that followed (`docs/design/2026-09-30-proxy-tls.md`); three runs of
`cargo test -p remo-proxy` at that point failed in exactly those seven, and none of
them only sometimes. Since that change put the HTTPS listener on rustls, none of the
seven fails: every proxy test binary passed on a Mac, run one at a time. MAC-09's box,
the last, was ticked on 2026-10-01 after three full `make check` runs on a Mac with that
change merged and a run of thirty-five proxy test processes at once (MAC-09).

Since, noted 2026-10-17: the browser took the RDP server's TLS over from the proxy
(2026-10-10), so the proxy has no server leg. Server-leg tests that MAC-01, MAC-03,
MAC-04, MAC-06 and MAC-08 below describe as passing on a Mac were deleted with it, as
was `split_pem_certificates`; read those entries as a record of what was found and
fixed, and look for a test by name before assuming it still runs. The paused-clock rule MAC-06 produced stands in CLAUDE.md.

Since, noted 2026-12-19: MAC-11, three proxy tests that failed now and then on a loaded
Mac, is fixed in the tests; its two paused-clock causes are in the CLAUDE.md rule too.

## Why a Mac is different

`native-tls` picks its backend by target, not by feature: on Apple targets it is
Security.framework, and the `vendored` feature in `remo-proxy/Cargo.toml` only
applies to the OpenSSL backend it does not use there. Every sentence in the proxy's
docs and `CLAUDE.md` that says "OpenSSL" is true on Linux only. The groups below
were first written as what the failures looked like and what was suspected. Every
one has had its root cause confirmed since, by the root-cause pass of the proxy TLS
design on 2026-09-30, and two of the suspicions were wrong (MAC-04's chain
evaluation, MAC-05's link to MAC-04). The failures have two causes, which the
grouping hid: Security.framework, which native-tls is on Apple targets (MAC-01 to
MAC-04, MAC-07, MAC-08 and the junk test under MAC-06), and a paused tokio clock
racing macOS loopback (MAC-00, MAC-05 and the rest of MAC-06). MAC-01, MAC-02 and
MAC-03 are left to the TLS backend change; the rest are fixed in the tests and
fixtures.

That was so until wave 2 of the proxy TLS design was merged, which put both of the
proxy's TLS legs on rustls with the aws-lc-rs provider, the server leg first and then
the HTTPS listener, and took native-tls out of the workspace with the benchmark arm
that last kept it. With that merged, `cargo tree -i native-tls`, `-i openssl-sys` and
`-i security-framework`, each with `--target all -e normal,build,dev`, match no package:
none of the three is in any build of the proxy or of its tests. Security.framework cannot
come back without a new dependency, and the
paused clock's race with loopback is held off by a rule for the tests (`CLAUDE.md`,
Working rules).

Since 2026-10-10 the proxy has one TLS leg, the HTTPS listener, still rustls with the
aws-lc-rs provider: the browser does the RDP server's TLS itself and the relay forwards its
records unread (`docs/design/2026-10-09-browser-tls.md`), so the server leg this
section names, and its tests, are gone. The browser's client is rustls on ring, whose
wasm32 build compiles ring's C with Homebrew's llvm on a Mac, since Apple's clang cannot
target wasm32 (the Makefile points `CC_wasm32_unknown_unknown` at it).

## Findings

### MAC-00. A paused clock and a real loopback connect (fixed)

- [x] `tests::connect::connect_within_the_timeout_hands_back_the_socket` timed out
  on every run in 0.00 s real time. A `start_paused` runtime advances to its next timer
  as soon as it has nothing to poll, and macOS reports a loopback connect's completion
  later than Linux does. Fixed by giving the test a real clock.

### MAC-01. Security.framework cannot import an EC PKCS#8 key

`Identity::from_pkcs8` fails with `Unknown format in import.` for
`tests/fixtures/ec-key.pem`. The RSA fixture loads. So on a Mac `--tls-cert` with an
EC key cannot start the HTTPS listener at all; `make cert` makes an RSA key, so the
default path works.

- [x] `tests::tls::load_identity_accepts_the_ec_fixture`
- [x] `tests::tls::load_identity_does_not_check_that_the_key_matches_the_cert` (pairs the
  RSA cert with the EC key, so it fails at the import, not at the pairing)
- [x] `proxy_https::https_works_with_an_ec_identity_too`
- [x] `proxy_https::a_key_that_does_not_match_the_cert_fails_every_handshake` (same
  pairing)
- [x] `proxy_relay::tls_session_with_an_ec_certificate_sends_the_raw_point` (its test
  server loads the EC identity through the same call)

Fixed in wave 2 of `docs/design/2026-09-30-proxy-tls.md`, by taking
Security.framework out of every path these tests exercise. The relay's fake RDP
servers were moved to tokio-rustls before the server leg moved, and the HTTPS
listener is rustls since the wave's listener change, whose `load_identity` reads an EC
key in PKCS#8, PKCS#1 or SEC1 from PEM on every platform.
The three EC tests pass as written. The two pairing tests were replaced on purpose by
wave 2's T2.6, since the rule they pinned, a mismatched pair loading, is not the rule any more:
`tls_acceptor` refuses a key that is not its certificate's, naming both files, so the
proxy exits 2 before it binds
(`tls_acceptor_refuses_a_key_that_is_not_its_certificates` in `src/tests.rs`,
`a_key_that_is_not_its_certificates_exits_2_naming_both_files` in `proxy_cli.rs`). All
five paths pass on a Mac, the proxy's test binaries run one at a time.

Root cause, confirmed on 2026-09-30: `Identity::from_pkcs8` goes
through `SecItemImport`, which answers `errSecUnknownFormat` for an unencrypted
PKCS#8 EC key, the fixture and a fresh OpenSSL 3.6 P-256 key alike. The same key
loads through `Identity::from_pkcs12`, and with the EC identity loaded that way both
EC serving tests pass, so ECDSA serving works and only the PEM import is missing.
The two pairing tests show a second difference: `from_pkcs8` finds the identity by
looking the certificate up in a temporary keychain, so on a Mac a key that does
not match its certificate is refused when the files are loaded ("The specified item
could not be found in the keychain."), where OpenSSL loads the pair and fails every
handshake.

### MAC-02. Security.framework takes a DER certificate where OpenSSL wants PEM

- [x] `tests::tls::load_identity_rejects_a_non_pem_file`: `rsa-cert.der` with the PEM
  key loads and builds an acceptor. Harmless as behaviour; wrong against
  `load_identity`'s documented contract, which is what the test pins.

Root cause, confirmed on 2026-09-30: `SecItemImport` detects the
format from the bytes, where OpenSSL holds `load_identity` to the PEM its
documentation names. `--server-ca` has no such gap, since `ServerTls::verifying`
runs `split_pem_certificates` first, and the same guard in `load_identity` made the
test pass.

Fixed in wave 2, by the listener's move to rustls: `load_identity`
reads the chain with rustls-pki-types' PEM reader and refuses a file that holds no
`CERTIFICATE` block, naming it, on every platform. The test passes as written, on the
Mac too.

### MAC-03. An IP-literal target is sent as SNI

- [x] `proxy_relay::an_address_target_is_dialed_without_sni`: the test server saw
  `server_name = Some("::1")`. RFC 6066 section 3 does not permit a literal IP address in
  `HostName`.

Root cause, confirmed on 2026-09-30. The suspicion first written here,
that Security.framework sends the name it verifies against as SNI whatever the
connector asks, was wrong. security-framework calls `SSLSetPeerDomainName` with the
name whenever `use_sni` is on, and Secure Transport then sends that string as SNI
even when it is an address. With `use_sni(false)` for an address, no SNI went out
and the name was still verified: a leaf for `other.example` and `10.9.9.9`, dialled
as `127.0.0.1`, was refused with "A host name mismatch has occurred." OpenSSL leaves
SNI out for an address by itself, which the proxy relied on without saying so.

Fixed in wave 2 of `docs/design/2026-09-30-proxy-tls.md`, by the change
that moves the server leg onto `remo-tls`: the relay dials with rustls
on every platform, and `ServerTls::connect` makes an address a
`ServerName::IpAddress`, for which rustls sends no server_name, the rule
`remo-tls/tests/server_name.rs` holds for IPv4, IPv6 and a DNS name. The test is
unchanged and passes on testhost, and on a Mac from the listener's move to
rustls on, the first change at which the proxy's tests run on a Mac again (MAC-09).

### MAC-04. Server-leg handshakes fail with errSSLClosedAbort (-9806)

- [x] `proxy_relay::server_tls_accepts_pinned_certificate`
- [x] `proxy_relay::a_bracketed_ipv6_target_is_verified_against_the_address_alone`

Both ended in `Error { code: -9806, message: "connection closed via error" }`, which
was first read as the test's own TLS client failing; it came from the test's fake
server (below). The **security-relevant** group: this is the leg that verifies the
RDP server (PRX-09), and until it was understood the proxy's certificate checking
was unverified on macOS.

What does work on macOS is `--server-pin` (added the same day): the three relay tests
for it (`a_pinned_self_signed_server_is_relayed_by_its_address`,
`a_server_whose_key_is_not_pinned_gets_nothing_from_the_browser`,
`a_self_signed_certificate_given_as_a_ca_fails_by_address`) pass on a Mac. A pinned
connector accepts the chain and checks the key itself after the handshake, so it does
not depend on how Security.framework evaluates a chain, which is where MAC-04 was
first suspected to sit.

Root cause, confirmed on 2026-09-30: the fixtures, not the proxy's checking. The
-9806 is the test's fake server (`accept_tls`) seeing the proxy walk away from a
certificate it refused. `rsa-cert.pem` and `v6-cert.pem` were valid for 100 years
from September 2026 and carried no extendedKeyUsage, and Apple's TLS policy refuses
a server certificate whose notBefore is on or after 2019-07-01 when its validity is
over 825 days (-67901) or it has no serverAuth EKU (-67609) ("Requirements for
trusted certificates in iOS 13 and macOS 10.15", Apple support HT210176), as an
anchor too. The proxy's verifying connector (native-tls with the certificate added
as a root) said so for both, and for `grd-cert.pem`: "The validity period in the
certificate exceeds the maximum allowed." The root-cause pass changed one property
at a time: 825 days is accepted and 826 refused, and a notBefore of 2019-06-30 with
107 years is accepted.

Fixed by making the two again from the same keys with a notBefore of
2019-06-30 and nothing else changed (subject, subjectAltName, CA:TRUE, notAfter),
which leaves the pins and `RSA_PUBKEY_DER` as they were;
`tests/fixtures/make-certs.sh` is the command, and makes `rsa-cert.der` from the new
PEM. Both tests pass on a Mac now, and the checks they are about are in force there:
with the `--server-ca` root left out of the connector both fail, and with the
verification name taken by splitting the target on ':' (the PRX-09 bug) the IPv6 one
fails. Wave 2 made them again, CA:FALSE from the same keys and with these dates,
since webpki never takes a CA:TRUE certificate as the server's own, and since the
server leg moved onto `remo-tls` the check both tests hold is `remo-tls`'s on a Mac as
on Linux.

What the proxy on a Mac verifies, measured by that pass: in the default mode and
with `--server-ca`, SecTrust with the SSL policy and the host, the `--server-ca` roots
added to the system's rather than put in their place. It refuses an unknown or wrong
CA (-25318), an expired certificate (-67818), a wrong address or name (-67602), and a
name found only in the CN (-67602). No certificate check is weaker than on Linux, and
the CA path is stricter (EKU, 825 days, no CN fallback), so a `--server-ca` setup that
works on Linux can fail closed on a Mac. What is weaker is the connection: Secure
Transport stops at TLS 1.2, and its ClientHello offers 22 suites, among them 3DES,
CBC-SHA1 and static RSA. That was the native-tls relay: since wave 2 a Mac and
Linux run one check, `remo-tls`'s, and one ClientHello, TLS 1.3 and 1.2 with ECDHE
and AEAD suites only.

The same rule made MAC-08 below, a test that passed on a Mac for the wrong reason.

### MAC-05. HTTPS listener tests: the test client's handshake fails

- [x] `proxy_https::https_listener_drops_client_that_sends_the_whole_h2_preface`
- [x] `proxy_https::https_listener_drops_client_that_says_nothing_after_the_handshake`
- [x] `proxy_https::https_listener_drops_client_that_sends_an_h2_preface_prefix`
- [x] `proxy_https::https_listener_drops_client_that_sends_no_request`

All four stop at `proxy_https.rs:55` with -9806 before they reach what they test.
Possibly the same cause as MAC-04 on the other side of the connection.

Root cause, confirmed on 2026-09-30: not MAC-04's but MAC-06's mechanism (below).
`paused_tls_connection` paused the clock before the TLS handshake, whose round trips
cross loopback, so the clock leapt to the listener's own 30 s `TLS_HANDSHAKE_TIMEOUT`
mid-handshake and the listener dropped the connection; that was seen in an `eprintln`
15 to 25 ms of real time after the accept, in every failing run. On 2026-09-30 the
four failed 36 times in ten runs of the binary. Fixed with MAC-06's two halves, the
late pause built on the real-time patience: the handshake now runs
on the real clock and the clock is paused after it, so the request deadline under test
is the one timer the paused clock can reach, and the tests' patience is real time. 0
failures in 50 runs of the binary.

"After it" came to need a version when the listener moved to rustls in wave 2,
which speaks TLS 1.3. There the client's Finished is the handshake's
last message (RFC 8446 section 2), so the listener finishes one loopback crossing
after the client does, and all four tests failed on testhost, Linux included: paused when
the client was done, the clock leapt to the listener's handshake deadline while that
Finished was in flight, and the request deadline was armed only after that, closing
the connection 57 to 59 s after the pause. Their client now offers TLS 1.2 alone,
in which the server's Finished is the last message (RFC 5246 section 7.3), so a client
that has it knows the listener has armed its request deadline; five
runs of the binary on testhost, and a Mac's, pass.

### MAC-06. Deadline tests on a paused clock

- [x] `proxy_http::http_listener_drops_client_that_sends_an_h2_preface_prefix`
- [x] `proxy_http::http_listener_drops_client_that_sends_no_request`
- [x] `proxy_http::http_listener_drops_client_that_sends_the_whole_h2_preface`
- [x] `proxy_http::http_listener_drops_client_that_says_nothing_at_all` (all four:
  `still open after 600s`, 38 times in ten runs of the binary on 2026-09-30: the
  test's own 600 s patience, a timer on the paused clock, ran out before the
  listener's close arrived. The real-time patience below fixes them; the
  pause now also follows the connect and the probe, as the rule has it)
- [x] `proxy_https::serve_https_drops_client_that_never_starts_tls` (`Elapsed`, 6 of
  ten runs on 2026-09-30: the test's own 60 s timer on the paused clock was reached
  before the listener had accepted and armed its 30 s handshake deadline; fixed with
  MAC-05's four by the late pause)
- [x] `proxy_relay::handle_socket_times_out_without_connection_request` (intermittent:
  failed 2 of 10 runs on its own, and passed in one full-workspace run. On
  2026-09-30 it failed 2 of 20 runs alone, none of 10 in the binary, and 17 of 60
  with ten running at once: closed with 1011 where the 1008 of `no connection
  request` is asserted. The only 1011 before that wait is the dial's `target
  unavailable`, so the paused clock most likely reached `--connect-timeout` before
  the proxy saw its connect finish, MAC-00 inside the relay)
- [x] `proxy_relay::handle_socket_times_out_when_server_sends_no_confirm` (intermittent:
  failed 6 of 10 runs on its own; passed in the first two full-workspace runs, which is
  why it was not listed at first. On 2026-09-30, 3 of 10 alone and 3 of 10 in the
  binary: `early eof` reading the X.224 request, the proxy's 10 s deadline for it
  having fired while it was in flight)
- [x] `proxy_relay::handle_socket_times_out_when_the_target_never_finishes_tls`
  (intermittent: 7 of 10, same history. On 2026-09-30, 7 of 10 alone and 6 of 10 in
  the binary: a reset, the proxy having closed on its confirm deadline with the
  confirm unread)
- [x] `proxy_relay::relay_closes_after_idle_timeout` (`early eof`; on 2026-09-30, 10 of
  10 alone and 8 of 10 in the binary, with `early eof` or a `handshake timeout`
  close: the request's or the confirm's 10 s deadline, long before the idle one)

  Now the four pause, in that order, once the proxy's dial has been
  accepted, the request has reached the fake server, the ClientHello has been read, or
  the confirm has reached the browser, and wait in real time. With that, none failed
  in ten runs each alone, 24 runs of the binary, or 60 runs each with ten at once.
- [x] `proxy_relay::tls_handshake_failure_ends_the_session_after_the_confirm` (got
  `handshake timeout`, 10 of 10 runs on 2026-09-30). Not the clock: this one is
  Security.framework's, found with the others because it looked like them. The fake
  server answered the ClientHello with `not tls at all`, whose first five bytes read
  as a record header (type 0x6e, length 8,308). Secure Transport waits for the whole
  announced record before it rejects anything, and with the socket held open the proxy
  failed at its own 10 s handshake deadline instead; OpenSSL rejects the header at
  once. The wait is bounded (PRX-07) and fails closed, so the proxy has no defect
  here. The junk is now a whole record of a type and version that are not
  TLS, which both backends refuse at once with `handshake failed`; with the proxy
  mutated to answer a refused handshake only at its deadline, the test fails.

These are the PRX-10 slowloris and idle deadlines. Suspected: the MAC-00 pattern, a
paused clock that has to wait out real I/O, which does not keep pace with the clock
on macOS. MAC-00 could drop the paused clock because it needed no deadline; these
need one, so the fix is to make the I/O visible before the clock is let go, not to
drop it.

Root cause, confirmed on 2026-09-30 by the root-cause pass of the proxy TLS design:
that pattern, and where it comes from. tokio 1.53's `park_thread_timeout`
(`runtime/time/mod.rs`) advances a paused clock to its next timer in the same park
that polls I/O with a zero timeout, and skips the advance only when `did_wake` is
set, which an I/O wakeup of a local task does not set. So a deadline and the I/O it
guards come due in the same step, and since `tokio::time::timeout` polls its inner
future first, the I/O wins only if its bytes are already readable. On macOS they
usually are not: in a std loopback probe, 1,984 of 2,000 writes were not yet
readable by the peer when `write()` returned (worst case 48 µs). On Linux they
presumably are, since testhost passes; that was not measured. It showed three ways:
the proxy's 10 s X.224 deadline fired while the test's frame was in flight; the
listener had not accepted yet when the test armed its own patience; and the test's
patience ran out before the proxy's FIN arrived.

The fix is in the tests alone, keeps the paused clock, and has two halves, each of
which was measured not to be enough alone (on MAC-05's four tests, the second half
alone still failed 35 runs in 50 and the first alone 9 in 50; both together, 0 in
50):

1. The clock is paused only after the last step that crosses loopback, so the
   handshakes and frames a test waits for run on the real clock and the one timer
   the paused clock can reach is the proxy's deadline under test.
2. A test's own patience is real time kept by a std thread (`within_real` in
   `tests/common`), never a timer on the paused clock, which would leap to it.

The second half took something with it. The old patience was a timer on the paused
clock, so it also capped the deadline under test (a request head closed within 600 s,
an idle relay within 3,600 s); on real time it caps nothing, since the paused clock
leaps to a deadline of any length. With the four deadlines raised to a day, five
minutes and two hours, all 13 tests still passed. So each also reads the paused clock
once the close has arrived and holds it to the deadline's documented value, written
out in the test rather than read from the proxy's constant
(`PausedClock::assert_within`, with a millisecond for tokio's rounding up
to its timer tick). That fails all 13 on a Mac against the raised deadlines, and 11
with each of the four raised by one second instead; the two whole-preface tests pass
that, since hyper closes those connections itself.

All three hold for any new proxy test that waits on loopback I/O under a paused
clock.

### MAC-07. Plaintext on the HTTPS listener waits out the handshake deadline (fixed)

- [x] `proxy_https::plaintext_http_on_the_https_listener_is_dropped`, not listed at
  first because it passed: on a Mac only after the listener's 30 s
  `TLS_HANDSHAKE_TIMEOUT` (30.1 s measured), 30 s on every Mac `make check`.

Security.framework's, as the junk test under MAC-06: "GET /" reads as a record header
announcing 0x202f bytes, the request was shorter, and Secure Transport waits for a
whole record before it rejects anything. The fix gave the request a header that made
it longer than that record, and held the close to a third of the deadline, which the
test failed on a Mac before the padding. Shutting the client's write side instead,
the other remedy considered, was measured to weaken the test: hyper drops a
half-closed connection without answering, so a listener mutated to serve plain HTTP on
the HTTPS port passed; with the padding it fails.

Since wave 2 the listener is rustls on every platform, which rejects the
record header's 'G' as it arrives, answering with one fatal alert record before it
closes. The test was changed on purpose with the listener's move: it takes that single
alert back and still nothing that is HTTP, and the padding went with Secure
Transport. It passes on a Mac in the binary's third of a second.

### MAC-08. The grd-shaped CA test passed on a Mac for the wrong reason (fixed)

- [x] `proxy_relay::a_self_signed_certificate_given_as_a_ca_fails_by_address`, found
  with MAC-04 by the same pass.

`grd-cert.pem`, valid for 100 years from 2026-09-23, was refused for its validity
under MAC-04's rule before its address was looked at, so with the name check taken out
of the verifying connector (`danger_accept_invalid_hostnames`) the test still passed
on a Mac. It is now made by `make-certs.sh` as well, from the same key
(`GRD_PIN` is unchanged) and starting on 2019-06-30, still CA:TRUE with no
subjectAltName, and a Mac refuses it for the reason the test names, "A host name
mismatch has occurred." (-67602); the same mutation fails the test, on a Mac and on
testhost. Since the server leg moved onto `remo-tls` the test is restated for the reason
`remo-tls` refuses the certificate, `CaUsedAsEndEntity`, before any name or address is
looked at, on a Mac as on testhost.

### MAC-09. Thirty proxy test processes at once left securityd deadlocked (fixed)

- [x] Not a failing test: a hazard to running the proxy's tests on a Mac, until the
  TLS backend change takes the keychain out of them. Fixed by wave 2 of the proxy TLS
  design, once merged; checked on 2026-10-01 (below).

On 2026-09-30 thirty proxy test processes were started at once, ten each of
`proxy_http`, `proxy_https` and `proxy_relay`, to load the timing fix. The HTTP ones
finished. In the other twenty, every test that loads a TLS identity or verifies a
server was still running ten minutes later, at 0% CPU. From then on any process that
asked securityd for a keychain hung the same way, including an older build's
`proxy_https` binary run alone and `security list-keychains`. `sample` shows the
test in `load_identity`, then native-tls's `Identity::from_pkcs8`, then
`SecKeychainCreate`, waiting in `mach_msg` for securityd
(`SecurityServer::ClientSession::Global::make`).

securityd's log shows what happened, but not why:

- It created 350 to 392 temporary keychains a minute during the runs just before,
  which had up to ten processes at once. After the thirty started it created 10, and
  then none.
- Seven minutes later it logged 100 `unlocking for makeUnlocked()` requests to SecurityAgent,
  then "securityd has reached its thread limit (100) - service deadlock is possible".
- SecurityAgent showed "proxy_https-857945bf4bbdae8b wants to use the "identity"
  keychain. Please enter the keychain password."

That keychain is the one native-tls 0.2.18's `from_pkcs8` makes in a temporary
directory (`identity.keychain`, `imp/security_framework.rs`), with a random
password that nothing keeps. So no answer to the dialog can be right, and Cancel is
the only way out. A SIGTERM to SecurityAgent did not close it, and securityd runs as
root.

Two things are not known: why securityd stopped creating keychains, and why those keychains
needed unlocking seven minutes later. There is a guess to check, which is not a
finding yet. native-tls's PKCS#12 path turns the keychain's lock off
(`KeychainSettings::new()`, no lock on sleep, no interval), and the `from_pkcs8`
path leaves `SecKeychainCreate`'s defaults. If those defaults lock after some idle
minutes, then a Mac proxy serving HTTPS would ask for that password at its first
handshake after an idle spell. Checking it means waiting out the interval on a live
listener, and if the guess is right that puts the same dialog up again. It was not
run, because the rustls change removes the keychain either way.

That change has landed: since the listener moved to rustls no proxy test touches the
keychain, and with wave 2 merged no build of the proxy or of its tests has native-tls or
security-framework in it (above). Checked on a Mac on 2026-10-01, with wave 2 merged:

- `otool -L` on the proxy's binary and on its `remo_proxy`, `proxy_https` and
  `proxy_relay` test binaries lists no Security.framework, CoreFoundation or
  SystemConfiguration, and `cargo tree --workspace --target all -e normal,dev,build`
  names no security-framework, core-foundation or platform verifier.
- `make check` ran three times in a row, each with 2,349 tests passed, the proxy's
  281 among them, and none failed. A watchdog polled for SecurityAgent every five
  seconds throughout and never saw it.
- Five copies of each of the proxy's seven test binaries were started at once,
  thirty-five processes, more than the thirty of 2026-09-30. All 1,405 tests passed,
  SecurityAgent never appeared, and a Mac's network was unaffected after.

So the rules this entry set are retired: the proxy's tests may run on a Mac as
anywhere else, several suites at once included. They were:

- Run the proxy's tests on a Mac one binary at a time, as `cargo test` does.
- Never run several proxy suites at once.
- If this happens again, cancel every dialog, or restart securityd, which needs root.

### MAC-10. A port bound and never listening is not refused on macOS (fixed)

- [x] `tests::connect::connect_target_reports_a_refused_port`, found 2026-10-18 by the
  macOS job of `.github/workflows/check.yml` (`left: TimedOut, right:
  ConnectionRefused`), and `proxy_relay::refused_target_closes_with_a_generic_reason`,
  which shares the cause but passed, since a timeout closes with the same generic
  reason after the connect timeout.

PX-27 (`docs/audit/2026-10-17-inventory-proxy-tls.md`) held each test's
refused port for its life with a socket bound and never listening, so a test beside it
could not take the port. It was run on testhost alone. Linux answers a SYN to a port where
no socket listens with a reset, whatever is bound there; macOS's BSD-derived TCP finds
the bound socket, sees it in the CLOSED state and drops the SYN without an answer, so
the dial waited out its deadline. Both tests now hold the port with the client end of a
loopback connection, kept open with its peer: nothing listens there, and the connected
socket matches only its own peer, so both systems answer with a reset, and the port is
still the test's for its life.

### MAC-11. Three proxy tests failed now and then on a loaded Mac (fixed)

- [x] Found 2026-12-19 on a MacBook Pro (10 cores, macOS 26.7.4, rustc 1.99.1),
  with the proxy's code as at `d72aeba7`, unchanged since 2026-12-04, and a
  `make check` that passed on the same Mac on 2026-12-13. The load average was
  about 6 at the time, Spotlight indexing. Each test failed once and passed
  every other time:
  - `proxy_http::a_client_that_reads_no_response_gives_its_slot_back`, in a
    full `make check`: `stalled response: ended 59.941s after the pause on
    the paused clock, past the 30s deadline`. It then passed 5 runs of 5 on
    its own and 6 of 6 with its binary.
  - `proxy_relay::a_message_past_the_bound_is_rejected`, in a second full
    `make check`: `expected the session to end, got None`, a clean end of
    stream where the test expected the reset that the oversized frame, still
    unread when the relay drops the socket, makes.
  - `proxy_relay::relay_closes_after_idle_timeout`, in one of 6 runs of the
    `proxy_relay` binary alone: its paused clock's reading held to the idle
    deadline by `PausedClock::assert_within` (`tests/common/mod.rs`).

  A `cargo test --workspace --no-fail-fast` right after passed every binary.
  Run 60 times each in a row on the same Mac, the three failed 8 times between
  them (58.7, 59.9 and 87.3 s read for the stall, 602.105 s for the idle
  relay); a load put on the Mac on purpose brought on none by itself.

Three causes, none the proxy's, each fixed in its test on 2026-12-19:

- The oversized message. Once tungstenite refuses a frame over `MAX_WS_MESSAGE`
  the relay lets the socket go with no closing handshake (Q3-04 of
  `2026-11-06-release-review/`). Where the frame's bytes have all reached the
  relay's receive buffer the drop sends a reset, which is what a page sees;
  where they have not, which on a busy Mac they need not have, since loopback
  delivers them after the write that sent them returns, the socket ends with
  an ordinary FIN. Both are the end of stream the test is about, and it had
  demanded the reset. It now takes either and refuses only a stream that stays
  open.
- The stalled response. `StallBounded` restarts its 30 s stall clock on any
  write that makes progress, as it should. On macOS the kernel takes more of a
  stalled write twice after the first write blocks: the writer's send buffer
  grows, 146,988 to 343,596 bytes measured, about 60 ms in, as the bytes it
  held cross to the client's receive buffer, which has a floor of 326,640
  bytes whatever `SO_RCVBUF` asked for; and at BSD's first window probe,
  `TCPTV_PERSMIN` of 5 s, the last 7,680 bytes that buffer has room for
  cross, the writer learning of it by a delayed ACK 100 ms later. A test
  that paused its clock before those read a 30 s stall restarted once or
  twice. The test now lets the stall settle in real time before it pauses
  (`settle_unread` in `tests/common`: on macOS 6 s from the request and then
  until the unread count has stood still for 300 ms, read by a peek; on
  Linux, which moves the bytes before the write returns, the stillness
  alone), so the `proxy_http` binary takes 6 s on a Mac where it took a third
  of a second.
- The idle relay. When the 600 s idle deadline fires the relay closes the
  target and arms `CLOSE_ANSWER_TIMEOUT`, 5 s, for the browser's answering
  close (R4-01 of `2026-11-06-release-review/`). The test reads the
  deadline's effect off the target's end of stream, which on a Mac arrives
  after the close that made it returns, and a park meanwhile, with the 5 s
  timer pending, auto-advances the paused clock toward it a slot of tokio's
  wheel at a time, so the reading ran 2.1 s past a deadline `assert_within`
  gives a millisecond. The test now holds the reading with that timer's room
  past the deadline (`PausedClock::assert_within_then`), which still refuses
  a deadline cut tenfold (`holds_nothing`).

The paused-clock rule in CLAUDE.md gained the last two: a deadline the relay
follows with a timer of its own is held with that timer's room, and a stall is
let settle in real time before the pause.
