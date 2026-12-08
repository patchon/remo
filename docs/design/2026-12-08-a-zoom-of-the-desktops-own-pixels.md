# A zoom of the desktop's own pixels

Decided 2026-12-08, the maintainer's ask from the phone, once the keyboard
there moved the picture as it should: whether the desktop's resolution could
follow what is shown, so that a zoom zooms the desktop and not a picture of
it. Two ways were offered, and the maintainer chose the first to try: **the
same desktop with more pixels**, not a smaller desktop.

Until now a touch screen's desktop was asked at 100 % in its own pixels
(`docs/design/2026-10-20-phone-step-1.md`), fitted whole into the window,
and a pinch enlarged the picture (`docs/design/2026-10-20-phone-step-2.md`).
A desktop that looks 640 x 856 was 640 x 856 pixels, shown across 1176 of
the phone's, so it was soft at rest and softer zoomed.

## 1. The rule

- **What a desktop looks like and how many pixels it has are two things on a
  touch screen.** A Desktop size, Fit to browser window included, says what
  the desktop looks like (`looks`: what `displaySize` gives at a ratio of 1,
  floor and ceiling as before). With Use full resolution on, it is asked
  with as many pixels to each of those as the display shows it with, and at
  the matching scale, so that everything on it stays the size it was and is
  drawn sharper. MS-RDPEDISP carries both, as it does for a computer's
  high-resolution display.
- **How densely it is shown is core's measure**
  (`display::monitors::shown_density`, the wasm's `desktop_density`): the
  desktop letterboxed into its room, the side that fills the room in device
  pixels, times the zoom, over what the desktop looks like on that side. A
  window of 448 x 857 CSS px at a ratio of 2.625 shows 640 x 856 across
  1176 device pixels: 1.8375 to one. Zoomed to twice the size, 3.675.
- **The density asked for is a step of a list**, the page's policy
  (`densityFor` in `store.mjs`): 100, 125, 150, 175, 200, 225, 250, 300,
  350, 400, 450 and 500 %, the scales Windows offers (`DENSITY_STEPS`). The
  least step that leaves the picture enlarged by no more than a twentieth
  (`DENSE_ENOUGH`), and never one whose desktop has more pixels than a 4K
  screen, 3840 x 2160 (`DENSE_PIXELS_MOST`, `densestStep`): 640 x 856 goes
  to 350 %, 1280 x 800 to 250 %, 1920 x 1080 to 200 %. A density running is
  left until it is short, or until the desktop has a quarter more pixels a
  side than are shown (`DENSE_SPARE`), so a small move of the fingers asks
  for nothing.
- **The pixels of a desktop at a density are core's rounding**
  (`denseSize`, over the wasm's `desktop_pixels`), under the page's policy
  of even sides, as every desktop's are.
- **At Connect and at a size chosen**, the density is the one the desktop
  is shown with whole. **After a zoom**, once the picture has stood
  `DENSE_SETTLE_MS` (400 ms) where the fingers left it, the same desktop is
  asked for again at the density the zoom shows (`denseAsk`): one request
  at a time, none while a finger is down or a button held, and only ever
  for the desktop running, never for another one (a window 28 px taller
  under a keyboard is another desktop, and is the window's to follow).
- **The request is quiet**: nothing on the bar, no amber dot, no line on
  the list of sizes, one `debug` line in Logs. Until its answer the picture
  is the old one enlarged, and the answer carries it into the new store, so
  nothing but the sharpness changes. A request no resize answers within
  `DENSE_WAIT_MS` (2 s) is given up without a word, and that size is not
  asked for again this login (`denseKept`), or a server that takes none
  would be asked at every pinch.
- **The view is kept**: the zoom and where the picture stands go by what
  the desktop looks like (`layoutChange` is fed `desktopLooks`), so a
  desktop come with other pixels is the same desktop, in the same place.
- **Use full resolution off** is the touch screen of before: 100 %, the
  desktop in its own pixels, a zoom the picture's alone.

## 2. The spike

CLAUDE.md asks for one before anything that depends on a server honouring a
field. The page as a computer, Fit to browser window with Use full
resolution, its window kept at 640 x 856 CSS px and the device ratio stepped
(the lab, 2026-12-08):

| Server | Steps of the list, 125 to 500 % | A scale between two steps | Answer |
|---|---|---|---|
| gnome-remote-desktop 51 (Fedora) | each given exactly, pixels and scale | given exactly | 0.44 to 0.81 s |
| Windows 11 | each given exactly | taken as the nearest step: 140 % as 150 %, 206 % as 200 %, the desktop then looking another size | 0.36 to 0.60 s |

So the steps are Windows' own, and nothing between them is asked. The
guest's Firefox on GNOME rounds a scale to its own app units (175 % reads
1.7647 there); the desktop's pixels were what was asked each time.

## 3. The fingers wait

A server changes to the new desktop at a moment the page cannot see, so a
press sent while a request waits is in one desktop's pixels and may be read
in the other's, at another place by the whole difference of the densities.

- **From a request until its answer**, a finger's moves, buttons and the
  scrolling a pan leaves over are kept in order (`holdTouches`,
  `keepTouch`), each with the place it was made at as a share of the
  desktop, and go in the pixels the desktop then has (`releaseTouches`). A
  mouse's and a pen's go as they come, as before.
- **And for `TOUCH_SETTLE_MS` (400 ms) after the resize has come**
  (`touchesAfterResize`), those made meanwhile too. Found by the lab the
  same evening: a Windows server says the new desktop at once, 30 to 60 ms
  after it is asked, and goes on changing to it, and drops presses it is
  sent meanwhile. On Windows 11, as a desktop went from 175 to 350 %, 11
  taps of 37 were never heard by the guest, every one of them sent within
  169 ms of the resize, where 8 others got through; none of the 18 sent
  later was lost, and none of 5 on the way back to 175 %. Nothing the
  server sends marks the end of it: its first picture of the new desktop
  came 48 to 230 ms after the resize, and holding the presses for that
  picture, which was tried first, still lost 6 of 24. So the wait is a
  time, over twice the latest loss seen. A slower path only adds to it,
  both ways. With a wait of 300 ms, 24 taps of 24 made in that window were
  heard, each at its pixel, and with 400, chosen for the room it leaves a
  slower server, 12 of 12. gnome-remote-desktop answers once it has changed
  and lost none, through a path of 40 ms each way too. SC-40 of
  `docs/audit/2026-11-16-server-compatibility.md`.
- **The remote pointer is put back at its place** in a desktop come with
  other pixels (`samePlace`), as a move ahead of whatever the fingers did
  meanwhile: the server keeps the pointer at its pixel, which is another
  place now.

## 4. The settings and the words

- Use full resolution applies on a touch screen (it was off there, saying
  why), the connection's as everywhere, on unless turned off. Its line
  there is `Sharper text, also when you zoom in`.
- Desktop size's ? has a touch screen's three paragraphs in place of a
  computer's two: what a size is there, what Use full resolution does
  there, and what it costs and when to turn it off.
- Statistics' Display has a row for the scale the desktop was asked at,
  with what the desktop looks like where the page knows: `Scale=350 %,
  looks like 640 × 856`.

## 5. Measured

With the page as a phone of 448 x 857 CSS px at a ratio of 2.625, in the
harness's Chrome, against the lab (2026-12-08):

- At sign-in the desktop is 1120 x 1498 at 175 %, shown 448 x 599 CSS px.
- A pinch to twice the size asks for 2240 x 2996 at 350 % 400 ms after the
  fingers lift. The resize came 0.63 to 0.81 s after the lift on
  gnome-remote-desktop, and about 0.45 s after it on Windows 11, whose
  first picture of the new desktop followed 0.05 to 0.23 s later. The
  picture's box did not move by a tenth of a pixel, and the stage's picture
  scene is sharper in the screenshot after than in the one before.
- A tap made while the request waited, and one made zoomed, landed where
  they were made by the guest's own word, within the pixel the page sends
  and the CSS pixel the guest counts in.
- Pinched back to whole, the desktop is asked back to 175 %.
- The phone's keyboard asks for nothing at a density either (the page
  test).

## 6. Not measured, and open

- **The phone itself.** What decoding 2240 x 2996 costs it, in time, heat
  and battery, cannot be measured from here; the 4K budget is a start to
  tune from, and Use full resolution off is the way back.
- **A server that takes the pixels and not the scale** shows the same
  desktop larger with everything on it smaller, at sign-in and more so
  zoomed. Ubuntu 24.04's GNOME (gnome-remote-desktop 46.3) does, measured
  with the same run: its guest reads a ratio of 1 at 175 % and at 350 %.
  It also read a press at twice its coordinates after the desktop was asked
  back from 350 to 175 %, 2 runs of 2, which is its own doing (SC-41 of the
  same audit). xrdp shows a desktop asked for at 200 % at a ratio of 1 too
  (The test suite, in CLAUDE.md), and was not run here. That is what Use
  full resolution already costs a computer's high-resolution display on
  such a server, and the remedy is the same: the connection's switch off,
  which the ? says. Nothing in RDP tells the page that a scale was not
  taken. **Open, the maintainer's to decide**: whether a touch screen
  should start with it off.
- **A press on a computer** straight after a Desktop size is chosen on a
  Windows server is sent as it comes, and can be lost the same way. It was
  not looked into: a mouse is not used the way a tap after a pinch is.
- **The suite has no check that runs the page as a phone.** The lab runs
  behind these numbers were made with a wrapper outside the tree
  (`ideas.md`).
- The pinch past whole was built later the same evening
  (`docs/design/2026-10-20-phone-step-3.md`, A pinch past whole): with the
  phone's keyboard up, the picture made smaller until all of the desktop
  shows over the keys. It is the picture's alone: the density follows a zoom
  in and never a view under whole.

## 7. More space (2026-12-08, the same evening)

Asked why a view may not be made smaller than whole, the maintainer was
offered three ways on, and asked to try the third beside the other two
(`docs/design/2026-10-20-phone-step-3.md`, A pinch gives, and a view made
smaller): more on the screen by a larger desktop, from Desktop size.

What a phone has without it. Fit to browser window is the window as it is,
each side held to the smallest desktop, 640 x 480: a phone's window of
448 x 857 CSS px is 640 x 856, the floor's width with the window's height,
which is not the window's shape, so it is shown 448 x 599 with black over
and under it. The fixed sizes are landscape, smaller still on an upright
phone.

**The rule.**

- Desktop size has two more choices, **Fit to browser window, more space**
  and **Fit to browser window, most space** (`FIT_MORE_SPACE`,
  `FIT_MOST_SPACE` in `store.mjs`): the window's shape, one and a half
  times the window a side, and twice (`fitTimes`). More of the desktop
  fits, everything on it is smaller, and a pinch zooms in. The names are
  the effect, as macOS names its largest resolution More Space.
- **They keep the window's shape**, which is what they are for: where
  those times of the window are under the smallest desktop on a side, the
  desktop is as many times the window as that side asks, both ways
  (`choiceSize`), so a phone 360 px wide has 640 x 1316 and not 640 x 1110.
  Fit itself is as it was.
- **They are the window's, as Fit is** (`followsWindow` goes by `fitTimes`):
  a phone turned asks for its new shape, and the phone's keyboard asks for
  nothing (`fitWaitsForKeyboard`, by the width as the desktop looks). The
  page follows the window by the choice running, never by Fit's name.
- **They are a touch screen's** (`moreSpaceHidden`): a computer shows a
  desktop at its own size, so one larger than its window only scrolls
  there. A computer lists one only where a connection has it, runs it as
  that, and does not stretch its picture to the window while a resize is
  followed, which is Fit's own.
- **Everything else is a touch screen's desktop like any other**: what it
  looks like is the choice's size, its pixels the density it is shown with
  (section 1), under the same budget. On the lab's phone more space is
  672 x 1286 asked at 175 %, 1176 x 2250, and a zoom to twice asks 300 %,
  the most the budget takes, where 350 % is what is shown; most space is
  896 x 1714 at 125 %, and 225 % zoomed to twice.

**Measured**, the page as a phone of 448 x 857 at 2.625 on the lab's GNOME
guest. More space: the desktop 1176 x 2250 at sign-in, its picture 447 x 857,
the whole screen; a pinch to twice brought 2016 x 3858, and back 1176 x 2250.
Most space: 1120 x 2142, its picture 448 x 856; zoomed to twice 2016 x 3856.
Each tap was sent as the pixel under the finger by the page's own count and
heard by the guest at that pixel, counted in the guest browser's own CSS
pixels (its ratio at 175 % reads 1.7647, section 2, so its window is
666 x 1275 of them where the desktop looks 672 x 1286, as Fit's is
635 x 849: a hundredth off, its own rounding). With the keyboard up, the
place last pressed came over the keys, and a pinch together showed all of
the desktop there, 225 x 432. On the lab's Windows 11 guest more space was
the same pixels at each step, the guest's window 672 x 1286 at a ratio of
1.75, and four taps of four, at rest, 470 ms after the pinch, zoomed and
whole again, were heard within 1.2 pixels of where they were made.

**Not measured, and open.** The phone itself: whether text at two thirds
or half the size is of use there, and what the larger desktop costs it.
Most space on Windows, and xrdp with either. **Open, the maintainer's to
decide**
once tried: whether Fit itself should have a phone's shape, so that it
fills the screen as these do (`ideas.md`), and whether both choices stay.

