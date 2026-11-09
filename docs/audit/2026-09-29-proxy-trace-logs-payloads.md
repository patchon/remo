# Audit: the proxy's websocket library logs frame payloads at `trace` (2026-09-29)

Found by the review of the clipboard's wave 1 proxy track, while
testing that the relay logs no form of a clipboard text. The defect is older than
the clipboard: it held in the proxy as it stood before the clipboard's work.

Status: fixed on 2026-09-29 by the clipboard's wave 2 proxy-logging track.
It adds `LibraryCap` to `remo-log`, which drops every
record above `debug` from outside the `remo_` crates, and has `remo_log::init()`
install the binaries' logger behind it, with `remo-proxy/tests/proxy_logging.rs`
running the binary under `RUST_LOG=trace` and under a
`tungstenite::protocol::frame=trace` directive. It puts `clipboard_log`'s capture
behind the same cap and runs its two tests that were ignored. After the track's
review, the cap is held to the binaries' libraries by name, `proxy_logging.rs`
finds the proxy's own records through the parser it searches a library's with, and
both log tests share one copy of the marker and its forms.

## Finding PRX-TRACE-1: tungstenite's `trace` lines carry every frame, both ways

- **What:** `remo-proxy` relays the browser's WebSocket with tungstenite 0.24, which
  logs each frame it receives and sends at `trace` (`received frame {}` at
  `tungstenite-0.24.0/src/protocol/frame/mod.rs:200`, `writing frame`, `Sending frame:`,
  `Received message`: 13 lines listed by the ignored test
  `no_trace_line_of_its_websocket_library_reaches_the_log` in `remo-proxy/src/tests.rs`
  as the proxy track wrote it). A received frame is printed before its mask comes off
  (`protocol/mod.rs:573`), but the mask key is recoverable: the review took it from the
  TPKT header's known `03 00` and the printed length, and unmasked a 78-byte clipboard
  Format Data Response byte for byte.
- **What leaks under `RUST_LOG=trace`** (or any directive enabling `tungstenite` at
  `trace`): the Client Info PDU with the user's password, every keystroke on the
  fast-path, and, once the clipboard is built, every clipboard text in both directions.
  CLAUDE.md's logging rule and the clipboard's rule (contents never logged, at any level,
  the proxy included) both forbid it.
- **Why the obvious fix is not enough:** `env_filter` 2.0 takes the longest matching
  directive (`directive.rs:13-21`, sorted at `filter.rs:158-162`), so a
  `filter_module("tungstenite", Debug)` added by the binary loses to a user's
  `RUST_LOG=tungstenite::protocol::frame=trace`. The cap has to be a `log::Log` wrapper
  in front of the logger, which drops the library's records above `debug` whatever
  `RUST_LOG` says.
- **Severity:** high for a deployment that turns on `trace` to debug a session, since the
  log then holds the credential; nothing leaks at the default `info` or at `debug`.
- **Fix:** its own track in the clipboard's wave 2 (`docs/design/2026-09-28-clipboard.md`):
  the wrapper in `remo-log` (shared by both native binaries), installed by the proxy's
  `main`, test-first with a test that runs the real binary (`CARGO_BIN_EXE_remo-proxy`)
  under `RUST_LOG=trace` and `RUST_LOG=tungstenite::protocol::frame=trace` and searches
  its stderr for the marker forms; the two ignored tests the proxy track added lose their
  `#[ignore]` once it passes.
