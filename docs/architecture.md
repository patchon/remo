# remo architecture

What the pieces are, how a session's bytes move through them, and why the
shape is what it is. Read this before changing anything; `readme.md` says
what remo does and how to deploy it, `docs/development.md` has the commands,
and `CLAUDE.md` has the working rules this document explains the reasons for.

## The shape

RDP access from the browser: one protocol library, the browser client built
on it, and the proxy that relays it to the server. Seven crates in the
workspace (`Cargo.toml`, `[workspace] members`):

| crate | what it is |
|---|---|
| `remo-core` | the RDP protocol engine. No I/O, no codec, no rendering. Compiles for native and for `wasm32-unknown-unknown`. |
| `remo-wasm` | the browser frontend, a `cdylib` + `rlib` loaded by `static/index.html`. |
| `remo-proxy` | axum web server that serves the page, sends the browser the certificate policy its flags make, and relays the WebSocket to an RDP server over TCP after its checks, carrying the browser's TLS records unread. |
| `remo-log` | the shared `env_logger` setup for the proxy, which the live checks install too. |
| `remo-spki` | the one checked X.509 `subjectPublicKey` walk. No `[dependencies]` table at all. |
| `remo-tls` | the one check of the RDP server's certificate, for every client: a base every target builds (the policy and its frame, which is all the proxy takes), `native` (rustls on aws-lc-rs, the live checks' handshake) and `web` (rustls on ring, the browser's `web::Client`). |
| `remo-live` | the checks against a real server (`make live_login`, `make live_clipboard`): `NativeTransport`, a TCP/TLS transport through `remo-tls`'s `native`, and `LiveConfig`, the `RDP_*` variables. A test harness, not a client; it decodes no video. |

```mermaid
flowchart LR
    subgraph browser [Browser]
        page["static/index.html + input.mjs + store.mjs<br/>canvas, WebCodecs VideoDecoder"]
        wasm["remo-wasm<br/>WsTransport, RdpController, session::run"]
        page <--> wasm
    end
    subgraph proxy [remo-proxy]
        ws["/ws handler: Origin, allowlist, limits,<br/>policy frame, RDP's shape, then a pipe"]
    end
    core["remo-core<br/>RdpSession&lt;T: Transport&gt;<br/>X.224, TLS, NLA/CredSSP, MCS/GCC, licensing,<br/>caps, rdpsnd, cliprdr, drdynvc, rdpgfx, zgfx, rle"]
    spki["remo-spki"]
    tlsc["remo-tls<br/>ServerTls, the policy frame;<br/>native on aws-lc-rs, web on ring"]
    logc["remo-log"]
    wasm --- core
    core --> spki
    wasm -- "web::Client" --> tlsc
    proxy -- "policy frame" --> tlsc
    tlsc --> spki
    proxy -.-> logc
    wasm -- "WebSocket /ws?target=host:port<br/>X.224, then the browser's TLS records" --> ws
    ws -- "TCP" --> server[(RDP server)]
```

`remo-live` is left out of the picture: it is a test harness that drives
core over `remo-tls`'s `native` handshake straight to a server, as the
browser's session would, and ships nowhere.

## The core

Everything runs through `RdpSession<T: Transport>` (`remo-core/src/client/`).

`Transport` (`protocol/mod.rs`) is four methods: `send`, `recv_exact`,
`close`, `start_tls`. That is the entire I/O surface of the library. It has
two implementations — `WsTransport`, the browser's, over a `WebSocket`, with
the server's TLS run inside it by `remo-tls`'s `web::Client` through a
`Tunnel`, and `NativeTransport`, the live checks', over `tokio` + `rustls`,
through `remo-tls`'s `native` handshake — and everything above it is shared.
`start_tls` returns the subjectPublicKey of the certificate the server
presented in that transport's own handshake, which is the key CredSSP binds
the login to (MS-CSSP 3.1.5).

The trait carries a cancellation contract that is easy to break by accident.
`recv_event` sends frame acknowledgements, the activation reply and DVC
responses from inside a future that the browser races against its input
queue and drops whenever input wins. So `send` must commit its bytes before
its first await and return without parking, and `recv_exact` must keep
partially read bytes across a drop. `WsTransport` gets this from
`WebSocket.send` being synchronous, encryption included, and from a read
whose one await is for the next encrypted chunk, which it feeds whole to the
TLS client before anything else can run (`tls_io.rs`); `NativeTransport`
keeps a write buffer for it. If a future that was dropped mid-send could lose bytes, the session
would desynchronise at the next PDU boundary.

### The connection sequence

`RdpSession::login(transport, &LoginOptions)` (`client/login.rs`) runs
X.224 → TLS → NLA/CredSSP → MCS/GCC → licensing → capability exchange →
activation, and returns a session that `recv_event` can read from. It ends by
consuming the server's Font Map PDU (MS-RDPBCGR 2.2.1.22) and asking the
server to start sending display updates (Suppress Output, 2.2.11.3.1).
`login_with_deadline` is the same thing raced against a caller-supplied
future, because core sets no timer of its own: the timer is a `setTimeout`
wrapped in a future in the browser, and tokio's in the live checks.

### The read loop

`recv_event()` returns one `RdpEvent` per call and demultiplexes everything
inbound.

```mermaid
flowchart TD
    rx["Transport::recv_exact<br/>TPKT / fast-path framing"] --> fp{"fast-path update?"}
    fp -- yes --> fpu["parse_fastpath_updates<br/>bitmap RLE, pointer"]
    fpu --> evB["RdpEvent::Bitmap / Pointer"]
    fp -- no --> mcs["MCS Send Data Indication<br/>channel id"]
    mcs -- "rdpsnd" --> snd["RdpsndHandler<br/>fragment reassembly"]
    snd --> evA["RdpEvent::Audio / AudioAgreed"]
    mcs -- "cliprdr" --> clip["Reassembly, 1 MiB text cap<br/>CliprdrHandler: fetch CF_UNICODETEXT on copy intent,<br/>clean-up by ClipboardControls, echo rule"]
    clip --> evC["RdpEvent::Clipboard"]
    clip -. "OK, Format Data Request / Response,<br/>through the chunker" .-> tx["Transport::send"]
    mcs -- "drdynvc" --> dvc["DrdynvcHandler<br/>DVC create/data/close"]
    dvc -- "rdpgfx DVC" --> gfx["RdpgfxHandler<br/>ZGFX decompress, PDU dispatch,<br/>surfaces, cache, AVC420/444"]
    gfx --> evG["RdpEvent::Bitmap / H264Nal / Resize"]
    gfx -. "frame ack via pending_acks" .-> tx["Transport::send"]
    dvc -- "audio DVC" --> dsnd["RdpsndHandler<br/>AUDIO_PLAYBACK_DVC, AUDIO_PLAYBACK_LOSSY_DVC"]
    dsnd --> evA
    mcs -- "I/O channel" --> io["deactivate-all, server redirection,<br/>auto-detect, licensing"]
    io --> evR["RdpEvent::Deactivated / Ready / Redirect"]
```

Three details worth knowing before you touch it:

- Pending frame acknowledgements are queued in `pending_acks` and flushed on
  the next call. A frontend that cancels `recv_event()` on a timeout would
  otherwise swallow an ack, and the server stops sending frames.
- A deactivation-reactivation sequence (MS-RDPBCGR 1.3.1.3) re-runs
  activation inside `recv_event` on a session that was already up, which is
  why `login.rs` owns `send_activation`/`wait_for_fontmap` and the read loop
  calls back into them.
- The clipboard's handler (`protocol/cliprdr`, MS-RDPECLIP) is ticked at the
  start of every call, before a message is read, by the clock the frontend
  lends (`LoginOptions::clock`): core sets no timer, so that is where a
  request the server never answered is abandoned. It is named at login only
  when `LoginOptions::clipboard` is set, and its rules, from spikes against
  gnome-remote-desktop, are `docs/design/2026-09-28-clipboard.md`.

Input goes the other way through `send_key_down/up`, `send_key_tap` (a press
and its release in one PDU), `send_unicode_tap` (a character, pressed and
released in one PDU too), `send_mouse_move`,
`send_mouse_button`, `send_mouse_wheel`, `send_mouse_hwheel` and `send_sync`.
A key release takes the same flags as the press: `KBDFLAGS_EXTENDED` for
arrows, right Ctrl/Alt, Insert..PgDn, keypad Enter and the Windows key. A
release without them is a different key as far as the server is concerned.
A key or button event sent is also what the clipboard counts as the user's
copy intent. The clipboard's text goes out through `share_clipboard_text`,
and `set_clipboard_direction` and `set_clipboard_controls` change its two
filters mid-session.

## Design decisions

### The core has no I/O, no codec and no rendering dependency

`remo-core` names no socket, no thread, no runtime, no decoder and no
window system. Its `[dependencies]` table has thirteen entries, and not one
of them is a transport, a codec or a renderer: `async-trait`, `thiserror`,
`log`, `getrandom`, `web-time`, `zeroize`, `remo-spki`, and the six
RustCrypto crates the NLA code actually calls (`md4`, `md-5`, `sha2`,
`hmac`, `rc4`, `subtle`). `js-sys` is added on wasm32 only, and only because
`getrandom`'s `wasm_js` feature and `web-time` have already put it in that
target's graph. That list is exact by construction —
`remo-core/tests/nla_dependencies.rs` fails the build if a declared
dependency is never named by the sources, which is how the speculative
crypto shelf (`aes`, `des`, `rsa`, `sha1`, `cipher`, `rand`) that no line
referenced came out.

What that buys is that the protocol code can be tested natively, against
core's scripted peer and against a real server through `remo-live`, and
still be exactly the code the browser runs. There is one X.224 parser, one
NTLM implementation, one ZGFX decompressor, one RDPGFX surface cache. It
also buys the 32-bit target: `make check_wasm` builds core and the browser
crate for `wasm32-unknown-unknown`, and that target is not a formality. The
2026-09 audit rated three bounds checks in `rdpgfx` safe, having read them on
a 64-bit host; on wasm32 `usize` is 32 bits, `offset + pdu_len` with a
`0xFFFFFFFF` length wrapped, passed the check and panicked in the slice.
Anything that adds a `usize` to a wire-derived length has to be
reasoned about at 32 bits.

The cost is that core decodes no video. RDPGFX hands each H.264 access unit
on raw as `RdpEvent::H264Nal`, naming its surface, because with several
monitors each surface has a stream of its own; the browser feeds each
surface's to a `VideoDecoder` of its own, and the live harness decodes none.
That is the deal: the alternative is a codec in the dependency graph of a
crate that has to compile to wasm32.

### Everything is single-threaded and `?Send`

Every async trait in core is `#[async_trait(?Send)]`. There is no work
queue, no `Arc<Mutex<…>>` around session state and no way to move a session
between threads.

The reason is wasm32, which has no threads in the build we ship: the browser
drives the session from `wasm_bindgen_futures::spawn_local` on the page's
event loop. Requiring `Send` would make the core uncompilable there, and the
core existing in one copy is the whole point of the previous section. Do not
add `Send` bounds.

The cost is that a session cannot be handed to a thread pool: a native
caller drives it on one thread, as the live checks do. The browser has one
thread and cannot have another, so `remo-wasm::session::run` is written
against a `SessionHost` trait rather than against `WsTransport` and the nine
`js_sys::Function`s the page passes. `BrowserHost` is what `connect` supplies;
a recording host plus the scripted peer in `remo_core::testing` is what the
tests supply, which is the only way to run a loop whose first statement is a
login.

### Why the browser needs a proxy, and what it is therefore trusted with

A browser cannot open a TCP socket. The only byte stream to an arbitrary host
it will give a page is a WebSocket, which is HTTP-framed and needs a server on
the other end that speaks it. So `remo-proxy` exists to be that server.

What it is no longer, since 2026-10-10, is a party to the
session (`docs/design/2026-10-09-browser-tls.md`, D1). RDP negotiates its
transport security in the X.224 exchange, and the browser now runs that
exchange and the TLS handshake with the RDP server itself, over the
WebSocket: `WsTransport` drives `remo-tls`'s `web::Client` and hands
CredSSP the key of the certificate its own handshake was shown. Until then
the proxy forwarded the Connection Request, did the server's TLS itself and
handed the browser the server's key in a control record of its own framing,
so it held the session keys and read the session in clear: the CredSSP
exchange, the Client Info PDU with the password, every keystroke and the
clipboard. So could anything that terminated the outer HTTPS between the
browser and the proxy, a TLS-inspecting middlebox included, and that is the
reason it changed. Now none of them can read a session, and none can complete
a login by terminating the inner TLS, since CredSSP binds the login to the
key in the certificate the browser's own handshake was shown.

What the proxy is still trusted with is three things:

- **the policy.** `--server-pin`, `--server-ca` and `--insecure-server-tls`
  stay proxy flags. The proxy's first WebSocket message is the policy frame
  they make (`rrpf`, version 1: the host it dialed, then the pins, the trust
  anchors of the system roots plus every `--server-ca`, or "insecure"), and
  the browser enforces it inside its own handshake, with `remo-tls`'s one
  check (below). The frame has one writer and one reader, both
  in `remo-tls`'s base. This adds no trust (D2): the proxy already serves
  the code that does the checking, and the page needs no settings of its own.
  It does mean the proxy can no longer enforce verification itself; the
  browser does;
- **the shape check.** Past the frame the proxy relays bytes it cannot read,
  which would make an allowlist rule a tunnel to every service it reaches. So
  it opens the pipe only for RDP's shape (decided 2026-10-10): the browser's first
  message must start `03 00`, a TPKT header (RFC 1006 section 6), the
  target's first byte must be `0x03`, and a second browser message before the
  target's first byte has passed is refused. Two byte comparisons before TLS,
  on bytes the path already shows. What it leaves is any service that acts
  on what it is sent, whatever it answers, since the browser's first message
  crosses before the target's answer is looked at (an inline Redis or
  memcached runs the lines after the `03 00`), and every service that speaks
  TPKT itself (ISO-TSAP and S7comm on 102, H.323 on 1720), so an allowlist
  rule names port 3389 where it can, and the proxy warns at startup for each
  one that does not;
- **the page it serves**, since that is the code that does the checking. An
  active middlebox on the path that rewrites what it delivers can serve code
  that hands it everything; this protects against reading and logging, not
  against that.

What the proxy, and the path to it, still see: the X.224 exchange, which
comes before TLS and carries the Connection Request's `Cookie:
mstshash=<user>` (MS-RDPBCGR 2.2.1.1), the name the person typed, or after a
redirect the routing token, and with none the redirect's generated user,
half of grd's one-time credential; the target in
`?target=`; and the size and timing of every message. Core refuses a server
that selects no TLS (SEC-01), so nothing after that exchange crosses in
clear.

It is still the operator's own component, and it must enforce, by itself:

- a target allowlist, default deny, checked *after* DNS resolution and
  against every address the name resolves to, with the connection made to the
  checked address rather than to the name again;
- RDP's shape on the first bytes each way, before it relays anything
  (above);
- a loopback bind by default, because anything that reaches the listen port
  skips the auth gateway the proxy is designed to sit behind;
- an `Origin` check, since WebSockets are not covered by the same-origin
  policy and any page the user visits could otherwise open `/ws` with
  whatever authenticates them to that gateway;
- connection, session, size and idle limits, the idle one on every step from
  the dial on, the policy frame's build and send and both closes included; a
  browser message is one
  PDU's TLS records, at most `remo_tls::MAX_RELAY_MESSAGE`, 65,715 bytes;
- and `X-Forwarded-*` trusted only from a configured source, and only for the
  log line — the allowlist, the origin check and the session ceilings all
  work from the socket's own peer.

`remo-proxy/readme.md` documents each of these as flags. The browser-facing
HTTPS listener (`--tls-cert`/`--tls-key`) is the proxy's one TLS, a separate
thing from the browser's TLS to the server, which crosses the proxy as
records. `axum::serve` cannot drive a TLS stream, so the proxy has its
own `accept_loop`: it takes a connection permit *before* accepting (so
connections past the ceiling wait in the kernel backlog, costing this process
neither a descriptor nor a task), sets `TCP_NODELAY`, turns the socket into
whatever hyper will speak over — the socket itself for HTTP, the handshake's
result for HTTPS — and serves it with the router as a tower service through
`into_make_service_with_connect_info`, so `ConnectInfo` and WebSocket upgrades
keep working.

It serves HTTP/1.1 with hyper's h1 builder and not `hyper-util`'s auto
builder, deliberately. The WebSocket upgrade this proxy exists for is an
HTTP/1.1 mechanism (RFC 6455 4.1) and the HTTPS listener negotiates no ALPN,
so h2 was only ever reachable by prior knowledge — and the auto builder reads
up to the 24 bytes of the HTTP/2 preface itself before handing the socket to
h1, while hyper arms `header_read_timeout` only once h1 has the socket. A
client that wrote one byte of the preface and stopped was therefore under no
deadline at all.

One more constraint follows from the browser rather than from us: the page
refuses to connect off a secure origin. `wsUrlFor` in `static/input.mjs`
returns `wss://` for an `https:` page, `ws://` for a loopback `http:` page,
and `null` for anything else. The password and every keystroke are inside
the browser's own TLS to the server now, but plain `http://` on a routable
address would bring the page and its WASM, the code that does that checking,
over a hop anything on the path can rewrite, and `VideoDecoder` is not
exposed there either.

### The certificate walker is its own crate

`remo-spki` is about sixty lines of DER walking, and it is a crate.

It started as two copies, one of them in `remo-proxy`, and they had
drifted: one accepted a nine-octet length that only fits a
`usize` because it is zero-padded and the other refused it, and they
disagreed about a certificate whose `tbsCertificate` length is understated.
For a parser of bytes a hostile target chose, that disagreement *is* the
defect (SEC-11).

The obvious home was `remo-core`, and the fix started there. It could not
end there: `remo-proxy` is the network-facing component, and making it
depend on `remo-core` would pull a dozen crates including the whole crypto
graph into the relay so it could walk some DER. So the walk went into a crate
with no dependencies at all — `proptest` is a dev-dependency, so nothing that
ships links anything. `remo-core` re-exports it as `protocol::spki`,
`remo-tls` depends on it directly (the pin rule, and the key
`web::Client::peer_spki` hands the browser), and `remo-live`'s transport
reaches it through core. The proxy reads no key since 2026-10-10, when the browser took
the server's TLS over, and no longer depends on it; it still builds it,
through `remo-tls`'s base, which is why the crate's having no
dependencies still matters. A guard test, `remo-spki/tests/one_walker.rs`,
reads the sources of every other crate of the workspace and fails the build
if the walk is ever defined outside `remo-spki` again; it read the proxy's
alone, from `mod one_walker` in `remo-proxy/src/tests.rs`, until it moved
(PX-26), though the crates that read keys are the others.

The trade-off is one more crate, which a first release would have to
publish before `remo-core` and `remo-tls`, as `remo-log` before
the proxy (nothing is published yet; CLAUDE.md, Releases).

### The server check is its own crate too

`remo-tls` holds the one check of the RDP server's certificate, for
every client: `ServerTls` and its three policies (the system roots plus
`--server-ca`, `--server-pin`, `--insecure-server-tls`), the rustls verifiers
behind them, the system roots, the policy frame's one writer and one reader,
and the two clients that apply them. Its base builds for every target,
wasm32 included, and is all the proxy takes: the policy and the frame, with
no verifier and no handshake. The `native` feature is the tokio handshake on
aws-lc-rs that `remo-live`'s `NativeTransport` dials with. The `web` feature is
`web::Client`, rustls on ring with no I/O of its own, which the browser runs
through its `Tunnel` by the proxy's policy since 2026-10-10; until then the
browser did not use the crate at all, since the proxy made the handshake for
it.

It exists for the reason `remo-spki` does: two copies of the check had
already parted. The proxy dialled with native-tls and checked a pin after the
handshake, where the other copy, on rustls, checked it inside. The proxy's CA
refusal could not name the server's pin (TLS-02). The other copy's
`--insecure-server-tls` checked no handshake signature, which left CredSSP's
binding to the certificate's key worth nothing against a man-in-the-middle
that showed the real server's certificate (TLS-01,
`docs/audit/2026-09-30-server-tls.md`). And native-tls is Security.framework
on a Mac, so the proxy's tests there ran a TLS stack nobody deploys the proxy
on (`docs/audit/2026-09-23-proxy-on-macos.md`). So the rustls check moved
into a crate of its own, and the proxy moved onto it
(`docs/design/2026-09-30-proxy-tls.md`). When the browser took the server's
TLS over (`docs/design/2026-10-09-browser-tls.md`), the proxy's handshake
left the crate and the browser's came into it. `native` is the live checks'
handshake, and the crate's behaviour tests (`chain`, `impostors`,
`refusals`, `server_name`, `insecure`, `signature_schemes`) run against both
of its clients, `native` and `web`, over the same fixture servers. A refusal
reads the same in both. A pin's refusal names the key it refused, and the CA
check's names the server's pin to use (`the server's key is sha256//…`) where
a pin could take the server, as `a_pin_could_take` in `verify.rs` judges it,
and gives webpki's words alone otherwise. The page says under the card that the certificate
is not trusted, and the refusal's own words, any pin among them, are the
last line of its Logs, which the Details button there opens.

It is two TLS providers, and ring in one place. aws-lc-rs is every native TLS:
`native`, so the live checks, the proxy's HTTPS listener through the
proxy's own entries, and the binaries' test clients. aws-lc-rs
and not ring there, because gnome-remote-desktop negotiates the post-quantum
X25519MLKEM768 and prefers it, which ring cannot offer on its own.
ring is `web`'s alone,
because aws-lc-rs cannot build for `wasm32-unknown-unknown` (D5 of the
browser design), and `web` carries its own X25519MLKEM768 group
(`web/hybrid.rs`: ML-KEM-768 from `ml-kem`, X25519 from rustls's ring
group), the one piece of cryptographic code this tree owns. So the browser's
ClientHello offers `native`'s groups: the hybrid first with a key share, X25519
with a key share, then secp256r1 and secp384r1. Its suites put
ChaCha20-Poly1305 first, where `native` (aws-lc-rs's order) puts AES-256-GCM first, because under ring on wasm32, whose AES has no
hardware path, it decrypts five to seven times faster than AES-GCM in every
browser engine measured, and grd follows the client's order (S3 and S2 of
the browser design). Every manifest that names rustls or tokio-rustls does so
with the default features off, since rustls's defaults turn aws-lc-rs on, and
each client names its provider rather than using rustls's process default,
since `cargo test --workspace` builds both on the host. The crate never
depends on core, which stays free of I/O and wasm32-clean, and its public
API names no rustls type, `web::Client`'s included, because the proxy's
public API carries its `ServerTls`: a later change of stack is this crate's
alone.

### The redirect budget, and its reset rule

`RdpEvent::Redirect` is a Server Redirection PDU (MS-RDPBCGR 2.2.13.1) — what
gnome-remote-desktop sends for the system-to-user session handover. The
session is finished: the frontend drops it, opens a new transport to
`redirect.target_host()` (or to the same host when that is `None`, because a
routing token routes the reconnect) and calls `login` again with
`options.follow(&redirect)`.

A server can redirect for ever, so there is a cap: `RedirectBudget`, three
consecutive redirections by default. The subtle part is what "consecutive"
means, and it was got wrong once with a security consequence worth recording.

The audit finding asked for the count to be cleared when a session succeeds,
and named `RdpEvent::Ready` as the signal. That shipped, and it made the cap
unreachable. `login` queues `Ready` at the end of *every* successful
connection sequence, including every redirected reconnect, and `recv_event`
drains pending events before it reads the socket — so `Ready` is the first
event of every session, the budget went back to zero before it could be spent,
and a server that redirects straight back kept a client reconnecting for ever.
That is the exact loop the cap exists to stop, and it was reintroduced in the
browser.

The rule now: **a signal that fires on every attempt cannot mark a successful
attempt.** A run of redirections has to end where a session was *used*, and
what the read loop can observe of that is whether the server sent any of the
desktop. `RdpEvent::is_session_output` states it — a non-empty bitmap, frame,
NAL or audio payload, a resize or a pointer shape; and not `Ready`,
`Deactivated` or `Redirect`, not the clipboard's news, not an audio format
agreed (`AudioAgreed`, a channel set up, which a server can do without
serving a desktop: only the sound itself counts), and not an empty update,
since an empty update is a PDU a server can send without running a session
at all.
`RedirectBudget::observe` is the only thing that clears the count, and
`RedirectBudget::reset` was deleted so no caller can drift from the
definition again.

The tests that hold it are as much of the fix as the code.
`a_server_that_redirects_straight_back_runs_out_of_budget`
(`remo-core/tests/core_client_login.rs`) drives repeated real logins, each
answered with a redirection, against the scripted peer, and requires the cap
to fire; the test of the same name in `remo-wasm/tests/session_loop.rs`
drives the browser's session loop through the reconnects a real redirect
produces, each leg a login against the scripted peer, rather than setting
the counter, and requires it to give up after exactly the cap. The test that existed before
the regression set the counter it was checking, which is why it stayed green
through it. A test that sets the state it asserts on does not test the
feature.

### Performance changes carry two numbers, and some were measured and rejected

The rule (`CLAUDE.md`) is that no performance change lands without a
before/after benchmark, with the benchmark committed first, against unchanged
code, in its own commit. `criterion` is a dev-dependency of every crate that
has benches, and a change's numbers are in its commit message.

The honest half of that record is what did not pay:

- `Tpkt::recv` still copies every received byte three times, exactly as the
  inventory describes. It measures 3.9 µs for the largest PDU the protocol
  allows, which is about 15.5 GiB/s; a 100 Mbit/s display stream spends under
  a tenth of a percent of one core there. Restructuring the path every PDU
  goes through to save that is not worth it.
- the proxy's server leg used native-tls/OpenSSL, and `relay/tls_stack_rustls`
  pushed the same 32 MiB stream in 38.1 ms against native-tls's 59.6 ms — a
  reproducible 1.56x in rustls's favour, measuring the stack alone. Not acted
  on in Phase B: swapping the TLS implementation is a dependency change, not
  a hot-loop change. It was swapped on 2026-10-01, for the certificate check,
  and end to end it did not pay: against one tokio-rustls server the relay
  took 65.6 to 65.7 ms on native-tls and 67.2 to 67.8 ms on rustls, 2 to 3
  per cent slower, in two back-to-back rounds on testhost. The server leg and both TLS benchmarks left the proxy
  on 2026-10-10, when the browser took the server's TLS over;
  `relay/server_to_browser_plain` measures what the relay does now.

## Guards that live as tests

Several rules in `CLAUDE.md` are enforced by tests rather than by review,
which is why they keep holding. They are worth knowing about before a change
trips one. CLAUDE.md's "One copy of each rule" table is the authority for which
rule each guards; this table adds what each refuses:

| test | what it refuses |
|---|---|
| `remo-core/tests/no_direct_output.rs` | `println!`/`eprintln!`/`dbg!` anywhere in core; libraries log through the facade |
| `remo-core/tests/nla_dependencies.rs` | a declared dependency of core that no source names |
| `remo-proxy/tests/no_unused_deps.rs` | the same for the proxy |
| `remo-spki/tests/one_walker.rs` | a second copy of the SPKI walk, or of the pin rule's time helpers, in the `src/` of any other crate of the workspace: core, `remo-tls`, the wasm, the proxy, `remo-log` and `remo-live` (PX-26: it was `mod one_walker` in the proxy, which reads no key at all since 2026-10-10) |
| `remo-proxy/src/tests.rs`, `mod one_verifier` | rustls's verifier trait, its `danger` module, a verifier installed or a rustls client configuration named anywhere in the proxy's `src/` but `tests.rs` (the relay dials no TLS, and its HTTPS listener's configuration is a server's); and a `src/` that names no `remo_tls::`, since the policy the relay sends has to be `remo-tls`'s |
| `remo-live/tests/live_one_verifier.rs` | a verifier implemented or installed, or a rustls client configuration built, in the live harness's `src/`; a `start_tls` in `transport.rs` that does not call `self.server_tls.connect(`, read outside its test module; and `rustls` or `tokio-rustls` anywhere in its manifest but the dev-dependencies, as `cargo metadata` reads it |
| `remo-wasm/tests/wasm_one_verifier.rs` | the proxy's stricter list in the wasm's `src/`; `ServerTls` or `policy_frame` there, or the frame's magic outside the router in `policy.rs`, a frame of the wasm's own; a `tunnel.rs` that does not call `web::Client::new`, and an `impl Transport for WsTransport` that does not call `tls_io::start_tls`, `tunnel.write` and `tls_io::read_exact`, each read outside test modules, comments and literals; a call of `Outbound::send_message` outside `send_raw`, or of the browser's `send_with_*` outside `WebSocket`'s `send_message`, a send past the open check and the meter; and `rustls` or `tokio-rustls` in any table of its manifest, dev-dependencies included, as `cargo metadata` reads it, so in every spelling cargo accepts |
| `remo-tls/tests/one_provider.rs` | a provider outside its one place, read from `cargo metadata` with each feature followed through the features it names: `native` turning on anything but aws-lc-rs, `web` anything but ring, the base's `rustls` entry any provider, `logging` or its default features, a `default` feature, rustls's `logging` turned on without `native`; another workspace member naming ring, any entry turning on a feature named `ring`, a `rustls` or `tokio-rustls` entry of any member with its defaults on, remo-wasm naming either crate; ring named in the sources outside `web.rs` and `web/`, aws-lc-rs outside `native.rs` and `testing.rs`, `ml-kem` outside `web/`; and the `testing` feature asked for from anything but a dev-dependency table |
| `remo-tls/tests/key_exchange.rs` | a ClientHello, from either client under any policy, whose groups are not X25519MLKEM768, X25519, secp256r1 and secp384r1 in that order with key shares for the first two, or that a server taking the hybrid alone, or X25519 alone, answers with a HelloRetryRequest |
| `remo-wasm/tests/wasm_one_annexb.rs` | a second H.264 Annex B NAL splitter in the browser crate; `remo_core::avc::annexb` is the one |
| `remo-wasm/tests/wasm_one_geometry.rs` | display geometry computed in the browser crate rather than through `remo_core::display` |
| `static/input.test.mjs`: `geometryCopies` and `RETIRED_GEOMETRY`, `connectGuard`, `wiringGuard`, `allScreensGuard`, `clipboardGuard` | in the page: a retired geometry helper back or a copy of core's rules; `connect` called other than through `connectAttempts`; a listed piece of the page's wiring (Two monitors, Use all screens) gone; a call that ends Use all screens' fullscreen; a `console.*` in the clipboard functions |
| `remo-log/tests/log_cap.rs`, `remo-proxy/tests/proxy_logging.rs` | a third-party library's record above `debug` reaching the proxy's log, whatever `RUST_LOG` says |
| `remo-wasm/tests/no_forgotten_closures.rs` | a JS handler not owned by the guard that detaches it |
| `remo-wasm/tests/web_sys_features.rs` | a `web-sys` feature the crate does not use |

`make check` is the gate: fmt, clippy over all targets with `-D warnings`,
`cargo doc` with `RUSTDOCFLAGS=-D warnings`, `cargo test --workspace`, the JS
tests and the two wasm32 builds. The doc build is in there because neither
clippy nor rustc resolves intra-doc links — one broken link survived most
of the 2026-09 campaign until someone ran `cargo doc` by hand. The
wasm32 build of the browser crate compiles ring's C, since `remo-tls`'s
`web` feature is in its graph, so it needs a clang that targets wasm32:
Fedora's does with no setting; Apple's cannot, so on a Mac the Makefile
points `CC_wasm32_unknown_unknown` at Homebrew's llvm when it is installed,
and `make preflight` says when it is missing.

## Where to read next

- `readme.md` — what remo supports, installing, configuring and deploying it.
- `docs/development.md` — building, testing, benchmarking, prerequisites.
- `remo-proxy/readme.md` — every relay flag and the rules behind it.
- `docs/audit/inventory.md` — the 2026-09 baseline audit: 65 findings, the
  severity rubric, the performance candidates and the coverage tables. Its
  `file:line` column predates the module splits, library extractions and new
  crates that followed it; read it as a record of what was found, not as a
  map.

