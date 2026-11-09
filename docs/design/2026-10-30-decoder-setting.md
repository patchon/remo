# The decoder as a setting

Status: decided 2026-10-30, the maintainer's ask: a setting for the hardware or the software decoder, the user's choice, with measurements later. Built the same day.

## What is known

The page asks WebCodecs for `prefer-software` because macOS VideoToolbox
takes this stream and outputs nothing, and the software decoder is right
everywhere. On the test phone (2026-10-30, the streams of
`docs/design/2026-10-30-test-automation.md`) software decodes a 640 × 960
picture in 5 to 8 ms, a third to a half of a core at 60 a second, and
asking for hardware gave 7 to 9 ms, steadier, every picture shown: no gain
in latency at that size, and what it saves in power and what it does at a
bigger picture were not measured. WebCodecs 7.9 makes the preference one a
browser need not honour, and nothing reports which decoder ran.

## The setting

- **Decoder**, in the window's Display under a Decoding heading, this
  browser's (`remo.prefs`' `decoder`, stored only as `prefer-hardware`;
  the decoder is the device's, not a connection's): a segmented choice,
  **Software** (the default) or **Hardware**. Its subtitle says it is what
  this browser is asked for, from the next connection, that Software works
  everywhere, and that Hardware may use less power or show nothing on some
  computers.
- **Read at each Connect** into the page's one hint (`decoderHint(search,
  stored)` in `store.mjs`), so a change in the window takes effect at the
  next connection without a reload. The address's `?decoder=` wins over the
  setting for the page's life, as `?log=` wins over the console switch; it
  is also the only way to `no-preference`, which is a measurement's value,
  not a choice to offer.
- **The request is named, never the result**: the configured line in Logs,
  Statistics' Decoder hint row and the stream's first lines say what was
  asked. A configuration the browser refuses is said on the bar and in Logs
  as today, naming the hint, so a person who chose Hardware on a computer
  that shows nothing knows what to turn back.

## Not chosen

- **Per connection.** The decoder belongs to the device the page runs on.
- **Changing mid-session.** Decoders are made per surface at a keyframe;
  a switch while connected would mean dropping them and asking for
  keyframes. A later step, if the setting is used enough to want it.
- **A platform default** (Hardware on Android, Software on macOS). Not
  before the measurements the maintainer deferred: power on the phone over
  adb (the test-automation design's M2), and a 1920 × 1080 picture under
  each hint, where a hardware decoder would earn a default.
- **In the session window's Display.** It takes effect at the next
  connection, and `docs/design/2026-10-25-settings-exposed-in-session.md`
  lets such a setting stay in the card's window.

## The fallback (decided 2026-10-30, the same day)

The maintainer chose Hardware on a Mac within the hour and got a black
screen: the configured line, then two minutes of `0 shown` with no error,
VideoToolbox's silence. On a Linux box without a hardware decoder Chrome
instead fails each attempt with an OperationError, which the page answered
by asking for a keyframe and trying again, a full refresh each time for
nothing. A setting must not be able to do either, so:

- **A decoder that shows nothing within a second is given up**
  (`decoderWatch` in `input.mjs`, `DECODER_SILENT_MS`): a decoder is
  configured at a keyframe that is fed to it at once, so a first picture is
  owed within a frame or two; the page starts a wait at each `configured`,
  ends it at the surface's first `decoded`, or when the decoder goes before
  then (a session's end, a resize, a redirect, its own error: what it never
  showed says nothing of the decoder asked for; R1-41 of
  `docs/audit/2026-11-06-release-review/`, where such a wait gave Hardware
  up a second after a Disconnect), and a wait that runs out names the
  surface. **A decoder error under a hint other than software** is the
  same case at once, a refusal of the configuration (`NotSupportedError`)
  included, which until R1-41 fell back a second later through the
  refused decoder's wait; under software a refusal is said, as above.
  **But a decoder the browser reclaims is no decoder failing** (T2-01 of
  `docs/audit/2026-11-06-release-review/`): WebCodecs 11 lets a browser
  reclaim an inactive or background codec, closing it with
  `QuotaExceededError`, and Chrome does so to a background tab's decoder
  idle for a minute, though it had shown pictures. Under any hint the page
  keeps the hint, says nothing on the bar or the Decoder row, writes one
  `info` line in Logs, and asks for a keyframe only at the surface's next
  chunk that is not one, whose new decoder needs it: asked at once, a
  still desktop in a hidden tab would have each new decoder reclaimed in
  turn, a refresh from the server each time.
- **The session falls back to Software**: the page's hint becomes
  `prefer-software`, the video is made anew (the worker's next generation,
  or the page's own decoders), each surface's last keyframe is fed to it
  again with no frame id (the page keeps a copy of each; the original is
  acknowledged by the old decoders' close: at once on the page's own path,
  and on the worker's by the `decoded` messages the worker sends under the
  old video's generation, which the page routes to that video through
  `sessionVideos`; until the review of 2026-10-30 found it, COR-004, the new
  video dropped those as another generation's, the frames were never
  acknowledged, and the picture froze after the fallback), and a keyframe asked for. The
  keyframe fed again is what brings the picture back at once: a still
  desktop answers the refresh request with nothing (measured headless at
  the greeter, 2026-10-30: no frame in 16 s after the request), and the
  request serves the deltas the old decoder swallowed on a moving one. Logs
  gets a warning naming the decoder that showed nothing, and the bar a
  notice, "The decoder asked for showed nothing, so this session decodes in
  software". Statistics' Decoder hint row follows at the next configured
  decoder. A fallback out of the poll that answers `connect()`, before the
  page holds the controller, is done once it does (`live()`).
- **The person is told three ways** (the maintainer's question of
  2026-10-30, how best to do it): the bar's notice, which rings the
  dot and writes the activity; the loading view's line while the picture is
  being brought back, since that is where the eyes are; and a note on the
  Decoder row in Display, that Hardware showed nothing on this computer and
  sessions on this page decode in software, so the setting explains itself
  where it would be changed.
- **The page remembers for its life** (`decoderShowedNothing`, never
  stored): a later Connect with the same hint chosen asks for software at
  once and says so in Logs, so a Mac with Hardware chosen does not go black
  for a second at every connection. The setting itself is left as the person
  set it, since a browser update may make it work.
- **The software decoder showing nothing** has nothing to fall back to: Logs
  gets an error line and the session goes on as before. Since R3-08 of
  `docs/audit/2026-11-06-release-review/` the bar says so too, as a notice,
  and the loading view says it in place of waiting for a picture, with no
  spinner and no whimsy (`docs/design/2026-10-30-connect-progress.md`).

## Open

1. The platform default, after the measurements above. **Answered 2026-11-02:
   Software stays the default everywhere, Android included.** Measured on the
   maintainer's test phone (Chrome 155) in its own
   Chrome, attached over adb (`perf_session.py --cdp --adb --battery`), the
   phone unplugged and its brightness fixed, at 1920 × 1080, the test
   account's maximized terminal flooded for 35 s, `?decoder=prefer-software`
   and `?decoder=prefer-hardware` alternated, three runs each (the range
   after each mean):

   | | Software | Hardware asked |
   |---|---|---|
   | Decode, median | 7.0 ms (6.8–7.1) | 9.9 ms (9.8–10.0) |
   | Decode, p90 | 17.0 ms (16.8–17.3) | 13.7 ms (13.3–14.1) |
   | Pictures decoded a second | 43.0 (41.9–43.6) | 39.0 (38.8–39.3) |
   | Pictures painted a second | 37.3 (36.6–37.7) | 24.3 (23.9–24.9) |
   | Power while scrolling | 2.72 W (2.46–2.98) | 2.70 W (2.55–2.87) |
   | Energy a decoded picture | 63 mJ (56–69) | 69 mJ (66–73) |

   Hardware saved no power that the runs' own spread does not cover, and it
   showed a third fewer pictures. Of the pictures it decoded, 38 % were never
   painted, where software leaves 13 % unpainted. **Why, measured the same
   day** (four more runs over USB, alternated, the paint and the page's
   handling of each picture timed by the harness):

   | | Software | Hardware asked |
   |---|---|---|
   | Pictures painted a second | 37.8, 36.9 | 25.2, 25.6 |
   | One paint call, median | 2.7 ms | 1.1 ms |
   | The page's handling of a picture, square-pixel frame included, median | 0.2 ms | 0.2 ms |
   | Gap between pictures into the decoder, median | 10.8 ms | 8.7 ms |
   | Shortest gap between decoded pictures | 2.0, 2.3 ms | 0.1, 0.1 ms |
   | Pictures a paint chose from, p90 | 2 | 3 |

   The paint is not slow (hardware's is faster) and the page's own handling,
   the square-pixel frame (`squared`) included, costs the same. Pictures go
   into both decoders at the same pace, in the server's bursts; software
   decodes a burst one picture after another, which spaces its outputs (never
   closer than 2 ms here), while the hardware decoder releases pictures of a
   burst together (0.1 ms apart), so several land inside one refresh and the
   presenter, which paints the newest at each animation frame (WASM-17),
   skips the rest. Nothing is broken: each painted picture is the newest, at
   a lower picture rate. A presenter that paints pictures arriving together
   on successive refreshes would keep them, at up to a refresh of added
   delay; with Software the default and the better here, it is not built.
   Counted in four more runs (`decode_gap_buckets`, `output_gap_buckets`, over
   adb on Wi-Fi after the phone's cable dropped twice): the gaps between
   pictures into the decoder are alike in both modes, 14 to 16 % under 1 ms
   and 28 to 34 % from 1 to 4 ms, the server's bursts. Out of the software decoder
   none is under 1 ms and 3.0 and 2.5 % are under 4 ms; out of the hardware
   decoder 14 % are under 1 ms and 43.3 and 41.7 % under 4 ms, the input's
   own spacing passed through. Those are the pictures inside one refresh
   that the presenter skips, and the pictures painted a second were 36.6 and
   36.5 against 22.4 and 23.7.
   The Statistics of a hardware run named
   `prefer-hardware` throughout, with no fallback, and the desktop 1920 × 1080.
