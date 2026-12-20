# Design: a WebSocket keepalive for idle sessions

Date: 2026-10-19
Status: **decided** and built.
Scope: `remo-proxy`'s relay (`relay` in `src/lib.rs`), one new flag
(`--keepalive-interval`); no change to core, the wasm or the page. The flag is
set where a deployment's path needs it; the proxy default is off.

## The problem it answers

The maintainer connected to testhost over the internet, used the desktop, left it
for an hour, and came back to the login card with `websocket closed with code 1006
(abnormal closure)`. The proxy's own log for that session read `session closed:
… (browser side ended …)`, not `idle`.

Those two facts together name the cause. Code 1006 is what a browser reports when
the TCP connection is lost with no WebSocket close frame (RFC 6455 7.1.5): some
box on the path cut the connection, because a clean close from this proxy carries
a registered code and a reason (1000/1008/1011, `CLOSE_*` in `lib.rs`), never
1006. And the proxy logged `browser side ended`
(`ResetWithoutClosingHandshake`, mapped in `browser_read_failed`), so what it saw
was the browser's socket reset from the far side, not its own idle timer
(`--idle-timeout`, 600 s) firing, which would have logged `idle` and sent a 1000.

So the connection looked cut upstream of testhost, by a stateful middlebox on the
path, a NAT or a firewall, of the kind that drops a TCP connection that has
carried no bytes for some idle window of its own.

Nothing on the path keeps an idle connection warm:

- On a still desktop GNOME Remote Desktop sends almost nothing. Its H.264 stream is damage-driven
  with an infinite GOP (`grd-hwaccel-nvidia.c`: `gopLength =
  NVENC_INFINITE_GOPLENGTH`), so a screen that does not change produces no frame.
- The browser sends nothing when there is no input.
- The proxy relays bytes but sends no keepalive of its own.
- The browser cannot send WebSocket pings itself: the WebSocket API (WHATWG) has
  no ping method; only the runtime and the server can.

The GNOME Remote Desktop clock in the top bar redraws once a minute, which is why the proxy's own
600 s idle timer did *not* fire here (that minute of traffic kept resetting it);
the middlebox's window was shorter than the idle gap, and it won
the race. A quieter desktop would eventually hit the proxy's idle timer too, with
a clean 1000 rather than 1006.

## The decision

The relay sends a WebSocket **Ping** to the browser every `--keepalive-interval`
seconds while the session is open (RFC 6455 5.5.2). A ping is traffic across every
box on the path, so none of them sees the connection as idle; the browser's
runtime answers with a Pong, which is traffic the other way. The maintainer sets
the interval well under the shortest middlebox idle window (30 s in the deployment below).

Who sends it: the proxy, because the browser cannot. The ping goes out from the
server-to-browser arm of the relay, which already owns the write half of the
WebSocket (`ws_sink`); the browser-to-server arm already ignores incoming Pongs
(and Pings, and Text) under its `Ok(other)` arm, so the Pong needs no new code.

### What the ping does not do

- **It does not reset the idle timer.** `--idle-timeout` stays a measure of real
  session traffic (bytes the relay carried), not of keepalive. A relay that
  treated its own pings as activity could never time out a half-dead session, the
  very thing the idle timer is for (`DEFAULT_IDLE_TIMEOUT`'s note). This matches
  the pre-existing rule already recorded at `MAX_WS_WRITE_BUFFER`: "`--idle-timeout`,
  which pings do not reset". So keepalive and the idle timer are independent: the
  ping keeps the *connection* warm; the idle timer still ends a session that
  carries no *data* for its whole window.
- **It does not track Pongs for liveness.** The proxy does not time out a session
  whose Pings go unanswered. Detecting a dead-but-open peer from missing Pongs is
  out of scope; a browser that is truly gone fails the next *write* (the Ping send
  returns an error → `BROWSER_GONE`), and a half-open socket is caught by the idle
  timer as before. Pong-based liveness can be added later if a case needs it.

### The flag

```
--keepalive-interval SECONDS   [default: 0 = off; at most 3600]
```

Off by default (0), like `--max-session-duration`: the proxy is a bespoke
component run behind a gateway (`docs/design/2026-10-09-browser-tls.md`, the
deployment model), so the operator opts in for the paths that need it, and a fresh
proxy's behaviour does not change. The ceiling is 3600 s because the relay arms it
as `interval_at(Instant::now() + period, period)`, an `Instant + Duration` that
panics on overflow (the reason the other timeouts are bounded), and a keepalive
longer than an hour keeps nothing warm that an hour would not. The first ping is
one interval in, not at connect, so a session that ends at once sends none.

## Deployment

The deployment's unit gains `--keepalive-interval 30`, and
`--idle-timeout` is raised from the 600 s default to 14400 (4 hours) so a desktop
left untouched for a few hours is not ended by the proxy's
own backstop while the keepalive holds the middlebox open. The two are separate
levers: 30 s keepalive stops the 1006, and the 4 h idle timer is the ceiling on a
session nobody is using.

## What the deployment showed (2026-10-19)

The keepalive did not stop the drops, and the diagnosis above was wrong on two
counts, found the same day (`docs/design/2026-10-19-reconnect.md`):

- The path over the internet does not go straight to the proxy's host
  but through a tunnel such as Cloudflare's: the tunnel's edge, its
  connector, a gateway on loopback, the proxy. That session's 1006 came
  over that path.
- An untouched desktop is not quiet: about 70 bytes a second each way, no gap
  over 0.7 s, measured on the socket under a live session. No idle timeout on
  the path can end a session that busy, so the pings change nothing there.

The keepalive stays: it costs a two-byte frame every 30 s, and it covers the
one idle case left, Cloudflare closing a WebSocket silent for about 100 s, on
a desktop that really is still. The drops are met instead by a close line that
says how the browser's side ended and by the page reconnecting by itself.

## How it was checked

- `the_relay_pings_an_idle_browser` (`tests/proxy_relay.rs`): a session with a
  short keepalive and no byte moving either way; the browser side receives a
  WebSocket Ping within a few intervals.
- `no_keepalive_means_no_ping`: with the interval off (the default), an idle
  session of the same length receives no Ping, only the idle close when its timer
  comes.
- `a_keepalive_ping_does_not_reset_the_idle_timer`: a session with keepalive on
  and an idle timeout shorter than nothing-else still ends at the idle timer, so
  pings are proven not to count as activity.
- CLI tests (`src/tests.rs`): the flag parses, bounds at 3600, maps 0 to `None`
  and a value to `Some(Duration)` in `session_limits()`.
