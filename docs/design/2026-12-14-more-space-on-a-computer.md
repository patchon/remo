# More space on a computer

The maintainer's ask of 2026-12-14: "often i find my remo-desktop cramped
inside the browserwindow and wanting more space", and, offered a choice
like the phone's: "i think it sounds wise to use the same idea as we do in
the mobile". Their display that day: Windows 11, 3440 x 1440 at 100 %.

## 1. What a computer has without it

Fit to browser window is the window as it is: on a display at 100 % one
desktop pixel to each of the screen's, on a display at 200 % the window's
device pixels at a scale of 200 %. Either way the desktop has exactly the
room the window has. The fixed sizes are no larger than 1920 x 1080, and a
desktop larger than the window scrolls. More of the desktop on the screen
needs one of two things:

- **The same pixels at a lower scale.** On a display with pixels to spare,
  a laptop at 200 %, the desktop asked for with the window's device pixels
  at 150 % has a third more room each way, every pixel still the screen's
  own: sharp, and no more pixels to send. A display at 100 % has none to
  spare.
- **More pixels than the window, scaled down to fit.** On any display, a
  desktop larger than the window shown whole in it, as Windows' own client
  does with smart sizing: everything smaller and softer, and more pixels to
  draw, send and decode.

The phone's Fit to browser window, more space (`docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md`,
7 and 8) is both at once: what the desktop looks like is twice the window a
side, and its pixels are the density it is shown with (that design's
section 1), so it uses the screen's own pixels first and is scaled down
past them.

## 2. The rule

- **A computer is offered three amounts of more space**, after Fit:
  `Fit to browser window, a little more space`, `Fit to browser window,
  some more space` and `Fit to browser window, more space`
  (`FIT_LITTLE_MORE_SPACE`, `FIT_SOME_MORE_SPACE`, `FIT_MORE_SPACE` in
  `store.mjs`): 1.25, 1.5 and two times the window a side (`fitTimes`).
  The last is the phone's own choice. Each row says what everything shrinks
  to under it (`sizeLine`): to 80 %, to two thirds and to half. The three
  are there for the maintainer to try on their own displays and say which
  stay; those that go will read as the nearest that stays
  (`normaliseDisplay`), as the phone's day of two choices did.
- **A touch screen keeps its one**, more space, and is offered neither of
  the other two unless it is a connection's choice, so that the list never
  shows nothing chosen (`moreSpaceHidden`, which now takes the choice).
- **Each is the phone's more space on a computer.** What the desktop looks
  like is the window's shape that many times over (`choiceSize`); it is
  the window's, followed as Fit is (`followsWindow` by `fitTimes`), the
  page asking only once a drag has settled.
- **Shown whole and centred in the stage** (`showCanvasBox`, by the wasm's
  `OneCanvas.fitted`, core's `letterbox`): a computer's more space no longer
  scrolls. While a resize is followed, the picture is fitted into the stage
  as it is, never stretched over it, as on a touch screen; the stretch is
  Fit's, whose desktop is the stage.
- **Asked at the density it is shown with** (`denseDesktop`, the touch
  screen's: core's `desktop_density` of what the desktop looks like in the
  window at a zoom of 1, and `densityFor`'s steps and 4K budget; with Use
  full resolution off, 1). On a laptop at 200 % with a window of
  1440 x 900, more space is 2880 x 1800 at 100 %, the window's own device
  pixels, pixel for pixel; some more space is 3240 x 2024 at 150 %, nine
  of its pixels shown in eight of the display's, a little softer; a little
  more space 3150 x 1966 at 175 %. On a display at 100 % each amount is
  its pixels at 100 %, scaled down to the window: a little more space in a
  window of 1000 x 700 is 1250 x 874, shown 1000 x 699.
- **The pointer maps by its share of the box** (`OneCanvas.pointer`, as for
  any box), so a press lands on the desktop pixel under it at any amount.
  The remote pointer keeps its own size: it is drawn at the density the
  desktop was asked at, as it always was, and is not scaled down with the
  picture, so it is the size it has over this computer's own desktop.
- **Statistics' Display says what the desktop looks like**, as on a touch
  screen (`Scale=100 %, looks like 4300 × 1624`), the page knowing it from
  the request.

## 3. What a server makes of a larger desktop

This is the server's, and the rule above does not change for it. On
testhost, gnome-remote-desktop 51.0 with an NVIDIA RTX 4070 Ti:

- **NVIDIA's H.264 encoder takes up to 4096 pixels a side.** Measured
  2026-12-14 with ffmpeg's `h264_nvenc` on testhost's own card: two frames
  of 3440 and of 4096 wide were encoded, and 4112, 4300 and 5160 were
  refused (`No capable devices found`); GStreamer's `nvautogpuh264enc`
  says `width: [ 160, 4096 ]`, `height: [ 64, 4096 ]`.
- **Past it gnome-remote-desktop encodes the monitor in RemoteFX
  Progressive on its processor.** Read in 51.0's
  `src/grd-rdp-dvc-graphics-pipeline.c`: a surface gets an NVENC session
  only where `grd_hwaccel_nvidia_create_nvenc_session` succeeds, and
  `grd_rdp_dvc_graphics_pipeline_refresh_gfx` encodes a surface without one
  with `refresh_gfx_surface_rfx_progressive`. Core decodes Progressive
  (Bitmap codecs in the graphics channel, CLAUDE.md), more slowly than the
  browser decodes H.264.
- So with the browser maximized on a display 3440 pixels wide, every amount
  is past 4096 and none is H.264 there; with the browser half that width,
  as the maintainer's was that day, every amount is within it.
- **remo caps no desktop at 4096** (decided 2026-12-14, the maintainer's
  word): the bound is this server's encoder's, not RDP's or remo's, and a
  cap would take the larger amounts away where they were asked for. If the
  picture is slow past it, that is measured then.

## 4. Measured

On 2026-12-14, with the page as it ships (a release build, through the
lab's own proxy) in headless Chrome against the lab's Fedora guest,
gnome-remote-desktop 51.0 with no hardware encoder, at its sign-in screen
(`tools/browser_repro.py --display`). The tool's window came out 1760 x
1333 page pixels where 1720 x 1300 was asked, and 3480 x 1333 for 3440 x
1300; the page asks by the window it measures.

| Window (page px) | Display | Choice | Desktop asked and given | Scale |
|---|---|---|---|---|
| 1760 x 1333 | 1 | a little more space | 2200 x 1666 | 100 % |
| 3480 x 1333 | 1 | a little more space | 4350 x 1666 | 100 % |
| 3480 x 1333 | 1 | more space | 6960 x 2666 | 100 % |
| 1480 x 933 | 2 | some more space | 3330 x 2100 (looks like 2220 x 1400) | 150 % |
| 1480 x 933 | 2 | more space | 2960 x 1866, the display's own pixels | 100 % |

- The server took every size, past 4096 a side included, and sent it in
  RemoteFX Progressive, as this guest sends everything.
- Each screenshot of the page shows the whole sign-in screen in the
  window, every corner of it, nothing scrolled.
- A press made through the page on the maintainer's row of the sign-in screen
  under a little more space opened its password prompt, drawn at 80 % of
  its size under Fit (its picture 128 pixels across against 160). The
  wasm's `OneCanvas.pointer`, watched in the page, took a move at
  696, 528 on a box of 1760 x 1332 to the desktop's 870, 659 of 2200 x 1666.

Not measured: what a moving picture costs at these sizes, on the server
(Progressive on its processor) or in the page (core's decoding of it).
The sign-in screen stands still.

## 5. Not measured, and open

- **Which amounts stay**: the maintainer's, once tried.
- **Amounts that land on a step for the screen in use**, so that each is
  pixel for pixel wherever the display has pixels to spare (at 200 %: 1.14,
  1.33 and 2 times the window, at 175 %, 150 % and 100 %), where the three
  fixed amounts are pixel for pixel only as section 6's table shows. Not
  proposed: on a display at 100 % no amount can be.
- **Whether a desktop is to be held to 4096 a side**, so that testhost
  keeps H.264 at any window: the maintainer's, once the cost of
  Progressive at those sizes is known (section 4). Held so, a maximized
  ultrawide window would have about a fifth more room each way at most.
- Windows' and xrdp's limits on a large desktop.

## 6. Softer on this screen, said under each amount

The maintainer tried the three on testhost's deployment on 2026-12-14, on
their display of 3440 x 1440 at 100 %, and found them not pixel perfect:
blurred, zoomed out. That is the arithmetic of a display with no pixels to
spare (section 1): a little more space shows each of the desktop's pixels
in 0.8 of the display's, and a line or a letter's stroke one pixel wide
cannot stay sharp in less than one. So each row now says so where it is
true (decided the same day, the maintainer's ask):

- **The line under an amount ends `and softer on this screen`** where the
  desktop it would ask for is shown shrunk by more than a hundredth, or
  enlarged by more than the twentieth the density steps take as sharp
  (`sizeLine`'s `shown`, `moreSpaceSoft` in `store.mjs`). `shown` is
  `moreSpaceShown` in the page: core's `desktop_density` of what the
  desktop would look like in the window as it is, over the step
  `densityFor` would ask it at, or 1 with Use full resolution off; the
  card's list by the card's switch, the session's by the session's.
- **The lines follow what they depend on**: drawn again at every `resize`
  of the window, which a zoom and a move to a display of another ratio
  make, at Use full resolution's change, and with the card's list.

Which amounts are pixel for pixel, the scale asked in steps of 25 %
(`DENSITY_STEPS`; the shown pixels are the display's to each of the
desktop's):

| Display | A little more space | Some more space | More space |
|---|---|---|---|
| 100 % | 0.8, softer | 0.67, softer | 0.5, softer |
| 125 % | 1, at 100 % | 0.83, softer | 0.63, softer |
| 150 % | 0.96 at 125 %, softer | 1, at 100 % | 0.75, softer |
| 175 % | 0.93 at 150 %, softer | 0.93 at 125 %, softer | 0.88, softer |
| 200 % | 0.91 at 175 %, softer | 0.89 at 150 %, softer | 1, at 100 % |
| 250 % | 1, at 200 % | 0.95 at 175 %, softer | 1, at 125 % |

Whether the browser could shrink the picture with less loss than its own
scaling of the canvas is section 7's.

## 7. A better shrink in the page: measured, not built

Asked the same day (the maintainer's ask): whether the page could shrink the
picture with less loss than the browser's own scaling of a canvas larger
than its box. A spike, never committed: with `?downscale=low|medium|high`
the video worker drew into a store of the desktop's own pixels and drew
that into the box's device pixels with `drawImage` at that
`imageSmoothingQuality`, once an animation frame after any draw.

Measured on 2026-12-14 against the lab's Fedora guest (gnome-remote-desktop
51.0, its sign-in screen) in headless Chrome at a display ratio of 1, a
window of 1760 x 1333, each amount and each way of shrinking one session;
the page's own picture (`pageshot`) compared with a Lanczos and a box
(area-average) shrink of the store (`shot`), made offline at the box's
exact place, over the text of the user list. Edge energy is the mean of a
3 x 3 Laplacian's magnitude, the fine contrast left:

| Amount | The browser, as remo ships | `low` | `medium`, `high` | Lanczos | Box |
|---|---|---|---|---|---|
| a little more space, 0.8 | 9.38 | 9.38 | 9.38 | 11.24 | 11.17 |
| some more space, 0.67 | 8.30 | 8.30 | 8.08 | 9.02 | 8.30 |
| more space, 0.5 | 6.50 | 6.50 | 6.50 | 6.56 | 6.51 |

- **The browser's own choices change nothing**: `low` is the browser's
  scaling pixel for pixel, `medium` and `high` are one picture, 0.4 to
  0.5 dB nearer the Lanczos shrink and no sharper.
- **A shrink of the page's own** (Lanczos, or an area average at 0.8) would
  keep about a fifth more fine contrast at 0.8 and a tenth more at 0.67, and
  nothing at 0.5, where the browser's is already the area average (57.7 dB
  to it). Seen at three times, the difference is in thin lines, an outline
  of two pixels; in the letters it is hard to see. None of them is pixel
  for pixel.
- Not measured: the maintainer's own Chrome on Windows, whose compositor
  draws on the GPU where headless Chrome draws in software, and what such a
  shrink costs a frame (a resampling pass over every picture, in WebGL or
  the wasm).

## 8. Sharper shrinking, the person's to try

Decided the same day (the maintainer's ask, after section 7: "add an option
for Lanczos and make it up to the user if it wants to try it or not"):

- **A switch of this browser's, off by default**: Display's Sharper
  shrinking (`sharpShrink` in `remo.prefs`, stored only when on), on a
  computer alone, since a touch screen's zoom enlarges the canvas with a
  CSS transform and a picture shrunk to the box first would lose what the
  zoom shows. It is this browser's because what it costs and what it gains
  are this screen's and this graphics card's, as the Decoder is. It acts at
  once, in a session too.
- **Where it shrinks**: a computer's desktop shown whole (an amount of more
  space), drawn by the video worker, and larger than its box in the
  display's pixels on a side (`sharpShrink` in `input.mjs`, the one rule).
  Anywhere else the browser scales the canvas as before, and a desktop
  shown pixel for pixel is never resampled.
- **What it does**: the worker draws every picture into a store of the
  desktop's own pixels, as ever, and shrinks it into the canvas on the
  page, which then has the box's size in the display's pixels, with
  Lanczos-3 in WebGL 2: Pillow's resampling (`Resample.c`,
  `precompute_coeffs` and `lanczos_filter`), a horizontal pass and then a
  vertical one, each output sample's weights computed once a size by
  `lanczosWeights` in `input.mjs` and held to Pillow's by its tests, and
  the pass between them kept to 8 bits as Pillow keeps it. The box stands on
  whole display pixels, its size the canvas's divided by the ratio, so the
  browser draws the canvas pixel for pixel and adds no scaling of its own.
  The shrink runs once an animation frame after a draw, in the frame of the
  draw (a picture drawn in the worker's animation frame is shrunk in that
  frame), never a frame later.
- **What reads the picture reads the desktop's own pixels**: `remoPixels`,
  `remoScreenshot` and every read of a kept picture are the store's, the
  same with the switch on or off.
- **Where it cannot**: a worker whose global has no WebGL 2, a context the
  browser refuses or loses. The worker says why once, the page writes it
  in Logs and under the switch, and the browser scales as before until the
  switch is turned on again.
- **Said in Logs**: each change between the page's shrink and the
  browser's, with the sizes.
- **Not a default**: section 7 found a fifth more fine contrast at a little
  more space, a tenth at some more space and nothing at more space, in
  headless Chrome; whether that is worth a resampling pass on this computer
  is the person's to see.

### Measured, 2026-12-14

- **What the page shows is Pillow's Lanczos**: the lab's Fedora guest at
  each amount, in headless Chrome at a display ratio of 1 with WebGL 2 on
  SwiftShader (`--use-angle=swiftshader --enable-unsafe-swiftshader`; with
  no flag headless Chrome gave the worker no WebGL 2, which the page said
  once in Logs and scaled as before). Chrome's own screenshot of the page,
  at the box, against Pillow 12.3.0's `resize(..., LANCZOS)` of the store:
  every pixel equal but for one patch at the top, GNOME's clock, which moved
  between the two screenshots, and a level of rounding in 1 pixel (some
  more space) and 242 (more space). So the box stood on whole pixels and
  the browser added no scaling of its own.
- **Fine contrast** over the same text as section 7 (edge energy), the page
  as it shows it: 10.64 against the browser's 9.38 at a little more space,
  9.03 against 8.30 at some more space, 6.56 against 6.50 at more space.
- **What it costs**, at the maintainer's display, 3440 x 1440 (stores of
  4300 x 1800, 5160 x 2160 and 6880 x 2880), the worker's own shrink lifted
  into a page, 120 shrinks in a row and one read at the end, three runs: on
  testhost's RTX 4070 Ti through OpenGL (`--use-angle=gl-egl`) 0.83 to 1.06
  ms a shrink, where a 2d `drawImage` of the same sizes is 0.10. Through
  Vulkan in headless Chrome on Linux the 2d canvas itself was not on the
  graphics card (a `drawImage` 40 to 76 ms), so those numbers say nothing.
  Not measured: Chrome on Windows (Direct3D), a smaller graphics card, and
  a moving picture's frame rate with it on.
- **Tried by the maintainer** from Chrome on Windows, on their display of
  3440 x 1440 at 100 %, on testhost's test build the same afternoon: "that
  makes all the difference!". **It stays off by default** (decided the
  same day, the maintainer's word: opted in, since it is a little more work
  for the computer).

## 9. One Fit row, and how much more space beside it

The maintainer's word of 2026-12-14 evening, after trying the three: keep them all, and lay them out
as is best for the person ("maybe a dropdown?"). The page has no native dropdown (every `<select>`
hidden and drawn, `docs/design/2026-10-21-no-native-dropdowns.md`), and four rows of Fit in a list
of nine read as four different sizes where they are one: the window's, in four amounts.

- **Desktop size lists Fit to browser window once.** Its row is chosen for Fit and for each amount
  of more space (`sizeRow` in `store.mjs`: the row a choice is drawn as), and the amounts have no
  row of their own in either window's list. Choosing Fit's row from another size chooses Fit
  itself, no more space.
- **A row under the list says how much more space, while Fit is chosen**: `More space`, a
  segmented choice of None, A little, Some and More (`MORE_SPACE_NAMES`; on a touch screen None and
  More, `moreSpaceAmounts`, with a smaller amount only while it is the connection's), and under its
  title what the chosen amount does (`sizeLine`): the size of this window for None, the screen's
  shape on a touch screen, and for an amount what everything shrinks to, softer on this screen
  where it is (section 6). Each button's tooltip is its own amount's line. Before connecting it sets
  the connection's choice; in a session it asks for that desktop, as the list's rows do, and names
  the amount running until a resize confirms another (the list's rule).
- **What is stored does not change**: a connection's `display` is still one of the four Fit
  choices, so a build before this one reads it as it did, and this one reads every older value.
- A note on a request (`sizeNotes`: asking, or kept) stands under the row the request is drawn as,
  so a request for an amount is said under Fit's.
