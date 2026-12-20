# Design: reconnect by itself, and a close line that says how the browser left

Date: 2026-10-19
Status: **decided** and built.
Scope: the page (`static/index.html`, pure helpers in `static/input.mjs`, the
preference in `static/store.mjs`) and one clause of the proxy's close line
(`remo-proxy/src/lib.rs`). No change to core or the wasm.

## What it answers

The maintainer's sessions over the internet still ended after 10 to 20 minutes with the
keepalive on (`docs/design/2026-10-19-websocket-keepalive.md`, whose diagnosis
this corrects there). The investigation the same day found:

- The path over the internet does not go straight to the proxy's host but
  through a tunnel such as Cloudflare's: browser, the tunnel's edge (with its
  sign-in), the tunnel, its connector, a gateway on loopback, the proxy.
- An untouched desktop is not quiet: the socket under a live session carried
  about 70 bytes a second each way, with no gap over 0.7 s in 2.5 minutes, so
  no idle timeout anywhere on the path can be what ends it.
- Of the day's long sessions, two ended at a proxy restart (a deploy); the
  others, at 10.1, 19.5 and 56.4 minutes, ended from the browser's side: the
  proxy logged `browser side ended`, the gateway no timeout, the tunnel's
  connector no lost link, and the edge's sign-in lasts 24 hours.

So something between the browser and the tunnel's edge, or the browser or the
laptop, ends a busy connection, and the proxy's host cannot see which. Two changes follow:
the proxy says how the browser's side ended, which tells a tab that closed from
a connection cut on the way; and the page reconnects by itself after a
connection lost, whatever cut it.

## The close line

When the browser's side ends a session, the proxy's `session closed` line says
how, after the reason:

- `browser side ended, close code 1001`: the browser sent a Close frame with
  that code (RFC 6455 7.4): 1001 is a page going away (a tab closed, discarded
  or navigated), 1000 a page that disconnected.
- `browser side ended, close frame without a code`: a Close frame with none.
- `browser side ended, no close frame`: the stream ended with no Close frame,
  a connection cut somewhere between the browser and the relay.

The Close frame's reason text is never logged: it is the page's to write, and
the logging conventions log codes, counts and sizes. A reset stays `browser
side failed`, as it was (PX-8).

## The reconnect

**When.** After a session that was live ends with a lost connection, and the
preference is on, and outside Use all screens. A lost connection, read off the
end's text (the wasm's `describe_close` writes `websocket closed with code N`
in one place, `remo-wasm/src/socket.rs`, and a guard holds the page's
reading to it):

- 1006, the browser's code for a socket that died without a Close frame;
- 1001, going away, which a proxy or an edge restarting sends;
- 1011 with the proxy's reason `server side failed`, the target's leg broken;
- the wasm's `timed out after 30s waiting for the proxy to open the
  connection`, a reconnect made before the network is back.

Not after a deliberate end: 1000 (the server ended the session, the proxy's
idle or max-duration), 1008 (a refusal, or a page of another build that must
reload), a login refused (a password changed is not mended by trying again),
the page's own Disconnect. Not in Use all screens, whose windows open only on a
user's gesture (CLAUDE.md, Use all screens).

**How.** The session view stays: the bar says `connection lost (code 1006);
reconnecting in 2 s, attempt 2 of 8`, and its Disconnect stops it and shows the
card. Each attempt is a Connect as the card stands (its fields, the password
still in its field, the session options that write onto it), so the session
comes back as it was asked for. A reconnect attempt that fails with a lost
connection waits for the next delay; one that fails otherwise, or the last one,
gives up and shows the card with why. Delays: 1, 2, 5, 10, 15, 30, 30 and 30
seconds, about two minutes in all, which covers a blip and a laptop waking. A
session that comes back says `reconnected` and starts the count over.

*Amended 2026-10-23 (the maintainer's decision, DEC-REQ-001 of the audit of
2026-10-22):* the one exception to "as the card stands" is the Desktop size. An
attempt asks for the size the session was running, which the bar's Display
popover may have changed from the card's, since the session it rejoins is still
at that size and the card's would resize it back after a blip. The card keeps
its own choice: a Connect from it after the session ended asks for the card's.

*Amended 2026-11-06 (R1-40 of the release review,
`docs/audit/2026-11-06-release-review/`):* the second exception is a clipboard
switched off for the session (Paused, `docs/design/2026-10-22-clipboard-paused.md`).
Every attempt, the one afresh after a rejoin GNOME Remote Desktop did not take included, asks
for it paused and keeps the direction it will resume, since the session it
brings back had stopped sharing and said so; the card's direction would have
turned sharing back on with nothing said but `Reconnected`. A Connect from the
card after the session ended asks for the card's direction.

*Amended 2026-11-06 (R1-03 of the release review):* the third is Mute. Every
attempt keeps the sound muted or not as the person left it, from the speaker
or the slider, where each one set it from Start muted again: a session muted
for a call came back playing, and one unmuted under Start muted came back
silent, with nothing said but `Reconnected`. A Connect from the card starts as
Start muted says.

*Amended 2026-11-06 (R2-04 of the release review):* while it waits or an
attempt connects, the desktop's canvas, which keeps the focus, still cancels
what it cancels in a live session, the keys, the wheel, a press and the back and
forward buttons, and sends nothing, there being no session to send to: left to
the browser, its own shortcuts ran under the session view (a reload, find,
Ctrl+W in full screen closing the tab, Ctrl+wheel's zoom, which the session then
reconnected at, back). The card cancels none of them.

*Amended 2026-11-06 (R2-19 of the release review):* **a connection gone
silent is a lost one.** A TCP connection that dies with no FIN or RST reaching
the browser (a laptop woken on another network, an address that roamed) fires
no close event until the operating system gives up, minutes later (Chromium's
45 s keepalive and the kernel's probes, about 7.5 minutes idle, or some 15 of
retransmissions once a key waits for its acknowledgement), and the session sat
frozen and Connected meanwhile, though GNOME Remote Desktop's round-trip requests (MS-RDPBCGR
2.2.14.1.1), which come every 70 to 700 ms on a still desktop as on a busy
one, had stopped within the first second. The page now watches for it,
one rule (`linkWatch` in `input.mjs`) over the half-second tick's readings of
the inbound byte total and the login's request count: in a session the
reconnect would mend (its switch on, outside Use all screens), on a visible
page, with no redirect under way, a connection whose server asked on three
readings of this login, the last request within 2 s of the last byte, and that
then hears nothing, no request and no byte, for 20 s of readings each on time,
is ended by the page as lost (`{ kind: 'lost' }`, the line `the connection went
silent: nothing heard from the server for 20 s` in Logs), its rejoin token kept,
and the reconnect runs as for a 1006. 20 s is about 28 times the longest gap
measured between GNOME Remote Desktop's requests, so a stall the network recovers from is let
be, and a wrong call costs a rejoin, which lands back in the session. A hidden
page, a reading more than a second late (a blocked thread, a laptop asleep), a
redirect and a new login, whose count starts at 0, start the count over; a
server that asked only while connecting never arms it, so its still desktop is
not taken for a dead connection, a redirected login's included: the watch
starts afresh at that login's sign-in, as the first login's does at go-live
(T1-18 of `docs/audit/2026-11-06-release-review/`). The ending task's own word on its end, when
its socket at last closes, goes nowhere: the page has done with its attempt.
Not checked against a dead link at the desk yet.

**The preference.** `Reconnect automatically`, in Preferences (this browser,
`remo.prefs`), on by default: the maintainer asked for it to be optional, and
the behaviour is what the loss calls for. The prefs store `reconnect: false`
only when it is off, so a browser's existing prefs read as on, as an
`allScreensTab` left out reads as the platform's default.

**What it keeps.** The password stays where it was, in the card's field for
the life of the page, as it did before; nothing new is stored.

## How it was checked

- The proxy: a browser that sends Close 1001, one that sends a Close frame
  with no code, and one whose connection ends with none each get their clause.
- The page: the classification and the delays are pure (`connectionLost`,
  `reconnectPlan`) and tested on their own; the flow runs in the fake page:
  a live session lost with 1006 stays on screen and connects again after the
  delay; a reconnect that fails with 1006 waits for the next; one refused gives
  up; 1000, the preference off and Use all screens show the card; Disconnect
  stops a wait. The preference survives a round trip and reads absent as on.

## A page in the background (2026-10-20)

Asked for by the maintainer after a phone's session dropped when Chrome went
to the background (Android cuts a background tab's connections, which no page
can prevent) and came back slowly. Chrome throttles a hidden page's timers,
and a network a phone has just left fails every attempt made meanwhile, so
the eight attempts could be spent, or still be waiting, by the time the page
is looked at again.

- **A reconnect does not go while the page is hidden.** A delay that runs out
  while the document is hidden (HTML's `visibilityState`) holds the attempt
  until the page shows again; the count does not move.
- **Shown again, a waiting reconnect goes at once**, whether its delay has run
  out or not, so the session is coming back by the time the person looks.
- **A socket that never opens is lost too, for a reconnect.** The first check
  in Chromium, the proxy restarted while a reconnect waited, showed the attempt
  failing with `websocket error before open` (the proxy, or the gateway's 502, not
  there yet) and the page giving up at once. A reconnect is only ever made to
  the address a session was live at a moment ago, so a socket that errors or
  closes before it opens there is the network or the proxy not back yet:
  `connectionLost` reads the wasm's `websocket error before open` and
  `websocket closed before open` as lost, which a first Connect never consults.
  The same holds for a redirect's socket during a reconnect.
- The rule is one pure function, `reconnectGoes(cause, hidden)` in
  `input.mjs`: the timer's firing goes only on a shown page, the page shown
  again always goes.
- **So is a server not back yet** (2026-11-06, R1-49 of
  `docs/audit/2026-11-06-release-review/`). After the target's leg broke
  (1011 `server side failed`, GNOME Remote Desktop crashing and systemd restarting it), the
  reconnect's first attempt can find the server not listening yet, and the
  proxy closes 1011 `target unavailable`, its dial refused. During a
  reconnect that is the connection still lost, for the same reason as a
  socket that never opens: the next delay waits, and a rejoin keeps its
  token, since GNOME Remote Desktop never saw it (`reconnectPlan`, `rejoinDropped`). Until
  then the token was dropped, an attempt went at once without it, met the
  same refusal and gave up, so the eight attempts over two minutes were one
  or two in a second. A first Connect and a live session's end are as they
  were: the card says the server can't be reached.

## A page in the background, on a computer (2026-11-25)

The maintainer, on a train with a shaky connection: the session's tab was
behind another when the connection broke, and coming back to it meant
watching the reconnect begin. "Can we actually be proactive and reconnect in
the background so the user doesn't have to wait for it?"

What kept a hidden page from trying (above) was a phone's case, and its cost
was the count: eight attempts spent unseen on a network that was gone, and a
failure card to come back to. So the count is what changes, and a phone
stays as it was.

- **On a computer a hidden page tries.** A delay that runs out while the
  document is hidden goes, as on a shown page (`reconnectGoes`), unless the
  screen is a touch screen (`touchScreen`: Android cuts a background tab's
  connections, and the tries would cost battery for nothing), the browser
  says it is offline (`navigator.onLine`, HTML 8.10.1), the hidden tries
  are used up (below), or the lost session was itself made while the page
  was hidden and lost before it was shown: since 2026-12-20 a hidden page
  reconnects once an absence ([a connection the page wakes
  to](2026-12-20-a-wake-check.md)). Then it is held until the page shows, as
  before.
- **An attempt made unseen that is lost again does not count.** The count of
  eight is of attempts a person could have watched: a lost attempt that
  began on a hidden page leaves the count where it was. While the page is
  still hidden the next comes at a shown page's pace at first (2, 5, 10 and
  15 s after the first four), so that a cut of a few seconds is mended as
  soon as on a shown page, and every `RECONNECT_HIDDEN_MS` (20 s) from then
  on; if the page shows meanwhile it goes at once (`reconnectPlan`'s
  `unseen` and `tries`). A refusal ends the reconnect as it does on a shown
  page.
- **At most `RECONNECT_HIDDEN_TRIES` (60) unseen tries a loss**, about
  nineteen minutes of them: a server switched off for the night is not
  asked every twenty seconds until morning. Past them the next is held until
  the page shows.
- **The browser saying it is back online sends a waiting attempt at once**,
  hidden or shown (the window's `online` event), under the same rule.
- **Shown again, a waiting reconnect goes at once**, as before, and what it
  makes from there is counted.

What it does not reach. A connection that goes silent with no close from the
browser is found only by the watch (above), which judges on a shown page
alone, its readings on a hidden page being late: such a session is still
found lost when the tab shows. And Chrome runs a hidden page's timers once a
second, and once a minute from five minutes hidden (its intensive
throttling), so the twenty seconds are a minute for a tab long hidden.

Checked by `live.py reconnect --hidden` (the page told it is hidden before
the cut, and back while it still is), with `--hidden-offline` as its own
check, which has to fail.

### What a closed lid showed (2026-12-19)

The maintainer's MacBook, lid closed for hours with a session open, is not
simply asleep: macOS wakes it briefly every quarter hour or so (hourly at
night), and at each wake the hidden page found its socket dead and
reconnected in a second, nine sign-ins in an afternoon in testhost's
journal, each re-creating GNOME's virtual monitor; the Mac slept again
within a minute, and nginx's TCP gave the connection up about 16 minutes
later ("browser side ended, no close frame"). Opening the lid then found the
connection made at the last wake alive on testhost but in TCP retransmission
backoff, Linux doubling the retry interval up to two minutes while the Mac
slept: the Mac's own segments were acknowledged, so the mouse moves reached
GNOME, but nothing came down until testhost's backed-off retransmit fired, a
minute or two of a black picture with no reaction. Read off the page's Logs
(a sign-in at 17:13:48 while hidden, three clipboard lists GNOME Remote Desktop
sent at 17:15:28 and 17:15:33, by its own timeouts, delivered at 17:16:14)
and testhost's journal. Before 2026-11-26 a closed lid made no sessions and
opening it fired one fresh connection at once, which is the behaviour the
maintainer remembered.

The silence watch said nothing because its path cadence armed only after
answers on three readings, and a page hidden for over five minutes gets its
timers once a minute, so a login made during a 45-second wake produced at
most one reading. Since 2026-12-19 the path's cadence is armed by the first
ping ([a round trip of our own](2026-11-17-a-round-trip-of-our-own.md), 4),
so at lid-open the picture greys after 3 s and the connection is rejoined
after 20 s. Since 2026-12-20 a connection the page wakes to has 3 s to
answer, and a hidden page reconnects once an absence, so a lid-closed Mac
makes one session where it made nine and lid-open is back in about 5 s ([a
connection the page wakes to](2026-12-20-a-wake-check.md)).

## A copy made on the way back (2026-12-04)

The maintainer, from the phone: text copied in another app and pasted on
the remote desktop gave the text copied before it, "it just pastes old
buffer". The proxy's journal had both of their returns to the page as
reconnects (`page hidden, online; back after 1 attempt, 7.6 s later`).

A phone does this at every return from another app that lasted more than
a few seconds. Android cuts a hidden page's connection, so the page shown
again reconnects; and in a session that syncs the clipboard automatically,
Chrome says `clipboardchange` once, as the page gets the focus again
(`docs/design/2026-09-28-clipboard.md`, spike B), which is that same
moment. The page read the clipboard only where there was a session to
offer it to (`autoReading`), so the copy was heard and dropped, nothing
said it again once the session was back, and the remote desktop went on
holding the text offered before: GNOME Remote Desktop fetches an offered
text at once, and GNOME keeps it when the connection that offered it goes.
A keyboard's Ctrl+V mends that by itself, since its paste event offers
this computer's clipboard then and there; a paste made on the remote
desktop's side, a phone's row of keys or the remote desktop's own Paste,
has no paste event here.

The copy is automatic mode's to carry, so it is now offered once the
session is back:

- **What is kept is that a copy was heard, never its text** (`autoMissed`,
  the view it was heard in): while a reconnect waits or logs in, or a
  login under way, a redirect's, has not said whether it has the channel
  (`autoAwaitsSession`), in a session whose automatic mode would read but
  for that.
- **It is read once the session can take it** (`autoCatchUp`): live, its
  login's channel there and its clipboard started (core's first Monitor
  Ready, SC-10), the window it was heard in focused, which a read needs.
  Tried at the clipboard's start, at go-live and at a window's focus. What
  is read is what the clipboard holds then, by the read automatic mode
  makes for any copy, and it is offered as any copy is.
- **Only to the session that was coming back.** A login without the
  channel drops it; so do the card (a reconnect given up, Disconnect), a
  Connect from the card, and a change of what is shared. A session still
  offers nothing of this computer's as it starts (the first Format List is
  always empty), a copy made while its first login runs included.

Checked by page runs that fail without it, and against the lab's
GNOME Remote Desktop 51.0 by `live.py clipboard --away`: in a session that
syncs automatically, a text is copied here and pasted there by keys alone,
the connection is cut, another text is copied here while it is down, and
once the page is back the guest's paste, by keys alone again, has to be
that text. With the page as it was: nothing offered once back, and the
guest pasted the text from before the cut. With this: 3 runs of 3 pass.
`--away-no-copy` makes no copy during the cut and has to fail, and does.
Not measured on a phone itself, whose Chrome I could not drive that day:
that its `clipboardchange` comes while the reconnect is under way is read
off the journal's two reconnects and the page's code, not off the phone.

### What the page counts of it (2026-12-07)

On the phone pasting still did not work (the maintainer, 2026-12-07). The
proxy's journal had both returns as reconnects again (`page hidden,
online; back after 1 attempt`, 4.1 and 3.5 s later), and says nothing of
what the phone's Chrome did between: whether it said a copy was made at
all, in which window state, whether the read was let through. So the page
now counts each step of automatic mode's, since the page started and
never by a session, since a copy is heard during a reconnect and read
after it (`autoSteps` in `index.html`, `autoStepsRows` in `store.mjs`,
three rows at the end of Statistics' Clipboard, which Send to the server's
log sends with the pane):

- **This browser**: whether it says when a copy is made here
  (`clipboardchange` on `navigator.clipboard`), and whether the page may
  read the clipboard without asking (the clipboard-read permission).
- **Copies heard**: how many, and of them how many while a session was
  coming back (kept for its return), in a window without the focus (not
  read), or with no session to offer them to.
- **Clipboard reads**: how many, and of them how many once a session was
  back, refused by the browser, offered to the remote desktop, or found to
  be the page's own write.

Counts and outcomes alone, as everything of the clipboard's. The lab's
`live.py clipboard --away` prints the three rows as a desktop Chrome has
them, to read a phone's against.

### Lists that cross (2026-12-07)

The first run of the lab's check with those rows failed, where it had
passed every time before: the copy made during the cut was heard, kept,
read and offered once back (`Copies heard 2, 1 while reconnecting`,
`Clipboard reads 2, 1 once reconnected, 2 offered`), and the guest pasted
nothing. The page's log of that login's clipboard, core's lines:

```
26.089  Format List of 0 formats sent              the login's first list
26.097  Format List of 1 format sent, offering 104 bytes     the copy
26.100  the server answered the first Format List
26.101  server Format List of 1 formats, ids [13]
26.101  the remote clipboard moved on: the offer is forgotten
26.103  the server asked for format 13, answered FAIL
26.401  the server asked for format 13, answered FAIL        the paste
```

GNOME Remote Desktop announces the clipboard it holds straight after it
answers a connection's first list: the list at 26.101, of the text it
kept from before the cut. Core took every server list for a newer copy on
the remote desktop and forgot its own offer at it. But this list was sent
before the server had read the offer: a static channel delivers in order,
and a Format List's recipient "has to update its local system clipboard
... and then send the Format List Response PDU in response" (MS-RDPECLIP
1.3.2.2.1; 3.1.5.2.2, "the recipient MUST send a Format List Response
PDU"), so a server list that comes before the answer to our list is older
than our list there. The server then read the offer, put it over its own
clipboard and asked for its text, twice, and was told FAIL, twice.

Whether the two cross is a matter of milliseconds. The offer goes once
the clipboard's read, a promise, has settled; the server's announcement
arrives a round trip after the login's first list. On the LAN, in the four
runs of the check that had passed, the announcement came 6 to 11 ms after
that list and the offer 13 to 31 ms after it: the announcement first, and
nothing is wrong, the offer going after it. In the run that failed the
offer went 8 ms after the list and the announcement came 11 ms after it.
On any path longer than a LAN the offer goes first every time, which is a
phone's path. With 40 ms each way between the proxy and the server
(`live.py clipboard --away --delay-ms 40`) the check failed 2 runs of 2
with the same lines, the offer 3 and 10 ms after the first list and the
answer to that list 105 and 120 ms after it.

**The rule, core's** (`crossed_ours` in `cliprdr/handler.rs`): a server
Format List that comes while our latest offer awaits its answer crossed
it, and moves nothing on. It is answered OK, as every list is; the offer
stays, to answer the server's requests; nothing of the list is fetched,
since the server has put ours over what it listed; and no frontend hears
of it. The specification says nothing of lists that cross, so this is
what the order on the channel means and not a rule of its own. **Not for
ever**: an offer's answer is waited for as long as a request's
(`CLIPBOARD_REQUEST_TIMEOUT`, 5 s), after which a server list is a copy
made there, as before, so a server that answered no list of ours, which
3.1.5.2.2 forbids and none of the lab's does, would lose an offer to its
own copy as it did and not every copy it makes for the session's rest.

Held by core's tests of the order above (the offer kept, the text answered
at each request, nothing said of the crossed list, the next list after
the answer a newer copy as before) and of the wait's end. On the lab's
GNOME Remote Desktop 51.0, `live.py clipboard --away --delay-ms 40`:
2 runs of 2 failed before, the guest pasting nothing; 3 runs of 3 pass
with the rule, the guest pasting the text copied during the cut, the
login's lines then

```
35.435  Format List of 0 formats sent
35.441  Format List of 1 format sent, offering 104 bytes
35.526  the server answered the first Format List
35.527  server Format List of 1 formats, ids [13]
35.527  the server sent its Format List before it read ours: ours is the newer there and stays offered
35.537  the server asked for format 13, answered with 104 bytes
```

and the check without the delay passes as before. Not measured on the
phone, whose Chrome cannot be driven from here: that this is what its
paste met is what a path of its length predicts, every time, and the
three rows above are what will say so or say what else it is.

### What the phone's own numbers said (2026-12-07)

They said what else it is. With the rule above deployed the maintainer's
phone still pasted the older text, and one Send of its Statistics read

```
Mode keys
This browser says when a copy is made here, reading the clipboard not allowed yet
Copies heard 1, 0 while reconnecting, 0 without the focus, 1 with no session to offer them to
Clipboard reads 0, 0 once reconnected, 0 refused, 0 offered, 0 this page's own writes
```

The session was never in automatic mode: the permission had not been
given, so Connect ran it on the keys. A copy made on the way back
(2026-12-04) and Lists that cross are both faults of automatic mode, real
ones, found in the lab and held there; neither is what the phone met.
That the phone ran automatic mode was taken for granted on 2026-12-04 and
not measured, which the counters now do.

On the keys a copy made here reaches the remote desktop in the paste
event alone (Clipboard in the page, Local to remote): a keyboard's paste
chord makes one, and a tap on the remote desktop's own Paste makes none.
So **on a touch screen, without a keyboard, the keys send nothing made
here**, and nothing on the page said so: the keys are the default, and on
a computer they need no word. The Sharing ? even said that a copy here
goes over when it is pasted on the remote desktop.

What the page does now, on a touch screen (`TOUCH_QUERY`), where the
connection shares toward the remote desktop and the keys are what runs
(`clipboardConnect`'s `touch`):

- **Sync automatically off for the connection**: at go-live the bar says,
  as a notice, `Without a keyboard, a copy made here is sent only with
  Sync automatically, which is off for this connection. Disconnect, turn
  it on in Settings under Clipboard, and connect again.` Before
  connecting, since the mode is settled at Connect, in whose click the
  permission is asked.
- **A browser with no automatic mode** (no `clipboardchange`, or no
  clipboard-read permission to ask about): `Without a keyboard, this
  browser cannot send a copy made here to the remote desktop`.
- **Sync automatically on and not what runs**: the reason, as anywhere,
  ending `so without a keyboard a copy made here is not sent this
  session` in place of the keys' names, and for a prompt that was not
  allowed, `reload the page and connect again to be asked`, since the
  page asks once a connection a page load.
- **Once a session** (`clipboardNoteSaid`): the note is go-live's, a
  phone is back from every other app by a reconnect, and a notice at each
  of them would ring Settings' badge at every return. A Connect from the
  card says it anew.
- The switch's subtitle adds `Without a keyboard, a copy made here is
  sent only with this on`, and the Sharing ? says the same in place of
  the sentence about pasting (`clipboardAutoOption`, `clipboardHelp`).
- On every screen, the session window's Sharing box shows `Sync
  automatically` as the session runs it, `On` or `Off` and `Set when you
  connect` (`#barAutoRow`), where the browser has automatic mode: the
  one-window design listed the fact (B) and it had not been built, so a
  session gave no way to see which mode it was in but Statistics.

Said `without a keyboard` and not `on a phone`: a tablet with a keyboard
pastes with its chord as a computer does.

**Not changed: the default.** Sync automatically stays off for a new
connection on every screen. With it on, every copy made on the phone
while the tab has the focus is sent to the remote desktop, a password
copied for another app among them, which is the person's to turn on.
Turning it on by default on a touch screen, and turning it on during a
session at a tap (the prompt needs one, and a session's mode is settled
at Connect today), are the maintainer's to decide.

Checked on the lab's GNOME Remote Desktop 51.0 with the page made a
phone's by Chrome's own emulation (448 x 857 at a ratio of 2, touch, no
hover): with Sync automatically off the notice is in the activity at
go-live, Settings' badge is on and the Sharing box reads `Off · Set when
you connect`; with it on and the permission given, `clipboard --away
--delay-ms 40` passes, the guest pasting the text copied during the cut.
Not measured: the maintainer's phone in automatic mode, which their next
try is.

## As built, 2026-10-31 (D-7, docs/audit/2026-10-30-full-review/)

The wasm classifies the end itself, where it writes the text, and hands the
page `onStatus('closed', text, { kind, code, reason })` (`EndStatus` in
`remo-wasm/src/events.rs`: `user`, `server`, `lost`, `proxy`, `failed`;
`code` the Close frame's code or the server's errorInfo; `reason` the Close
frame's or the server's words). `connectionLost` and `rejoinDropped` read the
kind when there is one and the text otherwise, so the text contract above
stands for an end that reaches the page as `connect()`'s rejection alone (a
socket that never opened), and the guards that hold the page's reading to the
wasm's writing stay. A `server` end, the remote desktop's own with or without
a stated reason (D-11), is not lost and is not reconnected.
