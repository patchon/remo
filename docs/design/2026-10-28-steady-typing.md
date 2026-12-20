# Design: steady typing on a slow network

Since 2026-11-04 one of four modes, When released (`steady`), of
`docs/design/2026-11-04-typing-modes.md`, which replaced the switch.

Decided 2026-10-28, the maintainer's ask.

## What was asked

The maintainer types into a terminal on the remote desktop through testhost's
deployment, over the internet. Letters came out repeated, `enabl` followed by about
30 more `l`s, `t` by about 23 more, with nothing held down. They asked
whether the page could stop it.

## Why it happens

The remote desktop repeats a held key itself. On GNOME under Wayland the
application repeats a key it was told is pressed and not yet released, after
the compositor's delay and at its rate. testhost's session has the defaults
(`org.gnome.desktop.peripherals.keyboard`: `repeat` true, `delay` 500 ms,
`repeat-interval` 30 ms). GNOME Remote Desktop passes on the press and the release as they
arrive.

About 30 letters at 30 ms after 500 ms means the release reached the
application about 1.4 s after its press. The page sends a key's release when
the browser reports it, so the gap opened somewhere between the page and the
application. The likeliest place is the path over the internet (a
middlebox or the tunnel on the way) holding a packet back for
a second, as a TCP retransmission would. A stall that holds back the press and
the release together types nothing extra. Only one that falls between them
repeats the letter.

What is not measured is whether the page itself is ever late. The `?debug=1`
overlay's input group counts the key events the page handled 100 ms or more
after the browser stamped them (`KEY_LATE_MS`), with the longest wait. If that
count stays at 0 while letters repeat, the delay is on the network.

## The rule

A switch per connection, **Steady typing on a slow network** (`steadyTyping`
in the entry, off by default), in Keyboard's This connection group of the
card's window, and in the session window's Keyboard topic, since it takes
effect at the next key. While it is on, for the physical keyboard in one
window and in Use all screens' views:

- A key's press is held back until its release or `KEY_TAP_HOLD_MS` (300 ms),
  whichever comes first. A modifier (Shift, Ctrl, Alt, the Windows key) is
  not held back.
- A release within that time goes out with its press as one tap:
  `RdpSession::send_key_tap`, the press and the release in one Input PDU
  (MS-RDPBCGR 2.2.8.1.2, numEvents; 2.2.8.1.1.3.1, numberEvents). A PDU
  arrives whole or not at all, so the network cannot part them.
- A key held past 300 ms goes out as a press then, and its release when it
  comes, as today. A held key still repeats, 300 ms later than it would.
- Order is kept. Anything else sent first sends every press held back, in
  the order they were pressed: a modifier, a repeat, a mouse button, or the
  release of a key that was not held back. A tap's release first sends the
  presses held back before it.
- A press held back when the session ends or a redirect begins is forgotten,
  as the paste hold's chord is. A key the page lets go at a blur goes out as a
  tap.

The cost is that each letter reaches the remote desktop when the key is let
go, not when it is pressed. That is about as long as a key is held, typically
a tenth of a second.

The phone keyboard and Keys (the Island's step 6, part 3) send their own
characters and are not held back.

## Its ?

The maintainer's ask of 2026-10-29: a ? on the switch's group, Typing, in
both windows, describing it in more detail than its subtitle can. Its bubble
(`steadyTypingHelp` in `store.mjs`, one rule's words for both) says:

- why letters repeat: the remote desktop repeats a key it was told is pressed
  and has not heard released, on GNOME after half a second by default, so a
  network that holds a release back that long repeats the letter until it
  arrives;
- what the switch does: each key is held back until it is let go, and the
  press and the release go together in one message, so a tapped key reaches
  the remote desktop whole and a pause can delay its letter but not repeat
  it;
- what it costs: each letter arrives when its key is let go, about a tenth of
  a second later; a key held past 0.3 seconds goes as pressed then, so a held
  Backspace or arrow still repeats, 0.3 seconds later; modifiers, Keys and the
  phone's keyboard are never held back;
- when to use it: on a connection whose letters repeat by themselves.

It claims nothing for a key held past 0.3 seconds, whose press and release go
apart as before.

## Confirmed

By the maintainer on testhost's deployment (2026-10-29).

## Not chosen

- **Turning off key repeat on the remote desktop.** A held Backspace or arrow
  would then not repeat. The page forwards the browser's own repeats, but
  whether GNOME Remote Desktop turns a second press of a held key into a character is not
  measured.
- **A longer repeat delay on the remote desktop.** It makes repeated letters
  rarer, not gone, and makes every key held on purpose slower to repeat.
- **On for every connection.** It would add a tenth of a second to every key
  on networks that do not need it.
- **Sending letters as Unicode events.** That loses shortcuts and the
  layout's dead keys (`docs/design/2026-10-20-phone-step-3.md`).
