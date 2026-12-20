# Design: trusting a self-signed RDP server by pinning its key

Date: 2026-09-23
Status: built 2026-09-23 (spki, the rustls verifier in a client since removed, and the
proxy)
Scope: `remo-spki` (the shared rule), a rustls verifier (built in that client, in
`remo-tls` since 2026-09-30), `remo-proxy` (native-tls). The browser never sees the
server's TLS; the proxy does it for it.
Superseded for the proxy's TLS by `docs/design/2026-09-30-proxy-tls.md`: since that
design's wave 2 (merged on 2026-10-01) the proxy applies the pin through the one
verifier in `remo-tls`, rustls on every platform, inside the handshake, as the live
checks do. The rule in `remo-spki` and the decisions below stand.
Superseded for the browser by `docs/design/2026-10-09-browser-tls.md` on 2026-10-10:
the browser does the server's TLS itself and applies the pin through the same
verifier, in `remo-tls`'s `web::Client`, from the policy frame the proxy's
`--server-pin` fills; the proxy checks no pin, and a mismatch shows in the page's status
line.

## The problem, measured

GNOME Remote Desktop generates its own certificate. On testhost it is:

    Issuer = Subject = CN=testhost
    X509v3 Basic Constraints: critical, CA:TRUE
    X509v3 Subject Key Identifier
    (no subjectAltName)

Handed to a client as `--server-ca`, it is refused, for reasons unrelated to trust:

- **rustls/webpki:** `CaUsedAsEndEntity`. webpki does not accept a
  CA:TRUE certificate as the server's own, even when it is the trust anchor. Without a
  subjectAltName it would fail the name check next anyway: webpki matches names against
  the SAN only (RFC 6125 section 6.4.4 deprecates falling back to the CN).
- **Proxy (native-tls/OpenSSL on Linux):** `openssl verify -CAfile grd.pem grd.pem` says
  OK, and the name check passes for `testhost` through the CN fallback. It fails for
  `192.0.2.10` (`IP address mismatch`): an IP address must be in the SAN as an iPAddress entry
  (RFC 2818 section 3.1; RFC 6125 leaves addresses out of scope). The page usually names the target by address.

So the one certificate most users of this client have cannot be verified, and the
documented setup is `--insecure-server-tls`. CredSSP's binding to the server's public key
stops a man-in-the-middle from completing the login, but it still gets the NTLMv2 response
to crack offline.

A certificate from a real CA with the right SAN already works with `--server-ca`, on
either stack, with no change. That route stays; this design is for everyone who will not
run a CA.

## What a pin asserts

"The server proved possession of the private key for **this public key**." That is what
authenticates it, and it is exactly what CredSSP binds to (MS-CSSP 2.2.1, the
`pubKeyAuth` field, computed over the server's public key), so the two checks agree on what
identifies the server.

A pin skips everything else a CA-issued certificate is checked for: the chain, the
CA:TRUE flag, the name. That is the point, and it is safe: whoever holds the pinned
private key *is* the server as far as the user is concerned; a name adds nothing a key
match has not already proved.

Possession is proved by the TLS handshake itself (the server's signature in
CertificateVerify, TLS 1.3, or ServerKeyExchange, TLS 1.2), which both stacks check
against the presented certificate's key whether or not the certificate is trusted. A pin
check therefore compares the presented certificate's key with the pin and relies on the
handshake for the rest. A test must show a server presenting the pinned certificate
without its key cannot complete a session.

## The shared rule

One function in `remo-spki`, since every client must agree and the proxy must not pull
in core's dependencies:

the SubjectPublicKeyInfo of a certificate (an extension of the existing checked
walker), a `Pin` that parses and prints `sha256//<base64>`, and the certificate's
notAfter for the warning. The crate stays free of dependencies, so the SHA-256 is handed
in by the caller, which has one already. Wire data and user input, so each gets the
crate's usual proptest (arbitrary bytes never panic) and round trips, and fixtures: a
grd-shaped certificate (CA:TRUE, no SAN), and a different key.

- **rustls:** a `ServerCertVerifier` that accepts when a pin matches, and
  otherwise hands the certificate to the ordinary `WebPkiServerVerifier`. The handshake
  signature methods delegate to rustls's own verification unchanged.
- **Proxy:** native-tls has no verification callback, so for a pinned target the
  connector accepts any certificate in the handshake, and the pin is checked on
  `peer_certificate()` **before** anything else happens: before the public-key control
  frame goes to the browser, before a byte is relayed. A mismatch ends the session like
  any other TLS failure, naming the pin.
  Superseded on 2026-09-30: the proxy dials through `remo-tls`, whose
  `PinVerifier` checks the pin inside the handshake, so no handshake completes with a key
  that no pin names, and the after-the-handshake check went with native-tls.

## Decisions (made 2026-09-23)

The trust model is **DANE-EE** (RFC 7671 section 5.1), the one spec for trusting a
server's own key without a CA. RFC 7469 (HPKP) was considered and does not fit: its pins
are checked *in addition to* ordinary chain validation (section 2.6), so under it a
self-signed server still fails.

1. **A pin is the server's public key**: the SPKI fingerprint of RFC 7469 section 2.4,
   SHA-256 over the DER-encoded SubjectPublicKeyInfo, which is also what RFC 7671 section
   5.1 recommends for DANE-EE ("SPKI(1) SHA2-256(1)"). Both give the reason: a pin on
   the key survives a new certificate for the same key.
2. **Given with a new flag, `--server-pin`** (`RDP_SERVER_PIN`, `:`-separated, for the
   live checks), repeatable, taking either the fingerprint written `sha256//<base64>`
   (the spelling curl's `--pinnedpubkey` uses for an RFC 7469 pin) or a path to a PEM
   certificate whose key is pinned. Anything else is read as a path, so the digest alone,
   as openssl's recipe prints it, is a file that cannot be read; since 2026-11-06 that
   refusal names the flag and how the pin is written (R1-16 of
   `docs/audit/2026-11-06-release-review/`). A server refused by ordinary verification
   has its fingerprint in the log, ready to paste, next to a reminder to check it out of
   band. Since 2026-11-06, a server a pin could take (R1-71 of
   `docs/audit/2026-11-06-release-review/`): the handshake signature is checked under a
   pin too, through webpki's parse of the certificate, so a certificate that parse refuses
   (X.509 v1, an unknown critical extension) or whose key the client's provider has no
   algorithm for is refused with no fingerprint offered, and since T1-02 of the same
   review so is an EC key in compressed form, which ring, the browser's provider, cannot
   read. Since 2026-11-06 so is one whose
   RSA key is under 2048 or over 8192 bits (Q1-08 of
   `docs/audit/2026-11-06-release-review/`), its size read by `remo-spki`: aws-lc-rs's RSA
   algorithms take 2048 to 8192 bits alone and ring's, the browser's, 2041 to 8192, so the
   browser offers no fingerprint for the seven sizes only ring takes either. Nor, since
   T1-03 of the same review, one whose RSA public exponent is not an odd one of 3 to
   2^33 - 1, the only exponents both providers verify with, read by `remo-spki` too.
3. **The certificate's dates are not checked** when its key matches a pin: RFC 7671
   section 5.1, "the expiration date of the server certificate MUST be ignored". The log
   warns when the presented certificate is past its notAfter, so it is visible.
4. **With pins given, the server must match one.** Nothing falls back to CA validation:
   DANE treats usable records that match nothing as a failure, and a fallback would let
   any CA-issued certificate for the name through, which is what a pin exists to stop.
   `--server-pin` therefore conflicts with `--server-ca` and `--insecure-server-tls`.
5. As DANE-EE says, **the name is not checked** for a pinned key ("MUST be considered
   authenticated even if none of the names in the certificate match").

## Order of work

1. Fixtures: a grd-shaped certificate and key (CA:TRUE, no SAN), generated once with
   openssl and committed with the command that made them.
2. `remo-spki`'s `Pin` (built as `spki::Pin`: `from_sha256`, `of_certificate`,
   `sha256`; planned here as a `pin_matches` that never existed under that name),
   test-first, with proptests.
3. The rustls verifier, test-first against a local rustls server presenting the GNOME Remote Desktop
   fixture by IP; then live against testhost.
4. Proxy connector, test-first in `tests/proxy_relay.rs` (by IP, which fails today); then
   live through the page. **Open question for this step:** on macOS the proxy's TLS is
   Security.framework (see `docs/audit/2026-09-23-proxy-on-macos.md`, MAC-04); the design
   is checked on Linux, where the proxy runs, and the macOS case is recorded there.
   Answered on 2026-09-30: MAC-04 was its test fixtures, and since the proxy TLS design's
   wave 2 the proxy's server leg, where the pin is checked, is rustls on a Mac as on
   Linux (its HTTPS listener followed in the same wave).
5. Docs: README, CLAUDE.md, `docs/test-server.md` tell GNOME Remote Desktop users to pass the server's own
   certificate, and correct the earlier "no extensions" wording.
