# Design: the sound drawn, and the pointer counted

Decided 2026-11-10, the maintainer's asks: a visualizer in the session
window's Sound while the session has sound; a Sound section in Monitor and in
Statistics; and the pointer's numbers beside the keyboard's in Statistics'
Input and Monitor's Input, which counted keys alone.

Every number here is a count, a size, a time or a level. Nothing records what
was played or where on the remote desktop something was clicked beyond the
pointer's last position, which Statistics shows for geometry checks.

## 1. The visualizer (Settings, Sound)

**Where the signal is read.** Each AudioContext the page opens for a session
(`openAudioContext`) gets one `AnalyserNode` before the volume gain:

```
block sources ─► analyser ─► volume gain ─► speakers
```

- Before the gain: the picture is what the remote desktop sends, so a low
  volume does not flatten it (the maintainer's choice). Muted, the context is
  closed (BR-8: the device is let go) and there is nothing to read; the
  visualizer is empty.
- In the graph: the analyser reads a block as it plays, so the picture keeps
  time with the sound despite the 150 ms the blocks are scheduled ahead
  (`audioSlot`).
- 8192 samples a transform and no smoothing of its own: the visualizer eases
  the bands itself.

**What it draws: musializer's look** (the maintainer's ask of 2026-11-10,
after a first version in the theme's colours; github.com/tsoding/musializer,
MIT, its rendering read and drawn again on a canvas, no code taken). A
canvas under the This session box, only while the session asked for sound,
dark (`#151515`, musializer's) in every theme:

- A band about every 6 CSS px, 24 to 128 (`bandCount`), evenly spaced in
  log frequency from 30 Hz to 16 kHz (`spectrumBands`: each band the loudest
  bin it covers, a band narrower than a bin read off the bin nearest its
  middle).
- Each band's height scaled against the frame's loudest band, as musializer
  does, from a floor of -100 dB, but never against less than -70 dB
  (`bandShares`; speech through the 8192-sample transform peaks near -67 dB a
  bin, measured against GNOME Remote Desktop), so a near-silent hiss stays low rather than
  filling the box.
- The heights eased at musializer's rate, 8 a second both ways, and a smear
  following them at 3 a second (`easeLevels`).
- Each band in its own hue round the colour circle at saturation 0.75 and
  full value (`bandColour`): a stem from the floor, `cell / 3 × √t` wide; a
  bulb on top, musializer's circle shader (a core 0.07 of the sprite, a fade
  of power 5: `glowAlpha`) drawn `cell × 12 × √t` across; and the smear, the
  same shader with a core of 0.3 and a power of 3, half of it stretched from
  the bulb to where the smear is, its round end there. The sprites are drawn
  once a band and kind, and again when the count of bands changes.
- Its state in words under it, one rule (`soundVisualState`): playing, muted
  here, waiting for the remote desktop to set up sound, or the browser
  holding the sound until a click or key (WebKit, iOS: `audioPlays`). Not
  playing, the bands fall away and the box is empty.
- Drawn on the animation frames of the page while the session window is open
  at Sound, and nowhere else: closing the window or changing topic ends the
  frames. Under `prefers-reduced-motion: reduce` the bands are set, not
  eased, with no smear, four times a second.
- The canvas is `role="img"` named by its state's words, not by the
  moving numbers, which would make a screen reader talk without end.

## 2. Monitor's Sound section

Between Video and Input, four charts on Monitor's rule (one scale a chart,
the shared minute, the crosshair and the tooltip), each sampled by the
half-second tick through `monitorTake` and `monitorRates` from counters the
page keeps as the sound arrives (`soundMeter`), started over at every
go-live with the other readings:

| Chart | Series | Read from |
|---|---|---|
| Sound received | bytes a second | the bytes of every audio block the wasm hands `onAudio`, counted before the mute check, so it shows what the server sends while muted too |
| Sound buffered | ms | the queue's lead at the tick, `audioNextAt - currentTime`, while the context runs |
| Sound blocks | played and dropped a second | `playBuffer`'s schedules, and its sheds (`audioSlot`), the blocks dropped while the browser holds the context, and those the browser refused |
| Sound level | left and right | the loudest sample of each channel since the last tick, read off each block before it is scheduled, in dBFS |

Played and dropped share a chart, as Pictures' shown and skipped do; the
first proposal had dropped blocks on Sound buffered, which would have put a
count on a scale of milliseconds.

The level is kept as its height above -60 dBFS (`LEVEL_FLOOR_DB`), 0 for
-60 dBFS or less and 60 for 0 dBFS, so the chart's arithmetic, which draws a
value from 0 up, holds; `valueScale(max, 'db')` is the fixed scale whose
ticks read `-40 dB`, `-20 dB`, `0 dB`, and `valueWords(v, 'db')` writes the
dBFS (`-12 dB`, `Silence` at the floor).

## 3. Statistics' Sound section

After Video, while the session asked for sound:

- **State**: `soundVisualState`'s words.
- **Format**: the last block's codec, rate and channels (`Opus, 48 kHz,
  2 channels`, `PCM 16-bit, 44.1 kHz, 2 channels`).
- **Received**: the audio bytes and their rate.
- **Played**: blocks scheduled.
- **Dropped**: blocks dropped and why (to catch up, held by the browser,
  refused by the browser).
- **Ran dry**: how many times the queue ran out and the next block waited
  the lookahead, a gap heard.
- **Buffered**: the queue's lead now.
- **Level**: left and right now.

## 4. The pointer

Every pointer event the page sends goes through one place, `pointerSend`
in the page (a move, a button, a wheel step either way), which counts it and
keeps the position it went to; the guard in `input.test.mjs` holds the
page's `controller.mouse_*` calls to it.

Statistics' Input gains, after the keyboard's rows:

- **Held buttons**: which buttons the remote desktop holds down now
  (`left`, `right`, `middle`, `back`, `forward`), `none` for none.
- **Pointer**: where the last move went on the desktop, `812, 440 on
  2560 × 1440`.
- **Pointer handled late**: pointer events the page handled `KEY_LATE_MS`
  or more after the browser stamped them, and the longest wait, as Keys
  handled late.
- **Moves sent**: the moves sent and their rate: every `pointermove` is one
  Input PDU, so a mouse polling at 1000 Hz sends a thousand a second.
- **Wheel steps sent**: the wheel events sent, either way.
- **Presses sent** (2026-12-16, section 13): the button presses sent, any
  button, and how long ago the last went, `57, the last 1.2 s ago`.
- **Last gesture**, on a touch screen alone: the gesture `touchGestures` last
  decided (`Tap`, `Double tap`, `Drag`, `Hold, a right click`, `Two-finger
  tap, a right click`, `Pinch`, `Two-finger drag`), which it names through a
  `named` callback beside `act`, so its acts are unchanged.

Monitor's Input gains:

- **Click to picture**: a dot a button press, from the press to the next
  picture, as Key to picture (`keyPressed`, `keysAnswered`, its own list).
  The cursor is drawn here, so a move has no latency to show; a click that
  changes the picture does.
- **Moves sent**: moves a second.

## 5. The sound starts as it was left

Decided 2026-11-10, the maintainer's ask: sound always started muted, since
the session's Mute was never stored and the connection's Start muted alone
decided. Now the speaker's Mute and its slider (a drag to 0 mutes) write the
connection's `startMuted` with its volume (`keepSound`), so the next session
starts as the person left the last, and the card's Start muted shows it. A
connection with nothing stored, a new one included, starts muted
(`normaliseConnection`: muted unless `startMuted` is `false`). A reconnect
still keeps the session's own state (R1-03).

## 6. Nothing playing

Decided 2026-11-10, the maintainer's ask: with a tab muted on the remote
desktop the visualizer fell still while everything still said Playing. A
session's sound is "playing" only while something louder than -60 dBFS
(`SOUND_QUIET_PEAK`) has come through within 1.5 s (`SOUND_QUIET_MS`),
measured on each block before it is scheduled (`soundMeterLevels`, the time
in `soundMeter.heardAt`); otherwise the session window's Sound says
`Nothing is playing on the remote desktop` (`sessionSoundLine`'s `quiet`),
and so do the visualizer's name and Statistics' State (`soundVisualState`'s
`quietMs`). Silence and no blocks at all read the same, since a muted source
may send either. The half-second tick follows it (`watchSoundQuiet`); turning
the sound on starts the count again, the blocks of a muted session never
having been read. The speaker on the bar keeps saying sound plays here,
which it does: the remote desktop sends nothing to hear.

Under the visualizer, a row says what it shows (Pitch from low to high:
what the remote desktop sends, whatever the volume here); the state stays in
the box above it.

## 7. Tuning (temporary)

The maintainer's ask of 2026-11-10: a panel under the visualizer with every
value it draws with (`VIS_TUNING`: background, height, room over the
tallest, band spacing, stem width, the ball's size, core and blur, the
smear's width, core and blur, the glow's brightness and whether glows add up,
the two speeds, saturation, colour brightness, the first hue and the hues
spanned, the floor and the quietest top in dB, and the lowest and highest
pitch), kept for the page's life alone, since the page stores nothing but
its two keys, with Copy settings (through `copyDetails`, the page's one
copy) to hand the values over. Once the maintainer has chosen, the values
become the rules' defaults and the panel goes.

## 8. Visualizers to choose, presets, one box, the topics remembered

Decided 2026-11-10, the maintainer's asks:

- **One place for the state.** The visualizer and the state's row are one
  box: the canvas on top, the row under it (`sessionSoundLine`), which is
  the whole box in a session without sound or with no visualizer. The row
  saying what the picture shows went: the picture says it, and the canvas's
  name says it to a screen reader.
- **Visualizers to choose** (`VISUALS`, this browser's, `remo.prefs`'
  `soundVisual`, Glow unless another is stored): Glow (musializer's, 1),
  Bars (the first version: mirrored bars in the theme's `--accent` to
  `--chart-out`, caps over them and the left and right meters, read off a
  splitter after the analyser), Wave (the waveform, from an analyser of
  2048 samples after the first, as a line in the accent colour, with a
  trail), Mountains (the spectrum as a monotone curve, `monotonePath`,
  filled in the accent and its smear a line in the second colour) and None
  (the state's row alone). Each visualizer draws on the theme's box but
  Glow, which keeps its dark ground.
- **Presets for the person to choose** (`VIS_PRESETS`, a list a visualizer,
  its first the default; `soundPresets`, a preset a visualizer, each stored
  only when not the first): each a set of values over the visualizer's
  defaults (`presetValues`), chosen in the session window's Sound under the
  visualizer. The temporary tuning (7) moves into a window of its own,
  floating over the page and dragged by its title, opened by Tune, so the
  picture stays in view; it shows the chosen visualizer's values, starting
  from its preset, and Copy settings hands over the visualizer, the preset
  and the values.
- **The topics remembered** (`topicSettings`, `topicSession` in
  `remo.prefs`, each only when not the first): Settings opens the session
  window at the settings topic last shown and the connection's button at the
  session topic last shown (`sessionTopicFor`, which takes a stored topic
  only where it is offered: Keyboard not on a touch screen), whatever showed
  it, Keys' Keyboard settings included. `SESSION_VIEWS` moved to store.mjs
  for it, the one list of which topic is whose.

## 9. Ten looks each, chosen with the picture in view

Decided 2026-11-10, the maintainer's asks:

- **Wave is gone**: Glow, Bars, Mountains and None (a stored `wave` reads as
  Glow).
- **Ten looks a visualizer, and no tuning for the person**: the looks are
  ours, after the common visualizers (musializer itself has none: one style,
  its constants). Peak caps, the "top" that hangs and slowly falls, are in
  Bars, and a choice in Glow (a cap over each ball) and Mountains (a peak
  line over the curve). The theme's colours are a choice in Glow and
  Mountains and Bars' default. Bars has several looks standing on the floor
  (Winamp, LED, Slim, Blocks, Rainbow, Mono, Calm) beside the mirrored ones
  (Classic, Neon, Lines). The values a look sets are VIS_TUNING's, with
  choices (`kind: 'choice'`: the colours, rainbow, theme, zones or mono) and
  LED segments (`segmentsIn`), zones coloured green to yellow to red by
  height (`zoneColour`), the theme's two colours mixed across the bands
  (`mixColour`).
- **The tuning window is the maintainer's alone**, behind `?tune=1` on the
  address, until the looks are settled; then it goes.
- **Choosing with the picture in view**: under the box, the visualizer as a
  segmented choice and the looks as a grid of chips (`segChoice`, each with
  its line as its title), all within the pane's first screen beside the
  picture; ‹ and › over the picture, shown on hover and focus, step through
  the looks. Where the window is narrow the box keeps to the top of the pane
  as it scrolls.
- **A window opens at its top**: the session window's and the card window's
  topic is remembered (8), not where its pane was scrolled; each topic shown
  starts at the top.

## 10. Tabs and thumbnails, a pill, a spectrum by the volume, windows that keep their size

Decided 2026-11-10, the maintainer's asks, from the mockups of four layouts
(B and C chosen together):

- **The visualizers as tabs on the picture's box**, the chosen one
  underlined in the accent, the scope's chip at the row's end; the picture
  under them and the state's row under it, one box.
- **The looks as thumbnails** under the box, five a row, each drawn by its
  look's own code (`paintGlow`, `paintBars`, `paintMountains`, which take the
  frame they draw) from a built-in sound (`sampleBands`: loud low pitches
  with a ripple, a bell high up), at the picture's proportions shrunk into
  it: no picture to make or keep in step with the looks. Drawn again only
  when the visualizer, the theme's colours or their width change, never a
  frame; Glow's thumbnails take sprites of 16 px.
- **‹ and › as a small pill** in the picture's corner, the look's name
  between them, shown on hover and focus and faintly on a touch screen, its
  buttons 24 px (44 on a touch screen), where two 44 px circles sat on the
  picture's sides.
- **The volume popover shows the sound**: sixteen bars of what the remote
  desktop sends, off the visualizer's tap, in the accent, a row of dots while
  muted or nothing comes, drawn while the popover is open.
- **Both windows keep one size whatever the topic**, made from the browser's
  window: 62 % of its width from 720 to 1040 px, 72 % of its height from 440
  to 760 px, at most the room on the session window's side and what shows of
  the card's. The session window grew and shrank with its topic, from 440 to
  580 px, and to its tallest for Logs; the card's window was 960 by 620. A
  shorter topic leaves room at its foot.

## 11. Quieter

Decided 2026-11-10, the maintainer's asks:

- **A ? in place of words under the picture**: the state's row shows only
  where no picture does (a session without sound, None chosen), and while
  the picture rests its middle says why in a small label (Muted here,
  Nothing is playing on the remote desktop, Waiting for the remote desktop
  to set up sound). The ? on the pane's heading says what the picture
  shows, how to choose, when it rests and where sound is turned on
  (`soundHelp`).
- **No ‹ and ›**: the thumbnails choose the look.
- **The volume popover's bars are small**, ten of them, 52 by 14 px, at the
  end of its heading's row beside the percentage.
- **The picture is 270 px tall**, whichever visualizer.
- **Both windows a tenth smaller**: 56 % of the browser window's width from
  648 to 936 px, 65 % of its height from 396 to 684 px.

## 12. None says so, the ? says what it is for, About on one line

Decided 2026-11-10, the maintainer's asks:

- **None chosen**, the box says where the picture was that the visualizer is
  turned off and how to turn it back on (`VISUAL_OFF_LINE`).
- **The ? ends in bold on what the picture is for**: showing that sound is
  flowing from the remote desktop to the browser, and nothing else
  (`soundHelpNote`).
- **About's licence on one row**, as the manifests' SPDX expression,
  `AGPL-3.0-or-later and GPL-3.0-only`, the whole sentence its title; the
  notices' line short enough for one row; About's lines under a heading in
  line with it, as a heading keeps a hairline in from its box's edge.

## 13. Presses sent

Decided 2026-12-16, the maintainer's yes after a click on the remote
desktop's taskbar did nothing at all and a second, later, worked. Their
Statistics, sent right after, said the page held no button and handled
no pointer event late, the round trip 4 to 13 ms and nothing queued, but
not whether the press had left the page: Input counted moves and wheel
steps and no button. So Input says **Presses sent**, every press
`pointerSend.button` sends, whichever button and from whichever view,
and how long ago the last went, to a tenth of a second under a minute,
which a Send of Statistics made just after a click that did nothing
reads as that click: the count and an age of a second or two say it
left the page, and the place to look is the remote desktop's side.
Counted from go-live, as the moves are. The stream's line every 5 s
carries the count (`presses 57`), so two lines say how many went
between them; it never gives way.

## Checks

- Pure rules tested first in `input.test.mjs` and `store.test.mjs`:
  `spectrumBands`, `bandShares`, `easeLevels`, `bandCount`, `bandColour`,
  `glowAlpha`, `channelPeak`, `peakCaps`, `levelShare`, `mixColour`,
  `zoneColour`, `segmentsIn`, `sampleBands`, `soundVisualState`, the
  visualizers, their tuning and looks (`VISUALS`, `VIS_TUNING`,
  `VIS_PRESETS`, `presetValues`), `levelAboveFloor`, the `db` scale and
  words, `monitorTake` and `monitorRates` with the new readings, the Sound
  and Input rows of `statisticsGroups`, `soundHelp`, `touchGestures`'
  `named`, the stored choices and `sessionTopicFor`.
- The page's wiring: the guard on `controller.mouse_*` (`pointerGuard`), and
  the visualizer and the charts checked against GNOME Remote Desktop with sound playing on
  the remote desktop (docs/test-server.md).
