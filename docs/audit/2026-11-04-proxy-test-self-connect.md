# Audit: a refused-port test that connected to itself (2026-11-04)

One finding, from a `make check` on testhost that failed once and passed on
the rerun, the maintainer's ask to record it and fix the test.

## TEST-SC-1. A held loopback port can be the proxy's dial's own (fixed)

- [x] `proxy_relay::refused_target_closes_with_a_generic_reason` failed:

  ```
  panicked at remo-proxy/tests/proxy_relay.rs:203:18:
  expected a Close frame, got Some(Ok(Text(Utf8Bytes(b"STEP: connected to 127.0.0.1:52886 in 0 ms"))))
  ```

  Nothing in the branch under test touched the proxy or the test; five reruns
  of the binary and the next whole `make check` passed. The unit test
  `tests::connect::connect_target_reports_a_refused_port` holds its port the
  same way and has the same exposure.

**Cause.** Both tests take "a port nothing listens on" as the client end of a
loopback connection held open with its peer (PX-27, then MAC-10 in
`docs/audit/2026-09-23-proxy-on-macos.md`), and dial it, expecting a refusal.
The client's port came from its `connect()`, and Linux shares a port a
connect took for itself with another connect whose peer differs. The proxy's
dial to that port is such a connect: its source port may be the held port,
the four-tuple `127.0.0.1:P -> 127.0.0.1:P` is unique, and the socket
connects to itself (a TCP simultaneous open), so the dial succeeds and the
proxy reports a connection where the test expects a refusal. A port taken by
`bind()` is never shared so.

**Evidence** (scratch, testhost, unprivileged network namespaces, `unshare
-rn`, the ephemeral range narrowed so the chance is high rather than about
one in tens of thousands):

- Python, the range `32800 32801`: a held client whose port came from its
  connect, then an ordinary connect to that port: connected, from
  `127.0.0.1:32800` to `127.0.0.1:32800`; with a third port free in the
  range, the same. The held client bound first: the dial was never given its
  port (`EADDRNOTAVAIL` with no other port in the range).
- The two test binaries, 20 runs each, each run in a fresh namespace with the
  range `32800 32815`: before, the relay test failed 2 times (the same
  "connected" step as on testhost) and the unit test 3 (its connect
  succeeded); after, 0 and 0.

**Fix.** The held client binds its port (`TcpSocket::bind` to
`127.0.0.1:0`) before it connects, in `common::closed_port` and in the unit
test. Nothing listens there still, so both systems refuse the dial (MAC-10's
reason stands), and no other test can take the port while the pair lives
(PX-27's).
