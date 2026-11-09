# remo audit inventory

Date: 2026-09-20. Baseline read-only audit of the whole workspace as it stood
that day, with the uncommitted rule changes of the same day. No source file was modified.

The area audits were run in parallel, each by its own auditor against the same severity
rubric, and merged here. The area files, not kept, held the full detail (spec tables, unsafe
ratings, copy counts, split proposal, per-area tool notes); this file is the index and the
plan.

| area | file | findings |
|---|---|---|
| core protocol parsers and hot paths | `core-protocol.md` (not kept) | 10 (CP-nn) |
| core NLA, CredSSP, crypto | `core-security.md` (not kept) | 18 (SEC-nn) |
| browser client (wasm + page) | `wasm-client.md` (not kept) | 17 (WASM-nn) |
| proxy | `proxy.md` (not kept) | 21 (PRX-nn) |
| rules adoption (earlier today) | [2026-09-20-rules-adoption.md](2026-09-20-rules-adoption.md) | 1 (RA-nn) |

67 findings were filed; after merging the two duplicates that two auditors found
independently there are **65 distinct findings: 2 critical, 16 high, 18 medium, 29 low**.

(Edited 2026-11-06, the maintainer's decision of that day: the desktop client, removed
from the workspace on 2026-10-18, is taken out of this file, with its area file, its
findings, its rows in every section and its share of every count, and so is the AVC
decode path in core that served it alone and went with it (CP-07, CP-11, CP-12 and
section 3's ranks 1 and 5). The other ids and ranks keep their numbers, so both have
gaps.)

What became of them was told in `2026-09-campaign.md` (not kept), the narrative
closing record of the fix campaign — what was fixed, what the work itself uncovered,
the one regression it introduced and caught, and the structural changes — with this
file as the detail behind it; section 2a below is its summary.

Severity rubric used by every auditor, and by the re-rating below:

- **critical**: remote code execution, credential or session-key disclosure, or a way for
  an unauthenticated party to reach the proxy relay despite the front auth proxy.
- **high**: an authenticated user reaching arbitrary hosts through the relay; remote crash
  or unbounded memory from one malformed PDU sent by the server; auth bypass; wrong crypto
  that weakens NLA; data corruption shown to the user.
- **medium**: crash needing unusual but reachable server behaviour; timing side channel;
  missing limit that needs a sustained hostile peer; measurable per-frame perf loss.
- **low**: cleanup, dead code, style, perf off the per-frame path.

Confidence: **confirmed** = traced end to end, **likely** = read but not every branch,
**suspected** = pattern match that needs a test. Threat model: the RDP server is a
semi-trusted peer (a hostile or compromised server is in scope), the proxy sits behind an
authenticating reverse proxy (see "Proxy deployment model" in `CLAUDE.md`), and
authenticated users are not trusted with the internal network.

### Headline

1. **The client can be downgraded to send the password in clear text** (SEC-01). It
   accepts a Connection Confirm that selects plain RDP or carries no negotiation
   response, skips TLS and CredSSP, and still sends the Client Info PDU with the password.
   Fix in core; it is the first item of phase 2.
2. **The proxy listens on every interface by default** (PRX-01), in the CLI default and in
   all three Makefile serve targets, which bypasses the front auth proxy.
3. **The client never authenticates the server anywhere**: the proxy's server leg checks
   no certificate (PRX-09) and the CredSSP server proof is received and discarded
   (SEC-02). NLA's SPKI binding is therefore decorative today.
4. **An authenticated user can open a raw TCP relay to any host and port** (PRX-02), with
   no Origin check so any web page can do it with the user's session (PRX-03).
5. **A hostile server can crash or exhaust the client with one PDU** in six places in the
   graphics path (CP-01..CP-06) and four in the login path (SEC-03, SEC-04, SEC-06,
   SEC-11). None of them needs more than a few bytes.

## 1. Architecture overview

`remo-core` is the protocol engine and has no I/O, no codec and no rendering dependency;
it compiles for wasm32 and native and is driven through `RdpSession<T: Transport>` in
`client/mod.rs`. The browser build (`remo-wasm`, a `cdylib` loaded by
`static/index.html`) embeds it. The browser cannot open TCP, so `remo-proxy` bridges
a WebSocket to the RDP server and performs the server-side TLS handshake on the browser's
behalf, handing the server's SPKI back in a control frame so NLA can bind to it.
`remo-log` is the proxy's `env_logger` setup.
`remo-spki` is the one checked X.509 `subjectPublicKey` walker, with no dependencies
of its own so that the network-facing proxy can share it without taking on core's crypto
graph; `remo-core` re-exports it as `protocol::spki` and `remo-proxy` depends on it
directly. The audit read a workspace without `remo-spki`: the crate is the shape
SEC-11's fix took, which is why it is in the diagram below but in none of
the findings' `file:line`. `remo-tls` (`docs/design/2026-09-30-proxy-tls.md`), which came later,
holds the one check of the RDP server's certificate, first on the proxy's server leg,
in place of the native-tls the diagram once showed there. It is rustls, on the ring
provider at first and on aws-lc-rs since 2026-09-30. It is in none of the findings
either.

**Correction (2026-10-10):** the proxy no longer performs the server-side TLS handshake on
the browser's behalf, and hands it no SPKI. Since the browser took the server's TLS
over (`docs/design/2026-10-09-browser-tls.md`), it runs the X.224 exchange and the TLS
handshake with the RDP server itself, over the WebSocket, with `remo-tls`'s
`web::Client` (rustls on ring), and the proxy sends it one policy frame, saying how to
verify the server as its flags set it, and then relays bytes it cannot read, once the
first bytes each way have RDP's shape. `remo-tls` is now a base every
target builds, which is all the proxy takes, plus `native` (aws-lc-rs) and `web`
(ring, the browser's). The proxy no longer depends on `remo-spki`.
So the diagram below shows the shape before that change in four places: the proxy's
`tls` node and its `TCP/TLS` edge (the proxy's edge to the server is plain TCP now), its
`uses` edge to `remo-spki`, the browser's missing edge to `remo-tls`, and the
`tlsc` node's label, "rustls on aws-lc-rs", which is the `native` feature alone now, the
browser's `web` being rustls on ring.
`docs/architecture.md` has the current one.

```mermaid
flowchart LR
    subgraph browser [Browser]
        page[static/index.html + input.mjs]
        wasm[remo-wasm<br/>WsTransport, RdpController]
        page <--> wasm
    end
    subgraph proxy [remo-proxy]
        ws[/ws handler]
        tls[TLS to server<br/>SPKI control frame]
        ws --> tls
    end
    core[remo-core<br/>RdpSession: X.224, TLS, NLA/CredSSP,<br/>MCS/GCC, caps, rdpsnd, drdynvc, rdpgfx, zgfx, rle]
    logc[remo-log]
    spkic[remo-spki<br/>subject_public_key]
    tlsc[remo-tls<br/>ServerTls, rustls on aws-lc-rs]
    wasm --- core
    proxy -.uses.-> logc
    proxy -.uses.-> spkic
    tls -.uses.-> tlsc
    tlsc -.uses.-> spkic
    core -. "re-exports as protocol::spki" .-> spkic
    wasm -- "WebSocket /ws?target=host:port" --> ws
    tls -- "TCP/TLS" --> server[(RDP server)]
```

The core read loop (`recv_event`, `remo-core/src/client/mod.rs:308` today;
`client.rs:627` when the audit read it) demultiplexes every inbound PDU:

```mermaid
flowchart TD
    rx[Transport::recv_exact<br/>TPKT / fast-path framing] --> fp{fast-path<br/>update?}
    fp -- yes --> fpu[parse_fastpath_updates<br/>bitmap RLE, pointer] --> evB[RdpEvent::Bitmap / Pointer]
    fp -- no --> mcs[MCS Send Data Indication<br/>channel id]
    mcs -- "rdpsnd channel" --> snd[RdpsndHandler<br/>fragment reassembly] --> evA[RdpEvent::Audio]
    mcs -- "drdynvc channel" --> dvc[DrdynvcHandler<br/>fragment reassembly, DVC create/data/close]
    dvc -- "rdpgfx DVC" --> gfx[RdpgfxHandler<br/>ZGFX decompress -> PDU dispatch<br/>surfaces, cache, AVC420/444 assembly]
    gfx --> evG[RdpEvent::Bitmap / H264Nal / Resize]
    gfx -. "frame ACK (pending_acks)" .-> tx[Transport::send]
    mcs -- "I/O channel" --> io[deactivate-all, server redirection,<br/>auto-detect, licensing error]
    io --> evR[RdpEvent::Deactivated / Ready / Redirect]
```

Public surface. The crate-root re-exports on 2026-09-21 (`remo-core/src/lib.rs:83-90`)
included `Credentials`, `FollowRedirect`, `LoginOptions`, `PointerEvent`, `RdpEvent`,
`RdpSession`, `RedirectBudget`, `RdpError`, `KBDFLAGS_EXTENDED`, `KBDFLAGS_EXTENDED1`,
`H264NalEvent` and `ServerRedirection`; more was reached through its own module, such as
`bitmap::Bitmap`, `protocol::Transport` and `protocol::rdpsnd::AudioFormat`. The audit
read this list at `lib.rs:11-15`, without `FollowRedirect`, `RedirectBudget` and the two
keyboard flags, which the campaign moved into core (WASM-10, WASM-15). Anything else in
core was free to move during the split proposed in phase 5.

## 2. Findings

Sorted by severity, then confidence. `file:line` is the primary location; the area file
listed every location. Where two auditors filed the same defect the row keeps one id and
names the others under "merged".

> **The `file:line` column is as-filed and is not maintained (note added 2026-09-21).**
> Every path and line number below points at the baseline this audit read.
> The code has since moved under it, through the fix campaign and the
> documentation pass that followed. Four moves account for most of the drift: `remo-core/src/client.rs` became the `client/`
> directory (`mod.rs`, `login.rs`, `event.rs`, `fastpath.rs`, `bitmap_update.rs`,
> `nscodec.rs`, `options.rs`, `pdu.rs`, `surface.rs`), `protocol/rdpgfx.rs` became
> `protocol/rdpgfx/` (`mod.rs`, `codec.rs`, `blit.rs`, `pdu.rs`), the proxy's single
> 642-line `main.rs` became a library (`lib.rs`, `origin.rs`, `policy.rs`,
> `forwarded.rs`, `tests.rs`) with a thin binary over it, and `remo-spki` was created. To
> follow one row to today's tree, search for the symbol it names rather than opening
> the line. The citations in section 1
> and in the two diagrams above *were* re-checked on 2026-09-21 and name today's files;
> nothing in this table was. Being accurate about being out of date beats a line number
> that silently points at something else.

| id | area | file:line | category | severity | confidence | suggested fix |
|---|---|---|---|---|---|---|
| SEC-01 | core | `protocol/x224.rs:140`, `client.rs:258-333` | security | critical | confirmed | Refuse a Connection Confirm that selects PROTOCOL_RDP or has no RDP_NEG_RSP, and never send Client Info with a password unless HYBRID (NLA) was negotiated. Tests `x224_recv_confirm_without_neg_rsp_is_error`, `client_login_never_sends_password_without_nla` |
| PRX-01 | proxy | `main.rs:40-41`, `Makefile:76,80,101` | security | critical | confirmed | Default `--listen` to `127.0.0.1:8081`; Makefile serve targets pass loopback or a `LISTEN` variable. Test `args_default_listen_is_loopback` |
| SEC-02 | core | `protocol/nla/cssp.rs:50-52` | security | high | confirmed | Derive server-to-client keys, unseal and verify the server pubKeyAuth (constant-time) before sending TSCredentials. Test `cssp_authenticate_rejects_wrong_server_pub_key_auth` |
| SEC-05 | core | `protocol/tpkt.rs:22-24`, `x224.rs:147-149` | security | high | confirmed | Trace hex dump of sent PDUs prints the first 64 bytes of Client Info, i.e. the start of the password; skip the dump for SEC_INFO_PKT. Merged: WASM-01 (the browser sink via `?log=trace`, whose console the headless harness writes to disk). Test `tpkt_trace_dump_skips_client_info` |
| PRX-02 | proxy | `main.rs:300,537,225-229` | security | high | confirmed | Default-deny target policy checked against every address from `lookup_host`, then connect to the checked `SocketAddr`; today the first websocket frame is written to any target before any check, and the `ERROR: {io::Error}` text is a port-scan oracle. Tests `target_policy_denies_by_default`, `target_policy_checks_every_resolved_address` |
| PRX-03 | proxy | `main.rs:295-303` | security | high | confirmed | Reject `/ws` upgrades whose Origin is not in a configured list (default: own Host); reject a missing Origin. Tests `ws_handler_rejects_foreign_origin`, `ws_handler_rejects_missing_origin` |
| WASM-03 | wasm | `static/index.html:465-466` | security | high | confirmed | The page picks `ws://` on any `http://` origin, so on the shipped `make serve` default the password and every keystroke cross the LAN in clear; refuse to send credentials when `!isSecureContext` and require `wss` off localhost. Under a TLS-terminating front proxy: low. Test `wsUrlFor refuses ws:// on a non-localhost http origin` (input.test.mjs) |
| CP-01 | core | `protocol/zgfx.rs:498-536` | security | high | confirmed | A match distance beyond the history extent underflows `HISTORY_SIZE + history_idx - distance` and panics the session on any RDPGFX payload; validate distance, bail on an invalid token. Test `zgfx_match_distance_beyond_history_does_not_panic` |
| CP-02 | core | `protocol/zgfx.rs:503,545-563` | security | high | confirmed | `decode_match_count` shifts `count` once per 1-bit with no ceiling, so ~5 bytes of 0xFF drive a ~1 GB `out.resize`; cap the run length per payload. Test `zgfx_run_length_is_capped` |
| CP-03 | core | `core/rle.rs:83-98` | security | high | confirmed | 32-bpp path lacks the 32 MiB guard the other depths have and multiplies in i32; 65535x65535 asks for ~17 GB (and overflows on wasm32). Test `rle_decompress_32bpp_rejects_huge_dimensions` |
| CP-04 | core | `protocol/rdpgfx.rs:411-431` | security | high | confirmed | CREATE_SURFACE allocates `width*height*4` with no cap; reject oversized surfaces with checked usize math. Test `rdpgfx_create_surface_rejects_oversized_surface` |
| CP-05 | core | `protocol/rdpgfx.rs:1025-1026,1064-1067,2296` | security | high | confirmed | `(w*h*4)` in i32 for SOLID_FILL / SURFACE_TO_CACHE rects overflows at 65535²; compute in usize with `checked_mul` and clamp rects to the surface. Test `rdpgfx_solid_fill_rect_size_does_not_overflow` |
| CP-06 | core | `protocol/drdynvc.rs:293,310-313` | security | high | confirmed | DATA_FIRST `Vec::with_capacity(total)` from the wire Length (up to 4 GB); cap `total`. Test `drdynvc_data_first_capacity_is_bounded` |
| SEC-03 | core | `protocol/nla/cssp.rs:151-157,172` | bug | high | confirmed | TSRequest DER lengths are used for slicing without bounds checks; one malformed TSRequest panics the client. Test `cssp_extract_token_rejects_overlong_field_length` |
| SEC-04 | core | `protocol/t125/ber.rs:85-125` | bug | high | confirmed | BER `decode_bool/integer/octet_string` index without bounds checks on the MCS Connect Response; reject INTEGER len > 4. Test `ber_decode_octet_string_overlong_is_error` |
| SEC-06 | core | `protocol/nla/ntlm.rs:150-158` | bug | high | confirmed | CHALLENGE TargetInfo `offset + len` as `u32 as usize` overflows on wasm32 and the slice panics; `checked_add`, return Err. Test `ntlm_challenge_out_of_range_target_info_is_error` |
| SEC-11 | proxy | `remo-proxy/src/main.rs:368` | bug | high | confirmed | `extract_rsa_pubkey`, which had a second copy, indexes past the slice when the TBS length lies; a 19-byte certificate from the peer panics it (the proxy loses one task). Make it one shared, checked core function. Merged: PRX-14. Test `connection_extract_rsa_pubkey_rejects_truncated_tbs` **Shipped (2026-09-21) as a zero-dependency workspace crate, `remo-spki`, not as a core function: `remo-proxy` may not depend on `remo-core`. See 2a.** |
| WASM-02 | wasm | `remo-wasm/src/lib.rs:338-341` | bug | high | likely | `connect` returns early on close/error before open with `onmessage`/`onclose` still attached; the queued `close` event then hits a freed closure. Detach in every exit path. Test `ws_transport_open_failure_detaches_handlers` (wasm_bindgen_test) |
| CP-08 | core | `client.rs:835-839,891-895` | security | medium | confirmed | rdpsnd/drdynvc reassembly buffers grow without a cap; `frag_total` is stored but never enforced. Test `client_channel_reassembly_is_capped` |
| CP-10 | core | `protocol/rdpgfx.rs:1140,1173` | perf | medium | confirmed | SURFACE_TO_SURFACE / CACHE_TO_SURFACE clone a frame-sized buffer per destination point. Bench `bench_surface_to_surface_1080p` |
| SEC-07 | core | `protocol/nla/cssp.rs:76-87` | bug | medium | confirmed | TSRequest length unbounded (`30 84 FF FF FF FF` buffers whatever the server streams); cap at 64 KiB and ≤ 4 length octets. Test `cssp_recv_ts_request_rejects_oversized_length` |
| SEC-08 | core | `protocol/nla/ntlm.rs:330-334` | security | medium | confirmed | `getrandom(..).unwrap_or(())` silently yields an all-zero client challenge and session key; propagate the error via an injectable RNG. Test `ntlm_authenticate_fails_when_rng_fails` |
| SEC-10 | core | `protocol/nla/cssp.rs:32,47,57` | security | medium | confirmed | CredSSP speaks version 2 only: no SHA-256 binding hash, no clientNonce, no errorCode (CVE-2018-0886 class). Advertise 6, negotiate min, implement 5+. Test `cssp_pub_key_auth_v6_uses_binding_hash` |
| PRX-04 | proxy | `main.rs:302` | security | medium | confirmed | Websocket message/frame limits left at axum's 64 MiB / 16 MiB; RDP client PDUs are ≤ 65535 bytes. Test `ws_message_larger_than_tpkt_max_is_rejected` |
| PRX-05 | proxy | `main.rs:144-156,176-217` | security | medium | confirmed | No concurrent-session limit; `Semaphore` with `--max-sessions`. Test `relay_refuses_beyond_max_sessions` |
| PRX-06 | proxy | `main.rs:457-517` | security | medium | confirmed | No idle timeout on the relay. Test `relay_closes_after_idle_timeout` |
| PRX-07 | proxy | `main.rs:549,562` | security | medium | confirmed | No handshake timeout: a browser that never sends the CR, or a target that never answers the CC, holds a task forever. Tests `handle_socket_times_out_without_connection_request`, `..._when_server_sends_no_confirm` |
| PRX-08 | proxy | `main.rs:226` | security | medium | confirmed | No connect timeout; DNS runs on the blocking pool unbounded. Test `connect_with_timeout_gives_up` |
| PRX-09 | proxy | `main.rs:586-589` | security | medium | confirmed | Server-leg TLS accepts any certificate; verify by default (`--server-ca`), make today's behaviour an explicit `--insecure-server-tls`. Together with SEC-02 this is why no server authentication exists at all. Tests `server_tls_rejects_unknown_certificate_by_default`, `server_tls_accepts_pinned_certificate` **Fixed (2026-09-21). See 2a.** |
| PRX-10 | proxy | `main.rs:150-156,210-212` | security | medium | confirmed | hyper's 30 s header read timeout is silently disabled on both listeners because no timer is set. Test `http_listener_drops_client_that_sends_no_request` |
| WASM-04 | wasm | `static/index.html:136-159`, `lib.rs:703-714` | perf | medium | confirmed | Bitmap path does a per-pixel BGR→RGBA loop in JS while core's `Bitmap::to_rgba` is unused. Test `bitmap_to_rgba_rgb565_white_is_full_white` then delete the JS loop |
| WASM-05 | wasm | `lib.rs:318,355,374` | perf | medium | confirmed | Three transport copies of every received byte before core's own two. Replace the `VecDeque` with a chunk queue. Tests `chunk_queue_recv_exact_spans_chunks`, `chunk_queue_keeps_partial_bytes_across_cancel` |
| WASM-07 | wasm | `lib.rs:716-725`, `static/input.mjs:174-211` | perf | medium | confirmed | H.264: `Uint8Array::from` per NAL, then a JS scan and Annex-B→AVCC copy, then the `EncodedVideoChunk` copy. Do the AVCC rewrite in wasm and hand over one buffer. Test `annexb_to_avcc_rewrites_start_codes` |
| CP-09 | core | `protocol/drdynvc.rs:315,341-343` | security | medium | likely | DVC fragment map has no entry or aggregate-size cap. Test `drdynvc_fragment_map_is_bounded` |
| SEC-09 | core | `protocol/nla/ntlm.rs:160-176,254-261` | security | medium | likely | MIC is computed but `MsvAvFlags` 0x2 is never set, so servers do not verify it; and it is silently off when the server omits MsvAvTimestamp. Test `ntlm_authenticate_sets_mic_flag_in_av_pairs` |
| WASM-06 | wasm | `lib.rs:276-283` | design | medium | likely | Inbound queue is unbounded with no backpressure; the only bound is the RDPGFX ack window, which does not cover fast-path bitmaps or audio. Track queued bytes and stop reading past a cap |
| CP-13 | core | `protocol/rdpgfx.rs:2312` | dead-code | low | confirmed | `build_caps_advertise` is `pub` but only used internally; `pub(crate)` |
| SEC-12 | core | `protocol/nla/ntlm.rs:227` | design | low | confirmed | AUTHENTICATE echoes server flags the client does not implement (56/40-bit, non-ESS, LM); validate and fail clearly. Test `ntlm_challenge_with_unsupported_flags_is_error` |
| SEC-13 | core | `protocol/nla/ntlm.rs:324-327` | bug | low | confirmed | wasm32 timestamp is the constant 1970-01-01 although `web-time` is a dependency for exactly this. Test `ntlm_current_timestamp_is_after_2020` |
| SEC-14 | core | `protocol/lic.rs:9-30`, `client.rs:367` | dead-code | low | confirmed | Licensing is vestigial and its result is discarded; error text prints the message type, not `dwErrorCode`. Test `lic_error_alert_with_non_valid_client_code_is_error` |
| SEC-15 | core | `protocol/sec.rs:1-33` | dead-code | low | confirmed | `SecurityLayer`, `build_security_header`, `SEC_*` have no callers; delete or use the constants at `client.rs:1131` |
| SEC-16 | core | `protocol/nla/cssp.rs:101-116,183-203` | design | low | confirmed | Duplicates `ber.rs`; `encode_ber_length` silently truncates ≥ 0x10000. Test `ber_encode_length_four_byte_form` |
| SEC-17 | core | `remo-core/Cargo.toml:18-28` | dead-code | low | confirmed | `aes`, `cipher`, `des`, `rsa`, `sha1`, `sha2`, `rand`, `bytes`, `futures-channel`, `futures-util` declared but unused (cargo-machete, verified by grep); `sha2` becomes used by SEC-10. Also fix the CLAUDE.md sentence that lists them |
| SEC-18 | core | `protocol/nla/ntlm.rs:104-109`, `client.rs:85-89` | security | low | confirmed | Password and session keys are plain `String`/`Vec<u8>`, cloned and never zeroized; `zeroize::Zeroizing` |
| RA-02 | core | `protocol/nla/ntlm.rs:19-46` | design | low | confirmed | Hand-rolled RC4 (stateful `Rc4Cipher` and one-shot `rc4_crypt`); replace with the RustCrypto `rc4` crate after the MS-NLMP 4.2.4.4 known-answer test exists (see section 6, phase 3) |
| PRX-11 | proxy | `main.rs:183-189,201-207` | security | low | confirmed | `serve_https`: no TLS handshake timeout and a busy loop on accept errors. Tests `serve_https_drops_client_that_never_starts_tls`, `accept_error_backs_off` |
| PRX-12 | proxy | `main.rs:278-293,297` | design | low | confirmed | `X-Forwarded-*` never read, so peer logs show the front proxy, not the user; nothing spoofable is trusted today. Add `client_addr(peer, headers, trusted)` honouring the header only from `--trusted-proxy`. Test `client_addr_uses_forwarded_for_only_from_trusted_proxy` |
| PRX-13 | proxy | `main.rs:552` | security | low | confirmed | Unexpected first websocket message is logged in full; log kind and length only. Test `first_frame_mismatch_logs_only_kind_and_length` |
| PRX-15 | proxy | `main.rs:585` | bug | low | confirmed | SNI hostname is wrong for IPv6 literals. Test `sni_hostname_handles_ipv6_literal` |
| PRX-16 | proxy | `main.rs:42-44,124-133` | bug | low | confirmed | `--static` does not disable the embedded assets as its doc says. Test `static_dir_overrides_embedded_index` |
| PRX-17 | proxy | `Cargo.toml:21` | dead-code | low | confirmed | `tokio-tungstenite 0.23` unused (axum brings 0.24) |
| PRX-18 | proxy | `main.rs:528-533,541,514-517` | design | low | confirmed | Errors are sent as text frames the browser client discards (WASM-09); send a Close frame with a generic reason |
| PRX-19 | proxy | `main.rs:144,178` | bug | low | confirmed | Startup failures panic instead of the one-line `log::error!` + `exit(2)` used elsewhere. Test `bind_failure_names_the_address` |
| PRX-20 | proxy | `main.rs:457-523` | design | low | confirmed | No per-session byte or duration cap. Test `relay_ends_at_max_session_duration` |
| PRX-21 | proxy | `Makefile:110` | design | low | confirmed | `make publish` uses `--allow-dirty` |
| WASM-08 | wasm | `lib.rs:625` | bug | low | confirmed | `RdpEvent::Resize` is discarded; the canvas never follows a server-side resize. Test `outgoing_from_event_maps_resize` |
| WASM-09 | wasm | `lib.rs:317` | bug | low | confirmed | Proxy `ERROR:` text frames dropped, so a refused target shows as `Connection failed: Closed` (pairs with PRX-18) |
| WASM-10 | wasm | `lib.rs:21,560,656-659` | bug | low | confirmed | Redirect cap counts lifetime redirects, not consecutive as documented. Belongs in core |
| WASM-11 | wasm | `lib.rs:381-396` | bug | low | confirmed | TLS control record: empty key accepted, header checked only two bytes; NLA then runs with an empty binding. Tests `tls_control_header_rejects_tpkt_and_fastpath_bytes`, `tls_control_header_zero_length_is_reported` |
| WASM-12 | wasm | `lib.rs:297-312` | perf | low | confirmed | `onopen`/`onerror` closures are `forget()`-ed and leak per connect, bounded by connect count |
| WASM-14 | wasm | `lib.rs:526,546`, `static/index.html:468-489` | design | low | confirmed | No connect or login deadline; belongs in core |
| WASM-15 | wasm | `static/index.html:178-253`, `static/input.mjs:54` | design | low | confirmed | Pointer AND/XOR→RGBA rules implemented in the page and `KBDFLAGS_EXTENDED` defined there again, beside core's; core `PointerEvent::Update::to_rgba()` and a re-exported constant |
| WASM-16 | wasm | `remo-wasm/Cargo.toml:17-20` | dead-code | low | confirmed | web-sys features `CloseEvent`, `ErrorEvent`, `Event`, `console` unused |
| WASM-13 | wasm | `lib.rs:707-708` | bug | low | likely | Signed bitmap origin cast to `u32`; a negative origin draws nothing. Test `bitmap_coords_negative_origin_is_clamped` |
| WASM-17 | wasm | `static/index.html:321-335` | perf | low | suspected | `VideoDecoder.output` draws synchronously; draw the latest frame from `requestAnimationFrame` and measure with the browser harness |

Re-rating decisions made during the merge:

- WASM-01 (critical by its auditor) is folded into SEC-05 at **high**: the leak needs an
  operator to opt into `?log=trace`, exposes only the first few password characters, and
  lands in the user's own console. It stays high, not medium, because the headless harness
  persists that console to disk.
- SEC-11 was rated medium by the security auditor and low by the proxy auditor for the
  same function, and high by the auditor of its second copy, where the panic was in the
  main task and killed the process on one malformed certificate from the peer, which is
  the rubric's "remote crash from one malformed input". **High**. The proxy copy only
  loses a task.
- SEC-06 was "high on wasm32, medium on 64-bit". The browser runs on wasm32, so
  **high**.
- WASM-03 stays **high** because it is the shipped default; under the documented
  deployment model (front proxy terminates TLS, page is `https`) it would be low.
- PRX-09 stays **medium** on its own, but read it together with SEC-02: with neither a
  certificate check nor a verified CredSSP proof, no server authentication exists anywhere.

### 2a. Outcome (2026-09-21)

The fix campaign is finished: each change named the finding it closes, and each
was reviewed by an independent skeptic. Of the 65
rows above, **all are fixed** (re-checked file by file against the tree on
2026-09-21; this replaces an earlier count, which still had three of them open, the
three below). The per-finding detail was in the area files, under "Outcome
(2026-09-21)" in each; this is the summary.

The three rows this section used to call open — WASM-10, WASM-14 and WASM-15, all the
same phase-5 item, "move the duplicated frontend logic into core" — were found still
open at the last check before their fixes landed, and are no longer what the tree
holds. The area files were corrected for those fixes and this table was not. Each of
the three re-checked against the working tree on 2026-09-21:

| id | outcome | what is true on 2026-09-21 |
|---|---|---|
| WASM-10 | fixed, not as prescribed | `count_redirect` is gone from `remo-wasm/src/events.rs`. Core has `RedirectBudget` with `follow`/`observe` and `DEFAULT_MAX = 3` (`client.rs:445-530`); there is no `reset()` and no `note()`. The reset on `Ready` the finding prescribed did ship, and a later fix took it out again: every Server Redirection PDU is acted on inside `recv_event` after a login that already emitted `Ready`, so clearing on `Ready` handed the budget a fresh three before it could be spent and the cap never fired (REDIRECT-CAP-REGRESSION). What clears it now is `RedirectBudget::observe` on the first event for which `RdpEvent::is_session_output` holds, given every event by the browser (`remo-wasm/src/session.rs:133`) — still the consecutive-not-lifetime rule the finding asks for, on a signal a redirect loop cannot produce. Tests `only_a_session_that_served_the_desktop_clears_the_count` (`remo-core/tests/client_redirect_budget.rs:37`) and `redirect_budget_resets_after_a_session_served_the_desktop` (`:114`), which replace the `redirect_budget_resets_after_ready` the finding named. |
| WASM-14 | fixed | Core has `RdpSession::login_with_deadline` (`client.rs:609`) and the browser races login against it with a 30 s `CONNECT_TIMEOUT` (`remo-wasm/src/session.rs:49,204`), with the socket open under the same deadline through `timer::with_timeout` (`remo-wasm/src/lib.rs:82`, `session.rs:189`). Test `login_fails_when_the_transport_stalls_past_the_deadline` (`remo-core/tests/core_client_deadline.rs:107`), the name the finding named. Since 2026-10-04 the 30 s is one constant, `remo_core::CONNECT_TIMEOUT`, pinned once in `remo-core/tests/core_client_deadline.rs`, which the browser reads; the wasm's own 30 and the test of it are gone. |
| WASM-15 | fixed | Core has `PointerEvent::to_rgba` (`client.rs:163`) and the browser uses it (`remo-wasm/src/deliver.rs:123`), so the JS decoder is gone; `KBDFLAGS_EXTENDED` is re-exported from core (`remo-core/src/lib.rs:16`). Test `pointer_update_to_rgba_matches_frontends` (`remo-core/tests/client_pointer_rgba.rs:37`), the name the finding named. This row is **fixed**. |

PRX-09, re-read on 2026-09-21 against the tree, is **fixed**: `Args::server_tls`
verifies unless told not to (`remo-proxy/src/lib.rs:232-238`), with `--server-ca <PEM>`,
repeatable and read at startup (`lib.rs:187-188`), and `--insecure-server-tls`, which
clap makes `conflicts_with = "server_ca"` (`lib.rs:195-196`) and which logs
`INSECURE_SERVER_TLS_WARNING` on every session (`lib.rs:817`, logged at `lib.rs:2009`).
Tests in `mod server_tls`
(`remo-proxy/src/tests.rs:705-790`), which begin
`the_server_certificate_is_checked_unless_a_flag_says_otherwise`.

What the check was worth is narrower than the finding's wording suggests, and saying so
is more useful than the severity label: because SEC-02 shipped, the client verifies the
server's CredSSP public-key proof in constant time, so a terminating man-in-the-middle
could not complete a login even before this. What an unverified certificate handed one
was the NTLMv2 response, to attack offline.

**Correction (2026-10-10, PRX-07, PRX-09, PRX-14, PRX-15, WASM-11):** the browser does the
RDP server's TLS itself since 2026-10-10 (`docs/design/2026-10-09-browser-tls.md`), which
changes what five rows above name. PRX-09's check is no longer one the proxy makes:
`Args::server_tls` makes the policy of the same three flags, the proxy sends it as its
first websocket message, and the browser's `web::Client` enforces it with `remo-tls`'s
verifiers. PRX-07's handshake steps and their timeout are gone with the
proxy's X.224 relay; a silent peer meets the idle timeout instead, the policy frame's
send included. PRX-14's control frame is gone, and the walker lives on in
`remo-spki`, which the proxy no longer depends on. PRX-15's host parse is still the
proxy's, as the name the policy frame carries; the SNI rule is `web::Client`'s. WASM-11's
control record, `parse_tls_control` and its two tests are gone; the key comes from the
browser's own handshake, and an unreadable one is still an empty key that core refuses for
NLA.

Everything else in the table is fixed, with four deliberate deviations from what the
audit prescribed, each argued at the time: PRX-03 (the
default Origin rule does not compare the scheme, which leaves a `Host` allowlist and
`X-Forwarded-Proto` as residuals of PRX-03 and **not** of PRX-12), PRX-18 (registered
RFC 6455 close codes instead of the private 4400/4502/4504 this inventory's proxy.md
entry named), SEC-14 (the audit's exact licensing input is a warning, not an error,
per MS-RDPELE 3.1.5.3), and WASM-05/WASM-11 (no chunk hand-over in `recv_exact`; the
empty TLS control record stays `Ok(0)` and core refuses NLA on it instead).

Three rows of this table are corrected in place below, because a fix made them untrue:

- **PRX-12** is scoped here as "add `client_addr(peer, headers, trusted)`". What
  shipped is a `--trusted-proxy <ip|cidr>` flag with a `Cidr` parser that
  refuses host bits, a `client_addr` that walks `X-Forwarded-For` from the right across
  multiple header lines with the RFC 7239 6.1-6.3 forms, a `client_label` that names
  the session in every relay line, and address canonicalisation. The trust boundary is
  unchanged: the header is read for the log alone, and the target allowlist, the origin
  check and the session ceilings all still use the socket's own peer. The per-client
  limit the row anticipates was not built.
- **SEC-11** asks for "one shared, checked core function", which is where the
  fix started (the walk went first into `remo-core/src/protocol/spki.rs`). It
  could not end there: `remo-proxy` is the network-facing component and may not
  take `remo-core`'s dependency graph for sixty lines of DER, so the next step
  converged the proxy's own copy on core's and renamed it `subject_public_key`
  without removing it, and the workspace still had two parsers of a hostile
  certificate. What shipped is a
  crate: `remo-spki`, a workspace member with no
  `[dependencies]` at all (`proptest` is a dev-dependency), holding
  `subject_public_key` (`remo-spki/src/lib.rs:60`) and its DER helpers;
  `remo-core::protocol::spki` was made a re-export of it
  (`remo-core/src/protocol/spki.rs:14`); the proxy's copy was deleted
  and `remo-proxy` made to depend on the crate directly
  (`remo-proxy/Cargo.toml:22`, `src/lib.rs:37`). So the finding is fixed as
  filed in substance -- one implementation, every length checked, `None` where
  it used to index past the slice -- and deviates from it in shape: the home is
  a new crate, not core. `mod one_walker` in `remo-proxy/src/tests.rs` reads
  the crate's own sources and fails the build if the walk or its helpers are
  defined there again.
- **SEC-14** names the test `lic_error_alert_with_non_valid_client_code_is_error`. That
  test exists and passes (`remo-core/src/protocol/lic.rs`), but its assertion was
  narrowed: the audit's exact input carries `dwStateTransition = ST_NO_TRANSITION`,
  which MS-RDPELE 3.1.5.3 defines as the server not changing state, so it is a `warn`
  plus `Ok(false)` and the `dwErrorCode` assertion runs over the transitions that do
  strand the client.

Two things this file says about the workspace are also no longer true. The crate
layout of section 1 still holds, but `remo-proxy` and `remo-wasm` are now
libraries with thin binaries/entry points over them, so the `file:line` column of
section 2 and the split proposal of `core-protocol.md` point at the baseline and not at
today's tree. And section 4's
premise that "nightly is not installed on this machine, so the harness is specified
here and run elsewhere" was worked around rather than resolved: the entry points listed
there are exercised by `proptest` tests on stable in the crates that own them, not by
`cargo-fuzz`; there is no `fuzz/` crate.

One defect the campaign introduced was found after it ended and is recorded on its
own, in [2026-09-21-nla-mic-regression.md](2026-09-21-nla-mic-regression.md):
NLMP-MIC, an AUTHENTICATE that carried the Version field without claiming
`NTLMSSP_NEGOTIATE_VERSION`, so a winpr server read the NTLM MIC eight bytes early
and refused every login against gnome-remote-desktop. SEC-09's fix did not
cause it but made it fatal, by announcing a MIC that servers had until then
skipped. Fixed on 2026-09-21.

## 3. Performance candidates

Each row names the criterion benchmark to write first, per the no-perf-change-without-a-
benchmark rule. Criterion goes in as a dev-dependency of the crate named, benches under
`benches/`. The browser numbers come from `tools/browser_repro.py --perf`, which already
records decode-to-present latency and bitmap counts.

| rank | function | crate | why it is hot | benchmark |
|---|---|---|---|---|
| 2 | `ZgfxContext::decompress` (`zgfx.rs:678`) | core | every RDPGFX payload passes through it, bit-serial | `bench_zgfx_decompress`: captured START_FRAME..END_FRAME payload; MB/s |
| 4 | `on_surface_to_surface` / `on_cache_to_surface` (`rdpgfx.rs:1084,1146`) | core | frame-sized clone per destination point (CP-10) | `bench_surface_to_surface_1080p`: full-screen copy, one dest point; copies/op |
| 7 | `WsTransport` receive path (`lib.rs:318,355,374`) + `Tpkt` (`tpkt.rs:42,68,81`) | wasm + core | five copies of every received byte on the main thread (WASM-05) | `bench_chunk_queue_recv_exact` (64 KiB chunks, 1 KiB and 16 KiB reads; MB/s) and `bench_tpkt_recv_64k_pdu` |
| 8 | `onBitmap` swizzle (`static/index.html:141-157`) | page | JS per pixel of every bitmap update on the non-AVC path, ~1M iterations per full 1280x800 rect (WASM-04) | Rust: `bench_bitmap_to_rgba_1280x800` on `Bitmap::to_rgba`; browser harness ms/rect before and after |
| 9 | `rle::decompress` (`rle.rs:122`) | core | per compressed slow/fast-path bitmap tile | `bench_rle_decompress_16bpp`: 64x64 16-bpp tile; ns/tile |
| 10 | relay server→ws arm (`remo-proxy/src/main.rs:490-512`) | proxy | one `Vec` allocation and copy per 32 KiB read on the display stream | loopback throughput harness (local `TcpListener` + ws client, 100 MB; MB/s and allocs), not criterion |

**Correction (2026-09-21, WASM-05):** rank 7's `bench_chunk_queue_recv_exact` was not
built with "64 KiB chunks". `remo-wasm/benches/transport.rs` moves one mebibyte per
iteration in messages of `32 * 1024 - 3` bytes — the size one read of the proxy relay's
32 KiB buffer gives (which row 10 of this very table already said), three bytes short so
the message boundaries walk across the PDU grid instead of sitting on it. The 1 KiB and
16 KiB read sizes are as prescribed, and the bench asserts through `spanning_reads` that
reads really are cut across two messages, since a message size that divides the PDU size
would hide the loop being measured.

A runner-up, worth a bench only if profiling points at it: `annexBToAvcc` in JS
(WASM-07, `bench_annexb_to_avcc_100kb` after porting; written on 2026-10-04 as
`remo-wasm/benches/avc.rs`, before the scan it measures gave way to core's one Annex B
walker).

## 4. Fuzz targets

cargo-fuzz layout: `fuzz/Cargo.toml` with `[dependencies] libfuzzer-sys`, one file per
target under `fuzz/fuzz_targets/`, entry `fuzz_target!(|data: &[u8]| { ... })`. Property
for every target: no panic, no allocation above a fixed ceiling, returns within a bound.
Nightly is not installed on this machine, so the harness is specified here and run
elsewhere; the same entry functions can be driven on stable with `arbitrary` +
`proptest` as ordinary tests, or with `cargo afl`. Entry points marked "pub(crate)" need a
`fuzzing` cargo feature (or `#[doc(hidden)] pub`) to be reachable from the fuzz crate.
(Corrected 2026-10-17: that advice is withdrawn. CLAUDE.md's Fuzzing rule now forbids
widening a library's visibility for a fuzz target; every built target goes through the
public API, as the corrections after the table say.)

| target | entry function | input shape | corpus source |
|---|---|---|---|
| `fuzz_zgfx` | `ZgfxContext::new().decompress(data)` (`core/protocol/zgfx.rs:678`, pub) | raw ZGFX payload incl. descriptor byte | captured RDPGFX payloads from a GRD/Windows session (add a `REMO_DUMP_ZGFX` env hook) |
| `fuzz_rle` | `rle::decompress(data, w, h, bpp)` (`core/core/rle.rs:122`, pub) | first bytes → w/h/bpp (bounded), rest RLE stream | the existing bitmap tests' inputs |
| `fuzz_rdpgfx_dispatch` | `RdpgfxHandler::dispatch_pdus(data)` (`rdpgfx.rs:278`, needs pub(crate)) | post-ZGFX PDU stream | decompressed captures |
| `fuzz_drdynvc` | `DrdynvcHandler::new().process(data)` (`drdynvc.rs:100`, pub) | one DVC PDU | hand-built CREATE/DATA_FIRST/DATA/CLOSE |
| `fuzz_rdpsnd` | `RdpsndHandler::new().process_data(data)` (`rdpsnd.rs:132`, pub) | one reassembled rdpsnd PDU | formats/wave from a capture |
| `fuzz_redirection` | `ServerRedirection::parse(data)` (`redirection.rs:116`, pub) | bytes after the 6-byte ShareControlHeader | the 11 existing unit-test vectors |
| `fuzz_autodetect` | `AutoDetect::new().handle(data)` (`autodetect.rs:191`, pub) | one auto-detect request PDU | the 10 existing unit-test vectors |
| `fuzz_ntlm_challenge` | `Ntlm::get_authenticate_message(data)` (`nla/ntlm.rs:138`) and `get_timestamp_from_target_info` (`:296`, make pub(crate)) | CHALLENGE_MESSAGE bytes | MS-NLMP 4.2.4 challenge |
| `fuzz_ts_request` | `extract_token_from_ts_request`, `decode_ber_length` (`nla/cssp.rs:144,183`, pub(crate)) | nested `30/A1/30/30/A0/04` with lengths off by one, 0x80 indefinite forms | a real TSRequest from a capture |
| `fuzz_ber` | `ber::decode_length/decode_integer/decode_octet_string/decode_bool` (`t125/ber.rs:62-128`) and `McsClient::recv_connect_response` through the mock transport | arbitrary bytes | GCC Conference Create Response from a capture |
| `fuzz_x224_confirm` | `X224::recv_confirm` via the mock transport (`x224.rs:104`) | 7..20 bytes, li vs actual length mismatches | RDP_NEG_RSP / NEG_FAILURE samples |
| `fuzz_license` | `parse_license_pdu(data)` (`lic.rs:9`) | 0..64 bytes | ERROR_ALERT sample |
| `fuzz_fastpath` | `parse_fastpath_updates(data, &mut frag)` (`client.rs:1264`; not audited this round, move to `client/fastpath.rs` in phase 5 first) | fast-path update stream | capture |
| `fuzz_extract_rsa_pubkey` | ~~the single shared DER helper after SEC-11 (today `remo-proxy/src/main.rs:345` and a second copy)~~ — **since 2026-09-21: `remo_spki::subject_public_key` (`remo-spki/src/lib.rs:60`, pub), the one home SEC-11 shipped; neither old copy exists.** The crate has no dependencies, so the fuzz target can depend on it alone | DER bytes ≤ 16 KiB; lying TBS length, missing version, EC key | any server certificate; `remo-proxy/tests/fixtures/{rsa,ec}-cert.der`, and the `proptest` cases already in `remo-spki/tests/certificates.rs` (corrected 2026-10-17: that file has examples only; the proptests are in `tests/pinning.rs` and `src/lib.rs`) |
| `fuzz_tls_control` | `parse_tls_control` extracted from `WsTransport::start_tls` (`remo-wasm/src/lib.rs:381-396`) | `[0,0,hi,lo,..]` and TPKT/fast-path look-alikes | proxy control frame |
| `fuzz_proxy_x224_cc` | `extract_selected_protocol` (`remo-proxy/src/main.rs:332`) and a pure `parse_tpkt_header` split out of `read_tpkt_frame` (`:306-321`) | ≤ 64 bytes | Connection Confirm samples |
| JS helpers | `h264CodecString`, `h264Nals`, `annexBToAvcc`, `h264AvcConfig`, `wheelNotches`, `canvasCoords` (`static/input.mjs`) | random byte arrays / numbers | property tests in `input.test.mjs` (fast-check or a hand-rolled generator), not cargo-fuzz |

**Built (2026-09-21).** Five of these exist under `fuzz/fuzz_targets/`: `zgfx`, `rle`,
`rdpgfx_dispatch`, `ts_request` and `spki`, and a sixth, `cliprdr`, since 2026-09-29
(below), run in a podman container because cargo-fuzz
needs a nightly `-Z sanitizer=address` and this host has no rustup. `make fuzz` runs one;
the README and CLAUDE.md say how. Three corrections to the table above, from writing them:

- `dispatch_pdus` is still private after the rdpgfx module split, and was NOT made public
  for the fuzzer. The target reaches it through `RdpgfxHandler::process`, which passes a
  payload through unchanged when the ZGFX descriptor byte is neither `0xE0` nor `0xE1`.
- `extract_token_from_ts_request` and the BER length decoder are private free functions.
  `ts_request` drives them through `Cssp::authenticate` over the scripted transport of
  core's opt-in `testing` feature, with the RNG and clock injected so a crash reproduces.
- The `fuzz_fastpath` row's caveat, to move the parser in phase 5 first, is stale: it
  already lives in `remo-core/src/client/fastpath.rs`.

Roughly 28 million executions across the five, no crash. The detection path was proved
rather than assumed: a throwaway target that panics on a known input wrote its reproducer
to `fuzz/artifacts/` and made `make fuzz` exit non-zero, then was deleted.

**The sixth (2026-09-29).** `cliprdr`, wave 3 of `docs/design/2026-09-28-clipboard.md`,
is not a row of the table: the clipboard channel came after it. It drives the channel's
reassembly, PDU parsers, text decoder, clean-up and handler through
`RdpSession::recv_event` over the same `testing` feature as `ts_request`, with no
visibility widened, its first byte the control-character mode.

**Two rows gone (2026-10-10).** `fuzz_tls_control` and `fuzz_proxy_x224_cc` name code
that no longer exists: since 2026-10-10 the browser does the RDP server's X.224 exchange
and TLS itself (`docs/design/2026-10-09-browser-tls.md`), so the proxy sends no control
frame and reads no Connection Confirm, and `parse_tls_control`, `extract_selected_protocol`
and `read_tpkt_frame` were deleted. Neither was built. What took the control frame's place
is the policy frame, whose one reader, `remo_tls::PolicyFrame::parse`, carries the
round-trip and arbitrary-bytes proptests every wire parser here gets; it has no
cargo-fuzz target.

## 5. Coverage per crate and per module

Measured on 2026-09-21 at the end of the fix campaign, on the same machine
and with the same command as the baseline:

```sh
LLVM_COV=/usr/lib64/llvm22/bin/llvm-cov LLVM_PROFDATA=/usr/lib64/llvm22/bin/llvm-profdata \
  REMO_ALLOW_MISSING_ASSETS=1 cargo llvm-cov --workspace --summary-only
```

The target adopted with this audit is **80% lines per crate**. Four of the five
crates meet it; `remo-wasm` does not.

| crate | lines | covered | line coverage | 80% target |
|---|---|---|---|---|
| remo-core | 17275 | 17065 | 98.8% | met |
| remo-log | 196 | 196 | 100.0% | met |
| remo-proxy | 1930 | 1839 | 95.3% | met |
| remo-spki | 154 | 154 | 100.0% | met |
| remo-wasm | 1632 | 1220 | 74.8% | **not met** |
| **workspace** | 21187 | 20474 | **96.6%** | — |

The workspace row sums these five crates; `cargo llvm-cov`'s own TOTAL line, in
the coverage report, counts more, a `std` thread-local shim that
belongs to no crate directory among it.

`remo-spki` is new since the baseline: it is the crate SEC-11 ended in, and
its 154 lines are the DER walk and its helpers, all reached from its own tests.

Why `remo-wasm` misses it. Five of its ten modules are wasm-bindgen glue that
only runs in a browser, so `cargo test` never enters them: `session.rs` (118
lines), `transport.rs` (95), `deliver.rs` (89), `lib.rs` (62) and `timer.rs`
(36), which wraps `setTimeout` in a promise. Those five are 400 of the crate's
1632 lines and carry 13 covered lines between them, all of them `timer.rs`'s
`CONNECT_TIMEOUT` assertions. Over the other five modules the crate is at 97.97%
(1207 of 1232). Covering the browser-only five needs `wasm-pack test --headless`,
and `wasm-pack` is not installed on this machine — the same gap that keeps
`make wasm` from running here — so no run on this host can close it; the gate
`make check` uses for this crate is `check_wasm`, a type check, not a test run.
The figure above is a snapshot taken while work on this crate was still in
flight, so it is the number of that day and not a final verdict on the crate. (Since, as of 2026-10-17: `wasm-pack` is installed in `~/.cargo/bin` and the
browser glue has five `*_browser.rs` suites that run in headless Firefox, by hand as
CLAUDE.md says, so the gap is closed for testing; `cargo llvm-cov` still cannot
instrument wasm32, so this number does not move.)

Every file below 95%, worst first:

| file | lines | covered | % |
|---|---|---|---|
| `remo-wasm/src/deliver.rs` | 89 | 0 | 0.0% |
| `remo-wasm/src/lib.rs` | 62 | 0 | 0.0% |
| `remo-wasm/src/session.rs` | 118 | 0 | 0.0% |
| `remo-wasm/src/transport.rs` | 95 | 0 | 0.0% |
| `remo-wasm/src/timer.rs` | 36 | 13 | 36.1% |
| `remo-proxy/src/main.rs` | 85 | 71 | 83.5% |
| `remo-core/src/plugin/mod.rs` | 35 | 31 | 88.6% |
| `remo-proxy/src/lib.rs` | 828 | 766 | 92.5% |

`remo-proxy/src/main.rs` is the binary's `fn main`, a thin layer over the library
since the fix campaign split it.

For comparison, the baseline this replaces — the same command, the same machine,
on the audited tree:

| crate | lines | covered | line coverage |
|---|---|---|---|
| remo-core | 6770 | 2533 | 37.4% |
| remo-proxy | 442 | 47 | 10.6% |
| remo-wasm | 444 | 112 | 25.2% |
| remo-log | 67 | 57 | 85.1% |
| **workspace** | 7723 | 2749 | **35.6%** |

The line counts grew with the coverage because the campaign was test-first: every
finding landed with the test that was red before it, and a characterization pass ran
ahead of the fixes over exactly the files the baseline named as least covered
(`nla/`, `t125/`, `zgfx.rs` and `rdpgfx.rs`).

## 6. Plan for phases 2 to 5

Every item is one commit with a failing test first, per the working rules. Phases are
ordered by risk, not effort; within a phase the order is the order to land them. Finding
ids refer to section 2 and the area files.

### Phase 2: security (nothing ships before this lands)

2a, credentials and server authentication, in core:

1. SEC-01 refuse the protocol downgrade; never send Client Info with a password without
   NLA. Tests `x224_recv_confirm_without_neg_rsp_is_error`, `client_login_never_sends_password_without_nla`.
2. SEC-05 redact the Client Info trace dump (covers WASM-01).
3. SEC-08 injectable RNG that fails loudly; this is also the seam every byte-exact NTLM
   test below needs.
4. SEC-02 verify the server pubKeyAuth (needs server-to-client keys; test with the mock
   transport).
5. SEC-10 CredSSP version 6 with the SHA-256 binding hash, clientNonce and errorCode.
6. PRX-09 verify the server certificate in the proxy (`--server-ca`, explicit
   `--insecure-server-tls`); with 4 and 5 in place the SPKI binding finally means
   something.
7. SEC-18 zeroize password and keys.

2b, proxy self-enforced controls, in the order of the "Proxy deployment model" section:

8. PRX-01 default bind `127.0.0.1`, Makefile targets follow.
9. PRX-02 resolve-then-check target allowlist, default deny, connect to the checked
   address; the page offers a configured target list instead of free text.
10. PRX-03 Origin (and Host) check on the websocket upgrade.
11. PRX-04, PRX-05, PRX-06, PRX-07, PRX-08, PRX-10, PRX-11, PRX-20 the limits and
    timeouts, one flag and one test each.
12. PRX-12 `X-Forwarded-For` honoured only from `--trusted-proxy`.
13. WASM-03 the page refuses to send credentials outside a secure context.
14. PRX-13, PRX-18 + WASM-09 error and log hygiene on the relay.

2c, one-PDU crashes from a hostile server (all confirmed, all small):

15. CP-01, CP-02 ZGFX distance and run-length validation.
16. CP-03, CP-04, CP-05 size guards and checked usize math for RLE, CREATE_SURFACE and
    the rect computations; introduce one `checked_frame_bytes(w, h, bpp)` helper and use
    it in all three.
17. CP-06 drdynvc capacity cap.
18. SEC-03, SEC-04, SEC-06, SEC-07 DER/BER/TargetInfo bounds on the login path.
19. SEC-11 one shared, checked `extract_rsa_pubkey` in core (shipped instead as the
    zero-dependency `remo-spki` crate, see 2a) (covers PRX-14); then the
    `fuzz_extract_rsa_pubkey` target.
20. WASM-02 detach the websocket handlers on every exit path; WASM-11 validate the TLS
    control record.

### Phase 3: robustness and test debt

1. MS-NLMP 4.2 known-answer tests in the order core-security.md lists them
   (`ntlm_gss_wrap_matches_ms_nlmp_4_2_4_4` first, it is writable today), then the RC4
   swap to the `rc4` crate (RA-02) with the 4.2.4.4 test as the guard; then SEC-09 (MIC
   flag), SEC-12 (flag validation), SEC-13 (wasm timestamp).
2. CP-08, CP-09, WASM-06 caps on reassembly buffers, the fragment map and the inbound
   queue.
3. Fuzz harness skeleton: the `fuzz/` crate, the `fuzzing` feature, and the first five
   targets (zgfx, rle, rdpgfx_dispatch, drdynvc, ts_request) with their corpora; run them
   where nightly exists and record the run in `docs/audit/`.
4. WASM-08 resize, WASM-13 signed origin, WASM-14 connect deadline, PRX-15, PRX-16,
   PRX-19.
5. Coverage: install `llvm22`, produce the real report from the kept profiles, and add
   the number to this file.

### Phase 4: performance (benchmark first, then change, then both numbers in the commit)

1. Land the criterion benches for ranks 2, 4, 7, 8 and 9 of section 3 and the proxy
   loopback harness, unchanged code, so the baseline is committed.
2. CP-10 stop cloning per destination point.
3. WASM-05 chunk queue; WASM-04 `Bitmap::to_rgba` in Rust, delete the JS loop;
   WASM-07 AVCC rewrite in wasm, one buffer across the boundary; WASM-17 draw from
   `requestAnimationFrame`.
4. Proxy rank 10 read into a fresh `Vec` per message, and evaluate `tokio_rustls` in
   place of native-tls (proxy.md perf rank 2) which would also drop the vendored OpenSSL
   build. (2026-10-01: the swap was made in wave 2 of
   `docs/design/2026-09-30-proxy-tls.md`, for the certificate check and not for speed,
   and the vendored OpenSSL went with native-tls; end to end the relay came
   out 2 to 3 per cent slower, see the correction under proxy.md's performance
   candidates.)

### Phase 5: structure and cleanup

1. Split `rdpgfx.rs` into `protocol/rdpgfx/{pdu,codec,blit,mod}.rs` and `client.rs` into
   `client/{fastpath,surface_cmds,pdu,mod}.rs`, one module per commit in the order
   core-protocol.md gives, keeping the public surface listed in section 1 unchanged
   (`make check` green after each).
2. Move the duplicated frontend logic into core: redirect cap and follow loop
   (WASM-10), `KBDFLAGS_EXTENDED` and the extended-key table (WASM-15), pointer AND/XOR
   to RGBA (WASM-15), connect/login deadline (WASM-14).
3. Dead code and dependencies: SEC-17 (ten unused core crates), PRX-17
   (`tokio-tungstenite`), WASM-16 (web-sys features), SEC-14, SEC-15, SEC-16 (cssp
   duplicates ber), CP-13.
4. Pedantic clippy: enable the three cast lints at `warn` and burn them down per file
   (rdpgfx, client, redirection first); leave doc and format-string lints off.
5. Conventions: PRX-21 drop `--allow-dirty` from `make publish`, and the CLAUDE.md
   sentence that lists crypto crates core does not use.

## 7. Tool output summary

The commands were run on 2026-09-20 with
rustc 1.98.1 (Fedora, LLVM 22) and `REMO_ALLOW_MISSING_ASSETS=1`.

### Pedantic clippy

Unique warnings per target, test-target duplicates removed:

| target | warnings |
|---|---|
| remo-core (lib) | 658 |
| remo-wasm (lib) | 25 |
| remo-proxy (bin) | 16 |
| remo-log (lib) | 2 |

By lint, the top of the list is documentation and style noise: `doc_markdown`,
`uninlined_format_args`, `missing_errors_doc`, `unreadable_literal` and
`must_use_candidate`. The group that matters for this audit is the cast family,
`cast_possible_truncation`, `cast_sign_loss`, `cast_possible_wrap` and `cast_lossless`.
Those sit on size and coordinate arithmetic in `rdpgfx.rs` (222 warnings in that file
alone), `client.rs` (128) and `redirection.rs` (44), which is exactly where
wire-controlled integers become buffer indices. Each area file said which of its cast
warnings were real. Recommendation for phase 5: enable `clippy::cast_possible_truncation`, `cast_sign_loss` and
`cast_possible_wrap` at `warn` in the workspace lints and burn them down file by file;
leave the doc and format-string lints off.

### cargo machete, verified by grep

| crate | flagged | verdict |
|---|---|---|
| remo-core | aes, cipher, des, rsa, sha1, sha2, rand, bytes, futures-channel, futures-util | **real**: none of these crate names appears in `remo-core/src`. Removing them shrinks the wasm bundle and the dependency tree; the crypto ones also stop suggesting the client does things it does not (see SEC findings on which algorithms are actually implemented) |
| remo-core | md-5 | **false positive**: the crate is `md-5` but its library name is `md5`, used in `nla/ntlm.rs` |
| remo-proxy | tokio-tungstenite | **real**: axum's own websocket extractor is used; the crate is never referenced |

Eleven real removals, all `dead-code` / low, each a one-line commit that must keep
`make check` green (the wasm32 build in `check_wasm` is the one most likely to notice).

### Coverage

The first run failed to merge profiles: rustc's bundled LLVM 22 writes raw profile
format 10 and the system `llvm-profdata` (LLVM 23) only accepts 11. The `llvm22`
package fixes that; the report in section 5 was produced from the same profiles with

```sh
LLVM_COV=/usr/lib64/llvm22/bin/llvm-cov LLVM_PROFDATA=/usr/lib64/llvm22/bin/llvm-profdata \
  REMO_ALLOW_MISSING_ASSETS=1 cargo llvm-cov --workspace --summary-only
```

The tools' output itself was not kept; the tables above are its digests.
