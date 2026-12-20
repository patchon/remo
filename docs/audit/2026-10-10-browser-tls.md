# Audit: the browser doing the RDP server's TLS

Date: 2026-10-10
Scope: the browser-side TLS work, built in nine planned steps from the design
`docs/design/2026-10-09-browser-tls.md`. This is the tenth step, its review. Four reviewers, none
of whom wrote the code, read one area each: the `remo-tls` crate (`BT-T`), the proxy
(`BT-P`), the wasm transport and its seams with core and the page (`BT-W`), and the rules,
guards, build and documents as a whole (`BT-D`). All four only read: no build or test ran
for this record, so a finding marked "unsure" names the run that settles it. Each finding
is fixed on its own, test-first where there is a behaviour to test, and its row is
ticked here. Findings with the same cause in two areas are listed once,
under the area that owns the fix, with the other id beside it.

No finding is in the new TLS path itself. The two High findings are in the proxy's relay
and WebSocket configuration and predate this work; they are fixed here because the
work's own comments claim the bounds they break, and because the deployment model
(CLAUDE.md) requires the proxy to enforce its limits.

## Decided while auditing (2026-10-10, the maintainer's)

- **A page from an older build is refused with a reason it shows (BT-W3).** A tab left
  open across a proxy deploy is an old page against the new proxy: it would read the
  policy frame's `rrpf` as a fast-path header and wait 30 s for bytes that never come, or
  fail with an unrelated X.224 error. The page adds a version marker to its WebSocket URL,
  and the proxy closes a socket without it before the frame, with a fixed reason the old
  page's `close_error` shows at once ("page from an older build: reload"). The check in
  the other direction, a new page against an old proxy, stays the first message's magic.

## Findings

Severity: **High** a security or correctness defect a user or attacker can hit; **Medium**
a defect under unusual conditions, or a guard that does not guard; **Low** a robustness or
clarity issue; **Nit**.

### The proxy

| Id | Sev | Where | Finding | Fix | Outcome |
|---|---|---|---|---|---|
| BT-P1 | High | `remo-proxy/src/lib.rs` `relay`, after the `select!` | The final `ws_sink.send(Close)` and the flush this work added have no deadline. A browser that keeps its TCP alive but stops reading once the proxy's send buffer is full (a frozen tab, or a client pumping pings, BT-P2) holds its session slot, its connection slot and the target socket for ever; `--idle-timeout` and `--max-session-duration` are defeated and the close line is never written. The send predates this work; the flush is new; the comment "under the idle timeout, as every step from the dial on is" claims a bound the code lacks. | Drop the target halves first, then bound the close and the flush with one `tokio::time::timeout` (the idle timeout, as `end_before_the_relay` does); a paused-clock test with a browser that never reads. | fixed, with its test helper and the cap test's clock fixed after it (below the table) |
| BT-P2 | High | `lib.rs` `ws_handler`'s upgrade config | Only `max_message_size` and `max_frame_size` are set; tungstenite's `max_write_buffer_size` defaults to `usize::MAX`, and every client Ping queues a Pong into the write buffer while the socket would block. A browser that pings and never reads grows the proxy's memory at link rate for `--idle-timeout` (pings do not reset it). Older than this work. | `.max_write_buffer_size(write_buffer_size + MAX_FRAME + MAX_WS_MESSAGE)` with the reason; a test that a never-reading pinger ends the session rather than growing it. | fixed, with its test helper fixed after it (below the table) |
| BT-P3 | Low | `lib.rs` `relay`, target EOF | A target that accepts and closes before sending a byte (a port forwarder with its backend down) now ends `1000 server side ended`, which the README defines as a session that ran; before this work it closed 1011. | At EOF with the target's first byte not yet seen, end 1011 (`server side failed`). | fixed |
| BT-P4 = BT-T6 | Low | `remo-tls/src/frame.rs` `policy()`, called per session from `handle_socket` | Each session reads and parses the system root bundle on a tokio worker (blocking file I/O, PEM and webpki parsing, dedup); a FIFO or a hung mount as `SSL_CERT_FILE` blocks the worker without bound; `root_store`'s per-session `[tls]` lines carry no session tag. | Build the frame in `spawn_blocking`; give the per-session lines the session or demote them. The re-read stays, so a CA added to the bundle needs no restart. | fixed; then the deployment rule restored, the build's wait given --idle-timeout and its test's deadline corrected; the per-session root lines changed in two steps (below the table); `SessionLimits::frame_builds` listed as a break |
| BT-P5 = BT-T2 = BT-D6 | Low | `lib.rs` `handle_socket`, `main.rs` | Every `policy_frame` refusal closes `1011 no root certificates`, under any policy: 65 `--server-pin` values (the frame caps 64), a `--server-ca` bundle past 1,024 anchors or 1 MiB, and a target name rustls refuses (`127.1:3389` under a `/8` rule, a scoped IPv6 literal). The configuration errors start cleanly and fail every session; the page reads the wrong cause. | `policy_frame` returns a small error enum; `main` writes one frame at start-up and exits 2 on a pins or anchors error; a name rustls refuses closes `1008 malformed target`; `no root certificates` then means what it says. | fixed (a policy the frame cannot carry that a running proxy meets, its system bundle grown past the caps since start-up, closes `1011 policy cannot be sent`, a reason added there); three follow-ups, the start-up reads bounded, the base's new items named in CLAUDE.md |
| BT-P6 | Low | README `--allow` examples, `Args` help, CLAUDE.md, the design | The documents say the shape check leaves "one that acts on what it is sent without answering". It leaves any service that acts on its input whatever it answers (an inline Redis or memcached runs the line after `03 00…`), and every TPKT service (ISO-TSAP/S7comm on 102, H.323 on 1720). No warning for a rule without a port. | Reword; log a warning at start-up for each `--allow`/`--allow-cidr` without a port. | fixed |
| BT-P7 | Low | `tests/proxy_relay.rs` `a_first_frame_the_relay_cannot_read_ends_the_session` | Its 65,716 bytes of `0x5a` also fail the shape check, so it passes without the size bound. | Start the oversized first frame with `03 00`. | fixed |
| BT-P8 | Low | `tests/proxy_relay.rs`, `tests/proxy_cli.rs` | Nothing holds the browser's first message to the check after the target has already sent `0x03` (a mutation skipping it then passes every test); the browser side's warn lines are never read from the binary's log. | Add both tests. | fixed |
| BT-P9 = BT-D9 | Low | `src/tests.rs` `the_relay_sends_the_policy_through_remo_tls`; `remo-wasm/tests/wasm_one_verifier.rs` `the_browser_dials_through_remo_tls` | Both "other half" guards pass on any `remo_tls::` path (the proxy's `pub use`, the wasm's `MAGIC`), so a hand-written frame writer in the proxy, or a transport bypassing `web::Client`, passes. | Require `.policy_frame(` in the proxy's sources and forbid `rrpf`/a second writer there; require `remo_tls::web::Client` in the wasm's. | fixed: the proxy half, and the wasm's half with BT-D9 |
| BT-P10 | Low | `tests/proxy_cli.rs`, `tests/proxy_logging.rs` | The binary tests' 10 s start-up and log deadlines fail under load on a Mac (first launches of fresh binaries are scanned by macOS). Not a regression. | One shared constant of 60 s: the deadline bounds a failure only. | fixed |
| BT-P11 | Low | `lib.rs` `handle_socket`'s session tag | `format!("{client} -> {target}")` puts the raw `?target=` text in log lines, so a `%0A` in it injects fake lines (`malformed target`, `target not allowed` paths). The connect line already uses `{target:?}` (PRX-13). Older than this work. | Build the tag from `{target:?}`. | fixed, with a follow-up |
| BT-P12 | Nit | `lib.rs` (`CLOSE_UPSTREAM_FAILED` doc, the "before anything upstream" doc, the bound and close-line claims), `tests/proxy_relay.rs:~673`, `benches/relay.rs:45` | Stale or overclaiming comments: the 1011 doc omits `target is not RDP`; the shape refusals come after the dial; a Connection Request can reach a target that spoke first before its banner is examined (the design allows it; the comment says neither side gets a byte). | Reword each. | fixed, with a follow-up |
| BT-P13 | Nit | `lib.rs` the frame's send | A frame send that timed out and one that failed both end `browser side failed` with nothing in the log saying which. | One debug line naming timeout or error. | fixed |

Two test faults the proxy track met on the way, both fixed in it: on Linux, BT-P2's test
failed only after waiting out the 600 s idle timeout, since its helper waited for the
target before reading a roots frame Linux's small buffers cannot hold; and
`relay_ends_at_max_session_duration` was flaky, since it started its clock after the relay
did, which BT-P1's earlier release of the target exposed. BT-P4's root lines went in two
steps: the root counts' caller-chosen level and the missing bundle's warn-once flag
first, the flag's reset after.

### The wasm transport

| Id | Sev | Where | Finding | Fix | Outcome |
|---|---|---|---|---|---|
| BT-W3 | Low | `remo-wasm/src/policy.rs`, CLAUDE.md, the design | "A page and a proxy from different builds fail at the first message" holds one way only: an old page against the new proxy reads `rrpf` as a fast-path header and hangs 30 s (pins) or fails with `Expected CC, got 66` (roots). | The maintainer's version marker (above), with tests both ways, and the claim worded for each direction. | fixed, its rule written first, with four follow-ups. A follow-up added a second reason, `page from another build: reload`, for a marker of another value, since such a page may be older or newer; kept on 2026-10-16, reasons in the design |
| BT-W1 | Low | `remo-wasm/src/transport.rs` `send_raw`, `Drop`, `tls_io.rs` | The best-effort close_notify or alert is sent on a socket already CLOSING or CLOSED, the common case at a session's end: a console error in Chrome, and 24-31 bytes counted that never leave. | Send and count only when `ready_state() == OPEN`. | fixed |
| BT-W2 | Low | `transport.rs` `connect`'s `onmessage`, `start_tls` | No test runs the first-message router or `start_tls`'s sequence: the native refusal test re-enacts the closure by hand, and nothing ties the `Tunnel` to the slot's frame (a `Tunnel::new(&ServerTls::insecure()…)` would pass `make check`). | Move the router into a pure type and `start_tls`'s steps after the handshake into a pure function, both tested natively; forbid `ServerTls`/`policy_frame` in the wasm's `src/`. | fixed |
| BT-W4 | Low | `remo-wasm/benches/transport.rs` | The bench measures `Inbound::recv_exact` by TPKT counts, a path that now reads only the Connection Confirm; the live path (about six more copies a byte through the deframer, the client's buffer and the tunnel) has no committed baseline for CLAUDE.md's benchmark rule. The doc names `main.rs` for what is in `lib.rs`. | A criterion bench of `tls_io::read_exact` against `FixtureServer`; fix the doc. | fixed (the bench against unchanged code; no later change of the wasm track changes performance) |
| BT-W5 | Nit | `tls_io.rs` `read_exact`; CLAUDE.md "sent at once" | No test has the server ask for an answer after the handshake (a KeyUpdate request), so removing the send in `read_exact` passes every test; a fatal alert for a record refused mid-session leaves at `Drop`, not from `read_exact`. | A `FixtureServer` key-update request and a test that the answer goes before the read returns; reword the two docs. | partly fixed; the send in `read_exact` kept, untestable with a rustls server, see its comment |
| BT-W6 | Nit | `transport.rs`, `socket.rs` | The page's own refusal is queued as `ERROR: …` and reaches the page as "proxy error: the proxy sent no policy frame first …", blaming the proxy for the page's diagnosis; `WsMessage::Text`'s doc says text comes only from a pre-PRX-18 proxy. | A refusal path without the "proxy error:" prefix; update the doc. | fixed |
| BT-W7 | Nit | `static/index.html:~2750-2764` | The secure-origin comment and its `console.error` no longer name what a plain `ws://` hop exposes: the policy frame (an active attacker could rewrite it to insecure) and the Connection Request's cookie. | Name both, and `VideoDecoder`'s need, as `input.mjs` does. | fixed (`wsUrlFor`'s comment and CLAUDE.md's rule name the two as well) |
| BT-W10 | Nit | `remo-core/src/protocol/spki.rs:3-5`, `transport.rs:~351-363`, `Tunnel::negotiated`/`held`, `tests/wasm_page_tunnel.rs:~131-135` | Wording: the proxy no longer takes the walker; the pinned-past-notAfter warning drops the pin the desktop client names; "has no channel binding" where core refuses that login; two public methods used by tests alone; "TLS 1.3 adds 22" reads as 29 + 22. | Reword; name the pin; document the two methods' audience. | fixed; the pin named with BT-W2's fix |

### `remo-tls`

| Id | Sev | Where | Finding | Fix | Outcome |
|---|---|---|---|---|---|
| BT-T1 = BT-D2 = BT-W9 | Medium | `remo-tls/tests/one_provider.rs` | The guard reads manifests by hand and can be bypassed by forms cargo accepts: a feature naming another (`native = [..., "web"]`), a `default` feature in remo-tls (`default = ["web"]` reaches both binaries, whose entries keep default features), dotted keys (`rustls.features = ["ring"]`, `ring.version = …`, `x.workspace = true`), single-quoted strings, a renamed `remo-tls`, `remo-tls?/web`, `ring` named on `rustls-webpki`, and the root `[workspace.dependencies]`. Nothing guards that rustls's `logging` stays out of the browser's graph. | Read the manifests through `cargo metadata --no-deps --offline` (cargo's own parser: kinds, targets, renames, optional, default features, the `[features]` tables) instead of by hand; expand remo-tls's features transitively before rules 2 and 3; refuse a `default` feature there; a rule that `logging` is `native`'s alone. | fixed: the guard reads `cargo metadata` through `tests/support/manifests.rs`, follows features through each other, refuses a `default` feature and holds `logging` to `native` (rule 9) |
| BT-T3 | Low | `remo-tls/src/web/hybrid.rs:19-30`, the design | The zeroization doc says every secret is in a `Zeroizing` buffer "on every path"; ring's X25519 `EphemeralPrivateKey` and the shared secret it computes on the stack are never wiped (ring says so, `agreement.rs:298,309`). | Name the X25519 exception in the module doc and the design. | fixed |
| BT-T4 | Low | the design (frame reader), `tests/frame.rs` | The design promises a proptest that the reader "never allocates more than the message's own length"; the test checks no panic only, and 1,024 minimal anchors allocate about twelve times the input (bounded by the caps). The code's own doc is accurate. | Reword the design to "bounded by `MAX_FRAME` and the count caps". | fixed |
| BT-T5 | Low | `remo-tls/src/web.rs` (ring's signature algorithms) | ring has no ECDSA P-521 and no ML-DSA verification, so a server whose key or chain uses them is accepted by the desktop client and refused by the browser under every policy; CLAUDE.md and the READMEs list only the CBC, static-RSA and DHE refusal. GNOME Remote Desktop's RSA key is unaffected. | State it beside the CBC refusal. | fixed: a P-521 or ML-DSA key under every policy, a chain so signed under the default one |
| BT-T7 | Nit | `remo-tls/src/lib.rs` `ServerTls::pinned`, `web.rs` `Client::name` | Public API with no production caller since this work. remo-tls is unpublished. | Delete `pinned()` and its test lines; keep `name()` with its reason or delete it. | fixed: both deleted; the sdl2 test that called `pinned()` already compared each policy with its constructor |
| BT-T8 | Nit | `frame.rs:550-554`, `lib.rs:14`, `one_provider.rs:18-20`, `hybrid.rs:163-165`, the design's `rand_core` adapter, `web.rs` `feed`'s doc, `INSECURE_SERVER_TLS_WARNING` | Stale or overclaiming text: "Task 5" as future; "a base and two features" listing three; rule 1 saying wasm32 builds no ring C; a wrong ciphertext "reported as the share it is" (implicit rejection gives another secret and no error); an adapter that does not exist; `feed`'s errors after the handshake still read "TLS handshake failed"; "dialing without checking". | Reword each. | fixed; rule 1's text with BT-T1's fix. `feed`'s error after the handshake is documented, its message unchanged (a new variant would change the public error type) |
| BT-T9 | Nit | `remo-tls/src/testing.rs` and `web.rs` | The fixture server's pump duplicates the client's line for line, so a fix to one can miss the other. | One private helper generic over `rustls::ConnectionCommon<D>`. | fixed (`src/pump.rs`) |

### Rules, guards, build and documents

| Id | Sev | Where | Finding | Fix | Outcome |
|---|---|---|---|---|---|
| BT-D1 | Medium | `CLAUDE.md:22` | "Neither binary nor the wasm … builds a rustls configuration" is false: the proxy's HTTPS listener builds a `ServerConfig`; every guard forbids only `ClientConfig`. A later change could "fix" the listener to obey the sentence. | "builds a rustls *client* configuration". | fixed |
| BT-D3 | Medium | `remo-sdl2/tests/sdl2_one_verifier.rs` | Its manifest reader misses a header with a trailing comment (the whole table goes unread), dotted keys and spaced headers, the forms already fixed in the wasm guard; with the source scan forbidding only `ServerCertVerifier for`, an aliased verifier plus `rustls` under a commented header passes. | The same `cargo metadata` reading as BT-T1. | fixed |
| BT-D4 | Medium | `Makefile` `lint` | The gate never builds `remo-tls` base-only, as the proxy ships it: feature unification across the workspace lets proxy `src/` that names a `native` or `testing` item lint and test clean, then fail only in `make proxy`, `cargo install` or `make publish`. | Add `cargo clippy -p remo-tls --no-default-features -- -D warnings` and `cargo clippy -p remo-proxy -- -D warnings`, each on its own, to `make lint`. | fixed, with the desktop client alone as well, which has the same gap with `web` and `testing` |
| BT-D5 | Low | `CLAUDE.md:664` | "the system roots plus every `--server-ca` …, read at that moment" reads as `--server-ca` re-read per session; only the system roots are. | "the system roots read at that moment, plus the `--server-ca` certificates read at start-up". | fixed |
| BT-D7 | Low | `CLAUDE.md:22`, `docs/architecture.md:370` | "Two providers, each in one place" holds for ring alone; "`logging` is `native`'s alone" is false for the proxy's own entries; "the browser's ClientHello is the native clients'" mixes groups (the same) with suites (the native client puts AES-256-GCM first); "both beside `web`" is garbled. | Reword to what holds. | fixed |
| BT-D8 | Low | `remo-core/src/client/login.rs:290-294`, `:176-180` | "Neither frontend verifies the server certificate" is untrue since PRX-09 and now the browser; "the certificate its handshake verified" is not so under `--insecure-server-tls`. | Give SEC-01's reason as verification that can be turned off. | fixed |
| BT-D10 | Low | `docs/architecture.md:542`, `wasm_one_verifier.rs:209-213` | The wasm guard's coverage is overclaimed ("any spelling TOML allows"): a root-level dotted `dependencies.rustls` and an inline `dependencies = { … }` under a target are missed. | Moot once the guard reads `cargo metadata` (BT-T1); otherwise narrow the claim. | fixed, by BT-T1's reading |
| BT-D11 | Low | `Makefile` source lists | `WASM_SRCS`, `PROXY_SRCS` and `SDL2_SRCS` omit the root `Cargo.toml`, so a release-profile change there (todo.md's size follow-up proposes one) leaves `make wasm` saying up to date. | Add it to all three. | fixed |
| BT-D12 | Low, unsure | `Makefile` `WASM_CC_PROBE`, `readme.md` | The probe checks that clang compiles for wasm32, not that `llvm-ar` exists; cc-rs falls back to `ar`, so Fedora with `clang` and without `llvm` may pass the probe and fail at archive time. Settle: `make check_wasm` in a fresh Fedora container with `dnf install clang` alone. | Probe `llvm-ar` too; name the `llvm` package. | settled, not a defect (2026-10-11): in a Fedora 44 container with `clang` 22.1.8 and no `llvm` (so no `llvm-ar`), `cargo build --locked -p remo-core -p remo-wasm --target wasm32-unknown-unknown` builds and links; cc-rs falls back to GNU `ar`, whose archive of wasm objects `wasm-ld` 22 links. The probe and hint stand |
| BT-D13 | Low | the earlier proxy and wasm-client audits' Outcome tables | PRX-04, PRX-07, PRX-09, PRX-14, PRX-15 and WASM-11 have no "see the correction" pointer in their Outcome rows, as earlier corrections do; the rows read as current. | Add the pointers. | fixed, WASM-03 as well |
| BT-D14 | Low | `docs/design/2026-10-09-browser-tls.md` | The design puts the verifiers in the base (the code gates them behind a client feature); describes a `rand_core` adapter that does not exist; promises browser-suite tests of the socket's success path that no step wrote (step 8 left it to step 11). | A dated "as built" note. | fixed; the adapter corrected in place with BT-T8's fix |
| BT-D15 | Low | `CLAUDE.md` | No rule that the Makefile's source lists name every workspace crate an output links (the stale-bundle defect fixed earlier will recur with the next crate); the `remo-tls` bullet states rules 7 and 8's properties without naming the guard. | One sentence each. | fixed |
| BT-D16 | Low | the work's changes | Two of its changes each bundled several fixes against CLAUDE.md's one-logical-change rule, and a refactor "with no change in behaviour" added ml-kem's lock tree two steps before the code that uses it. | Recorded here. | recorded |
| BT-D17 | Low | `Makefile:41-43` | Its allowlist examples have no port, against the READMEs' new advice. | Add `:3389`. | fixed |
| BT-D18 | Nit | the work's plan | Its progress stamps moved backwards. | Stamp each step from the time it was made. | fixed |
| BT-D19 | Nit | `lib.rs:773` ("the workspace's one TLS stack"), `remo-core/src/testing.rs:124`, `remo-core/src/protocol/spki.rs:3-4`, `docs/design/2026-09-28-clipboard.md:2942-2943`, the proxy README's Development and the root README's macOS prerequisites | Stale phrases, and missing Homebrew llvm and macOS lines. | Reword or add. | fixed; its `lib.rs:773` phrase with BT-P12, its `spki.rs` one with BT-W10 |

## Fix order

One track at a time on a Mac (a cold `make check` there takes about an hour while macOS
scans each new test binary), each finding fixed on its own, each track gated by `make check`
on a Mac and on testhost's copy:

1. The proxy: BT-P1, BT-P2, BT-P3, BT-P5, BT-P4, BT-W3 (both halves together), BT-P11,
   BT-P6, BT-P13, BT-P7, BT-P8, BT-P9, BT-P10, BT-P12.
2. The wasm: BT-W1, BT-W2, BT-W5, BT-W6, BT-W4 (the bench committed first, against
   unchanged code), BT-W7, BT-W10.
3. The guards and the build: BT-T1 and BT-D3 (and BT-D10 with them), BT-D4, BT-D11,
   BT-D12, BT-D17.
4. `remo-tls` and the documents: BT-T3, BT-T4, BT-T5, BT-T7, BT-T8, BT-T9, BT-D1, BT-D5,
   BT-D7, BT-D8, BT-D13, BT-D14, BT-D15, BT-D18, BT-D19.
