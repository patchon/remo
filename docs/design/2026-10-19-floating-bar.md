# The session bar floats, and tucks away

Changed on 2026-10-20 by `docs/design/2026-10-20-bar-at-any-edge.md`: the
handle is gone, and the bar sits on any edge and comes back when the pointer
rests on that edge. The timing below stands.

Status: asked for by the maintainer on 2026-10-19 (to start on the floating bar), the session half of direction B of the design canvas
(boards "B · One field ·
Session", "B · Session, bar tucked away", "B · Session options", "B ·
Connection lost, reconnecting"). The card's half is
`docs/design/2026-10-19-one-field-card.md`.

## What changes

Today the bar is a 44 px row above the desktop, and the desktop has the rest
of the window. Now:

- **The bar floats.** `#session` is a pill at the top centre of the window,
  over the desktop, holding what it holds today (the dot, who, the status
  line, Desktop size, the keyboard, audio and clipboard markers, the backlog,
  the session options and Disconnect). It takes no room.
- **The desktop has the whole window.** The stage (`#canvasWrapper`) is
  everything below nothing, so every size the page measures off it is the
  window's: Fit to browser window asks for the window, Two monitors splits
  the window, and Use all screens' tab view is measured in the whole window.
  No rule of the geometry changes; what it measures is 44 px taller.
- **It tucks away.** Three seconds after a session goes live, and a second
  and a half after the pointer leaves it, the bar slides up out of sight. A
  **handle** stays at the top centre, a small tab hanging from the window's
  edge: the session's dot, the keyboard marker, the user and host, and a
  chevron. Pointing at the handle, or clicking it, brings the bar out.
- **The bar stays out while it is in use**: the pointer on it or on the
  handle, the focus inside it, the session options open, or a reconnect
  waiting (which is when the bar says what is happening and Disconnect is
  the way to stop it). Anything said on its status line brings it out for
  four seconds, so a message is never written where no one can see it.
- **It does not come out at the window's top edge.** A desktop's own panel
  often lives there (GNOME's top bar, Activities and the clock), and a bar
  that came out whenever the pointer reached it would cover what the person
  was reaching for. Only the handle brings it out.

## Why it floats rather than pushing the desktop down

A bar that took room while shown would resize the remote desktop each time it
came out or tucked away (Fit asks MS-RDPEDISP for every new size, and GNOME Remote Desktop
re-creates its surfaces for each). Floating, it costs the desktop nothing
either way; what it covers while out is the top of the picture, for as long
as someone is using it.

## What the handle covers

The handle hangs over the desktop's top centre, about 30 px tall, which is
where GNOME's clock sits: a click there goes to the handle, not to the
remote desktop. It is kept small and only as wide as what it says.

## Accessibility

- The handle is a button, `aria-expanded` saying whether the bar is out and
  `aria-controls` naming it; its label says what it does.
- The keyboard marker on the handle has the same accessible name as the one
  on the bar (`keysMarker`), so whether typing reaches the desktop is
  always on screen and always said.
- A tucked bar is moved out of view, not taken out of the document: a focus
  that reaches it holds it out.
- Under `prefers-reduced-motion` it appears and goes without sliding.

## The rule, in one place

`tuckingBar` in `static/input.mjs`, pure with its timers injected: `start()`
at go-live, `reveal(ms)` for a status line, `hold(reason, on)` for the
pointer on the bar, the pointer on the handle, the focus inside, the menu
and a reconnect, and `onChange(shown)` for the page to draw. The page writes
the status line through one function, `sayOnBar`, which reveals the bar for
a non-empty text.
