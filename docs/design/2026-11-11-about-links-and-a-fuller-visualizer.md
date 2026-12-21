# About's links, and a visualizer that fills its room

Decided 2026-11-11, the maintainer's asks from screenshots of the phone
(testhost's deployment of `d19dc06`).

## 1. The visualizer fills the Sound page

With the picture at 270 px at most (`docs/design/2026-11-10-sound-page-
volume-password-notices.md`, 1), a phone's session window taller than the
page left an empty band under the looks. The picture now takes the room the
pane has, growing past its height as well as giving way to 140 px
(`#soundVisStage`: `flex: 1 1 var(--vis-h, 270px)`; the tuning window's
Height is where it starts, no longer a ceiling), and the box grows with it
only while the picture shows: with None, or in a session without sound, the
box is its one line and nothing grows. The looks keep their size; taller
thumbnails were the other choice, and a picture that fills reads better.

### A visualizer at rest draws nothing

The maintainer's ask, from a screenshot of Mountains with nothing playing:
the empty box and the line in its middle read well, and every visualizer
does the same at rest. Once the visualizer rests (muted here, nothing
playing, sound not set up yet, or the browser holding it) and its bands
and meters have fallen (`restingFrame` in `input.mjs`: each under a
hundredth of the height), the whole picture fades out, Glow's dark ground,
the smears, caps and floor lines with it (Mountains' curve along the
bottom, Bars' 1 px bars and the meters' empty tracks), and once it has
gone nothing is drawn: the box's own ground shows, with the rest line in
its middle. When sound plays again the picture fades back in. The fade is
the canvas's own opacity, which the browser composites, stepped evenly
over 300 ms out and 250 ms in (`fadeToward`, `VIS_FADE_OUT_MS`,
`VIS_FADE_IN_MS`), and set at once under reduced motion, so Glow never
flashes from light to dark. While it plays, every visualizer draws as
before.

Measured against testhost with real sound: waiting for every smear and cap
to fall too, and fading with an easing that only nears its end, left Glow
dark and empty 3.4 s after a mute. Fading once the bands have fallen, the
smear going with the picture, takes about a second.

A row of the box that gives way to the picture leaves at once, where the
page's rows fade and slide out over `--quick` keeping their place
meanwhile: from None to a visualizer, "The visualizer is turned off" kept
its 84 px for 170 ms, the picture squeezed beside it, and the rest line
slid down 41 px when it went (measured at 412 px). A row that comes still
fades in.

The tabs over the picture lose their accent underline: the chosen one is
bold, and a keyboard's focus keeps its ring.

## 2. About's links

- **In line with their rows.** Measured in Chrome at 412 px and 1320 px,
  every About row's key and value share a centre within 0.4 px but Source
  code's, whose GitHub link sat 1.5 CSS px above it (3 device pixels on the
  phone): the link was an inline flex box on the value's text baseline. A
  value holding a link is now a flex box itself, centring the link in the
  row as the key is.
- **Like the other values.** About's links are in the values' muted
  colour and type, their marks too, with no underline: the mark says a
  value is a link, and a mouse's hover underlines the words (the
  maintainer's ask, after a first build in the text's colour and the
  commit in a monospace type).
- **The commit is a link.** The copy button goes. The commit is a commit's
  mark (a circle on a line, as git's tools draw a commit) and its first 12
  characters, linking the commit on GitHub
  (`https://github.com/patchon/remo/commit/<commit>`, `commitLink` in
  `store.mjs`), the whole hash and where it goes its tooltip. A build that
  names no commit shows a dash, with no mark and no link.
- **The source is the repository.** Source code's GitHub links the
  repository's root, `https://github.com/patchon/remo`, whatever the build
  (`sourceLink`), its tooltip "remo's source on GitHub"; the build's own
  commit is the commit's link, which offers that source still (AGPL-3.0
  section 13).
- **No line under About's title.** "This page and what it keeps" said what
  the headings under it say.

## Checks

- `make test_js`: `restingFrame`; the tabs with no underline; `commitLink`; About's commit link, its tooltip, the dash
  without a version; no copy button; no underline; the Sound page's rules.
- In headless Chrome against testhost: the rows' centres measured again,
  and the Sound page at 360 and 412 px with no band under the looks and no
  scroll.
