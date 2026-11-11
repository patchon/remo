# remo flying while the page connects

Decided 2026-11-11, the maintainer's choice from the design canvas "remo's
robot in the app" (Connecting: the loading view), with the ground the
maintainer argued for: the theme's own, so pressing Connect changes nothing
behind the card.

## The view

The loading view (`#loading`, `docs/design/2026-10-30-connect-progress.md`)
shows from go-live until the first picture, again from a redirect before
one, and while a reconnect waits.

- **remo flies in place of the spinner**: the robot of the README's "Fast
  performance" section, his speed lines kept, 150 px wide, floating up and
  down and tilting a little (`remoFly`, 1.8 s a sway). He holds still while
  the line says no picture can come (`data-stuck`, as the spinner stopped),
  and under `prefers-reduced-motion: reduce`. Decoration: an empty `alt`
  and `aria-hidden`.
- **The view has the theme's ground** (`--bg`, light or dark as chosen) and
  the theme's colours for its words (`--text`, the whimsy `--muted`): the
  page behind the card goes on behind remo, so nothing changes when the
  card goes. Until now the view drew no ground over the black stage and so
  took the dark scheme's colours whatever Light or dark said (R1-23 of
  `docs/audit/2026-11-06-release-review/`); with a ground of its own it
  takes the theme's, held to 4.5:1 on it in every theme.
- **The first picture fades the view out** over `--slide`, 320 ms
  (`#loading.leaving`, its opacity alone), so the picture comes up through the theme's ground;
  where the picture does not fill the window, the stage's black around it
  comes up with it. Nothing else fades it: Disconnect, the session's end
  and a Connect that starts over hide it at once, and a view shown again
  while it fades stays. Under reduced motion it goes at once.
- **The stage stays black** around a picture that does not fill the
  window, as video and other remote desktops do: a bright frame around the
  desktop would draw the eye from it, and glare in a light theme.

## While a reconnect is under way

The maintainer's ask, from the canvas's Reconnecting artboard: from a lost
connection until the session is back or the reconnect gives up, waiting or
trying, the view shows the robot of the README's "Automatic reconnection"
section, the cloud with its circled arrows (`#loadingReconnect`,
`static/robot-reconnecting.webp`, made by
`docs/images/src/robot-reconnecting/make.py` the same way, at its own size),
in remo's flying place, 90 px tall (the maintainer's size), and **still**: the countdown under
it already says something is happening, and a robot standing by reads as
the calm wait it is. The view keeps it from the reconnect's first wait to
its end (`data-mode="reconnect"`), so it does not flip back to the flying
robot for each attempt's stages.

The stage line is 12 px (`--t-stage`, the maintainer's size of 2026-11-11), connecting or reconnecting. Its words while a reconnect waits are two lines, what happened and what happens next
(`reconnectLines`: `Connection lost` or `Connection lost (code N)`, then
`Reconnecting in N s, attempt N of 8`), each a phrase (the wording's rule
3), where the session bar and Logs keep the one line of two sentences
(`reconnectLine`). The stage line keeps a line break as it is
(`white-space: pre-line`), within its two lines of room.

## The image

`static/robot-flying.webp`, served as every embedded file is, `image/webp`,
`no-store`, loaded with the page (about 30 KB), so he is there the moment
the view shows. Made by `docs/images/src/robot-flying/make.py` from the
avatars' sheet: the robot cut out by `docs/images/src/avatars/make.py`'s own
`cut`, at his own 379 × 291, lossy WebP at quality 90 with his alpha kept.

## Checks

- `make test_js`: the view's markup (the robots, decoration, their sizes; the
  live region and the whimsy as before), its ground and colours, held to
  4.5:1 in every theme, light and dark; remo still while stuck and under
  reduced motion; the first picture fading the view out and the other ends
  hiding it at once.
- `cargo test -p remo-proxy`: the image served as `image/webp`,
  `no-store`; the four edits held together by the build script's test.
- In headless Chrome against testhost: the view in a light and a dark
  theme while connecting, and its fade as the first picture comes.
