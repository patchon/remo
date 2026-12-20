# The Sound page, Remember the volume, the password's eye, the notices

Decided 2026-11-10, the maintainer's asks after the narrow windows, each
agreed as written here.

## 1. The Sound page

- **No "This session" heading.** It said nothing the page does not. The
  `?` moves to a heading of its own, **Visualizer**, over the visualizer's
  box, shown while the session asked for sound; a session without sound
  shows its one line, which says why, and no heading.
- **The `?` says "the visualizer"**, never "the picture", and its bold
  last line is: *"The visualizer has one job: to show that sound is flowing
  from the remote desktop to your browser. It does nothing else. It's
  pretty neat, though, isn't it?"*, followed by a line of thanks: *"Its look
  is inspired by Tsoding's musializer. Do check out the original."*, with
  musializer a link to github.com/tsoding/musializer (a new tab, no
  referrer). "Inspired by", not "the original source": the look was drawn
  again, and no code was taken.
- **The visualizer gives way in height**, so the Sound page fits a phone's
  session window without scrolling: the pane is a column held to the
  window's height, as Details is, and the picture takes what is left, from
  140 px up to its height (270 px, the tuning window's Height, which sets
  that ceiling). A window too short even at 140 px scrolls the pane.

## 2. Remember the volume

Start muted ("Begin the session with sound muted, as the bar's speaker last
left it") read as nonsense, since it was written by the speaker and only
shown on the card. It becomes **Remember the volume**, a connection's
switch in Settings, Sound (`rememberSound`, on unless stored `false`):

- **On** (the default): a session starts at the volume and mute state the
  last one left (`startMuted` and `volume`, which the speaker writes as
  before, `keepSound`). A connection that has never had a session starts
  muted: the first session is muted, every one after it is as it was left.
- **Off**: every session starts muted, the volume still the last one, so
  unmuting brings it back.

Its subtitle says which, by the switch: on, "Each session starts at the
volume you left it at"; off, "Each session starts with sound muted"
(`rememberSoundLine`). One rule decides a session's start, `startsMuted`
in `store.mjs`. A reconnect keeps the sound as the person left it, as
before (R1-03).

## 3. The clipboard button's labels

On a phone the three choices of Show the clipboard button share a narrow
row and "For new copies" did not fit its third. Each choice carries a long
label and a short one (For files / Files, For new copies / New copies,
Always / Always), and a choice whose long labels overflow it shows the
short ones (`data-short` on the choice, decided by `labelsTight` in
`input.mjs` from the choice's measured widths, its content's and its own,
at every change of its size, a `ResizeObserver`). The choice is measured,
not a button: the buttons grow to their words, so on a 360 px phone the
long labels made a row 3 px wider than the choice and "Always" ran into its
edge while every button measured as fitting. Where the long ones fit, they
stay.

## 4. The password's eye

An eye button at the Password field's end shows the password as text, and
a crossed eye hides it again (`#passShow`, `aria-pressed`, named "Show
password" or "Hide password").

- A mouse press on it keeps the cursor in the field.
- The password goes back to dots at every Connect, before the attempt
  reads it, and whenever the card comes back, so a returning card never
  shows it.
- It sits outside the field's label, since a label may hold no other
  control (HTML 4.10.4), placed over the field's end, and the field leaves
  it room.
- Edge's own reveal button is hidden (`::-ms-reveal`), so there are never
  two eyes.

## 5. The third-party notices, a block at a time

Opening About laid out all of the notices at once, about 440 KB of wrapped
text, and held the page for one long frame: 95 to 126 ms on testhost's
Chrome, unthrottled, at a desktop's size and a phone's (five page loads
each, `long-animation-frame` entries, 2026-11-10), several times that on a
phone, long enough for the sound queue to run dry. The notices are now
drawn as blocks, one per crate entry and one per licence text
(`noticeBlocks` in `store.mjs`, whose blocks put together are the text as
served), each with `content-visibility: auto`, so the browser lays out the
blocks in view and skips the rest until they scroll near. The box scrolls
as before; the text is unchanged.

## Checks

- `make test_js`: `startsMuted` and `rememberSoundLine`, the entry's
  `rememberSound`, `labelsTight`, `noticeBlocks` putting the text back
  together, the eye's markup and wiring, the Sound pane's heading, help
  and layout rules.
- Against testhost's GNOME Remote Desktop in headless Chrome: the Sound page on a 360 px
  phone without scrolling; the labels long at a desktop's width and short
  on the phone; the eye; About's longest frame before and after.
