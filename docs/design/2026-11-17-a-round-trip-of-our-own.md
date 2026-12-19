# A round trip of our own

Decided 2026-11-17, the maintainer's ask after SC-18 of
`docs/audit/2026-11-16-server-compatibility.md`: "fix all things that you
list as open". Two of them need a round trip the server does not give:

- **xrdp measures nothing.** It gives the session no message channel, so
  it sends no RTT Measure Request and no Network Characteristics Result
  (MS-RDPBCGR 2.2.14). On xrdp the bar's signal is unlit, Statistics'
  Connection says `Not measured yet`, Monitor's Round trip has no point,
  Typing's Automatic never switches, and the watch for a silent
  connection never arms.
- **A Windows server's reports do not show a stall.** Typing through a
  relay that added 40 ms and held everything for 1.5 s and later for 3 s,
  its results came about every 7 s, their average 43 to 46 ms but for one
  of 94. Automatic switches on a reported round trip of 300 ms, so it does
  not switch on Windows.

## What was considered

RDP has no echo a client may send. The round trip is the server's to
measure (2.2.14), and so is the heartbeat (2.2.16). What a client can
send that draws an answer is each wrong for this:

- A Refresh Rect (2.2.11.2) draws a picture: its time is the server's
  drawing, and it counts as a picture shown.
- A Shutdown Request (2.2.2.1) is answered with a denial only while a
  user is signed in; at a sign-in screen the server ends the connection.
- A second Control or Font List PDU, or an MCS Channel Join after the
  connection sequence, is answered by xrdp, as read in its source, and
  is out of sequence everywhere: what a server this tree has not met
  does with one is not known, and one that ends the session for it costs
  far more than the number is worth.

So the echo is not RDP's. The page already talks to the proxy beside the
relay, in websocket Text messages (`NOTE: `, `DEBUG: `, the proxy's
`STEP: `), and those ride the session's own connection.

## The echo

1. **The page asks, the proxy answers.** During the relay, once the
   target's first byte has passed, a Text message `PING: <n>`, `n` one to
   ten decimal digits, is answered with the Text message `PONG: <n>`.
   Anything else after `PING: ` is ignored as any other text is.
2. **It rides the session's connection, in order.** The answer is sent
   by the arm that sends the server's bytes to the browser, behind
   whatever it is sending, so a connection that stalls holds the answer
   as it holds the picture. That is what is measured.
3. **Bounded.** At most one answer waits: a ping that comes while one
   does is dropped. It is not activity (`--idle-timeout` stays a measure
   of the relay's traffic), nothing of it is relayed, counted or logged
   above `trace`, and the answer is never longer than what was asked.
   No flag: it tells the page nothing the dial's `connected to … in n ms`
   step does not, and a page that never asks is never answered.
4. **What it measures.** The path from the browser to the proxy and
   back, through whatever stands between them (a gateway, a tunnel), and
   the page's own delay in reading the answer, as a server's measurement
   includes the page's delay in answering. Not the proxy's leg to the RDP
   server: the proxy is a pipe there and reads nothing. In the documented
   deployment the proxy stands beside the server, and that leg is the
   dial's few milliseconds.

## The wasm

`PathProbe` (`remo-wasm/src/probe.rs`, pure, tested natively) keeps one
ping outstanding at a time: `ask(now)` gives the next number to send
unless one waits; `answered(n, now)` takes its answer, the round trip the
time between, and counts it; an answer to any other number is ignored.
The controller's `Link` holds one, started over at every socket (a
redirect's, a reconnect's), and:

- `RdpController.ping()` asks, on the page's half-second tick, through
  `socket::send_note`, the one place a note leaves the crate;
- the socket's `onmessage` routes `PONG: <n>` to it (`TextRoute::Pong`);
- `path_round_trip_ms()`, `path_round_trips()` (how many, for telling a
  fresh one) and `path_waiting_ms()` (how long the outstanding ping has
  waited) are what the page reads.

Time is the page's `performance.now()`, read where the ping is sent and
where its answer is routed.

## The page

Two measurements, each named for what it is.

1. **Which one is the connection's.** The server's own, while the server
   measures on a clock of its own (it has asked unprompted on three
   readings this login, the watch's own evidence: gnome-remote-desktop).
   Otherwise the path's, once it has answered: xrdp, and a Windows
   server, whose reports are rare and blind to a stall. With neither, the
   server's last word if it has one. The bar's signal, Statistics'
   Connection and Monitor's Round trip all go by that one choice
   (`roundTripSource` in `store.mjs`).
2. **Said for what it is.** A path measurement reads `Good (42 ms to the
   proxy)` in Statistics' Connection and the signal's words; Statistics'
   Network also has a row for each measurement that exists, `Round trip
   to the proxy` and `Round trip the server reports`, the latter with its
   age.
3. **Typing's Automatic goes by either.** A stall is a fresh server
   report of 300 ms or more, a path answer of 300 ms or more, or a ping
   that has waited 300 ms. Calm reports are fresh ones of either kind
   (`typingFeed` in `store.mjs`, in front of `autoTyping`, whose rule
   stands).
4. **The watch for a silent connection has a third cadence.** A
   connection the page has pinged and that then hears no answer and no
   byte for 3 s is quiet, and for 20 s is lost, whatever the server. The
   server's own cadences (unprompted requests, heartbeats) stay, judged
   apart by what the server sends alone, since the proxy answers a ping
   while the server behind it is gone. Until 2026-12-19 the path's
   cadence was armed as the server's are, by answers on three readings;
   it is armed by the first ping since, because the proxy that served the
   page answers every ping, so there is no burst to tell a cadence from,
   and because a login made while the page was hidden has had its
   readings a minute apart or none (Chrome's intensive throttling), so a
   watch armed by readings never armed for it and a connection half dead
   when the lid was opened went unjudged for the minute or two until TCP
   gave it up ([the reconnect design](2026-10-19-reconnect.md), A page in
   the background). The path's silence is counted from the first ping,
   not before it.

## Not done

- The proxy's leg to the server is not measured. `TCP_INFO` would give
  the kernel's estimate for it, and needs either `unsafe` or a new
  dependency in the proxy.
- No per-server probing inside RDP (above).

## How it is checked

- `make check`: the proxy's relay tests (a ping answered in order, one
  waiting at most, none before the target's first byte, not activity),
  the grammar guard, `PathProbe`'s tests, the page's rules.
- On the lab: xrdp as a temporary account reads a rating and its
  millisecond count; the lab's proxy stopped under it greys and then
  ends and reconnects; typing on Windows through the stalling relay
  switches Automatic to whole key presses; gnome-remote-desktop reads its
  own measurement as before.

## A ping before the server's first byte (2026-11-24)

The proxy answers no ping before the target's first byte has passed, and
says nothing of one it drops; the probe keeps one ping waiting at a time.
So a ping the page's tick sent in the some hundred milliseconds between a
socket opening and its server's first byte waited for ever, and that
connection had no round trip to the proxy for its life: a redirected
login's socket is open under the tick, and gnome-remote-desktop's remote
login is two redirects. Found when a paste's watch, which reads the same
probe, had nothing to go by in one run of two
(`2026-11-24-a-text-that-arrives-late.md`, 12). `Link::ping` sends none
before the connection's handshake has run, which follows the server's
first bytes.
