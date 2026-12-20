# Design: a connection the page wakes to, and one reconnect an absence

Date: 2026-12-20
Status: **decided** (the maintainer's ask of 2026-12-20, "resolve this once and
for all", and their choice of one reconnect an absence) and built.
Scope: the page (`static/index.html`, pure helpers in `static/input.mjs`), and
the lab's check of it (`tools/suite/live.py`, `tools/netem_relay.py`). No
change to core, the wasm or the proxy.

## 1. What happened

On 2026-12-19 the maintainer opened their MacBook's lid after a few hours and
found remo's picture black, nothing answering the mouse, and the desktop back
by itself a minute or two later. Read off the page's Logs and testhost's
journal ([the reconnect design](2026-10-19-reconnect.md), What a closed lid
showed):

- The Mac is not simply asleep with its lid closed: macOS wakes it for about a
  minute every quarter hour (hourly at night). At each wake the hidden page
  found its connection dead and reconnected in the background, which it has
  done on a computer since 2026-11-26: nine sign-ins in one afternoon, each
  re-creating GNOME's virtual monitor.
- The connection the page found at lid-open was the one the last of those
  wakes had made, alive on testhost's side and in TCP retransmission backoff:
  testhost had sent data the sleeping Mac never acknowledged, and Linux doubles
  the wait between retransmissions up to two minutes. What the page sent went
  up and was acknowledged, so the mouse reached GNOME; nothing came down until
  testhost's next retransmission. Three clipboard lists GNOME Remote Desktop sent
  at 17:15:28 and 17:15:33, by its own timeouts, reached the page together at
  17:16:14.
- The silence watch said nothing. Its path cadence then armed only after the
  proxy's answers on three readings, and a page hidden for over five minutes
  gets its timers once a minute, so a login made during a brief wake armed it
  at most once. Since the evening of 2026-12-19 the path cadence arms at the
  first ping ([a round trip of our own](2026-11-17-a-round-trip-of-our-own.md),
  4), so such a connection is greyed 3 s and taken for lost 20 s after the
  page is shown.

Twenty seconds of a picture that cannot move, after every lid-open, is still
too long. And a connection that lived through a sleep is never worth waiting
for: any connection whose server sent anything while the computer slept is in
backoff, and a new connection has none.

## 2. The rules

**A connection the page wakes to has 3 s to answer.** A wake is the page shown
again, or a shown page's reading of the half-second tick that comes
`WAKE_GAP_MS` (5 s) or more after the one before it. The gap is read on both
clocks the page has: `performance.now()`, which macOS stops while it sleeps
(Chrome's monotonic clock there excludes sleep), and `Date.now()`, which does
not, so a sleep with the page on screen is a wake too. From a wake, a
connection that hears nothing, no byte and no answer to the ping the page
sends at the wake's own tick, for `WAKE_WAIT_MS` (3 s) is lost: ended as a
silent connection is, its rejoin token kept, and reconnected at once
(`linkWatch`'s `wake`).

- What the wake's own reading counts is not heard: it spans the time away, so a
  connection that died after bytes came in during a brief wake would pass.
  Anything heard from the next reading on ends the wait.
- A ping still waiting from before the wake is the probe: its answer, or any
  byte, ends the wait. One that was sent and never answered is itself the
  sign of a connection in backoff.
- While the browser says it is offline (HTML 8.10.1) the wait starts again at
  each reading, so the 3 s count from when it is online.
- The page hidden again ends the wait. The watch's own conditions hold: a
  visible page, a session the reconnect would mend (Reconnect automatically on,
  outside Use all screens), no redirect under way.
- 3 s: a healthy connection answers far sooner. GNOME Remote Desktop asks for
  a round trip every 70 to 700 ms, a Windows server sends a heartbeat every 1
  to 2 s, and the proxy answers a ping within a round trip, 4 ms on the LAN and
  under 200 ms through Cloudflare. It is the quiet threshold the watch already
  has (`LINK_QUIET_MS`).
- 5 s: a shown page's tick comes late by that much only when the page or the
  computer was suspended, or the page's thread held that long, and a probe
  after a held thread costs nothing.

**A hidden page reconnects once an absence.** A session that went live while
the page was hidden and is lost while the page is still hidden is not
reconnected in the background: its reconnect waits until the page is shown,
and then goes at once (`reconnectGoes`' `unseenSession`). Logs says why. The
maintainer's choice of 2026-12-20, over keeping the background reconnects of
2026-11-25 for every loss: a train's first drop is still mended before the
person looks, and a lid-closed Mac makes one session where it made nine. Shown
again, nothing is held: a session made while the page shows, or lost after
the page was shown, reconnects in the background as before.

## 3. What it costs

- A false wake loss is a rejoin of about a second, into the same session. It
  needs a connection that hears nothing for 3 s after a wake while alive: a
  path so congested that neither the proxy's answer nor a byte gets through,
  or a page whose proxy answers no ping, which since 2026-11-17 is only a page
  served by `--static` from another build. After a sleep it is no loss at all:
  that connection was in backoff.
- After a lid-open the session comes back in about 5 s: the 3 s, the
  reconnect's first delay of 1 s, and the sign-in.
- A second drop while the person is away is mended when they come back, in
  about 2 s, where the background reconnect would have mended it unseen.

## 4. Checks

- `linkWatch` (`static/input.test.mjs`): the page shown again with nothing
  heard is lost at 3 s and not before; anything heard after the wake's own
  reading clears it, and what that reading counts does not; a shown page's
  reading 5 s late on either clock is a wake, and 4.5 s is not; offline holds
  the wait; hidden again ends it; no ping, no wake loss.
- `reconnectGoes`: a hidden page's attempt for a session made unseen is held,
  shown it goes, and nothing else changes.
- Two page runs: a page shown again to a connection that hears nothing is
  rejoined 3 s on, with Logs' line; a session made hidden and lost while still
  hidden waits for the page to be shown, then connects at once.
- In the lab, `live.py reconnect --wake` (`scripts/lab_suite.sh reconnect GUEST
  --wake` in the lab's own scripts): the page signs in through a relay in front of the
  proxy, is told it is hidden, the downlink of every connection then open is
  stalled for two minutes (`stall-down` of `tools/netem_relay.py`, which leaves
  new connections alone, as backoff does), and the page is shown 5 s later. It
  has to be back within `WAKE_BACK_S` (10 s) of being shown, in the same
  session, with presses landing. The build before this change has to fail it:
  its watch ends that connection 20 s after the page is shown.

## 5. Not covered

- A sleep is seen by the page only at its next tick, and a connection the
  sleeping computer's network dropped (a new address, a Wi-Fi that changed)
  already ends with the browser's own close at the first send, as before.
- The second rule holds a reconnect only while the page is hidden. A page left
  on screen while the computer sleeps reconnects at every wake, as before; the
  wake check then finds the last one at once.
- How the lab's result reads is in section 6.

## 6. Measured

On 2026-12-20, on the lab's GNOME Remote Desktop guest (Fedora 45,
GNOME Remote Desktop 51.1) through `scripts/lab_suite.sh reconnect
lab-grd-fedora --wake`, headless Chrome on testhost:

- This change: back 4.5, 4.4 and 4.6 s after the page was shown, 3 runs of
  3, each time in the same session, the scene not started again, its marks
  where they were and presses landing. The time is the wake's own reading,
  at most half a second after the page shows, the 3 s, the reconnect's first
  delay of 1 s and a sign-in of under half a second on the lab's network.
- The build before (`683f5596`, deployed then): back 20.9 s after the page
  was shown, past the 10 s, so the check fails, as it has to: its watch
  took the connection for lost 20 s on.

The first runs could not sign in at all, whichever build: the harnesses'
`type_text` sent a capital's events with no Shift flag, which no keyboard
does, and since 2026-12-18 the page lets go of a modifier an event says is
up ([a modifier the browser never let
go](2026-12-18-a-modifier-the-browser-never-let-go.md)), so every typed
password reached the guest in lower case. Fixed in the harnesses
(`tools/browser_repro.py`, `tools/perf_session.py`); the live checks of
GNOME Remote Desktop and xrdp guests, whose sign-ins are typed, had failed
that way since 2026-12-18.
