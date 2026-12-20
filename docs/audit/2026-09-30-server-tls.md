# Audit: the server-facing TLS of both clients

Date: 2026-09-30
Scope: the RDP server leg of `remo-proxy` and `remo-sdl2` on master as of 2026-09-30, read while
designing `docs/design/2026-09-30-proxy-tls.md`, which fixes each finding in the wave named
beside it. These hold on Linux as well as on macOS, so they are here rather than in
`docs/audit/2026-09-23-proxy-on-macos.md`. All three were found by reading the code; none
was run before this record. Each is fixed in its own commit, test-first, and ticked here.

Status (2026-10-01): all four fixed on master, TLS-04 having been added from step P3's run
on testhost rather than from reading the code. Waves 1 and 2 reached master, and each fix
below names its wave and what it changed.

Status (2026-10-10): the proxy has no server leg any more. The browser now does
the RDP server's TLS itself (`docs/design/2026-10-09-browser-tls.md`), with `remo-tls`'s
`web::Client` on ring, by the policy the proxy's flags make and its first WebSocket message,
the policy frame, carries, and the relay forwards the records unread. Each fix below moved
with the check rather than being undone. TLS-01's `NoCertVerifier`, which checks both
handshake signatures, is the one the browser uses under `--insecure-server-tls`, and the
`insecure` and `signature_schemes` tests run against both clients. TLS-02's refusal that
names the server's pin is `remo-tls`'s, so it reaches the page's status line now, not
the proxy's log, which has no TLS line at all. TLS-03's one provider became two, each in one
place: aws-lc-rs for every native TLS and ring in `web` alone, which
`remo-tls/tests/one_provider.rs` holds. TLS-04's close line covers what is left between
`session opened` and the relay (no root for the policy, a malformed target, a frame the
browser did not take within `--idle-timeout`), through `end_before_the_relay`. The proxy's
TLS step that the text below names (`connect_upstream`, the handshake timeout, the control
frame) is gone.

## TLS-01: the desktop client's `--insecure-server-tls` checks no handshake signature

- [x] `NoCertVerifier` (`remo-sdl2/src/connection.rs`, lines 67-112 on master) returns
  `HandshakeSignatureValid::assertion()` from both of its signature checks. rustls leaves
  those checks to the verifier, so in this mode the server never proves that it holds the key
  in the certificate it presents. The consequence reaches past the flag's own warning.

  - A man-in-the-middle can present the real server's certificate, which anyone can fetch by
    connecting, and finish the handshake with its own ephemeral key.
  - It then relays the NLA exchange to the real server unchanged. The client binds CredSSP's
    `pubKeyAuth` to the key in the certificate it was shown (MS-CSSP 3.1.5), which is the
    real server's key, so the real server accepts the binding and the client's check of the
    server's answer (SEC-02) passes too.
  - The login completes, and the man-in-the-middle reads everything after it: keys, screen,
    clipboard.

  `CLAUDE.md` says that "CredSSP's public-key binding means a terminating man-in-the-middle
  cannot complete the login". That holds only while the handshake signature is checked. The
  proxy's OpenSSL checks it; the desktop client does not. Wave 1's T1.5 is the failing test
  that shows the defect, and the shared insecure verifier that checks signatures is the fix.

  Fixed in wave 1 (`tls/crate`): `NoCertVerifier`, now in `remo-tls`,
  checks both handshake signatures with the provider's algorithms, as `PinVerifier` does:
  ring's in wave 1, aws-lc-rs's since the provider switch (`tls/provider`), which
  `remo-tls/tests/signature_schemes.rs` holds for all three verifiers. T1.5 saw the
  defect first: a server presenting a certificate without its key completed the handshake
  under `--insecure-server-tls`, over TLS 1.2 and 1.3 alike
  (`remo-tls/tests/insecure.rs`), and through the desktop client's `start_tls`
  (`an_insecure_connection_still_refuses_a_certificate_without_its_key` in
  `remo-sdl2/src/connection.rs`). All three refuse it now with `BadSignature`.

## TLS-02: the proxy's CA refusal does not name the server's pin

- [x] The `--server-pin` help (`lib.rs`: "A server refused for want of a pin has its own in the
  log"), the root README ("which a refused session prints in the log") and
  `docs/test-server.md` ("the proxy's in its log") all say that a CA refusal logs the server's
  pin. `handle_socket` logs only native-tls's error, `TLS handshake failed: {e}`, and
  native-tls hands over no certificate from a failed handshake. As far as the code shows, the
  pin reaches the proxy's log only in pin mode, when the key is the wrong one. The desktop
  client's `PinHintVerifier` does print it, and the proxy inherits that in wave 2 (T2.2).
  Step P confirms the defect on testhost first.

  Confirmed on testhost on 2026-09-30 (the design's step P3), a default-mode session against
  GNOME Remote Desktop through master's proxy: the proxy's one line for the refusal is `WARN remo_proxy:
  [127.0.0.1:45910 -> 127.0.0.1:3389] TLS handshake failed: error:0A000086:SSL
  routines:tls_post_process_server_certificate:certificate verify failed:...: (self-signed
  certificate)`, with no pin at `RUST_LOG=debug` either, and a `--server-ca` refusal by
  address likewise (`(IP address mismatch)`).

  Fixed in wave 2 (`tls/proxy`), by the change that moves the server leg onto
  `remo-tls`, whose `PinHintVerifier` puts the server's pin in every refusal of the CA
  check. T2.2 (`a_self_signed_ca_as_server_ca_is_refused_and_the_log_names_its_pin` in
  `remo-proxy/tests/proxy_cli.rs`) saw the defect first on testhost: with GNOME Remote Desktop's kind of
  certificate given as `--server-ca` and the target dialled as `localhost`, the binary's one
  line for the refusal was `TLS handshake failed: error:0A000086:SSL
  routines:tls_post_process_server_certificate:certificate verify failed:...: (hostname
  mismatch)`, with no pin. It now reads `TLS handshake failed: unexpected error: invalid
  peer certificate: Other(OtherError(CaUsedAsEndEntity)); the server's key is sha256//...,
  and if you have checked that it is your server's, --server-pin sha256//... trusts it`, by
  name and by address alike.

## TLS-03: the default features of rustls and tokio-rustls build aws-lc-sys

- [x] `remo-sdl2/Cargo.toml` names `rustls = { version = "0.23", features = ["ring"] }` and
  `tokio-rustls = "0.26"` with their default features, and the proxy's dev-dependencies name
  `tokio-rustls = "0.26"` with its defaults too. Those defaults enable the aws-lc-rs provider
  in both crates. `cargo tree -i aws-lc-sys` on an archive of master (Mac, 2026-09-30,
  dependencies freshly resolved offline) shows it reached through `rustls` and `tokio-rustls`
  from `remo-sdl2`, and through the proxy's `tokio-rustls` dev-dependency. So aws-lc-sys's
  C build is part of every desktop-client build and every proxy test build today, although the
  comment in the proxy's manifest says `default-features` off keeps it out. The code picks
  ring explicitly everywhere, so nothing uses aws-lc-rs. Spike B's clean test build fell from
  26.4 to 19.2 s, mostly from turning this off. The draft's claim of "no C TLS library in the
  workspace" under B holds only with this fixed. ring still compiles its own C and assembly.

  - [x] The desktop client's half, in wave 1 (`tls/crate`), on ring: `rustls` and
    `tokio-rustls` have `default-features = false` in `remo-tls` and `remo-sdl2`,
    dev-dependencies included. `cargo tree -p remo-sdl2 -i aws-lc-sys -e
    normal,build,dev` and the same for `remo-tls` then found no such package, where both
    had printed a path before, and a build of either on its own compiled no aws-lc-sys until
    the switch below.
  - [x] The one provider, after step P (`tls/provider`, with the guard added after
    it). Decision 2 now names aws-lc-rs, so what TLS-03 asks of a manifest is that it
    name that provider and no other, not that it keep aws-lc-sys out. `remo-tls` names
    `aws_lc_rs`, and `prefer-post-quantum`, which puts X25519MLKEM768 first, with no `ring`:
    `cargo tree -p remo-tls -i ring -e normal,build,dev` finds no such package. The
    desktop client's own build has no ring either (`cargo tree -p remo-sdl2 -i ring -e
    normal,build` finds none), and aws-lc-sys is now its one provider's C build.
    `remo-tls/tests/one_provider.rs` fails the build if that crate's manifest names ring
    or keeps a default feature set, or its sources name ring's provider; `cargo tree` stays
    the check for the other manifests.
  - [x] `remo-sdl2`'s test build still compiles ring. Its `rustls` dev-dependency keeps the
    `ring` feature for the fixture servers in `src/connection.rs`'s tests, which call
    `rustls::crypto::ring::default_provider()` four times. Once they name aws-lc-rs, the
    manifest drops it. Wave 2 does both, in its change for the proxy's half below (the
    design's wave 2 file list).
  - [x] The proxy's half, in wave 2: its `rustls` dev-dependency names `ring`, and its
    `tokio-rustls` dev-dependency keeps its default features, which turn on aws-lc-rs. Until
    then, and until the item above, a `--workspace` build (`make check`) compiles both
    providers for every member. `rustls` is one package in the workspace's graph, so the
    features those dev-dependencies turn on are on for every member built beside them, and
    the workspace-wide `cargo tree -i ring` names `remo-tls` and `remo-sdl2` as well
    as the dev-dependencies that turn it on.

    Fixed with the item above in wave 2 (`tls/proxy`), by the change that moves
    the four fixture servers of `remo-sdl2/src/connection.rs`'s tests and the relay
    benchmark's `tls_stack_rustls` pump to aws-lc-rs: the proxy's `rustls` and
    `tokio-rustls` dev-dependencies have `default-features = false` with `aws_lc_rs`, and
    neither the proxy nor `remo-sdl2` names `ring`. Before it, `cargo tree -i ring -e
    normal,build,dev` on the workspace printed ring reached through `rustls` and
    `rustls-webpki`, from `remo-tls` and both crates' dev-dependencies; after it, with
    `--target all` as well, it prints nothing, and `cargo tree -i aws-lc-sys` names
    aws-lc-rs, the one provider, reached through `rustls` and `rustls-webpki`.

## TLS-04: a session refused at the server's TLS writes no close line

- [x] Seen on testhost on 2026-09-30 (the design's step P3): after a refused handshake the proxy
  writes `session opened` and the WARN above, and no session-close line. CLAUDE.md's logging
  conventions say "proxied sessions log `client -> target`, and the session close line
  carries frame/byte counters per direction", so every session that opens should close in
  the log, a refused one included, whatever the counters are then. Not yet read in the code
  whether any other early end skips it too. Wave 2 moves this path onto `remo-tls`; the
  fix is a failing test there that a refused handshake logs its close line.

  The refused handshake is fixed in wave 2 (`tls/proxy`), by the change that
  moves the server leg onto `remo-tls`: every end of the TLS step (a refusal, the
  handshake timeout, a configuration that cannot be built, a target whose host is no name)
  now writes `session closed: <client> -> <target> (<reason>, browser -> server 0 frames / 0
  bytes, server -> browser 0 frames / 0 bytes)`, the reason being the one the page is sent.
  `a_session_refused_at_the_servers_tls_writes_its_close_line` in
  `remo-proxy/tests/proxy_cli.rs` failed first, the binary logging no such line within
  ten seconds of the refusal. Read in the code since: every other end of a session between
  `session opened` and the relay skips the line too (the browser's connection request that
  never comes, is not binary or cannot be read, the confirm that never comes or is not a
  TPKT frame, a browser gone before the confirm or the control frame reaches it), which the
  next change fixes.

  Those are fixed in wave 2 as well, in a change of their own: every end of a
  session between `session opened` and the relay goes through one place, which sends the
  page its close where it has one and writes the close line with the same reason (`handshake
  failed`, `handshake timeout`, `no connection request` and `unexpected message` as the page
  reads them, and `browser side ended` or `browser side failed` where the browser is what
  went), so no session that opens is left without its end in the log. Only a session refused
  before it opens (a target not allowed, malformed or unavailable) has no close line, since
  it logged no `session opened` either.
  `a_session_that_ends_before_the_relay_writes_its_close_line` in
  `remo-proxy/tests/proxy_cli.rs` failed first, at its first case: a browser that closes
  before its connection request left no close line within ten seconds.

  "One place" was a helper each of fifteen returns called, and the wave's review found nine
  of them held by no test: with the call dropped at any one of those nine, every proxy test
  still passed. Two later changes in `tls/proxy` close that. The first adds
  three of the nine to the binary's tests (a browser whose TCP ends with no close frame, a
  target that never answers the ClientHello, a configuration with no root), each checked by
  dropping its call. The second makes the one place structural: everything
  between `session opened` and the relay is `connect_upstream`, which returns how the
  session ended instead of ending it, and `handle_socket` sends the close and writes the
  line for every `Err` in one match arm.
