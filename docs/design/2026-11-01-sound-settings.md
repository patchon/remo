# Sound: what the Sound topic could hold

Status: proposed 2026-11-01; **Option A (playback settings) chosen and built
the same day**. The maintainer asked for "more sound settings",
chose a design first, then picked A. This lays out all three options; A is
built (see its section), B and C await a decision. The
Sound topic was split out on 2026-10-27 (`docs/design/2026-10-26-island.md`)
to give these a home, and today it holds only the audio switch.

## What is known

The client plays sound one way only: the server's `rdpsnd` output, decoded as
uncompressed PCM. `remo-core/src/protocol/rdpsnd.rs` negotiates
`WAVE_FORMAT_PCM` alone (8 or 16 bit, mono or stereo, any non-zero rate),
hands the samples up as `AudioEvent`, and the page plays them through Web
Audio (`pcmToPlanar` in `static/input.mjs`, an `AudioBuffer` per block). The
only control is the bar's mute marker (`audioMarker`); there is no volume, no
input, no choice of codec, and audio is a static channel fixed at login (the
switch names it, so turning it on is a reconnect).

GNOME Remote Desktop 51.0 on testhost offers more than the client takes: its
daemon has the microphone channel (`AUDIO_INPUT`) and links libopus and
libfdk-aac, so it can send compressed output and take microphone input. mstsc
and FreeRDP use both. So the gap is the client's, not the server's.

Three things could go under Sound, in rising order of cost. They are
independent; one, two or all three could be built, each in its own commit
behind its own test, and the big one (input) wants a design of its own.

## Option A — playback settings (small, no protocol)

What: a remembered **volume** and a **mute by default**, per connection, in
the Sound topic.

- Volume is client-side gain: a `GainNode` between the `AudioBuffer` source
  and the output, 0 to 100 %, stored in the connection (`remo.connections`).
  No protocol: the server keeps sending full-scale PCM and the page scales it,
  so it works against GNOME Remote Desktop today and needs no capability. (MS-RDPEA has a
  Volume PDU and a `dwVolume` in Client Audio Formats, but GNOME Remote Desktop ignores the
  client's volume — spike before relying on it; client-side gain is certain.)
- Mute-by-default is the bar's existing mute, remembered per connection and
  applied at go-live, so a connection whose sound you never want starts muted.
- Cost: UI and `store.mjs` only, both unit-testable; the gain node is a small
  addition to the page's audio path. No core change. The desk check is that
  the slider changes loudness live and the default is honoured at connect.

**Built 2026-11-01** (`store.mjs` gains `volume` and `startMuted`, a GainNode
goes in front of the output, and the Sound topic gains a Volume slider and a
Start muted toggle): volume is a per-connection percent applied at go-live
through the gain, start muted begins the session with the bar's Mute on.
Volume starts as the card's setting, set before connecting and applied at
go-live.

**Follow-up built 2026-11-01**: the session bar's speaker (the audio marker)
opens a volume popover (`#audioMenu`) — a regular slider (`barVolume`) with
Mute at its end (`barMute`) — so volume is changed live from the bar, where
Mute already lived (the maintainer's ask: on the speaker, not buried in a
settings topic). `setVolume` scales the client-side gain at once and
`keepSessionChange` stores the connection's volume for the next session, as
the density switch changes the running desktop. The marker becomes a popover
opener (`aria-expanded`), joining the one-grammar openers in `barGrammar`;
mute moved off the marker's click into the popover's button. Volume is marked
**mid-session** in `docs/design/2026-10-25-settings-exposed-in-session.md`'s
inventory and held to a control inside the bar by `settingsOnTheBar`. (An
interim build put the slider in a session-window Sound topic; the maintainer
asked for it on the speaker instead, so the topic was dropped.) Building it
surfaced an Option A bug: `volume` and `startMuted` were missing from
`store.mjs`'s `ENTRY_SETTINGS`, so a new connection's card fell to the range
input's midpoint (50 %) instead of 100 %; fixed in the same work.

**Refined 2026-11-01** (the maintainer's asks, from the phone): the slider
fills the popover width with a 44 px Mute, and the mute uses the speaker's own
cross and the accent colour so the bar and the popover never disagree; a
percentage shows beside "Volume" (`barVolumePct`). The slider and mute are
coupled -- dragging to 0 mutes, above 0 unmutes, and the Mute button moves the
slider to 0 and back to the volume. `volumeShown(muted, volume)` is the one
rule: the slider and percentage show 0 while muted, the level is kept so
unmuting restores it and the connection stores the level (never 0 from a
mute). `applyAudio` closes the context when muted or there is no channel and
opens it with the gain otherwise, replacing the old `setMuted`/`setVolume`.
And the **volume slider is gone from the card's Sound topic** before
connecting: it was abstract (no sound to judge) and, with 0 now meaning muted,
redundant with Start muted; only Start muted stays there, the volume being set
live on the bar and persisted (`chosenVolume` carries the stored value to
Connect and back).

**A custom slider, grabbed and smooth (2026-11-01, the maintainer's asks from
the phone).** A first cut styled the native `<input type="range">` (the thumb
grew on `:hover`/`:active`, the mute/unmute slid by a `requestAnimationFrame`
loop). On the phone it was unsatisfying: the native thumb's `:active` never
reliably fires under a touch-drag, so grabbing did not grow it, and a native
thumb's position cannot be CSS-transitioned, so the slide was a per-frame script
rather than a true animation. So the slider became a **custom pointer-handled
control**, like those mobile dashboards use, which
work well on a phone for exactly these reasons.

- **Shape.** Three elements inside `#barVolume` (`role="slider"`): a `.voltrack`
  (a 4 px pill, `--s-1`), a `.volfill` (the accent, `scaleX` to the thumb) and a
  `.volthumb` (a 16 px accent circle with a `--menu` ring). `touch-action: none`
  (the browser never steals the touch as a scroll), `user-select`/`tap-highlight`
  off. The script sets only the thumb's position (`--thumb-x`) and the fill's
  `scaleX`, from core-mirrored geometry (`sliderGeometry`); `width`, `height` and
  the ring are literal, which `styleScale` allows for a component's own geometry.
  **The thumb is positioned with the compositor-animated `translate` property
  (reading `--thumb-x`), never `left`** (2026-11-02, the maintainer seeing the
  handle "step" on a mute from 100): animating `left` relays out and repaints on
  the main thread every frame, which drops frames under a live session's load,
  while `translate` -- like the fill's `scaleX` -- runs on the compositor and
  stays smooth. The grow is the separate `scale` property, so position and grow
  animate at their own durations without sharing one `transform`. (An audit found
  this was the page's only transition of a layout property; every other
  animation -- the spinner, the connection dot's pulse, the window's grow -- was
  already `transform`/`opacity`.)
- **Grab.** A press adds `.grabbing` (so a finger too, not the flaky `:active`)
  and the thumb grows by `--thumb-grow`: `1.75` on a touch screen (28 px from
  16, the maintainer wanting it a few pixels bigger, 2026-11-01) and `1.5`
  under a mouse (24 px: on a computer 28 px read too big, the maintainer's ask
  of 2026-11-02, a finger covering the thumb and a mouse not); a mouse also
  grows it on `:hover`. This is the tactile feedback that was missing.
- **Drag vs. slide.** During a drag (`.dragging`, added once the finger moves
  past 3 px) the thumb and fill have **no** transition, so they track the finger
  1:1; a tap and the keyboard carry the shorter `var(--open)` transition, so they
  slide quickly to the point. Grabbing the thumb keeps a grab offset so it does
  not jump to the finger's centre; a tap on the track slides the thumb to the
  press. `setPointerCapture` routes the drag.
- **Mute/unmute.** The flag, marker and Mute button are set at once, then the
  slider slides to the shown value (0 or the level). This slide is longer and
  eased in and out (`.sliding`, 260 ms `cubic-bezier(0.37, 0, 0.63, 1)` =
  ease-in-out sine, `VOL_SLIDE_MS`), gentle at both ends -- a separate class so a
  tap and the keyboard keep the snappy `var(--open)` (the maintainer wanting the
  mute/unmute slide smoother, 2026-11-01). The gain fades to match with
  `AudioParam.setTargetAtTime` (`rampGain`) -- an exponential approach, a natural
  click-free fade that re-targets smoothly if mute is toggled mid-slide, rather
  than a per-frame loop or a straight ramp that could throw on overlap; mute
  releases the context after the fade, unmute opens it quiet and fades up.
  The slider moved within a Mute's fade unmutes in its place: the close is
  called off and the fade cancelled (`applyAudio`; R1-04 in
  `docs/audit/2026-11-06-release-review/`: the close came anyway, and the
  sound stopped under a speaker saying it played).
  `volumeShown` is still the one rule for the displayed value, the level kept
  while muted.
- **Keyboard and a11y.** `role="slider"` with `aria-valuemin/max/now/valuetext`;
  arrows move by one, Page by ten, Home/End to the ends (`sliderKeyStep`). With
  no audio channel the slider is dimmed (`.off`), out of the tab order and inert
  (since 2026-11-07 a session that did not ask for sound has no speaker at all,
  so the popover does not open there: `docs/design/2026-10-22-one-grammar-markers.md`,
  "No speaker without sound");
  its focus ring is gated like every ring but a text field's. A mouse press on
  the slider takes no focus from the desktop (its `mousedown` is cancelled, as
  the bar's buttons' is). Mute takes the focus a click gives it, so Space
  presses it again, and with no ring: the page's ring gate leaves the rings off
  for Space or Enter on the button the last pointer press landed on (the
  maintainer, 2026-11-02, who saw a ring after a click and a Space; a day's
  try that cancelled Mute's press sent the Space to the remote desktop
  instead, and was taken back). Tab still reaches both, and rings. Under
  `prefers-reduced-motion` the CSS transitions and the gain ramp are both off.
- **Tests.** `sliderValueFromX`, `sliderGeometry` and `sliderKeyStep` are pure
  and unit-tested in `input.test.mjs`; the DOM wiring was driven with synthetic
  PointerEvents against GNOME Remote Desktop from a phone-emulated Chrome (grab grows the thumb,
  a drag tracks 1:1, a tap and the keyboard slide, mute goes to 0 and unmute
  restores the level).
- **Confirmed** by the maintainer from the phone on testhost's deployment
  (2026-11-02): the grab, the 1:1 drag and, once the thumb moved by
  `translate`, a mute/unmute slide with no visible steps.

## Option B — compressed playback: Opus or AAC (medium)

What: decode the compressed audio GNOME Remote Desktop can send, instead of PCM, so a noisy
desktop costs a fraction of the bandwidth.

- Core negotiates a compressed `WAVE_FORMAT` in the Client Audio Formats
  reply (GNOME Remote Desktop's Opus; AAC as a second) alongside PCM, and hands the compressed
  blocks up as a new `AudioEvent` kind naming the codec. The page decodes
  them with WebCodecs' `AudioDecoder` (Opus and AAC are in its registry) and
  plays the PCM it yields through the existing path.
- Cost: format negotiation and framing in `rdpsnd.rs` (parsers get proptests,
  as every wire reader does), a new event kind, and a decode path in the page
  injected for the node tests as the video decoder is. No hand-rolled codec:
  the browser decodes, as it does H.264. A fuzz target over the compressed
  block, like `rdpsnd` today.
- Open question, now spiked (2026-11-01, below): does GNOME Remote Desktop offer Opus to a
  client that lists it, and how is it framed? It does; the framing follows
  from FreeRDP's interop contract and is confirmed by ear in the desk check.

Why it might wait: PCM over a LAN or the tunnel is not a measured problem;
this pays off on a constrained link, which is not today's.

### Spike result (2026-11-01)

Enabling audio in the live harness and logging `rdpsnd` at debug against
testhost's GNOME Remote Desktop (one throwaway run, reverted) showed GNOME Remote Desktop's Server Audio Formats
PDU offering three formats, in GNOME Remote Desktop's own preference order:

| idx | tag | rate | codec |
|---|---|---|---|
| 0 | `0xA106` | 44100 Hz 2ch 16-bit | AAC (`WAVE_FORMAT_AAC_MS`) |
| 1 | `0x704F` | 48000 Hz 2ch 16-bit | Opus (`WAVE_FORMAT_OPUS`) |
| 2 | `0x0001` | 44100 Hz 2ch 16-bit | PCM (`WAVE_FORMAT_PCM`) |

The tags are FreeRDP's (`libfreerdp/codec/audio.h`): GNOME Remote Desktop links libopus and
libfdk-aac and advertises both to a Windows-NT client that names the channel.
So GNOME Remote Desktop offers Opus. Core today announces only the PCM format back
(`numFormats=1`), which is why PCM is what plays.

**We take Opus, not AAC**, though GNOME Remote Desktop prefers AAC: WebCodecs' `AudioDecoder`
decodes Opus everywhere it exists (Chrome, Firefox, Safari), while AAC decode
is not guaranteed in Firefox or an open Chromium build (silent no-sound), AAC
is patent-encumbered where Opus is royalty-free (RFC 6716), and Opus is better
at low bitrate and lower latency. Opus at 48 kHz stereo is GNOME Remote Desktop's offer.

**Framing.** Each `SNDC_WAVE2` PDU carries one Opus packet: FreeRDP's server
DSP calls `opus_encode` once per block and FreeRDP's own client calls
`opus_decode` once per received block, so one block is one packet (Opus packets
are not self-delimiting; a concatenation could not be decoded). The frame is
one legal Opus duration (FreeRDP's `FramesPerPacket`, 20 ms at 48 kHz unless
set otherwise). WebCodecs reads the frame size from each packet's TOC byte, so
the client needs only the sample rate and channel count to configure the
decoder; the exact duration is a latency detail, confirmed by ear in the desk
check. This was not measured off the wire — observing Opus blocks needs sound
playing in the throwaway account's GNOME Remote Desktop session, which the desk check provides;
the framing above is FreeRDP's interop contract, and a wrong guess shows at
once as silence or noise.

### Design (being built 2026-11-01)

Automatic, no setting (the maintainer's call): the client offers Opus whenever
the browser can decode it and lets GNOME Remote Desktop choose.

- **Capability**: the page asks `AudioDecoder.isConfigSupported({ codec:
  'opus', sampleRate: 48000, numberOfChannels: 2 })` once at start-up (as it
  probes the video decoder), and passes the answer to `connect()` as
  `audioOpus` (default false). No `AudioDecoder`, or Opus unsupported, means
  PCM as today.
- **Core** announces Opus (`0x704F`) first and PCM second in Client Audio
  Formats when `LoginOptions::audio_opus` is set and GNOME Remote Desktop offered Opus, PCM
  alone otherwise. GNOME Remote Desktop then sends `SNDC_WAVE2` blocks tagged with the format
  index; core hands each block up as `AudioEvent` carrying the codec
  (`AudioCodec::Pcm` or `AudioCodec::Opus`) with the format's rate and
  channels, never decoding. A block of a format core did not announce is
  dropped with a warning.
- **Page**: `onAudio` with `codec === 'opus'` feeds each block to a
  per-session `AudioDecoder` configured from the event's rate and channels, as
  one `EncodedAudioChunk` (`type: 'key'`), and plays the PCM it yields through
  the existing gain/mute path; `codec === 'pcm'` is the path that exists. A
  decoder error gives up on Opus for the session and says so (the video
  decoder's fallback pattern), though GNOME Remote Desktop cannot be re-asked for PCM mid-stream
  without a reconnect, so the fallback is "no sound, said" rather than silent.
- **Tests**: `rdpsnd.rs` parsers get examples and proptests (no panic, no
  unbounded allocation on arbitrary bytes), the existing `rdpsnd` fuzz target
  feeds compressed blocks too, and the page's decode path is injected for the
  node tests as the video decoder is. The desk check is sound by ear on Chrome,
  Firefox and Safari, and the `rdpsnd` debug log showing Opus negotiated.

  *Amended 2026-11-06 (R1-07 of the release review,
  `docs/audit/2026-11-06-release-review/`):* the page's decode path was
  inline, calling the browser's `AudioDecoder` itself, and no test ran it. It
  is now `opusPlayer` in `input.mjs`, handed the browser's objects as
  `surfaceDecoders` is, and tested: configured from the first block, a key
  chunk a block, one give-up said once with nothing decoded after it, closed
  at the session's end with nothing of the old decoder's reaching the next;
  a page run holds `connect()`'s `audioOpus` to sound on and a decoder that
  takes Opus. Building it found an empty block, which core hands up for a
  12-byte Wave2 and which `AudioDecoder` fails with `EncodingError` (Chrome
  158, Firefox 159), giving up the session's sound; the player skips it.

## Playback, whatever the codec (2026-11-06)

Both paths, PCM and Opus's decoded output, end in one `AudioBufferSourceNode`
a block, started on the session's `AudioContext` through the volume gain.

- **A context the browser holds plays nothing, and the next press resumes it**
  (R2-12 in `docs/audit/2026-11-06-release-review/`). WebKit starts a context
  made outside the person's input suspended (Web Audio 1.1, the
  `AudioContext` constructor: one not "allowed to start"), and starts it only
  for `resume()` called while their input is handled. A reconnect's context
  is made by its timer, so in Safari the session an automatic reconnect
  brought back was silent for good, and every block went on being scheduled
  on a clock that did not move, each source keeping its buffer: one minute of
  48 kHz stereo PCM kept 3,000 sources and 59 MB in headless Chrome's
  suspended context (the same held state). So a block is dropped unless the
  context is `running` (`audioPlays`), the Opus decoder still fed every
  packet, since it carries state from one to the next; and a capture listener
  on the window resumes a held context at the activation-triggering events of
  HTML 6.4.3, a mouse's `pointerdown`, a touch's or pen's `pointerup` and
  `touchend`, and a `keydown` (`resumeAudio`). Chrome and Firefox start a
  reconnect's context at once, the page having been used, so nothing changes
  there. Dropping rather than queueing also keeps `applyAudio`'s promise of
  no burst at a resume. The desk check is Safari's: sound on, a forced
  automatic reconnect, then a press, and sound again. It was not run, and
  since 2026-11-22 is not owed: no change waits for a check in Safari
  (CLAUDE.md, Browser page).
- **Where a block starts** is one rule, `audioSlot` in `input.mjs` (R2-13 in
  the same audit; since 2026-12-03 `soundPlan`, which is this rule exactly
  with Keep sound whole on a shaky connection off and a target as late as
  sound has come with it on,
  `docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md`): straight after what is queued while anything is, a late
  block putting in no silence; a lookahead (`AUDIO_LOOKAHEAD_MS`, 150 ms)
  ahead of the clock once the queue has run dry, under `AUDIO_DRY_MS` (50 ms,
  over twice the device buffer the browser renders ahead by: 21 ms under
  Chrome 158's `playback` hint, 11 ms in Firefox 159, measured headless);
  and a lead grown past `AUDIO_SHED_MS` (300 ms) is shed, each block dropped
  until it is back at the lookahead. The rule it replaced started a block a
  lookahead ahead whenever less than that was queued, which put silence in
  while sound was still queued and left the lead at the worst stall so far:
  one 1.2 s stall, whose blocks TCP delivers at once when it ends, kept the
  sound 1.37 s late for the rest of the session, and a lead past 2 s (a 5 s
  stall, or a server clock 30 ppm fast for about 17 hours) started a second
  stream over the queue still playing. Now a stall the queue rides out
  costs nothing, a longer one costs one splice and the lead is back at the
  lookahead within a second, and nothing is ever scheduled over what is
  queued. Decoded sound is what is dropped, never an Opus packet before its
  decoder, which carries state from one to the next. The desk check is a
  remote video through a stall (the proxy's link held for a second): one
  skip, then the sound in step again.

## Option C — microphone input (large, its own design, privacy-sensitive)

What: send the microphone to the remote desktop over `AUDIO_INPUT`
(MS-RDPEAI), so a call or dictation on the remote machine hears this one.

- A new dynamic channel the client opens only when the person turns input on,
  a capture through `getUserMedia` (a permission, a sensitive one), encoded to
  PCM (certain) or Opus (if B lands), and sent. New in core (the channel, its
  PDUs, their parsers and a fuzz target) and in the page (capture, a level
  meter, a clear in-session indicator that the mic is live).
- This is a capability of its own weight and a privacy surface of its own: the
  mic is as sensitive as the clipboard, and the rules that keep clipboard
  content out of logs and storage have to be written for audio too (never log
  or store a sample; an unmistakable on-air indicator; off by default; a
  single clear way to stop). It needs its own design doc before any code, and
  the maintainer's yes on the privacy model.
- Open question to spike first: does GNOME Remote Desktop take `AUDIO_INPUT` from a Windows-NT
  client as it does from mstsc, and what does it do with it (which app
  receives it)? Measure off GNOME Remote Desktop's journal before designing.

Why it might wait: it is the most code and the most risk for a use the
maintainer has not named; it earns a design only once wanted.

## Recommendation

Build **A** if anything, and only when a session has wanted it: it is a day's
work, testable against GNOME Remote Desktop, and has no protocol risk. **B is being built**
(2026-11-01): the spike showed GNOME Remote Desktop offers Opus at 48 kHz stereo, so the client
takes it automatically where the browser can decode it (the Design above);
hold **C** for its own design and a stated need, since it is a channel, a codec
and a privacy model at once. None is urgent: sound works today.

## Open question

Which, if any, to build now — the maintainer's to pick. Until then the Sound
topic keeps the audio switch alone, and this doc is the menu. Since 2026-11-07
the session window's settings have a Sound topic too: this session's sound in
words, and the connection's Play remote audio for the next sign-in
(`docs/design/2026-10-26-island.md`, In a session).
