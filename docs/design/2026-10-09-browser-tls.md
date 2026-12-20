# Design: the browser does the RDP server's TLS

Date: 2026-10-09
Status: designed with the maintainer on 2026-10-09 (decisions D1 to D5 below); built
on 2026-10-10 (the switch, then its review fixes) and the
docs that described the proxy's TLS rewritten; reviewed
(`docs/audit/2026-10-10-browser-tls.md`, every finding fixed or settled) and
checked live against GNOME Remote Desktop on 2026-10-16 ("Live check against GNOME Remote Desktop" below), then
deployed on testhost the same day.
Step 0's three spikes ran the same day and all passed ("Step 0 findings" below): ring
builds under wasm-pack on both machines, GNOME Remote Desktop takes our X25519MLKEM768 with no
HelloRetryRequest, and ChaCha20 is five to seven times faster than AES-GCM in every
browser engine.
Scope: `remo-tls` (split into a base and two features, and a new browser client),
`remo-wasm` (its transport), `remo-proxy` (it stops terminating the server's TLS),
CLAUDE.md, the Makefile, guard tests, docs. Core does not change, nor does the native
handshake the live checks dial with.

## Why

Today the proxy terminates the RDP server's TLS (`docs/design/2026-09-30-proxy-tls.md`)
and relays the session to the browser in clear inside the page's WebSocket. Anything that
terminates the outer HTTPS between the browser and the proxy can therefore read the
whole session. That includes a TLS-inspecting proxy. It sees the Client Info PDU with the password, every
keystroke, the clipboard and the H.264 picture.

With this change the browser runs the X.224 exchange and the TLS handshake with the RDP
server itself, over the WebSocket, and the proxy relays TLS records it cannot read. The
key CredSSP binds the login to is then the one the browser's own handshake verified.

### What it protects and what it does not

Protected: anyone who reads the path between the browser and the proxy, a
TLS-inspecting middlebox included, and the proxy host's own logs. None of them can read
a session, and none can complete a login by terminating the inner TLS.

Not protected:

- **A middlebox that rewrites what it delivers.** The page and its wasm come over the
  same path, so an active middlebox can serve code that hands it everything. This design
  protects against reading and logging, not against an active attacker on that path.
- **The gateway's own credential.** A basic-auth header crosses the
  outer HTTPS in every request.
- **Traffic analysis.** The target in `?target=`, the timing and the size of each
  message stay visible.
- **What an allowlist rule reaches past RDP.** The proxy relays bytes it cannot read,
  so what keeps it from tunnelling to every other service an allowlist rule permits is
  the shape check (step 4 of "remo-proxy: checks, one frame, a pipe"), which looks at
  the first bytes each way and nothing else. It leaves any service that acts on what it
  is sent, whatever it answers, since the browser's first message, up to 65,715 bytes
  that start `03 00`, crosses before the target's answer is looked at (an inline Redis
  or memcached runs the lines after the `03 00` as commands); and every service that
  speaks TPKT itself, ISO-TSAP and S7comm on port 102 or H.323 on 1720, whose answers
  start `0x03` and pass (worded so on 2026-10-10, BT-P6 of the review; the first wording
  said only a service that answers `0x03` or acts without answering). A rule without a
  port is a network on every port, so an allowlist rule should name port 3389, and the
  proxy warns at startup for each rule that names none.
- **The Connection Request's cookie and a redirect's routing token.**
  `build_connection_request` (`remo-core/src/protocol/x224.rs`) writes
  `Cookie: mstshash=<user>` (MS-RDPBCGR 2.2.1.1) before TLS, the name the person typed;
  after a redirect it writes the routing token, and with no routing token the redirect's
  generated user, half of GNOME Remote Desktop's one-time credential. A reader of the browser-proxy path
  gets that name. Core's trace dumps already leave the field out for that reason
  (`connection_request_variable`).

## Decisions (2026-10-09, the maintainer's)

- **D1. Replace, do not add a mode.** The browser always does the server's X.224 and TLS.
  Once its checks pass, the proxy is a byte pipe. It keeps no X.224 relay, no TLS client
  to the server and no SPKI control frame. There is one path to test. The proxy can no
  longer enforce verification itself; the browser enforces it.
- **D2. The proxy names the policy.** `--server-pin`, `--server-ca` and
  `--insecure-server-tls` stay proxy flags. The proxy sends the policy they make to the
  browser when the WebSocket opens, and the browser enforces it inside its handshake.
  The page gets no new settings, every browser works at once, and the deployment's
  pin setting stays the one source of truth.

  This adds no trust. The proxy already serves the code that does the checking.
- **D3. Post-quantum first.** The browser offers X25519MLKEM768 first, as the native
  client does. A party that records traffic now to decrypt it later is the very threat
  here. In the hybrid, X25519 still protects the session if ML-KEM fails.
- **D4. The proxy sends its roots.** With no pin, the policy carries the CAs the proxy
  would have trusted itself: the system roots plus every `--server-ca`, as trust
  anchors. No flag changes meaning, and the wasm carries no root store of its own.
- **D5. rustls with ring in the browser.** rustls's own ring provider, plus one key
  exchange group of ours for X25519MLKEM768. aws-lc-rs cannot build for
  `wasm32-unknown-unknown`. ring's CI runs its tests on that target in headless
  Chrome. The other two options are recorded under "Alternatives".

## As built (2026-10-11)

Where the code differs from the sections below (BT-D14 of
`docs/audit/2026-10-10-browser-tls.md`):

- **The three verifiers are not in the base.** They compile only with a client feature,
  `native` or `web`, since only a client uses them, so the base the proxy builds has no
  dead code to allow. The crate is also a base and *three* features: `testing`, a
  sans-I/O fixture server on aws-lc-rs for other crates' tests, came out of planning ("Decided
  while planning").
- **There is no `rand_core` adapter.** ML-KEM's 64-byte seed comes from ring's
  `SystemRandom::fill` and the key from `from_seed`, so the one randomness source holds
  without one (corrected in place under `web::Client`).
- **No browser-suite test covers the socket's success path.** "Tests" below sends what
  needs a browser to the `wasm-pack test --firefox` suite; the switch brought the native
  tests and the browser suite's refusals (`transport_browser.rs`), and left a session
  that opens, takes the frame and completes its handshake in a browser to the
  live check against GNOME Remote Desktop, which ran on 2026-10-16 (below).

## Live check against GNOME Remote Desktop (2026-10-16)

The "Live" list under "Tests", on the build with the review's last fix, from a
`git archive` on testhost, against
GNOME Remote Desktop in system mode on 127.0.0.1:3389, logged in with the system credential at the
greeter only (no OS account, so no user session was touched). The page ran in Google
Chrome through `tools/browser_repro.py` and a release proxy on 127.0.0.1:9000 with
`--allow-cidr 127.0.0.1/32:3389` and the policy each item names. GNOME Remote Desktop's pin is written
`<GNOME Remote Desktop's pin>` here, as `docs/test-server.md` writes it. All passed.

- **A login**, `--server-pin <GNOME Remote Desktop's pin>`, headless on testhost: the console reads
  `[tls] negotiated TLSv1_3, TLS13_CHACHA20_POLY1305_SHA256, X25519MLKEM768`, then
  `[CredSSP] negotiated version 6`; GNOME Remote Desktop's greeter drawn at the current time. So GNOME Remote Desktop
  takes the browser's ChaCha20 first (S2) and the hybrid with no HelloRetryRequest.
- **The handover redirect**: `server redirection received: … flags=0x0001c016
  target=None … routing_token=25 bytes`, `following server redirection 1 of 3`, the
  same `[tls] negotiated` line on the second socket, then `desktop resized to
  1280x800` and `H.264 decoder for surface 1 configured as avc1.64082A`.
- **The proxy's log** has no TLS or certificate line under a pin: per session only
  `websocket client … connected`, `session opened` and `session closed: … (browser
  side ended, browser -> server 39 frames / 4807 bytes, server -> browser 66 frames /
  353332 bytes)`, the first socket closed by the redirect.
- **A clipboard round trip**, `--clipboard both --clipboard-field 511,458`: checks 1, 3
  and 5 passed under `strip`; again with `--clipboard-auto --mac --clipboard-controls
  keep`, checks 1, 2 (automatic mode), 3 and 5 passed, Cmd+V and Cmd+C sent as Ctrl+V
  and Ctrl+C.
- **A wrong pin**, `--server-pin sha256//AAAA…=`: the page's status line reads
  `Connection failed: IO error: TLS handshake failed: unexpected error: the server's
  key is sha256//<GNOME Remote Desktop's pin>, which no --server-pin names`, the pin the deployed
  proxy is started with; the proxy logs the session opened and closed, 1,509 bytes
  out and 3,155 back, and nothing of the refusal. The `unexpected error:` is rustls's
  wording for a verifier's own error, inside the `ConnectError` both clients share, so
  both clients word it alike; it reads awkwardly and is left as it is.
- **The insecure warning**, `--insecure-server-tls`: the console reads `the server
  certificate is not checked: --insecure-server-tls` at each `start_tls`, before the
  redirect and after it, and the proxy logs its start-up warning and the same line per
  session.
- **The desk, from a Mac**: the page in a visible Chrome on the laptop's Retina panel
  (`--headed`, devicePixelRatio 2) over `ssh -L 9000:127.0.0.1:9000 testhost`, pinned.
  The same two `[tls] negotiated` lines and redirect, a 2560 × 1600 desktop at 200%
  shown at 1280 × 800 CSS px, GNOME Remote Desktop's greeter sharp, and checks 1, 3 and 5 passed as a
  Mac. `--clipboard-field` is in canvas pixels, so at 2x it is (1022, 916); a first
  run given the 1x (511, 458) missed the field and failed checks 3 and 5, the
  harness's input and not the page.
- **The live check** on the same build: `make live_login` with `RDP_SERVER_PIN`,
  `logged in and served, after 1 redirect(s)`.

On the same build `make check` passed on testhost (from the `git archive`) and on a Mac,
124 test suites each, none failing, which closes the review, and `wasm-pack test --headless
--firefox remo-wasm` passed on testhost: five browser suites, 76 tests.

## Architecture

```
Browser (remo-wasm) ══ WebSocket ══ remo-proxy ── TCP ── RDP server
 X.224, TLS (rustls+ring),             Origin, slots, allowlist after DNS,
 CredSSP, RDP                          one policy frame, then a pipe
```

### remo-tls: a base and two features

It stays the one place where the server's certificate is checked.

- **The base** builds for every target, wasm32 included. It holds:
  - `ServerTls` and the reading of its pins and CA files;
  - the system roots (`system_roots` and its sources). They are file and environment
    reads that compile on wasm32 but are never called there. The proxy needs them for
    D4's frame, and the live checks for their own;
  - the policy frame's one writer and one reader (below);
  - the three verifiers (`NoCertVerifier`, `PinVerifier` and the webpki path), which
    now take the signature algorithms of the provider in use instead of calling
    aws-lc-rs's;
  - `ConnectError` and `Negotiated`.

  The proxy depends on the base alone.
- **`native`** is today's tokio handshake on aws-lc-rs, unchanged: `ServerTls::connect`
  and `ServerStream`. The live checks dial with it, then through a client since removed
  and today through `remo-live`'s `NativeTransport`.
- **`web`** is rustls on ring, plus the hybrid group, plus a client with no I/O of its
  own (`web::Client`, below). Its public API names no rustls type, as the crate's other
  items do not. remo-wasm uses it.

`cargo test --workspace` builds remo-wasm for the host too. So on the host the
workspace unifies both features: rustls is built with `aws_lc_rs` and `ring`, and
ring's C is compiled. This is accepted. Each client names its provider explicitly and
never uses rustls's process default, so a native binary never runs ring. The guards
below hold each manifest to the provider it names.

### remo-proxy: checks, one frame, a pipe

1. The WebSocket upgrade: the Origin check, a session slot, `?target=` required. All
   unchanged. After it, and before the dial, the page's version marker, `policy=` on the
   URL, without which the socket closes `1008 page from an older build: reload`
   (decided 2026-10-10, under "Decided while planning").
2. The dial: the allowlist is checked after DNS, within `--connect-timeout`. Unchanged.
3. **The policy frame**, the proxy's first WebSocket message. The proxy builds it per
   connection from its `ServerTls`. It reads the system roots at that moment, as the
   client configuration does today, so a CA added to the system bundle needs no
   restart. If verification is on with no pin and no root can be loaded at all, the
   proxy closes that session with `1011 no root certificates` and logs the message
   `root_store` gives today, instead of sending a frame that can verify nothing. The
   frame's send runs under `--idle-timeout`, and so does the close of a session that
   ends before the relay, so a client that does not take the frame in that time ends
   as `browser side failed` (decided 2026-10-10, below).
4. **RDP's shape, before anything crosses.** The browser's first binary message must
   start `03 00`, a TPKT header (RFC 1006 section 6), as the Connection Request does,
   and the target's first byte must be `0x03`. Each is checked before its bytes go on,
   the target's at the first byte it sends whether or not the browser has sent
   anything, so a service that speaks first is refused before the browser sees any of
   it. An RDP client sends nothing between its Connection Request and the Confirm, so a
   second browser message before the target's first byte has passed is refused as well,
   and the Connection Request is the one thing that crosses before both checks have. A
   browser that fails closes `1008 unexpected message`, a target that fails
   `1011 target is not RDP`, and nothing of either is relayed or counted. These are two
   byte comparisons before TLS, on bytes the path already shows, so the proxy still
   reads nothing of the session (decided 2026-10-10, below).
5. **The relay**, both ways, until either side closes or `--idle-timeout` (600 s)
   passes with no data. Past those first bytes it reads nothing.

Removed:

- the forwarding of the Connection Request;
- `read_tpkt_frame`, `extract_selected_protocol`, and `connect_upstream`'s TLS path;
- `tls_control_frame`;
- the `1011 handshake failed` close;
- `--handshake-timeout`, with `DEFAULT_HANDSHAKE_TIMEOUT` and
  `MAX_HANDSHAKE_TIMEOUT_SECS`. It bounded steps the proxy no longer takes (PRX-07).
  The browser's login keeps core's `CONNECT_TIMEOUT` of 30 s, and a peer that says
  nothing still meets the idle timeout. testhost's deployment does not pass the flag.

`MAX_WS_MESSAGE` grows. A browser message is now one PDU's TLS records. A 65,535-byte
PDU is at most four records of 16,384 bytes. Each record adds at most 29 bytes, the
5-byte header, 8-byte explicit nonce and 16-byte tag of TLS 1.2 with GCM; TLS 1.3 adds
22. So the bound is `65_535 + 4 * 29 + 64`, and its comment says so.

The proxy no longer logs the server's TLS: no negotiated line and no refusal. The
session's open and close lines are unchanged, with `client -> target` and the counters
for each direction.

### The policy frame

The frame is one binary WebSocket message, the first the proxy sends, after the dial and
before any server byte. remo-wasm's `onmessage` hands the first message to the
transport's policy slot and every later one to the byte stream. The frame therefore
never mixes with RDP bytes, and the browser still sends its Connection Request as soon as
the socket opens.

All integers are big-endian. Version 1:

| Field | Size | Contents |
|---|---|---|
| magic | 4 | ASCII `rrpf` |
| version | 1 | `1` |
| name length | 2 | 1 to 255 |
| name | n | UTF-8: the host part of `?target=` as the proxy dialed it |
| kind | 1 | `0` roots, `1` pins, `2` insecure |
| count | 2 | roots 1 to 1,024; pins 1 to 64; insecure 0 |
| entries | | per kind, below |

- A pin entry is 32 bytes: the SHA-256 of the server's DER SubjectPublicKeyInfo
  (RFC 7469 section 2.4).
- A trust-anchor entry is three fields, each a 2-byte length followed by the bytes
  webpki's `TrustAnchor` holds for it, which are the *contents* of the DER SEQUENCE with
  its tag and length stripped (`der::expect_tag` in webpki's `trust_anchor.rs`), so a
  subject starts with `0x31` and a subjectPublicKeyInfo with `0x30`:
  - subject, 1 to 16,384 bytes;
  - subjectPublicKeyInfo, 1 to 16,384 bytes;
  - nameConstraints, 0 to 16,384 bytes, where 0 means none, which webpki reads as no
    constraints (RFC 5280 4.2.1.10 forbids an empty one anyway).

  The proxy turns each certificate into one with `webpki::anchor_from_trusted_cert`,
  which is what rustls's own `add_parsable_certificates` calls.

The whole frame is at most 1 MiB. The per-field and count caps alone would allow about
48 MiB, and the largest frame measured is 60 KB (S3), so 1 MiB bounds what the browser
holds while reading and still fits 1,024 anchors of the largest size seen.

The reader refuses:

- a wrong magic or version;
- a frame over 1 MiB, checked against the message's length before anything is parsed;
- a length or count out of range;
- an unknown kind;
- a name that is not UTF-8 or that rustls's `ServerName` will not take;
- a short field;
- bytes past the last entry.

Every refusal is an error that names the field, never the bytes. The magic's first byte,
`0x72`, cannot be the `0x03` a TPKT starts with, so a page newer than its proxy, whose
first message is the Connection Confirm, fails at that message with an error saying so.
A page older than its proxy never reads a frame: it is refused before the dial, by the
version marker it does not send ("Decided while planning", 2026-10-10).

Like every wire parser here, the reader gets fixtures, a round-trip proptest over every
kind, and an arbitrary-bytes proptest that it never panics. What it allocates is bounded
by `MAX_FRAME` and the count caps, not by the message's own length: 1,024 minimal anchors
allocate about twelve times their input (BT-T4). The writer and the reader live once, in the base. The proxy
calls the writer, and the wasm calls the reader through `web::Client`.

### web::Client

This is a client with no I/O of its own: bytes in, bytes out. It is built from a parsed
frame and holds a rustls `ClientConnection`.

**Settings:**

- TLS 1.3 and 1.2, ECDHE key exchange and AEAD suites only, as the native client has.
  A server that offers only CBC, static RSA or DHE is refused, as today.
- **Groups, in order:**
  - X25519MLKEM768, ours, with a key share;
  - X25519, with a key share, sent through the hybrid's `hybrid_component`;
  - secp256r1;
  - secp384r1.

  This is the ClientHello the native client sends (step P1 of
  `docs/design/2026-09-30-proxy-tls.md`), so neither GNOME Remote Desktop nor an X25519-only server
  needs a HelloRetryRequest.
- **Suites:** TLS_CHACHA20_POLY1305_SHA256 first, then AES-256-GCM and AES-128-GCM,
  with the ChaCha20 suites first for TLS 1.2 too. GNOME Remote Desktop follows the client's order (S2:
  offered AES-128-GCM first, it chose it). ring's AES on wasm32 is its constant-time
  bitsliced C (`aes_nohw`) with no hardware path, and S3 measured ChaCha20 at five to
  seven times AES-GCM's speed in every engine, so the order is settled.
- **Verification** by the policy:
  - `PinVerifier` for pins: DANE-EE, RFC 7671 section 5.1, with name and dates not
    checked;
  - webpki for roots, against the anchors and the frame's name;
  - `NoCertVerifier` for insecure, which still checks the handshake signature
    (TLS-01).

  All three take ring's signature algorithms. A name that is an address gets no SNI
  (RFC 6066 section 3), as today. ring has none for ECDSA P-521 or ML-DSA and reads an
  EC key in uncompressed form alone, so under every policy the browser refuses a server
  whose key is one of those, and under the default policy a chain signed by one, where
  `native`, on aws-lc-rs, takes all three; the CA check's refusal names no pin for such a
  key (T1-02 of `docs/audit/2026-11-06-release-review/`).
- **Time and randomness:** certificate dates use `Date.now()`, through rustls-pki-types'
  `web` feature. Randomness comes from `crypto.getRandomValues`, through ring's
  `wasm32_unknown_unknown_js` and getrandom 0.2's `js`. ML-KEM's key generation draws
  its 64-byte seed from ring's `SystemRandom::fill` and builds the key with `from_seed`,
  with no `rand_core` adapter (none was needed, BT-T8), so the wasm build has one
  randomness source and needs no `RUSTFLAGS` cfg for a second getrandom (S1).
- No session resumption: a redirect's login does a full handshake.

**Surface (the plan fixes the signatures):** `new(frame: &[u8]) -> Result<Client, ConnectError>`,
`feed(&[u8])`, `take_outgoing() -> Vec<u8>`, `is_handshaking()`,
`write_plain(&[u8])`, `read_plain(&mut Vec<u8>) -> usize`, `close()` (close_notify),
`peer_spki() -> Option<Vec<u8>>` (through `remo_spki`), `negotiated()`,
`pinned_past_not_after()` and `kind()`.

**Refusals** are `ConnectError`, worded exactly as the native client words them. So the
page and the live checks say the same thing, including the server's pin to use when no
pin matched. The insecure policy logs the native warning on every connection, at `warn`.

### The hybrid group

`X25519MLKEM768` is codepoint `0x11EC`, specified in RFC 10024. It is the only crypto code
this tree owns, and it exists once, in `remo-tls`'s `web` module.

- The client share is the ML-KEM-768 encapsulation key (1,184 bytes) followed by an
  X25519 public key (32 bytes).
- The server share is the ML-KEM ciphertext (1,088 bytes) followed by its X25519 public
  key (32 bytes).
- The shared secret is the ML-KEM shared secret followed by the X25519 shared secret.

ML-KEM comes from RustCrypto's `ml-kem` 0.3.2 with its `zeroize` feature, which
implements FIPS 203. It is unaudited, and the hybrid exists so that this is tolerable.
X25519 is rustls's own ring group, `kx_group::X25519`, whose `ActiveKeyExchange` the
hybrid holds as its classical half and returns from `hybrid_component`, so ring's
`agreement` API is never called directly (S1 built it this way). A share of the wrong
length is an error. Secret keys and shared secrets are zeroized when dropped, but for
the X25519 half: ring wipes neither its `EphemeralPrivateKey` nor the shared secret it
computes on the stack (ring 0.17.14, `agreement.rs`, said there), so only the hybrid's
own copy of that secret, in the concatenation, is zeroized (BT-T3).

The group implements rustls's `SupportedKxGroup` and `ActiveKeyExchange`, including
`hybrid_component` and `complete_hybrid_component`. The proof that its bytes are right is
interoperation: native handshakes against rustls servers on aws-lc-rs, whose
X25519MLKEM768 is aws-lc's own.

### remo-wasm's transport

- **`connect`:** unchanged, apart from routing the first message to the policy slot.
- **`start_tls`:**
  1. Take the frame. A socket that closes first is an error, "the proxy sent no policy".
  2. Build `web::Client`.
  3. Feed it any bytes `Inbound` already holds after the Connection Confirm; anything
     there is TLS.
  4. Run the handshake: outgoing bytes go out with `WebSocket.send`, and incoming
     chunks are awaited from `Inbound` and fed in.
  5. Return `peer_spki()`. A certificate with no key it can read gives an empty key,
     with today's `read_tls_control` warning. core's NLA then refuses the login, as
     today (`login.rs`).

  The deadline is core's, through `login_with_deadline`.
- **`send`:** encrypt, then send the records as one WebSocket message. It still commits
  its bytes in its first poll and never parks, as the `Transport` contract requires.
- **`recv_exact`:** read from a plaintext buffer. Its only await is for the next
  encrypted chunk, which is fed and decrypted before anything else can run, so a
  `recv_event` future dropped mid-read loses nothing (`session.rs`'s `select!` drops
  them). What rustls must answer, such as an alert or a KeyUpdate, is sent at once.
- **`close`:** send close_notify, then close the socket. `Drop` keeps detaching the JS
  handlers.
- **`socket::Traffic`** keeps counting what crosses the socket, which is now encrypted
  bytes, in the same two places.
- **Deleted:** `read_tls_control`, `parse_tls_control` and their tests.

A redirect opens a new `WsTransport`. It gets the proxy's frame for that connection and
does a full handshake.

The page itself changes little. A refusal reaches its status line as the error string
`connect()` already reports. The live check confirms the wording reads well there.

## Rules, guards and docs

### CLAUDE.md, before any code ("write the rule first")

Each change is merged into the section it belongs to:

- **The `remo-tls` bullet.**
  - The base, `native` and `web` split.
  - One stack becomes two providers, each in one place: aws-lc-rs for all native TLS
    (the live checks' through `native`, the proxy's HTTPS listener), and ring only in
    `web`.
    No other provider. Dev-dependencies that build aws-lc-rs fixture servers for `web`'s
    tests may name it beside ring.
  - The browser's ClientHello as above.
  - The hybrid group exists once.
  - Neither binary nor the wasm crate implements a verifier or builds a rustls
    configuration.
- **"Proxy TLS handoff"** becomes "The proxy is a pipe after its checks": the frame, its
  one writer and reader, D2's reasoning, and the threat model above.
- **The secure-origin gate stays, with a new reason.** The password is inside the
  browser's TLS now, but the page's code still crosses that hop, and `VideoDecoder`
  needs a secure origin.
- **The clipboard rule.** "The proxy sees clipboard bytes in clear" is true of no
  session: core refuses a server that selects no TLS (SEC-01, `recv_confirm` in
  `remo-core/src/protocol/x224.rs`, pinned by
  `x224_recv_confirm_selected_protocol_rdp_is_error`), so what the proxy sees in clear
  is the X.224 exchange and nothing after it, and every keystroke and clipboard byte
  crosses it in TLS records.
- **The proxy deployment model** adds: it cannot read a session; the browser verifies
  the server by the policy the proxy sends.
- **Toolchain.** wasm32 builds compile ring's C and need a clang that targets wasm32.
  testhost's Fedora clang does with no setting. A Mac's Apple clang cannot, so there the
  Makefile points `CC_wasm32_unknown_unknown` at Homebrew's llvm clang for the
  wasm targets when it is installed (cc-rs then finds `llvm-ar` beside it; S1), and
  `make preflight` says so when it is missing. Homebrew's llvm was installed on a Mac
  on 2026-10-09 for this.
- **The architecture diagram and the WsTransport line** describe the browser's TLS.

### Guards

- **`remo-tls/tests/one_provider.rs`:** `native` and the base name aws-lc-rs or
  nothing; `web` names ring only; no other workspace manifest names ring; remo-wasm
  names no `rustls` at all.
- **`remo-tls/tests/key_exchange.rs`:** also reads `web::Client`'s ClientHello, with
  `read_client_hello`: X25519MLKEM768 first, and key shares for it and for X25519.
- **New `remo-wasm/tests/wasm_one_verifier.rs`:** the counterpart of the one-verifier
  guard of a client since removed, whose file is `remo-live/tests/live_one_verifier.rs`
  today. The proxy's `mod one_verifier` stays.
- **remo-tls's behaviour tests** (`impostors`, `refusals`, `server_name`, `insecure`,
  `signature_schemes`) run against both clients over the same fixture servers. "One
  check" is then proven for both clients, not assumed.

### Docs

- `docs/architecture.md`: the lines saying the browser cannot drive TLS over a
  WebSocket, and that the proxy sees everything in clear.
- `docs/audit/proxy.md` (an audit no longer kept): the stale lines on the server leg.
- The proxy's README: `--handshake-timeout` removed, and the server-certificate section
  (the browser verifies, and the page shows refusals).
- A review of the built change, with its findings in `docs/audit/` and its fixes in
  separate commits.
- **After the deploy:** the proxy logs the new pin when
  GNOME Remote Desktop's certificate changes. From now on the page shows it.

## Decided while planning (2026-10-09)

Mapping the code for the implementation plan
found these details open. Each is settled here so the plan and the code agree with the design.

- **The no-roots session closes with a fixed reason.** Close reasons are fixed strings
  (PRX-18), so the proxy closes with `1011 no root certificates` and logs the full
  message `root_store` gives at `error`, naming the session.
- **The proxy keeps its per-session insecure warning.** With `--insecure-server-tls` it
  logs `INSECURE_SERVER_TLS_WARNING` for every session, as today, since the operator's log
  should say which sessions were told not to check. The browser logs the same warning at
  `start_tls`, to the console.
- **The frame is not counted** by the relay's `browser -> server` and `server -> browser`
  counters, which count what the relay moves; it is sent before the relay starts. One
  `debug` line names its kind, its entry count and its length.
- **The message bound lives once, in `remo-tls`'s base**, as `MAX_RELAY_MESSAGE`
  (65,715), since the wasm cannot see the proxy's crate; the proxy's `MAX_WS_MESSAGE` is
  that constant, and the wasm's test that one PDU's records fit is written against it.
- **`remo-spki` leaves the proxy's dependencies**, since the proxy reads no key any
  more, and `Pin` gains `sha256()` so the frame writer can put a pin's digest on the wire.
  `mod one_walker`'s `the_relay_takes_the_walk_from_remo_spki` goes with it; the
  walker's "not defined here" guard stays.
- **rustls's `logging` feature is `native`'s alone.** The browser has no `LibraryCap`, so
  rustls's own `trace` lines would reach the console under `?log=trace`. The web client
  writes the one negotiated line itself.
- **The verifiers compile only with a client feature** (`native` or `web`), since only a
  client uses them; the base alone, which the proxy builds, holds `ServerTls`, the roots,
  the frame and the error types, with no dead code to allow.
- **A `testing` feature gives the wasm a TLS peer without naming rustls.** It exposes a
  sans-I/O rustls server on aws-lc-rs with the test fixtures (`testing::FixtureServer`), so
  remo-wasm's native tests can drive `web::Client` through its tunnel. It implies
  `native` and is a native-only dev-dependency of remo-wasm.
- **No new `ConnectError` variant.** A frame the browser cannot use is
  `ConnectError::Config`, and a rustls error is `Handshake(io::Error::new(InvalidData, e))`,
  so the two clients print identically. The wasm maps a `ConnectError` to
  `RdpError::Io(e.to_string())`, as the native transport did then for `Config` and
  `Handshake`, in a client since removed, and as `remo-live`'s `NativeTransport` does
  today.
- **`web::Client` also reports `pinned_past_not_after`**, through a base helper the native
  client shares, so the pinned-expired tests run against both clients and the browser logs
  the same warning the proxy did.
- **The first message is checked when it arrives, not at `start_tls`.** Core reads the
  Connection Confirm before `start_tls`, so a proxy from an older build, whose first message
  is the CC, must fail at that message: the wasm's router checks the magic as the message
  comes in and ends the stream with an error naming the policy frame.
- **The relay says what it ignores.** A Text or Ping message during the relay is logged at
  `trace` with `describe_message`, which otherwise has no caller left.
- **The pipe opens only for RDP's shape (2026-10-10, the maintainer's).** A relay of bytes
  it cannot read tunnels to any service an allowlist rule permits, and a rule without a
  port is "a network, any port" (`remo-proxy/readme.md`; the root README's example is
  `RDP_ALLOW_CIDR=10.0.0.0/8`), so an authenticated user could reach SSH, HTTP admin pages
  and SMB across the range and read the replies. The relay this design replaces required a
  TPKT reply before it relayed anything, which in practice confined it to RDP. So the proxy
  checks the plaintext framing alone, before it relays anything in either direction: the
  browser's first message, the X.224 Connection Request, must start `03 00`, and the
  target's first byte must be `0x03`. Both fall before TLS, on bytes this design already
  lists as visible (the Connection Request carries the cookie in clear), so the proxy reads
  nothing of the session. A browser whose first message fails closes with the existing
  `1008 unexpected message`; a target whose first byte fails, with a new fixed reason,
  `1011 target is not RDP`. What the check leaves is under "What it protects and what it
  does not". One consequence was found while building it, as what "before it relays
  anything" asks of the browser's next message, and the maintainer confirmed it the same
  day after a review checked that no RDP client sends one: a second browser message before the
  target's first byte has passed is refused as `unexpected message` too, since an RDP
  client sends none (it waits for the Confirm) and relaying it would let bytes cross
  before the target's check. It is refused rather than held, so that a browser's close
  during that wait is still read at once and nothing is buffered.
- **The frame is sent under the idle timeout (2026-10-10, the maintainer's).** The frame
  goes after the dial and before the relay, so neither the relay's idle timer nor
  `--max-session-duration` covered it, and a client that upgrades and never reads, with a
  small receive window and a 60 KB roots frame or up to 1 MiB with `--server-ca`, held its
  session slot, its connection slot and a TCP connection to the target for ever;
  `--handshake-timeout` used to bound every step before the relay (PRX-07). So the frame's
  send, and the close `end_before_the_relay` sends, run under `--idle-timeout`, which makes
  "a peer that says nothing still meets the idle timeout" (above) true of this step too; a
  timeout ends the session as `browser side failed`.
- **A page from an older build is refused with a reason it shows (2026-10-10, the
  maintainer's; BT-W3 of `docs/audit/2026-10-10-browser-tls.md`).** The frame's magic
  catches one direction only. A page newer than its proxy gets the Connection Confirm as
  its first message and fails there, naming the frame. A page older than its proxy, a tab
  left open across a proxy deploy, reads the frame's `rrpf` as a fast-path header and
  waits 30 s for bytes that never come (a pins frame), or fails with an unrelated
  `Expected CC, got 66` (a roots frame). So the page puts a version marker on its
  WebSocket URL, `policy=<remo_tls::VERSION>`, in one place, `WsTransport::connect`,
  so a redirect's socket carries it as the first one does; and the proxy, after the
  upgrade and before the dial, closes a socket whose query lacks it with `1008` and the
  fixed reason `page from an older build: reload`, which the old page's `close_error`
  shows at once. It is checked before the dial so that an old page costs the target
  nothing, and after the upgrade because a page reads no reason from a refused upgrade,
  only from a close frame. The proxy logs the refusal at `warn`, naming the client and
  nothing of the query.
- **A marker of another version is a page from another build (added on 2026-10-11 by the
  review's follow-up of the proxy track; kept on 2026-10-16).** A marker that
  names another version than the proxy's is refused `1008 page from another build:
  reload` rather than as an older page: every page without a marker predates the marker,
  but one with another version may be older or newer, and the proxy cannot tell which.
  Kept because the proxy then says only what it knows (the tree's rule: never claim more
  than is known); the remedy is a reload in both directions, since the page the proxy serves is the
  one that matches it (a page newer than its proxy is a tab kept across a roll-back);
  and the alternative of letting such a page through would dial the target and fail at
  the frame reader's version check with an error that names no remedy. The empty marker
  `policy=` counts as another build, since no page of any build writes one.

## Step 0 findings (2026-10-09)

All three spikes ran on 2026-10-09, in scratch directories only. Nothing in the
repository was changed, and nothing on testhost was restarted. The spike code is throwaway;
the plan rewrites it test-first.

- **S1, ring under wasm-pack: yes, on both machines.** A crate with rustls 0.23.45
  (`ring`, `std`, `tls12`, `logging`), ring 0.17.14 (`wasm32_unknown_unknown_js`),
  rustls-pki-types 1.15 (`std`, `web`) and ml-kem 0.3.2 (`zeroize`) built with
  `wasm-pack build --release` on testhost with no environment at all, and on a Mac with
  `CC_wasm32_unknown_unknown=$(brew --prefix llvm)/bin/clang` alone (cc-rs 1.6 finds
  `llvm-ar` next to it). Without it, Apple's clang fails with "No available targets are
  compatible with triple wasm32-unknown-unknown". The wasm build carries one getrandom,
  0.2.17 through ring, and needs no `RUSTFLAGS`.
  - Size, after wasm-pack's wasm-opt: TLS plus ML-KEM added about 550 KB raw, 231 KB
    gzip and 184 KB brotli over a bare wasm-bindgen crate (570,434 against 19,620 bytes
    raw). That is under the research estimate of 260 to 350 KB compressed.
  - A clean build took 20 s on a Mac and 43 s on testhost under a load average of 28.
  - Interop, natively, against rustls servers on aws-lc-rs, 8 of 8 on both machines:
    the hybrid in both directions; X25519 through `hybrid_component` against an
    X25519-only server with no HelloRetryRequest; a HelloRetryRequest to secp256r1
    against a secp256r1-only server, completed; a 1,119-byte server share refused. The
    first ClientHello carried key shares for X25519MLKEM768 (1,216 bytes) and X25519
    (32).
- **S2, the real GNOME Remote Desktop on testhost (127.0.0.1:3389): it takes the hybrid.** Natively and as
  wasm in node, each run sent the X.224 Connection Request, got `RDP_NEG_RSP flags=0x0b
  selectedProtocol=PROTOCOL_HYBRID`, and completed TLS 1.3 with
  `TLS13_CHACHA20_POLY1305_SHA256`.
  - The design's order (hybrid first, both key shares): X25519MLKEM768, no retry.
  - X25519 first, hybrid second: a HelloRetryRequest naming X25519MLKEM768, then the
    hybrid. GNOME Remote Desktop prefers the hybrid, as step P of the proxy TLS design found.
  - X25519 alone: X25519, no retry. The hybrid alone: the hybrid, no retry.
  - AES-128-GCM offered first: GNOME Remote Desktop chose it. It follows the client's suite order.
  - The server's pin in every run was `sha256//<GNOME Remote Desktop's pin>`,
    exactly the pin testhost's deployment sets.
  - Handshake time on testhost: 7 ms natively, about 33 ms as wasm in node, under load.
  - Against `openssl s_server` 3.6.4 on a Mac, the wasm build also did TLS 1.2 with
    `TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256`.
- **S3, the roots frame: the bounds hold with headroom.** A Mac's `/etc/ssl/cert.pem`
  gives 128 anchors and a frame of 59,770 bytes; testhost's bundle 121 anchors and 55,190
  bytes. gzip takes about 20% off (44 to 47 KB), since the frame is mostly public keys.
  The largest field is a 546-byte RSA-4096 key, against the cap of 16,384; the largest
  count is 128, against 1,024. Every certificate became an anchor. Two findings changed
  the text above: an anchor's fields are SEQUENCE contents, not whole DER, and the
  frame needed a total cap. testhost itself never sends a roots frame: with `--server-pin`
  its frame is one pin and the name `127.0.0.1`, 51 bytes. On Fedora 45 the first
  candidate bundle `remo-tls` lists, `/etc/pki/tls/certs/ca-bundle.crt`, does not
  exist, and it falls through to `/etc/ssl/certs/ca-certificates.crt`, which does; that
  is today's behaviour and is not changed.
- **S3, AEAD speed under ring: ChaCha20 wins by five to seven times.** Decrypting with
  tag check, 16 KiB records, MB/s, at the workspace's opt-level 3: node 26 on a Mac
  416 against 62 (AES-256-GCM) and 80 (AES-128-GCM); headless Chrome 154 on the Mac
  404 against 61 and 77; Safari 27.2 358 against 60 and 77; headless Firefox 156 on
  testhost 230 against 35 and 44. 1,400-byte records are within 10% of those.
  simd128 adds 12 to 17% to ChaCha20 and takes 10 to 17% off AES on the Mac, and
  opt-level s costs 10 to 20% everywhere, so neither changes the order. AES-128-GCM is
  1.25 to 1.3 times AES-256-GCM, so the fallback keeps the native order. Firefox is not
  installed on a Mac.
  - **Measure nothing with DevTools' debugger attached:** with it attached,
    Chrome ran the same wasm 13 times slower (31 against 404 MB/s), confirmed with a
    bare CDP client before and after `Debugger.enable`. Login times and throughput are
    measured in a plain headless Chrome or from the page's own timestamps.
  - On a Mac, cargo is run through the rustup wrappers in `$(brew --prefix rustup)/bin`;
    the toolchain's own `cargo` binary fails to link with `Library not loaded:
    @rpath/libLLVM.dylib`.

Not proven by the spikes, and so left to the plan's tests and live check: no real
browser ran the TLS handshake (node only, built with `--target nodejs` where the page
uses `--target web`, so `crypto.getRandomValues` was not exercised); no session went
through a proxy in pipe mode; the verifiers were not fed a wrong handshake signature
(remo-tls's `impostors` tests do that natively, and they run against `web::Client`
too, "Guards" above); and ring's decrypt was timed alone, not inside rustls's record
layer.

**The bundle as built (2026-10-10).** `static/pkg/rdp_wasm_bg.wasm`
from `make wasm` on a Mac grew from 672,109 to 1,440,143 bytes raw (+768,034), from
247,871 to 553,456 with gzip -9 (+305,585) and from 196,291 to 418,560 with brotli -q 11
(+222,269). The plan's limit of about 600 KB raw was exceeded; the compressed growth,
which is what a browser downloads, is within the 260 to 350 KB estimated above, and the
maintainer accepted it on 2026-10-10. S1's 550 KB raw was a bare crate built with
`opt-level = "s"`, LTO and one codegen unit; the workspace builds the wasm with cargo's
default release profile (opt-level 3, no LTO), and the build links more than S1 did (the
webpki chain check the roots policy needs, the three verifiers, the frame reader). Which
of those accounts for how much is measured below.

**Where the bytes went (2026-10-16).** Measured with `tools/wasm_size.py` on bundles of
the tree before the switch and of the merged change, finished by hand as wasm-pack finishes them but with the name
section kept (the tool's docstring says how), on a Mac. Code grew from 600,633 to
1,306,389 bytes (+705,756) and the data section from 63,035 to 127,610 (+64,575),
together +770,331, the shipped +768,034 within wasm-bindgen's few kilobytes of drift.
By crate, code bytes: rustls 260,688; ring 151,221 (88,237 Rust and 62,984 C: P-256 and
P-384 field arithmetic, ed25519, the bitsliced AES, X25519, the signature algorithms the
verifiers accept); webpki 60,612 (12,396 of it the CRL parser, which nothing feeds a CRL
but which the verifier links); `core` and `alloc` +87,776 (instantiations the TLS crates
ask for: formatting, `Vec`, sorting); `remo_wasm` +75,845 (`Tunnel::feed` 45,493,
`start_tls` 27,308); `remo_tls` 19,890; ML-KEM (`ml_kem`, `module_lattice`,
`hybrid_array`, `keccak`) 21,909; `rustls_pki_types`, `untrusted` and `remo_spki`
18,059. `remo_core` itself is 1,489 bytes smaller. Nothing is there by accident: the
record layer and handshake are rustls's, the chain check webpki's, the signatures ring's.

What a release profile would take off, each variant built in a scratch target directory
from the same tree, finished with wasm-pack's `wasm-opt -O`, then `gzip -9` and
`brotli -q 11` (`wasm-opt -Oz` instead takes 1 to 2% more off raw and nothing off
compressed):

| profile | raw | gzip | brotli |
|---|---|---|---|
| release as the workspace has it (opt-level 3) | 1,446,279 | 555,785 | 420,182 |
| opt-level s | 1,164,329 | 473,229 | 370,891 |
| opt-level z | 1,083,944 | 449,354 | 357,577 |
| opt-level 3, fat LTO, one codegen unit | 1,297,526 | 517,946 | 397,099 |
| opt-level s, fat LTO, one codegen unit | 1,084,893 | 456,811 | 360,963 |
| opt-level z, fat LTO, one codegen unit | 1,004,086 | 429,103 | 345,132 |
| the TLS crates at s, the rest at 3 | 1,273,528 | 504,359 | 390,211 |
| the TLS crates at z, the rest at 3 | 1,233,387 | 490,882 | 383,454 |

(The TLS crates: rustls, ring, webpki, rustls-pki-types, untrusted, ml-kem,
module-lattice, hybrid-array, remo-tls, remo-spki, as `[profile.<name>.package.*]`
overrides.) So a blanket size level with LTO takes 18% off brotli and would slow core's
parsers and ZGFX with the TLS; a size level on the TLS crates alone, through a named
profile that `wasm-pack build --profile` selects and the native binaries never see,
takes 7 to 9% off brotli (30 to 37 KB) and costs only the handshake and the decrypt,
which S3 put at 10 to 20% for `s`: about 330 MB/s instead of 400 against a session's
2.5 MB/s. **Not adopted (2026-10-16):** the compressed size is what a browser downloads
and was accepted on 2026-10-10; and either change is a performance change, which the
tree's rule measures with criterion natively, where a wasm32-only profile is invisible.
If a size profile is wanted later, the rule for benchmarking the wasm itself (a timing
in the browser suite, say) goes into CLAUDE.md first, then the benchmark, then the
profile, in that order of commits.

## Step 0: spikes, as planned

These were measurements only, with nothing committed. The findings are above; the plan
as it stood is kept here so the fallbacks stay on record.

- **S1. ring under wasm-pack.**
  - Build rustls with ring and the `ml-kem` crate for `wasm32-unknown-unknown` through
    wasm-pack: on testhost with Fedora's clang 23, and on a Mac with Homebrew's llvm,
    installed with the maintainer's go-ahead.
  - Record the build steps the Makefile needs.
  - **If it cannot be made to build on both:** fall back to alternative A below. The
    hybrid group carries over unchanged.
- **S2. The real GNOME Remote Desktop.**
  - Run the hybrid group and the ring configuration natively against GNOME Remote Desktop on testhost: the
    X.224 exchange first, then the handshake.
  - Then run them once in a browser, through a proxy hacked into a pipe.
  - Record the group GNOME Remote Desktop picks, whether it sends a HelloRetryRequest, and the suite and
    version.
  - **If GNOME Remote Desktop refuses the hybrid:** fix the group. Interop with aws-lc-rs should already
    have caught a layout error.
- **S3. The numbers.**
  - Speed: ring's AES-GCM against ChaCha20-Poly1305, decrypting records in Chrome,
    Safari and Firefox. This decides the suite order (above).
  - Size: how much the wasm grows, raw, gzip and brotli. If it is far past the research
    estimate of 260 to 350 KB compressed, look at `opt-level` and wasm-opt before going
    on.
  - The roots frame's size from testhost's and a Mac's system bundles.
  - Login time on the LAN, before and after, read from the page's timestamps.

## Tests

All are written before the code they cover.

- **Frame:**
  - byte fixtures for each kind;
  - the reader's refusals, one per rule;
  - the two proptests.
- **web::Client, natively, over in-memory pipes against rustls fixture servers on
  aws-lc-rs:**
  - every suite and version;
  - every group, the hybrid in both directions;
  - a server that forces a HelloRetryRequest;
  - the shared behaviour tests;
  - `peer_spki()` equal to `remo_spki`'s reading of the fixture certificate;
  - close_notify.
- **Transport:** the pieces that need no browser are native unit tests:
  - the first-message routing;
  - a `recv_exact` dropped mid-wait and called again loses no byte;
  - one PDU becomes one message, and a 65,535-byte PDU fits `MAX_WS_MESSAGE`.

  The rest go in the browser suite, run with `wasm-pack test --firefox`.
- **Proxy:**
  - the frame comes first, for each flag;
  - a client that never reads the frame is ended at the idle timeout;
  - bytes are then relayed unchanged both ways, once the first bytes each way have RDP's
    shape;
  - a browser whose first message is not a TPKT header is refused `1008 unexpected
    message`, and a target whose first byte is not `0x03` (an HTTP reply, an SSH banner)
    `1011 target is not RDP`, and nothing of either crosses;
  - the new message bound;
  - `--handshake-timeout` is refused as an unknown flag;
  - the existing Origin, slot, allowlist, limit and logging tests are unchanged.
  - `proxy_logging.rs` still finds no relayed marker in the log.
- **Live:** `docs/test-server.md`'s loop against GNOME Remote Desktop on testhost:
  - a login;
  - the handover redirect;
  - a clipboard round trip;
  - a wrong pin, whose refusal shows GNOME Remote Desktop's pin in the page;
  - the insecure warning.

  `make check` passes on testhost and on a Mac.

## Order of work

One logical change per commit, on a branch from master.

1. Step 0, findings into this document (done 2026-10-09).
2. CLAUDE.md's rules (above).
3. Split `remo-tls` into the base and `native`, with no change in behaviour.
4. The frame's writer and reader.
5. `web`: the ring configuration, the hybrid group, `web::Client`, and the shared
   behaviour tests. Nothing uses it yet.
6. **The switch, in one commit:** the proxy sends the frame and pipes, and the wasm does
   the TLS. The proxy's X.224 relay, its TLS client, the control frame and
   `--handshake-timeout` go. Master never has a page and a proxy that disagree.
7. Docs.
8. The review, with findings in `docs/audit/` and fixes in their own commits.
9. The live check.

After that: the deploy to testhost, with the owner's go-ahead, and the
deployment's note on where a new pin shows.

## Alternatives

- **A. Our own provider on RustCrypto crates:** `aes-gcm`, `chacha20poly1305`,
  `x25519-dalek`, `ml-kem`, `rsa`, `p256`, `p384`, `hmac` and `sha2`.
  - For: pure Rust, so no toolchain change, and one crypto family that core already
    uses.
  - Against: we would write and own the record protection for six suites over two
    versions, the key exchanges and the signature checks.
  - It is the fallback if S1 fails.
- **B. rustls-rustcrypto with our hybrid group.**
  - For: the least code of ours.
  - Against: its only release is 0.0.2-alpha (2024-04). It says not to use it in
    production and carries eight `cargo audit` advisories. Its unreleased master is
    unreviewed, and the ML-KEM pull request there is unmerged.
  - Rejected.
- **Keeping proxy-terminated TLS as a second mode,** per connection or per proxy.
  Rejected by D1: two paths to test and keep in step, and the proxy keeps a TLS client
  it no longer needs.
- **A pin saved in the page.** Trust on first use, or set by hand, per saved connection.
  Rejected by D2. It needs UI and an accept in every new browser. It only adds
  protection against a middlebox that tampers with the WebSocket but not the page,
  which is an odd attacker.
- **The browser offering X25519 alone.** Rejected by D3.
- **Webpki-roots built into the wasm, or no default policy.** Rejected by D4. The first
  grows the bundle and differs from the proxy's roots. The second breaks today's
  flag-less default and `make serve`.

IronRDP's web client was read, and is not an alternative: its gateway terminates the
server's TLS (RDCleanPath), the model this design replaces.

## Research behind the decisions (2026-10-09)

Measured on a Mac: rustc 1.98.1, node 26.5 (V8), OpenSSL 3.6.4.

- **rustls in WebAssembly in the browser.** rustls 0.23.45 with `std` builds for
  `wasm32-unknown-unknown`. It needs rustls-pki-types' `web` feature: without it,
  `UnixTime::now` does not compile.
- **Handshakes against a stand-in for GNOME Remote Desktop.** In V8, rustls on a pure-Rust provider with
  an `ml-kem` plus `x25519-dalek` hybrid completed handshakes against `openssl s_server`
  with Fedora's DEFAULT groups and suites:
  - X25519 alone: no retry.
  - X25519MLKEM768 first: no retry.
  - X25519 first with the hybrid second: a HelloRetryRequest, then the hybrid.
  - ChaCha20 first: chosen.

  Each took 11 to 13 ms on loopback.
- **GNOME Remote Desktop's TLS settings.** FreeRDP's `tls.c` sets no TLS 1.3 suites and no
  `SSL_OP_CIPHER_SERVER_PREFERENCE`, so OpenSSL follows the client's suite order. That
  was read in source, and confirmed only against the stand-in.
- **Providers.**
  - aws-lc-rs lists only `wasm32-unknown-emscripten` among WebAssembly targets.
  - ring 0.17.14 tests `wasm32-unknown-unknown` in headless Chrome in its CI. Apple's
    clang 21 cannot target wasm32. testhost's Fedora clang 23.1.2 lists `wasm32`.
- **AEAD speed in V8 (RustCrypto, not ring).** Decrypting 16 KiB records:
  - ChaCha20-Poly1305: about 350 MB/s.
  - AES-GCM: 60 to 130 MB/s.

  A 20 Mbit/s session is 2.5 MB/s. ring is S3's to measure.
- **Size.** rustls plus a pure-Rust provider added about 1.1 MB raw, 260 to 350 KB
  compressed, to a minimal wasm-bindgen crate.
