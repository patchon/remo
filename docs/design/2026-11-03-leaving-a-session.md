# Leaving a session: the browser's prompt, and a dim behind Disconnect

Decided 2026-11-03, the maintainer's ask: a warning, over a dimmed page, that a reload ends the session, the same dim behind the Disconnect question, and then, told what a page can do:
the page's own dim for Disconnect, and the browser's standard leave-site prompt for a reload where nothing supported intercepts it.

## What a page can do about a reload

Nothing of its own. The reload button, the browser's menu, the back button,
the address bar and closing the tab end the document through the browser,
which gives the page one chance to object: `beforeunload`.

- **The prompt is the browser's.** HTML 7.4.2.4 ("Preventing navigation", the
  steps to fire `beforeunload`): when the event is cancelled, or its
  `returnValue` is not empty, the browser asks the person to confirm, and
  "the message shown to the user is not customizable, but instead determined
  by the user agent. In particular, the actual value of the returnValue
  attribute is ignored." The page cannot word it, place it or dim anything
  behind it. Chrome says "Reload site?" or "Leave site?", Firefox and Safari
  their own.
- **It asks only after the page was used.** The same steps ask only when the
  document's global "has sticky activation": a page nobody has clicked or
  typed into reloads without a word. A live session always has it, since its
  Connect was a press.
- **Nothing supported intercepts it instead.** The Navigation API's
  `navigate` event can cancel a reload the page starts, but HTML 7.4.3 ("To
  reload a navigable") fires it only "if userInvolvement is not 'browser
  UI'": the reload button's reload never reaches it. And the keys that reload,
  F5 and Ctrl+R (Cmd+R), are the remote desktop's while its canvas has the
  focus: the canvas cancels every key it takes and sends it on.

So the page holds a `beforeunload` listener that cancels the event while a
session is live, and the browser asks in its own words.

## Where it holds one

- **From `showSession` to `showLogin`**: the session's view coming up (a
  go-live, a reconnect that came back) and its going (Disconnect, an end, a
  reconnect that gave up). A reconnect's wait keeps the session view, and so
  the prompt: leaving then loses the session the wait would bring back.
- **One window and Two monitors, never Use all screens.** A `beforeunload`
  confirmation takes every window of the opener chain out of fullscreen
  (Chromium's `ForSecurityDropFullscreen`, `docs/design/2026-09-25-browser-multi-monitor.md`,
  item 5), so C's companion would leave its screen at the question. The rule
  is `asksBeforeLeaving({ session, allScreens })` in `input.mjs`: yes for a
  session outside C, no otherwise. `allScreens` is the same reading
  `showSession` uses for Full screen's button, `inAllScreens()`: a desk, a
  live C session, or its windows phase. Not the flow's state alone, which
  stays once its attempt is over, idle; read so, every session after one
  in the page went without the prompt (R3-07,
  `docs/audit/2026-11-06-release-review/`).
- **One place.** `holdLeavePrompt(ask)` in `index.html` adds or removes the
  one listener, `askBeforeLeaving` (`preventDefault()`, and `returnValue` set
  for the browsers that read only that), and is called only with
  `asksBeforeLeaving`'s answer. The C guard in `input.test.mjs`, which refused
  the word `beforeunload` anywhere in the page, refuses it anywhere but there,
  and refuses a call of `holdLeavePrompt` with anything but that answer.

## What it does not catch, and what it must not

Measured in Chrome 158 headless, 2026-11-03, on a page holding the listener
after a real click (a scratch page driven over CDP):

| What | Prompt |
|---|---|
| Reload | yes |
| Navigating away | yes |
| A `download` link to a `blob:` URL (the clipboard's Save) | no, and the file came |
| An iframe navigating (the streamed Save, `__stream/<id>`) | no |
| Reload once the listener is removed | no |
| Reload with no click first | no |

So a Save during a session is not taken for leaving. Firefox and Safari were
not measured here; the maintainer's desk check is the one in a real browser.

## The dim behind Disconnect

With **Ask before disconnecting** on, Disconnect opens its popover
(`docs/design/2026-10-22-bar-popovers.md`, 7). While it is open the desktop
behind it is dimmed: `#disconnectDim`, a fixed layer over the stage and under
the bar (z-index 5, the bar's 6), black at 75% (45% at first; the maintainer
asked for it a little darker the same day, 60%, and once the question stood
on its dark panel, darker again: "try 75%").

- **It fades by its opacity alone**, over `--open` with the page's `--ease`
  in and out, its `visibility` following the fade so it takes no press once
  gone, and appears and goes at once under `prefers-reduced-motion: reduce`.
- **A press on it closes the question**, as a press anywhere outside a popover
  does (`closeMenus` on the document's click), and reaches nothing under it:
  not the remote desktop, which gets no click and no pointer move while it
  shows, and not the stage's own press handling. `touch-action: none`, so a
  finger on it neither scrolls nor zooms.
- **It goes with the popover**, by the popover's `onClose`: Esc, a press
  elsewhere, the popover's Disconnect, the session's end (`showLogin` closes
  every popover).
- Use all screens' companion is not dimmed; the question is the tab's, on the
  tab's bar.

## In the middle

The maintainer's ask of 2026-11-03, once the dim was deployed (the question in the middle of the screen): the question opens in the middle of what shows, over the
dim, whichever edge the bar is on, instead of under or beside the bar's cross.

- **Where**: `centredBox(view, width, height, margin)` in `input.mjs`, from
  `placeMenus`, which places every popover when it opens and whenever the bar
  is placed (a resize, the visual viewport's resize or scroll). `view` is the
  visual viewport (`visualView`), since a phone with its address bar showing
  keeps `position: fixed` on a layout viewport larger than, or offset from,
  what is on screen; the answer is in that layout viewport's offsets, rounded
  once at the end so the words are not drawn across half pixels. A box that
  does not fit inside the margins on an axis sits at that axis's start margin,
  as `menuAcross` holds a menu too wide for its room.
- **How**: `#session #disconnectMenu` is `position: fixed` at `--centre-x`
  and `--centre-y`, above the edge and side rules by its two ids. The bar
  creates no containing block for it (no transform while it is out, which an
  open popover holds it), as a touch screen's fixed popovers already rely on.
  It stays inside the bar's stacking context, so it draws over the dim.
- **Its motion**: it grows into place from 96% by its transform, timed by
  `.menu`'s transition, rather than dropping 5 px from a button it no longer
  hangs from; under `prefers-reduced-motion: reduce` it appears at once, as
  every popover does.
- **What stays**: it is the same popover, still the bar's, registered with the
  others: a press elsewhere or Esc closes it, opening another closes it, its
  Disconnect ends the session, and the focus stays where the press left it, so
  a second Enter on the bar's cross closes the question rather than ending the
  session. Its width is its own on every screen, as since 2026-10-29.

## Its look

Four tries on 2026-11-03, each the maintainer's ask:

1. a bigger button, styled differently, from a screenshot of
   the centred question (a small button outlined in red inside a menu's white
   box, 148 by 78 px): a card of the theme's (`--card`, `--r-card`, a deeper
   shadow) holding one solid button.
2. Asked what would make that card earn its room, dropping it or naming the
   connection on it: the second, the connection named, with no white card around the button. The name and the button stood
   on the dim with nothing around them.
3. Where the remote desktop had text behind the middle it competed with the
   name, so a soft dark glow went behind the two (a radial gradient of black).
   It was measured only over GNOME Remote Desktop's dark greeter, where it helped; over a light
   desktop, which the dim turns a mid grey, it was a black smudge (it looked very bad).
4. back to a button on a panel darker than the background, holding the text: what is built now, below.

- **A dark panel holding the name and the button**: the dark scheme's card
  whatever Light or dark says (`--d-card`, opaque, its `--d-line` border,
  `--r-card` corners, `--s-5` by `--s-6` inset, a deep shadow). The lightest
  ground the dim can make is its black over a white part of the remote
  desktop, a 25% grey (40% while the dim was 60%); every theme's `--d-card` is darker than that, which a
  test holds, so the panel is darker than the background the maintainer
  saw. Opaque, so nothing of the desktop shows through it. Over a dark
  desktop it is about as dark as the dim, and its border draws its edge.
- **The connection named over the button** (`#disconnectWho`): its colour
  dot, a `.tag` that takes the hue the bar wears (`tintBar` puts `.hue-N` on
  `#session`), and who you are connected as, the bar's own words, written at
  each opening. Not a question, which the maintainer took out on 2026-10-29:
  it says which session a press ends, which matters on a phone, where the bar
  is far from the middle, and with sessions in several tabs. The button names
  it to assistive technology (`aria-describedby`). A long name is cut with an
  ellipsis, never wrapped. Its words are the dark scheme's text (`--d-text`),
  at `--t-l` and 600, held to 4.5:1 on the panel in every theme.
- **One solid danger button**: filled with `--danger`, its power icon and word
  in the card's colour, 48 px tall (the card's field height and 6 px, as
  Connect is the control height and 6), at least 220 px wide, its word `--t-l`
  at 600. A dark theme's danger is a light red and a light theme's a dark one,
  so the card's colour reads on it in both: `THEME_PAIRS` in `input.test.mjs`
  holds `--card` on `--danger` to 4.5:1 in every theme, dark, light and
  System. It is lit on hover as Connect is.
- **Its ring after a key** is light on a dark gap (`--d-text` over `--d-bg`),
  which the dark panel shows in every theme, where the danger colour alone was
  lost on a light theme's dark red; the same test holds the light part to 3:1
  on the panel.
- **A power icon**, not the bar's cross: inside the button a cross could read
  as "close this question", the opposite of what the press does.

The lesson of the third try, for the next look: check it over a light desktop
as well as GNOME Remote Desktop's dark greeter. The live check puts a white block under the
dim, over half the stage, so the question straddles both.
