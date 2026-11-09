# The mouse's back and forward buttons stay in the session

Status: asked for by the maintainer on 2026-10-20 (the mouse's back button, pressed in the session, took the browser back, and forward again came to the card).

## What happens today

The page sends the back and forward buttons (Pointer Events 3, 4.1.1.2: `button`
3 and 4) to the remote desktop as MS-RDPBCGR's extended buttons (`BUTTON_MAP`'s 4
and 5, `PTRXFLAGS_BUTTON1` and `PTRXFLAGS_BUTTON2`), and the browser also goes
back or forward in its own history. Going back ends the session: an open
WebSocket keeps the page out of Chrome's back/forward cache, so going forward
again loads the page afresh, at the card.

## What the browser lets the page cancel (measured)

Spike, Chromium 156 (headless shell over CDP, 2026-10-20), on a canvas whose
`pointerdown` is cancelled and captures the pointer as the session's does:

| Release of back or forward | Cancelled | Browser navigates |
|---|---|---|
| alone | nothing | yes |
| alone | `pointerup` | no |
| alone | `mouseup` or `auxclick` | yes (no `mouseup` fires after a cancelled `pointerdown`) |
| while the left button is held | `pointerup` | yes (the release is a `pointermove`, 4.2.4) |
| while the left button is held | `pointermove` | no |

Chromium navigates at the release and lets the page cancel it there, in the
event that reports the release. Firefox was not measured; its back button may
not be the page's to cancel, which a desk check on it answers.

The spike's events came from CDP, which enters the renderer directly. The
maintainer confirmed the rule with a real mouse on testhost's deployment the same
day: the remote browser went back and the session stayed. A first try had
seemed to fail, but that tab was still running the page from before the
deploy: back and forward take a page from the HTTP cache despite its
`no-cache`, and testhost's log showed no fetch of `/` after the deploy until a
hard reload.

## The rule

On the session's canvas and on each of Use all screens' views, a `pointerup` or a
`pointermove` whose `button` is 3 or 4 is cancelled (`historyButton` in
`static/input.mjs`), so the button reaches the remote desktop and the browser
stays where it is. Nothing else changes: the press and release go out as before.

## No setting (decided 2026-10-20)

The maintainer decided against a setting for this. With it off, the only thing
the buttons would add is a way to end the session by accident, since going
forward again lands on the card. Outside the remote desktop (the card, a
dialog, the bar) the buttons are the browser's as they always were.

## What was left out

A `beforeunload` confirmation while a session is live would also catch the
toolbar's arrow and Alt+Left, but the page had none on purpose: its confirmation
ends fullscreen in every window of Use all screens' opener chain, and a guard
test held the page to that. Since 2026-11-03 a session outside Use all screens
holds one (`docs/design/2026-11-03-leaving-a-session.md`), so the toolbar's
arrow there asks first; Use all screens still has none.
