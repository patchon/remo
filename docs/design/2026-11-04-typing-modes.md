# Design: how keys are sent, a choice of four

Decided 2026-11-04, the maintainer's ask, after the spike of the same day.

## What was asked

Typing from a shaky line, the maintainer got `hhhhhhhhhhhhhhhh` with nothing
held, and Statistics' Keys handled late at 0, which counts the page's own
lateness. They asked how others avoid it, wanted it to happen in the
background with nothing required of the remote computer, and then: a choice of typing mode, each with a clear explanation.

## Why letters repeat

The remote desktop repeats a key it was told is pressed and has not heard
released: GNOME after 500 ms, then every 30 ms. A network that holds a
release back past that, as a TCP retransmission does for a second, types
the letter again until the release arrives. A stall that holds back the
press and the release together types nothing extra, and so does a stall
toward the browser.

## The spike (2026-11-04, reverted)

Chrome, a relay on the browser's leg holding one direction for 1 s every
2.5 to 4 s, testhost's grd, the test account typing a to z at five keys a
second with 90 ms presses into `cat > FILE`, the file the ground truth;
three rounds of each mode, 27 stalls each.

| | Taps a stall split | Repeated | Key to picture |
|---|---|---|---|
| As typed (the default until now) | 9 | 9, 163 extra letters | 28 ms |
| Steady typing | 13 | 0 | 117 ms |
| Whole presses | 13 | 0 | 28 ms |

Holding a key 1.5 s with the browser's repeats every 33 ms: 35 letters as
typed (GNOME's own repeat; the forwarded repeats typed nothing), 32 as whole
presses (the browser's 31 repeats and the press). Shift with whole presses
gave capitals exactly.

What the page can see of a stall toward the server: nothing in what arrives
(the largest gap 70 ms, as on a calm line). grd's Network Characteristics
Result (MS-RDPBCGR 2.2.14.1.5), sent about once a second once it has
measured the bandwidth, said 934 to 1002 ms after each of 16 stalls either
way, 2 to 3 s after it began, and 0 to 1 ms otherwise (testhost is local).

What others do: SPICE's viewer holds presses (`keypress-delay`, 100 ms, on by
default since 2012), as Steady typing does; x11vnc and Chrome Remote
Desktop's X11 host turn the server's repeat off and forward the viewer's,
which Wayland cannot do per client; Wayland's `wl_keyboard` version 10
(2024) lets a compositor take repeat over for this, in neither mutter nor
grd yet as far as found.

## The rule

A choice per connection, `typing` in the entry, in Keyboard's Typing group
of the card's window and of the session window (it takes effect at the next
key), a list of choices whose rows say in one line what each does, and a ?
with a paragraph each:

- **Automatic** (`auto`, the default): as you type, until the remote
  computer reports a round trip of 0.3 s or more, then whole key presses
  until it has reported steady round trips for two minutes (the
  maintainer's ask of 2026-11-04: Automatic going back once the connection is good again, where it first kept them for the rest of the session). 0.3 s because GNOME repeats after 0.5 s and
  a key is held about 0.1 s, so a release held back 0.4 s repeats. The
  report is grd's Network Characteristics Result, whose averageRTT core
  keeps (`AutoDetect::network`, `RdpSession::network`) and the wasm hands
  the page (`RdpController.round_trip_ms`), which reads it on its half-second
  tick. A server that sends none stays as you type. Each switch is said on
  the bar's live region and in the activity, with a line of Logs;
  Statistics' Input says which way keys go.

  Switching back (`autoTyping`, `TYPING_CALM_MS`, `TYPING_CALM_REPORTS`):
  only a fresh report counts, the count `round_trip_reports()` moving on,
  since grd measures nothing while the desktop is still and the last
  report then stands. The two minutes run from the first fresh calm report
  after the stall, so a still desktop's silence is no calm, with at least
  60 reports in them; a stall inside them starts them over. Two minutes,
  not less: a shaky line comes and goes, whole key presses held a while
  longer cost nothing, and a switch back too soon lets the next stall
  repeat a letter before it is seen. A reconnect keeps the state (its new
  login's count starts at 0 and is counted from there), a Connect starts
  over, and the network is followed whatever the mode, so Automatic chosen
  mid-session knows it already.
- **As you type** (`as-typed`): each press and release goes the moment it
  happens, as until now. Holding a key works everywhere; on a shaky line a
  letter can repeat by itself.
- **Whole key presses** (`whole`): each key goes as a press and its release
  together, one Input PDU (`key_tap`), the moment it is pressed, and each of
  the browser's own repeats of a held key the same; its release sends
  nothing. No delay, and a pause can delay a letter but not repeat it. A
  held key repeats at this computer's rate; the remote desktop never sees a
  key other than a modifier held down, which games and keys held to do
  something need. Modifiers (Shift, Ctrl, Alt, the Windows key) still go
  as pressed and released. A key pressed whole stays whole until it is
  let go, its repeats included, whatever the mode is by then: its release
  sends nothing, so a repeat sent as a press after Automatic went back to
  as you type would leave the key held on the remote desktop (R1-08 in
  `docs/audit/2026-11-06-release-review/`).
- **When released** (`steady`, Steady typing until now): each key waits until
  it is let go, or 0.3 s, then goes whole. A held key repeats 0.3 s later
  than it would; each letter arrives about a tenth of a second late.

A stored `steadyTyping: true` reads as `steady`, anything else as `auto`.
The phone keyboard and Keys send characters of their own and are not
affected by any mode.

On a Mac a key other than a modifier pressed while Command is down (its
keydown's `metaKey`) goes whole whatever the mode, in one window and in Use
all screens' views: macOS sends its keyup only with Command's, so the page
let it go only then, and the remote desktop repeated it meanwhile; one
Cmd+V with Command kept down a second pasted about 15 times (R2-02 in
`docs/audit/2026-11-06-release-review/`). A key pressed just before
Command and still down when Command comes down is let go then, and goes
whole from there, its repeats taps and its keyup, if one comes, nothing:
macOS sends no keyup for a key let go under Command whenever it was
pressed, and where Command stood for Control nothing else let it go, so it
stayed down on the remote desktop (Q1-23, the same audit). Command, and the Control a
shared clipboard's Cmd+C, Cmd+X or Cmd+V stands for, stay held until
Command comes up, as modifiers repeat nothing.

## Not chosen

- Whole key presses always, for everyone: holding a key would never reach
  the remote desktop as held.
- The page's own key-to-picture time as Automatic's signal: it caught every
  stall in the spike but only while typing into something that draws, and
  reads a key that draws nothing as a stall.
