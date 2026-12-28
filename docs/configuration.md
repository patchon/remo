# Configuration

This page describes how to configure remo: the proxy's flags, remo-client's
address parameters, what remo-client keeps in the browser, and the proxy's
log.

The [proxy reference](proxy.md) describes every flag in depth, and the
[installation guide](install.md) shows how to start remo with them.

## The proxy's flags

`remo-proxy -h` lists them, and `remo-proxy --help` gives the reasons behind
each; so does the [proxy reference](proxy.md). The proxy's own
default address is `127.0.0.1:8081`, for a gateway on the same machine; the
container and the standalone unit in the [installation guide](install.md) listen on
`0.0.0.0:8443` with HTTPS of their own.

| Flag | Default | Description |
|---|---|---|
| **Help** | | |
| `-h` | | Print every flag with one line each |
| `--help` | | Print every flag with the reasons behind it |
| `--version` | | Print the version and the commit it was built from, such as `remo-proxy 0.1.0 (de68914c 2026-12-20)` |
| `-V` | | The same as `--version` |
| **Listening** | | |
| `--listen <ADDR>` | `127.0.0.1:8081` | The address and port to listen on. Bind another address only on purpose: the proxy signs in nobody. |
| `--static <DIR>` | none: remo-client built into the binary | Serve remo-client's files from this directory instead, for development. A file the directory lacks is a 404. |
| `--tls-cert <PATH>` | none: plain HTTP | A PEM certificate chain to serve HTTPS with, for when nothing in front of the proxy handles TLS. Needs `--tls-key`. |
| `--tls-key <PATH>` | none | The private key for `--tls-cert`, PEM: PKCS#8, PKCS#1 or SEC1, unencrypted |
| **Access control** | | |
| `--allow <HOST[:PORT]>` | none: every server is refused | An RDP server the browser may reach, `name[:port]` or `ip[:port]` (IPv6 in brackets). Repeatable. A name is checked after it is resolved and reaches public addresses only. |
| `--allow-cidr <CIDR[:PORT]>` | none | A network the browser may reach, `net/len[:port]`. Repeatable. The way to let a name reach loopback, private or link-local addresses. |
| `--allowed-origin <URL>` | remo-client from the proxy's own `Host`, and with `--tls-cert` only an `https` one | An origin, `scheme://host[:port]`, allowed to open `/ws`, for remo-client served from another origin than the one the browser reaches the proxy by. Repeatable. A request without an Origin is always refused. |
| `--trusted-proxy <IP\|CIDR>` | none: the header is ignored | A proxy in front of this one whose `X-Forwarded-For` names the client, for the log and for `--max-sessions-per-client`. Repeatable. Name the gateway, not its network. |
| `--show-dial-steps` | off: the browser hears only where the proxy connected, or that it could not | Send the browser every step of reaching the server, failures included, shown in remo-client's Logs. It tells whoever can open a session what the allowlist's names resolve to. |
| `--log-browser-debug` | off: remo-client shows no button that sends them | Write remo-client's debug lines (its layout lines and Statistics), when a user sends them, to the log at `info`, up to 200 a session |
| **The RDP server's certificate** ([choose one](install.md#choose-how-the-browser-checks-the-rdp-server)) | | |
| `--server-pin <PIN>` | none | Trust exactly this key: `sha256//<base64>`, or a PEM file of the server's certificate. Repeatable. Not with `--server-ca` or `--insecure-server-tls`. |
| `--server-ca <PATH>` | none: the system's trust store only | A PEM file, or directory, of CAs the server's certificate may chain to, on top of the system's. Repeatable. |
| `--insecure-server-tls` | off | Check no certificate, only that the server signs the handshake with its key. Not with `--server-ca`. |
| **Limits and timeouts** | | |
| `--max-sessions <N>` | `64` | Sessions at once; past it the next is refused with 503 |
| `--max-sessions-per-client <N>` | `0`, no limit | Sessions one client address may hold at once (an IPv6 address counted by its /64); past it the next is refused with 503 |
| `--max-connections <N>` | 8 × `--max-sessions`, so `512` | TCP connections held open at once; past it new ones wait in the kernel's backlog |
| `--idle-timeout <SECONDS>` | `600` | End a session after this long with no data either way, 1 to 604800 (7 days). It cannot be turned off. |
| `--connect-timeout <SECONDS>` | `10` | Time to resolve the server and connect to it, 1 to 300. Keep it well under 30: remo-client gives reaching the server and the whole sign-in 30 seconds together. |
| `--max-session-duration <SECONDS>` | `0`, no limit | End a session after this long however busy, up to 2592000 (30 days) |
| `--keepalive-interval <SECONDS>` | `0`, off | Ping the browser this often, up to 3600, so a firewall on the way keeps a quiet connection open. A ping does not count as activity for `--idle-timeout`. |

Give every allowlist rule a port, 3389 for RDP. The proxy checks only that the
first bytes each way look like RDP, so a rule without a port also reaches any
other service in its range that answers the same way, and the proxy warns
about each such rule at start-up.

## Address parameters for remo-client

Two parameters in remo's address change remo-client for one visit, for example
`https://remo.example:8443/?log=debug`:

| Parameter | Description |
|---|---|
| `?log=<level>` | Also write remo-client's log to the browser console, at `error`, `warn`, `info`, `debug` or `trace`; `off`, or anything else, writes nothing there. Without it the log is read in remo-client's Logs. |
| `?decoder=<hint>` | Ask the video decoder for `prefer-hardware`, `no-preference` or `prefer-software` for this visit, over the Decoder setting. Another value is named in Logs and ignored. |

In `localStorage`, remo-client keeps up to three entries:

| Entry | What it holds |
|---|---|
| `remo.prefs` | This browser's own settings |
| `remo.connections` | The saved connections with their settings, and for one that opens [one program](client.md#opening-one-program) its name and what to start it with |
| `remo.licenses` | This browser's ID for Remote Desktop licence servers and the licences they gave it, from the first time a server asks for one ([Remote Desktop licences](compatibility.md#remote-desktop-licences)) |

> [!IMPORTANT]
> It never stores a password or anything from the clipboard, and it sets no
> cookies.

## Logging

The proxy writes its log to stderr, which systemd's journal and `podman logs`
collect. Each line is

```text
<UTC time, RFC 3339 to the millisecond> <LEVEL> <module>: <message>
```

with the level one of `ERROR`, `WARN`, `INFO`, `DEBUG` or `TRACE`. Control
characters in a message, other than newline and tab, are written escaped, so a
line cannot drive the terminal. It names the client and the target, and never
what the session carries.

Every way to choose what is logged:

| Setting | Where | What it does |
|---|---|---|
| `RUST_LOG=<level>` | the proxy's environment | `off`, `error`, `warn`, `info`, `debug` or `trace`. Without it, `info`. |
| `RUST_LOG=<level>,<module>=<level>` | the proxy's environment | A level for each module, the most specific winning, for example `RUST_LOG=warn,remo_proxy=debug` |
| `RUST_LOG=<filter>/<text>` | the proxy's environment | Keep only the lines whose message contains the text as written (not a regular expression), for example `RUST_LOG=info/session` |
| The cap on libraries | always | Libraries outside remo log at `debug` at most, whatever `RUST_LOG` says, so a `trace` setting cannot make the WebSocket library print the frames it carries |
| `--show-dial-steps` | a proxy flag | Sends the browser every step of reaching the server, read in remo-client's Logs |
| `--log-browser-debug` | a proxy flag | Writes remo-client's debug lines, when a user sends them from Logs or Statistics, to the proxy's log at `info` |
| Browser notes | always | At each session's start after the first since remo-client was opened, after a reconnect for example, remo-client sends a line saying how the session before ended (how long it was up, why it ended, its video numbers), written at `info`, at most 4 a session; never a password, clipboard content, the user name or anything the server sent |
| remo-client's Logs | remo-client: Settings → Logs before connecting; in a session, Settings on the session bar → Logs | Every line of remo-client at `debug` and above, of the last attempt and the session, with Copy |
| `?log=<level>` | remo's address | The same lines in the browser console too, at that level, `trace` included |

One whole session at `debug`: remo-client loaded, a sign-in at
GNOME Remote Desktop's login screen, the hand-over to the user's desktop (GNOME Remote Desktop
moves the connection twice in one sign-in, and each move is a new
WebSocket), a sign-out, and the proxy stopped. Run as
`RUST_LOG=debug remo-proxy --listen 127.0.0.1:9620 --allow 127.0.0.1:3389 --server-pin sha256//AbC...=`:

```text
2026-11-22T09:27:03.248Z INFO  remo_proxy: allowing target 127.0.0.1/32:3389
2026-11-22T09:27:03.248Z INFO  remo_proxy: no --allowed-origin given: /ws accepts only an Origin equal to the Host the request was sent to
2026-11-22T09:27:03.248Z INFO  remo_proxy: at most 512 concurrent connections and 64 sessions, each given 10s to reach its target and ended after 600s without data
2026-11-22T09:27:03.249Z INFO  remo_proxy: listening on http://127.0.0.1:9620
2026-11-22T09:27:04.596Z INFO  remo_proxy: http "GET" "/" -> 200 for 127.0.0.1:49434 in 38.4µs
2026-11-22T09:27:04.609Z INFO  remo_proxy: http "GET" "/robot-at-laptop.webp" -> 200 for 127.0.0.1:49434 in 23.6µs
2026-11-22T09:27:04.609Z INFO  remo_proxy: http "GET" "/robot-peeking.webp" -> 200 for 127.0.0.1:49450 in 4.2µs
2026-11-22T09:27:04.615Z INFO  remo_proxy: http "GET" "/robot-saved.webp" -> 200 for 127.0.0.1:49450 in 16.9µs
2026-11-22T09:27:04.615Z INFO  remo_proxy: http "GET" "/robot-error.webp" -> 200 for 127.0.0.1:49434 in 4.1µs
2026-11-22T09:27:04.626Z INFO  remo_proxy: http "GET" "/robot-flying.webp" -> 200 for 127.0.0.1:49434 in 59.0µs
2026-11-22T09:27:04.627Z INFO  remo_proxy: http "GET" "/robot-reconnecting.webp" -> 200 for 127.0.0.1:49450 in 4.7µs
2026-11-22T09:27:04.674Z INFO  remo_proxy: http "GET" "/pkg/rdp_wasm.js" -> 200 for 127.0.0.1:49450 in 21.8µs
2026-11-22T09:27:04.675Z INFO  remo_proxy: http "GET" "/input.mjs" -> 200 for 127.0.0.1:49434 in 7.9µs
2026-11-22T09:27:04.675Z INFO  remo_proxy: http "GET" "/store.mjs" -> 200 for 127.0.0.1:49454 in 7.0µs
2026-11-22T09:27:04.702Z INFO  remo_proxy: http "GET" "/pkg/rdp_wasm_bg.wasm" -> 200 for 127.0.0.1:49434 in 23.5µs
2026-11-22T09:27:04.711Z INFO  remo_proxy: http "GET" "/favicon.ico" -> 200 for 127.0.0.1:49454 in 39.8µs
2026-11-22T09:27:04.740Z INFO  remo_proxy: http "GET" "/proxy.json" -> 200 for 127.0.0.1:49434 in 13.1µs
2026-11-22T09:27:04.741Z INFO  remo_proxy: http "GET" "/version.json" -> 200 for 127.0.0.1:49454 in 14.1µs
2026-11-22T09:27:04.749Z INFO  remo_proxy: http "GET" "/video-worker.mjs" -> 200 for 127.0.0.1:49454 in 23.3µs
2026-11-22T09:27:04.764Z INFO  remo_proxy: http "GET" "/input.mjs" -> 200 for 127.0.0.1:49454 in 21.0µs
2026-11-22T09:27:04.834Z INFO  remo_proxy: websocket client 127.0.0.1:49460 connected, requesting target="127.0.0.1:3389"
2026-11-22T09:27:04.835Z INFO  remo_proxy: http "GET" "/ws" -> 101 for 127.0.0.1:49460 in 114.5µs
2026-11-22T09:27:04.835Z INFO  remo_proxy: session opened: 127.0.0.1:49460 -> "127.0.0.1:3389"
2026-11-22T09:27:04.835Z DEBUG remo_proxy: [127.0.0.1:49460 -> "127.0.0.1:3389"] policy sent: Pins, 1 entries, 51 bytes
2026-11-22T09:27:07.573Z DEBUG tungstenite::protocol: Received close frame: None
2026-11-22T09:27:07.573Z DEBUG tungstenite::protocol: Replying to close with Frame { header: FrameHeader { is_final: true, rsv1: false, rsv2: false, rsv3: false, opcode: Control(Close), mask: None }, payload: b"" }
2026-11-22T09:27:07.573Z DEBUG remo_proxy: [127.0.0.1:49460 -> "127.0.0.1:3389"] browser closed the websocket
2026-11-22T09:27:07.573Z INFO  remo_proxy: session closed: 127.0.0.1:49460 -> "127.0.0.1:3389" (browser side ended, close frame without a code, browser -> server 39 frames / 4853 bytes, server -> browser 65 frames / 353332 bytes)
2026-11-22T09:27:07.577Z INFO  remo_proxy: websocket client 127.0.0.1:49462 connected, requesting target="127.0.0.1:3389"
2026-11-22T09:27:07.577Z INFO  remo_proxy: http "GET" "/ws" -> 101 for 127.0.0.1:49462 in 128.6µs
2026-11-22T09:27:07.578Z INFO  remo_proxy: session opened: 127.0.0.1:49462 -> "127.0.0.1:3389"
2026-11-22T09:27:07.578Z DEBUG remo_proxy: [127.0.0.1:49462 -> "127.0.0.1:3389"] policy sent: Pins, 1 entries, 51 bytes
2026-11-22T09:27:19.896Z DEBUG tungstenite::protocol: Received close frame: None
2026-11-22T09:27:19.896Z DEBUG tungstenite::protocol: Replying to close with Frame { header: FrameHeader { is_final: true, rsv1: false, rsv2: false, rsv3: false, opcode: Control(Close), mask: None }, payload: b"" }
2026-11-22T09:27:19.896Z DEBUG remo_proxy: [127.0.0.1:49462 -> "127.0.0.1:3389"] browser closed the websocket
2026-11-22T09:27:19.896Z INFO  remo_proxy: session closed: 127.0.0.1:49462 -> "127.0.0.1:3389" (browser side ended, close frame without a code, browser -> server 234 frames / 13261 bytes, server -> browser 267 frames / 408859 bytes)
2026-11-22T09:27:19.899Z INFO  remo_proxy: websocket client 127.0.0.1:48130 connected, requesting target="127.0.0.1:3389"
2026-11-22T09:27:19.899Z INFO  remo_proxy: http "GET" "/ws" -> 101 for 127.0.0.1:48130 in 160.6µs
2026-11-22T09:27:19.899Z INFO  remo_proxy: session opened: 127.0.0.1:48130 -> "127.0.0.1:3389"
2026-11-22T09:27:19.900Z DEBUG remo_proxy: [127.0.0.1:48130 -> "127.0.0.1:3389"] policy sent: Pins, 1 entries, 51 bytes
2026-11-22T09:28:13.265Z DEBUG remo_proxy: [127.0.0.1:48130 -> "127.0.0.1:3389"] server closed the connection
2026-11-22T09:28:13.265Z DEBUG tungstenite::protocol: Received close frame: Some(CloseFrame { code: Normal, reason: Utf8Bytes(b"server side ended") })
2026-11-22T09:28:13.265Z INFO  remo_proxy: session closed: 127.0.0.1:48130 -> "127.0.0.1:3389" (server side ended, browser -> server 1456 frames / 69149 bytes, server -> browser 2463 frames / 2045827 bytes)
2026-11-22T09:28:13.274Z INFO  remo_proxy: http "GET" "/favicon.ico" -> 200 for 127.0.0.1:59852 in 16.7µs
2026-11-22T09:28:19.207Z INFO  remo_proxy: http "GET" "/sw.js" -> 200 for 127.0.0.1:59852 in 22.2µs
2026-11-22T09:28:22.354Z INFO  remo_proxy: stopping on SIGTERM: open sessions end with the process
```
