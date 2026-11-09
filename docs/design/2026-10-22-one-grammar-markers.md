# One grammar for the bar's markers (2026-10-22)

## The asks (the maintainer, from Chrome on Windows, 2026-10-22, with the icons deployed)

1. The keyboard marker looks selected while input reaches the remote desktop, so the speaker would be expected to look selected while sound plays.
2. A click on the bar takes typing away from the remote desktop, as the marker then says, but a click on the marker, which says it gives the keys back, does nothing.
3. The clipboard is still confusing: the marker says Clipboard auto, its explanation says sharing is set up at connect and turned on in Options, yet the bar's settings can still turn it off.
4. An overhaul that makes it one consistent model.

## What the page did

- The keys marker was an image (`role="img"`, `tabindex="0"`), filled while typing
  reached the desktop. Its title, "Click it to type there", meant the desktop; a click on
  the marker focused the marker, so typing reached nothing and the marker dimmed.
- The audio marker was outlined in every state, the clipboard marker too: one bar, two
  grammars.
- The clipboard marker's explanation was one sentence for every state but a refused and a
  pending channel: "Clipboard sharing is set up when you connect. Turn it on in Options
  before connecting", shown while sharing was on. The session options' Direction choices
  pick which way text crosses and nothing there turns sharing off, since on or off names a
  channel at sign-in (`docs/design/2026-09-28-clipboard.md`); no words said so. The
  maintainer confirmed that reading: the Direction choices looked like an off switch.

## Decisions (the maintainer's, 2026-10-22: the reading confirmed, go ahead)

1. **Filled means flowing now, outlined means not**, on all three markers
   (`.marker[data-live="true"]`, the keys marker's look until now). Keys: filled while
   typing reaches the desktop. Audio: filled with the waves once a format is agreed with
   the server and not muted (since the release review of 2026-11-06, RD-14 in
   `docs/audit/2026-11-06-release-review/`: sound is what the server agreed, not what
   Connect asked for, so "while sound plays" had been every session that asked); outlined
   with the waves crossed out while muted here; outlined, the speaker alone with no waves
   and no slash, while the session asked for audio and the server has agreed no format
   ("Audio not set up"); outlined and struck through when the connection has no audio.
   Clipboard: filled with the direction's arrows while shared;
   outlined and struck through when the connection has none, the server offered none, or
   a sign-in has not reported yet. Kept control characters keep the warning colour, as a
   fill while shared.
2. **Every marker is a button, and a click does the one obvious thing.** Keys gives the
   desktop the focus (what the `#keysAway` chip does). Audio toggles Mute, the session
   options' switch, when the connection has audio, and does nothing otherwise. Clipboard
   opens the session options and puts the focus on the Clipboard group's checked
   direction. **A mouse press on a marker never takes the focus from the desktop**: its
   `mousedown` is cancelled, which cancels the focusing steps (HTML, "focusing steps" run
   from the mousedown's activation behaviour; cancelled in Chromium and Firefox), so muting
   does not stop the typing. Tab still reaches each marker, as a button.
3. **Every explanation says the state now, what a click does, and only then what cannot
   change here.** One pure rule per marker in `input.mjs`, the words:
   - keys: `Typing goes to the remote desktop`; `Typing doesn't reach the remote desktop.
     Click to type there.`
   - audio (`audioMarkerTitle(negotiated, muted)`): `Sound from the remote desktop plays
     here. Click to mute.`; `Sound from the remote desktop is muted here. Click to
     unmute.`; `No audio on this connection. Turn on Play remote audio in Options and
     reconnect.`
   - clipboard (`clipboardStateLine(state)`, then `clipboardMarkerTitle(state)` built on
     it): shared: `Clipboard shared both ways, synced automatically, control characters
     kept. Click to change the direction.` (the parts that apply: `both ways`, `to the
     remote desktop only`, `to this computer only`; `, synced automatically` in auto mode;
     `, control characters kept` under `keep` with text coming here); not asked: `No
     clipboard on this connection. Turn on Share clipboard in Options and reconnect.`;
     refused: `The server offers no clipboard for this session.`; pending: `Waiting for
     sign-in to finish.` `CLIPBOARD_MARKER_TITLE` becomes the not-asked sentence, which
     the Direction choices' title shows while disabled, as before.
   The explanation is the marker's whole title while the bar lies (the name line of the
   icons revision is dropped: the state is in the sentence) and the tooltip's second line
   while it stands. The accessible name stays the short text (`Audio muted`,
   `Clipboard ⇄, auto`).
4. **The session options agree with the bar**: the Clipboard heading carries the state
   line in its plain span (`Shared both ways, synced automatically`; `Not on this
   connection`; `Not offered by the server`; `Waiting for sign-in`), the same rule's
   words, so the menu and the marker never contradict.

## Checks

- `make check`: the three rules' tables in `input.test.mjs`; the page runs: the markers
  are buttons with `data-live`; a click on the keys marker focuses the canvas; a click on
  the audio marker toggles Mute and leaves the focus where it was (its mousedown
  cancelled), and does nothing without audio; a click on the clipboard marker opens the
  session options on the checked direction; each title per state; the heading's line.
- The maintainer from Chrome on Windows on testhost's deployment: the three fills, the
  clicks, the hover texts.

## Revision: the clipboard's own popover, Mute on the icon alone, one look (2026-10-22, later)

The maintainer, with the grammar deployed: the clipboard's settings in a popover from the clipboard icon; room between the clipboard icon's lower arrow and its board, and the same for the speaker; sound out of the settings menu, its icon toggling it; Full screen and Settings looking and behaving as the other icons.

5. **The clipboard marker opens its own popover** (`#clipboardMenu`, in a `.menuWrap`
   with the marker, registered as the other popovers are, so opening it closes them and
   Escape closes it): the Clipboard group as it stood in the session options, the heading
   with its state line, the Direction choices and the two control-character switches,
   with the focus on the checked direction when the choices can take it. The session
   options keep Desktop size, Display and keyboard, and Appearance. Decision 2's
   "opens the session options" becomes "opens its popover".
6. **Mute is the audio marker alone.** The session options' Mute row goes; the page's
   `muted` is the state's one home, and the marker's name (`Audio muted`) and title say
   it. A new session starts audible, as before.
7. **The icons keep clear of their edges**: the clipboard's arrows sit inside the board
   with room under the lower one, the speaker's waves and cross inside the icon's box, and
   `.barIcon` has `overflow: visible`, so a stroke at the edge is never clipped (the UA
   sheet gives an inline `svg` `overflow: hidden`).
8. **Full screen, Session options and the phone's keyboard button look as the markers
   do**: round, outlined, `--control` wide, with one hover for all of them and the markers
   (the glyph and the ring in the text colour; a filled marker keeps its fill). The grip
   and Disconnect stay as they are.

Checks: the page runs: a click on the clipboard marker opens `#clipboardMenu` on the
checked direction and the session options stay closed; no Mute row; the icon buttons'
shared rule; `overflow: visible` on the icons. The maintainer from Chrome on Windows on
testhost's deployment: the popover, the icons' room, the four round buttons.

## Revision: one grammar for every button of the bar (2026-10-28)

The Island's flat bar replaced revision 8's round outlined buttons, and the
grammar here, marked while what it stands for flows, now covers every button
of the bar: a dimmed square while its window or panel is open, and a picture of
its own in the accent colour while it is on. `docs/design/2026-10-26-island.md`,
In a session, has the rule.

## Revision: no speaker without sound (2026-11-07)

The maintainer's ask, written into `CLAUDE.md` first (the session bar, "A
session started without sound has no speaker on the bar"): whether a session
has sound is fixed at sign-in, since the audio channels are named in the
login, so a speaker struck through for a session that did not ask could do
nothing but take room and explain itself. From go-live the audio marker
(`#audioMarker`) is hidden for the whole of a session whose Connect had Play
remote audio off (`showAudioState`, from the session's `sessionAudio`), so its
volume popover never opens; a session that asked shows it as before, waiting
(the speaker alone) until the server agrees a format and then with its waves
(decision 1, RD-14). The bar's list of what shows (`BAR_NAMES`, Logs' "bar
shows" line) and its measured length follow the `hidden` attribute, as they
do for Keys on a touch screen.

The words for a session without sound move to the session window's settings,
a topic of their own, Sound (`#sessPaneSound`, between Display and Clipboard
as the card's window has it): `sessionSoundLine` in `input.mjs` says the
session's state from the same three facts as the marker (off because Play
remote audio was off when it signed in; the remote desktop has not set up
sound; plays or is muted here, its volume the speaker's on the bar), and under
it the connection's Play remote audio, mirrored from the card's window as
Reconnect automatically is (`sessAudio`, stored in the session's connection as
it changes, the card's switch drawn from it), saying that a change takes
effect when you reconnect. `audioMarkerTitle`'s sentence for no audio stays
the hidden marker's words.
