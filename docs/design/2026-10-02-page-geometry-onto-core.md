# Design: one monitor and "Two monitors in this window" onto core's geometry

Date: 2026-10-02
Status: built on 2026-10-02 and 03, checked at the desk, and merged ("Built, and checked at
the desk", near the end). Revised the day it was written after review (see "What the reviews
changed", at the end). Its premises are the maintainer's three decisions of 2026-10-02 (D1
to D3, below). Every other choice it needs is a numbered recommendation, R1 to R15. R14 was
withdrawn in review, and the number is kept so that references stay stable. Three wave 0
spikes ran the same day ("Wave 0's answers", near the end): R8 stands, R9 keeps its ratio
history, and R12's defect shows on master, so its desk check can tell it from its fix. The
maintainer had told the lead to go ahead with everything, so the lead settled the
recommendations as written, with those answers ("Settled", near the end). The maintainer can
still overturn any of them. The desktop client this design also changed (R12, wave 2's sdl2
track) and compares with (R13) was removed on 2026-10-18, and what R12 built
went with it: what this text says of that client is history and no longer applies, and the
page's, the wasm's and core's parts stand as built.

The design is written from master as of 2026-10-02 and from three read-only reports made the same
day: the size copies, the pointer and cursor, and the clip and the `Desk`. Their measurements
are quoted with the method that produced them. Every count this revision adds or changes was
rerun in node for the review, by the same method.

Scope:
- `remo-core`: two length rules in `display::dpi`, one clip in `display::monitors`, and
  the wording of two debug lines.
- `remo-wasm`:
  - a sibling of the `Desk` for one canvas;
  - two free functions;
  - the cursor step, shared with the `Desk`;
  - the clip on each `onH264` object;
  - the scale a mid-session resize asks for;
  - one doc comment on `InputEvent::MouseMove`.
- the desktop client of the time (since removed): its frame clip becomes core's, and a frame
  goes to its home window only.
- `static/`: the copies go, and the page's own numbers and policy stay.
- `tools/browser_repro.py`: a `--device-scale-factor` option.
- The desk harness, which is outside the repository: new
  pointer commands, an `arrange` command, and `geom_desk_auto.py`.
- Docs.

Specs:
- MS-RDPBCGR 2.2.1.3.2, 2.2.1.3.6, 2.2.8.1.1.3.1.1.3 (and its fast-path form,
  2.2.8.1.2.2.3), 2.2.9.1.1.4, and 2.2.9.1.2.1 (the fast-path updates the R9 spike reads);
- MS-RDPEDISP 2.2.2.2 and 2.2.2.2.1;
- MS-RDPEGFX 2.2.2.5, 2.2.2.14 and 2.2.2.15;
- CSSOM View 4 and 10;
- Pointer Events 3;
- HTML's canvas "image smoothing".

CLAUDE.md's working rule "Display geometry is to exist once" lists eight copies of core's
display geometry that the page still keeps. Each entry says what blocks moving it ("To go:
..."). "Use all screens" (C) already takes all of its geometry from `remo_core::display`,
through the wasm's `Desk` (item 5 of `docs/design/2026-09-25-browser-multi-monitor.md`). One
monitor and A ("Two monitors in this window") do not. Step 2 of that design measured the
copies and kept them, because core's rules give other sizes, hotspots and scale pairs, and
its item 5 left "moving one monitor and A onto core's geometry" for later. On 2026-10-02 the
maintainer decided the three questions that stood in the way (D1 to D3). This design moves
the rest and retires all eight copies.

Two rules shape everything below.
- **The page's own numbers stay the page's.** These are:
  - `window.innerWidth` and `innerHeight` (less the bar's 44 px until 2026-10-19, when the bar began to float over the desktop: `docs/design/2026-10-19-floating-bar.md`);
  - `devicePixelRatio`;
  - the canvas's box, from `getBoundingClientRect`;
  - a pointer event's position;
  - the canvas's store.

  The page also keeps its policy on top of core's sizes: the 640 x 480 floor, the 8192
  ceiling, even widths and heights, the fallback size, and A's split of the window (R4, R5).
  Core is given only the numbers its rules take. The wasm never reads the DOM, just as the
  `Desk` never does.
- **Every rule that turns those numbers into something else is core's**, reached through the
  wasm. That covers a desktop size, a scale, a CSS size, a pointer pixel, a cursor and a clip.
  A guard keeps each copy from coming back, as `wasm_one_geometry.rs` already does for the
  wasm's own, and as the desktop client's geometry guard did for that client's.

What it costs:
- **Login and resize requests.** At a whole percent:
  - one desktop asks for 2 device pixels more on a side than today, or the same;
  - each of A's two monitors does the same, so A's union is 4 more or the same.

  At a ratio that is not a whole percent, a side can move by up to 14 either way (D1, R3,
  R5).
- **Fit can overflow.** A Fit canvas, and A's union, can be up to half a device pixel wider
  than the window measured. Whether Chrome then lets the canvas scroll is D1's desk check, run
  right after the CSS size lands. R6 names the fallback.
- **The cursor.** It no longer shrinks while a resize stretches the canvas (D2). Its edges are
  resampled by core instead of by the browser (R9).
- **The pointer.** It lands on the pixel under the hotspot instead of half a pixel right and
  down of it. With pointer events it also reaches the odd pixels at 200% (R7, R8). How a
  button released outside the canvas arrives changes with that (R8).
- **Ordinary displays.** A mid-session resize on an ordinary display sends no scale pair where
  it sent 100/100 (D3).
- **Zero-size pictures.** A picture whose surface has a visible size of 0 is no longer drawn
  (R10).
- **The desktop client** (of the time, since removed). With `--multimon` it draws each frame in
  its home window only. That fixes a stacked layout's padding rows, which today reach the
  window below (R12).
- **C.** C changes as well:
  - its settle, connect and overlay paths take A's new layout function (step 1);
  - its cursor step moves into a shared file (R9);
  - its views take a picture's part from the picture (R11).

## The copies, and how each goes

Each entry gives the copy, CLAUDE.md's "To go" for it, how this design meets it, and the step
that does it (see "Order of work").

1. **`displaySize`** (`static/store.mjs`, with `even`), and **`displayScalePercent`**
   (`static/index.html`), which feeds it a whole percent.
   - **To go:** "decide the rounding ..., and have the page hand core `devicePixelRatio`
     itself; the clamp can stay the page's."
   - **How:**
     - D1 decides the rounding.
     - The page hands `devicePixelRatio` itself to a new wasm function, `desktop_pixels`
       (R2, R3). That function is core's `PixelRatio::from_f64`, then `device_size`, with its
       scale from `desktop_scale`.
     - The floor, ceiling and even rounding stay the page's, applied to core's answer (R4).
     - A's halves are cut from the whole stage's device width (R5).
     - `displayScalePercent` goes.
   - **Step:** 3.1.
2. **`cursorFit`** (`static/input.mjs`), with `cursorCss`'s `drawImage` and the page's
   `pointerCache` of CSS strings.
   - **To go:** "decide that the pointer follows the ratio the desktop was asked at
     (`desktopRatio`, which core holds exactly) instead of the layout ...; and whether core's
     resampling in `window_cursor` replaces the canvas's `drawImage`."
   - **How:** D2 decides the first, and R9 the second (yes). The cursor becomes
     `OneCanvas.cursor`: core's `PointerCache::show` and `window_cursor`, at the ratio the
     desktop now on the canvas was asked at.
   - **Step:** 3.5.
3. **The scale of a mid-session resize** (`InputEvent::DesktopSize` in
   `remo-wasm/src/session.rs`, `DisplayScale::from_ratio` of the page's percent).
   - **To go:** "the wasm keeps the scale it last asked for, and those requests' bytes
     change."
   - **How:** D3. R13 says where the scale is kept and what resets it.
   - **Step:** wave 1, track scale.
4. **`canvasCoords`** (`static/input.mjs`).
   - **To go:** "with `partAt`, when one monitor and A move onto core's geometry through the
     wasm."
   - **How:** It becomes `OneCanvas.pointer`. That is core's `desktop_point` over one view
     whose part is the whole canvas. The view's pointer space is taken from the box by a new
     core rule (R7), and pointer events feed it (R8). `partAt` was never on the pointer path,
     and it goes with the clip (entry 7).
   - **Steps:** 3.3 and 3.4.
5. **The canvas's CSS size** (`applyCanvasSize`, `static/index.html`), the page's copy of
   `PixelRatio::window_size`.
   - **To go:** "decide whether the CSS size keeps its fraction ...; and have the wasm hand the
     page core's answer for the ratio the desktop was asked at ..., where the page divides by
     its own `desktopRatio`."
   - **How:** R6 keeps the fraction, through a new core rule, `window_extent`, at the exact
     ratio. `OneCanvas.desktop_shown` hands it over, on every path that leaves the canvas at a
     size (R15).
   - **One deviation from the "To go":** the ratio is the one the desktop *now on the canvas*
     was asked at. The page's `settleResize` learns that ratio when a resize confirms a
     request. The controller knows only the request it last sent, which stays pending until
     the server answers (R6).
   - **Step:** 3.2.
6. **`surfaceClip`** (`static/input.mjs`), and its counterpart **`nv12_dest_rect`** (in the
   desktop client of the time, its `ui.rs`).
   - **To go:** "one clip in `remo_core::display`, taking the area to clip to ...;
     `nv12_dest_rect` becomes a call of it and `sdl2_one_geometry.rs` keeps it that way; and
     the page gets it from the wasm, as a rectangle on each `onH264` object or as an export,
     deciding the two edge cases on the way."
   - **How:**
     - R10 puts the clip in core as `DesktopPart::clip` and `picture_clip`, and decides the
       two edge cases.
     - R11 delivers it on each `onH264` object.
     - R12 moves the desktop client onto it.
   - **Steps:** wave 1 (core), wave 2 (wasm and sdl2), and 3.6.
7. **`partAt`** (`static/input.mjs`), core's `window_at` again.
   - **To go:** "one monitor and A move onto core's geometry through the wasm, ... which
     retires it with `canvasCoords`, `cursorFit` and `displaySize`."
   - **How:** Its one caller is `surfaceClip` (`input.mjs:803`), so it goes with the clip.
     The home part becomes `picture_clip`'s, which shares `window_at`'s half-open test (R10).
   - **Step:** 3.6.
8. **`union`** (`static/store.mjs`), core's `MonitorLayout::size` again.
   - **To go:** "the wasm hands the page the size of the layout it was given, or the page
     takes the canvas from onResize alone and passes the primary's size ..."
   - **How:** the first of those. `layout_desktop(monitors)` (R2) answers with the layout's
     `MonitorLayout::size`. It also answers with the parts the layout makes when it is served
     as asked: core's `served_parts`, the rule `resize_parts` already uses for that corner.
   - **The callers.** It serves all four of `union`'s callers:
     - A's canvas;
     - `partsAsAsked`;
     - the overlay's `layout sent` row;
     - `allScreensDesktop`.

     Three of those are C's, so step 1 changes C too (Risk 5).
   - **Step:** 3.1.

Once these eight are gone, CLAUDE.md lists no known copy. Its "exists once" paragraph names
instead what the page keeps on purpose: R4, R5, and R6's fallback if it is built.

## The maintainer's decisions (2026-10-02)

**D1. A scaled desktop size rounds to the nearest device pixel**, as core's
`PixelRatio::device_size` does, not down as the page's `displaySize` does. It is checked at
the desk for a scrollbar, since it may ask for up to half a device pixel more than the
viewport measured.

What it changes on the wire. The page's clamp and even rounding are kept after core's rounding
(R4). The counts for one desktop were measured on 2026-09-26 for step 2 of the multi-monitor
design. The method ran the page's own functions in node against `remo-core` in a scratch
crate, and the counts were reproduced exactly on 2026-10-02.
- **One desktop's size.** A width or height goes up by exactly 2 device pixels or not at all,
  and never down. Core's nearest is at most one more than the page's floor, and the page's
  even rounding turns one more into two more only when the floor was odd.
  - 6,124 of 40,960 Fit widths change (1..=4096 CSS px at 100, 110, 125, 133, 150, 175, 200,
    225, 250 and 300%).
  - 588 of 1,904 fixed-choice sizes change (four choices at every percent 25..=500).
  - Examples:
    - 585 CSS px at 110% is 643.5 device pixels. It is asked for as 642 today and as 644
      after.
    - 1920 x 1080 at 38% is 728 x 480 today and 730 x 480 after.
- **A's two monitors** (R5, rerun for the review by the same method). Each half grows by 2
  device pixels or not at all, and never shrinks. So the right monitor's `left` moves by 2 or
  0, and the union by 4 or 0.
  - Over A's stage widths 1..=8192 CSS px at the same ten percents, 6,118 of 81,920 change.
    None changes at 100%, 200% or 300%.
  - The split as first drafted cut a whole-CSS-px half before core rounded it. It would have
    made 3,606 of those widths narrower by 2 device pixels per half, at 133%, 175%, 225%, 250%
    and 300%, which is the rounding down that D1 rejects.
- **Where it lands.**
  - Client Core Data's `desktopWidth` and `desktopHeight` at login (MS-RDPBCGR 2.2.1.3.2).
  - MS-RDPEDISP's `Width` and `Height` mid-session (2.2.2.2.1).
  - For A, both TS_MONITOR_DEF rectangles, the right monitor's `left`, and the union
    (2.2.1.3.6.1).
  - The scale fields do not change.
- **At ratios that are not a whole percent, with R3**, the change is larger. Today the page
  rounds `devicePixelRatio` to a whole percent, and core takes the ratio as the fraction it
  stands for.
  - At 4/3 (a 2x display at Chrome's 67%), 3,615 of 4,096 Fit widths move, by up to 14
    device pixels. 1920 x 1080 asks for 2560 x 1440 where it asked for 2552 x 1436.
  - At 2/3, 3,138 of 4,096 move. 1920 x 1080 asks for 1280 x 720 where it asked for
    1286 x 722.
  - At 1/3, 2,172 of 4,096 move.
  - The page's float goes too. 1280 x 800 at 113% asks for 904 rows where the page's
    `800 * 1.13` gave 902.

What it changes on screen. Under D1 every change rounds up, so the desktop is more than the
viewport times the ratio. A Fit canvas shown at its exact CSS size (R6) is then wider or
taller than the stage, by under half a device pixel.

The table was rerun for the review. The method:
- the ratio is core's `from_f64` of Chrome's preset zoom factor on a 1x display;
- each width goes through `device_size` and the page's even rounding down;
- the widths are 200..=4000 CSS px, leaving out any that the 640 floor or the 8192 ceiling
  clamps, since those scroll today by design;
- the overflow, in CSS px, is the device width divided by the ratio, less the stage.

Heights follow the same rule. A's union never overflows by more than one desktop does,
because twice a half is at most `round(w × r)`.

| ratio | widths over the stage | at most, in CSS px |
|---|---|---|
| 25% | 362 of 1,443 | 2 |
| 33% (1/3) | 347 of 2,082 | 1 |
| 50% | 681 of 2,722 | 1 |
| 67% (2/3) | 0 of 3,041 | 0 |
| 75% | 787 of 3,148 | 0.667 |
| 80% | 640 of 3,201 | 0.5 |
| 90% | 823 of 3,290 | 0.556 |
| 110% | 855 of 3,419 | 0.455 |
| 125% | 872 of 3,489 | 0.4 |
| 150% | 893 of 3,574 | 0.333 |
| 175% | 908 of 3,635 | 0.286 |
| 220% | 686 of 3,433 | 0.182 |
| 250% | 755 of 3,021 | 0.2 |
| 100%, 200%, 300%, 4/3 | none | 0 |

- **Today.** The page's rounding down never overflows.
- **Whether it scrolls.** `#canvasWrapper` is `overflow: auto` (`index.html:520`). Whether
  Chrome makes it scrollable for a fraction of a pixel is the desk check's question. R6 says what
  follows from each answer.
- **At 4/3.** The picture becomes 1:1. Today 2552 device pixels are styled 1918.8 CSS px,
  which is 2558.4 physical pixels, a stretch of about 0.25%.

**D2. The cursor follows the ratio the desktop was asked at** (`desktopRatio`, which core
holds exactly), core's rule, not the canvas's measured layout. So it no longer stretches
while a resize waits for the server.

What it changes on screen. None of it shows on the wire, since a pointer update carries no
scale (MS-RDPBCGR 2.2.9.1.1.4).
- **During a stretch.** A pointer image that arrives during a Fit stretch is no longer shrunk
  by the stretch. Today 32 px becomes 25 at a 2560-pixel canvas over 2021 CSS px, and stays
  cached at that size until the server sends the image again.
- **Without a stretch, hotspots.** At every percent from 101 to 500 and eight pointer sizes,
  92,514 of 14.4 million hotspots move by one pixel (0.64%). In every case it was the page's
  answer that was one short. For example, hotspot 101 at 101% on a 6748-pixel canvas, read
  back as 6681.1875 CSS px, is 99 in the page and 100 in core.
- **Without a stretch, sizes.** About 0.003% of sizes change, and none at 200%.
- **At a ratio of 1 or less**, neither rule shrinks anything.

**D3. A mid-session resize asks for a scale the way core's `PixelRatio::scale_to_ask` does**,
not by `DisplayScale::from_ratio` of the page's percent. On an ordinary display it asks for no
scale unless the desktop had one over 100%. The wasm keeps the scale it last asked for, and
those requests' bytes change.

What it changes on the wire:
- **Percents 101 to 1000:** byte for byte the same.
- **Percents 1 to 100.** These are an ordinary display, a page zoomed out, or "Match display
  density" turned off.
  - The one-monitor DISPLAYCONTROL_MONITOR_LAYOUT_PDU is 56 bytes (MS-RDPEDISP 2.2.2.2).
  - Its last eight bytes, `DesktopScaleFactor` and `DeviceScaleFactor`, go from
    `64 00 00 00 64 00 00 00` to all zeros.
  - The exception is a desktop last asked for a scale over 100%, which still gets 100/100.
    That happens with density turned off on a Retina display, or with a Fit window dragged
    onto an ordinary display. The request after it sends zeros.
- **The zero pair.** MS-RDPEDISP 2.2.2.2.1 says the server MUST ignore the pair unless both
  fields are in range. It does not say what scale the desktop then has. For every request the
  page makes, the desktop was last asked for 100% or for no scale (`scale_to_ask`, R13).
  So "the server keeps its scale" and "the server resets to 100%" give the same outcome here.
  What GNOME Remote Desktop does is measured at the wave 1 desk check, by the bytes sent and GNOME's scale.
- **GNOME Remote Desktop already gets zero pairs.** `Desk::follow` sends one for a 1x monitor (`FOLLOWED_PDU`,
  `remo-wasm/tests/session_loop.rs:1354`), and so did the desktop client of the time on a
  1x display.
- **Login bytes** do not change, since `login_scale` already asks core's `desktop_scale`.

## Recommendations

Each recommendation is a choice this design needs that D1 to D3 do not make. The maintainer
settles them before wave 1 branches. A settled one goes into CLAUDE.md first (wave 0), by the
rule "Write the rule before running work measured against it".

**R1. A sibling class, `OneCanvas`, and not the `Desk` with one view.** The `Desk` cannot take
one window's canvas without a mode for each of seven of its rules. Its geometry is item 5's,
and C's desk checks hold it there.
1. **Screens.** `Desk::new` needs each display's screen and the view inside it
   (`desk.rs:289`). One window has no Window Management access, and a fixed size larger than
   the window puts the canvas partly outside any screen.
2. **Whole CSS px.** It refuses anything but whole CSS px (`Rect::whole_as`, `desk.rs:77`).
   The one-window canvas's box has a fraction at every ratio but 1 (R6).
3. **Smallest side.** It refuses a side under 200 CSS px (`MIN_SIDE`). The page's 640 x 480
   floor at 400% zoom is 160 CSS px.
4. **Layout.** It builds its layout with `display_control_monitors`, which has a 200 floor,
   no even height, and device sizes taken from the view. One window logs in with Fit's
   policy (R4).
5. **Parts.** Its pointer needs a served part for each view. One window's parts are the
   server's monitors, and they can be empty (`events.rs:385`). Its pointer must map over the
   whole canvas.
6. **Pointer space.** Its pointer space is fixed at login, or measured again by
   `view_measured`, which letterboxes. One window stretches instead, and its box changes at
   every resize, density toggle and zoom.
7. **Cursor ratio.** Its cursors' ratio is fixed at construction (`asked`, `desk.rs:354`).
   One window's changes mid-session.

A sibling that calls the same core functions and shares the `Desk`'s cursor step (R9) is
smaller than a `Desk` with all seven switched. It also leaves C's code alone, apart from that
shared step, and four desk runs have checked that code.
- **Lifetime.** `OneCanvas` is made at Connect for one window and for A, and freed as the
  `Desk` is (`index.html:4266`).
- **Files.** Its pure half is `remo-wasm/src/canvas.rs` and its class is in `lib.rs`,
  matching `desk.rs` and the `Desk` class.

**R2. Two free functions beside it**, since neither needs a session.
- **`desktop_pixels(width, height, ratio)`** returns `{ width, height, scale }`.
  - The width and height are a desktop in CSS px, and the answer is in device pixels.
  - The ratio is `PixelRatio::from_f64(ratio)`, or `ONE` for a ratio that is no display's.
    The page reads such a ratio as 1 today (`displayScalePercent`'s 100).
  - The size is `device_size`, with no clamp but `u16`'s. The page's floor and ceiling are R4.
  - The scale is `desktop_scale`'s percent, or 100 for none. `connect()`'s `scale` and
    `request_desktop_size`'s third argument keep their meaning, since `login_scale` and D3's
    rule both read 100 as no scale. That keeps both calls unchanged.
  - **What does change: `want.scale` below a ratio of 1.** Today the page's `want.scale` is
    80 or 90 on a page zoomed out, and after R2 it is 100 at every ratio up to about 1.005.
    One reader of it judges a size: `applyDisplayScale`'s early return,
    `if (want.scale === 100) return;` (`index.html:1419`). That return moves to the ratio
    (R3), so its correction keeps running on a zoomed-out page as it does today.
  - It throws, naming `width` or `height`, for a value that is not a whole number of CSS px,
    as the `Desk`'s readers do.
- **`layout_desktop(monitors)`** returns `{ width, height, parts }`.
  - `monitors` is read by `options::monitor_requests`, the reader `connect()` uses.
  - The size is `MonitorLayout::new(..)?.size()`.
  - The parts are `served_parts` of the layout against itself, which is what the server gives
    for a layout honoured as asked. They are in `onResize`'s shape and measured from the
    union's corner.
  - It throws, naming `monitors`, for a layout MS-RDPBCGR 2.2.1.3.6 forbids, as `connect()`
    does.

The guard's word list has no `fn desktop_pixels(` or `fn layout_desktop(`, so neither name
collides with core's (`wasm_one_geometry.rs`).

**R3. The page hands `devicePixelRatio` itself, as a float, wherever it hands a ratio.** This
is the second half of `displaySize`'s "To go".
- **The float.** `scaleFor` becomes the page's `ratioFor()`, which returns
  `density ? window.devicePixelRatio : 1`. `desktopFor` answers `{ width, height, scale,
  ratio, monitors }`.
- **Where it goes.** `desktopRatio`, `sizeAsked` and `settleResize`'s answer carry that float,
  never `scale / 100`. Core turns it into the fraction it stands for at each call
  (`from_f64`), so 2/3 is 2/3 and not 0.67.
- **Where the percent stays.** The percent stays where a percent is the wire's unit:
  `connect()`'s `scale`, each monitor's `scale`, and `request_desktop_size`'s third argument.
  `from_f64` of the percent gives the same `DisplayScale` as `from_f64` of the float, since
  `desktop_scale` rounds to a whole percent either way. This was checked: `Math.round` and
  core agree at every ratio the reports ran.
- **`requestDesktopSize` takes the whole `want`.** Its "already there" test, and
  `applyDisplayScale`'s, compare `desktopRatio` with `want.ratio`.
- **`applyDisplayScale` returns early on `want.ratio === 1`**, not on `want.scale === 100`
  (R2). That keeps today's behaviour at every ratio: on an ordinary display it does nothing,
  and at 0.9 it still corrects a desktop that is not Fit's size.

**R4. The page's policy stays the page's, applied to core's answer.** `displaySize` keeps
these steps:
- choosing and parsing a choice;
- the fallback to 1280 x 800 for anything unreadable;
- the 640 x 480 floor;
- the 8192 ceiling;
- rounding width and height down to even.

It applies them to what `desktop_pixels` answers, and takes that function injected:
`displaySize(choice, viewport, ratio, pixels)`.
- **Why injected.** Injected, `store.test.mjs` still runs in node without the wasm.
- **Why the policy is the page's.** CLAUDE.md already calls the floor and the even height
  the page's policy. The even width has two reasons (`docs/design/2026-09-22-display-control.md`,
  "The wire format"): MS-RDPEDISP 2.2.2.2.1's odd-width rule, and H.264's 4:2:0 chroma.
- **No conflict with core.** Core's `nearest_legal_size` holds a request to the spec's
  200..=8192 and an even width. The page's policy is stricter on every axis, so nothing the
  page asks for is changed by it.
- **`displayChoiceFor`.** It reads a fixed choice's own numbers at ratio 1, where every rule
  is the identity, and needs no wasm.

**R5. A cuts its halves from the whole stage in device pixels, and its placement stays the
page's.**
- **The rule.**
  - `desktop_pixels(w, h, ratio)` is called once, for the whole stage.
  - Each half's width is `even(floor(D.width / 2))` under R4's 640 floor and 8192 ceiling.
  - The height is R4's policy applied to `D.height`.
- **Why not halve first.** Halving the stage in CSS px and rounding each half (as drafted:
  `desktop_pixels(Math.floor(w / 2), ...)`) drops up to half a CSS px before core rounds. That
  is up to 1.5 device pixels at 300%, and it makes halves 2 device pixels narrower than
  today's at 133% and from 175% up. For example:
  - a 1285 CSS px stage at 250% gives 1606-pixel halves today, and would give 1604;
  - 1411 CSS px at 220% (the laptop at Chrome's 110%) gives 1552 today, and would give 1550.
- **What the rule gives.** Over the same widths, the rule above never goes down. It is +2 or
  0 at every whole percent, and it is unchanged at 100%, 200% and 300% (D1's counts).
- **At ratio 1** it asks for what it does today at every width. An odd stage's device width
  is odd, and its half is floored to even, as `even(641.5)` gives 640 today.
- **The union.** The union is at most `round(w × r)`, so A's canvas overflows the stage by no
  more than Fit's does.
- **The placement.** The right monitor sits against the left at `(width, 0)`. That is the
  page's rule for splitting one viewport, not core's placement of measured displays. Core's
  `display_control_monitors` would bring its 200 floor and free height parity, and would place
  the right monitor by its CSS offset. Core's checks still apply in the wasm, since
  `layout_desktop` and `connect()` both run `MonitorLayout::new`.
- **One view, not two.** A stays one view over the union for the pointer (R7).

**R6. The canvas's CSS size keeps its fraction, and the fraction is core's.**
- **The rule.** Core gains `PixelRatio::window_extent(self, device: u32) -> f64`: device
  pixels as window coordinates, exactly, `device * window / device_ratio`.
  - `OneCanvas.desktop_shown(width, height, ratio)` answers with it, for the ratio the desktop
    now on the canvas was asked at.
  - The page sets the box from that answer through one helper, `showCanvasBox()`, called from
    `applyCanvasSize` and from the two paths R15 names. The helper keeps the ratio-1 branch,
    which removes the properties.
- **Why keep the fraction.** It shows the desktop one device pixel per physical pixel at any
  ratio.
  - Core's `window_size` rounds to whole window coordinates. SDL needed that, in the desktop
    client of the time, and CSS does not (CSS Values allows any length).
  - Rounded, a 1126-pixel desktop at 110% would stretch over 1024 CSS px instead of 1023.64,
    about 0.04%. The picture would then be resampled across its whole width, and text would
    be sharp only at the left edge.
- **The alternatives, as measured in two of the reports:**
  - **Whole CSS px.** Never overflows at a ratio of 1 or more, but still overflows by up to
    1 CSS px below 1 (917 of 7,337 widths at 0.75). It equals the viewport in 25,815 cases
    and falls at least 1 CSS px short in 8,416.
  - **C's model** (the box is the room, the store is the part). Never overflows, but is
    always resampled.
- **The fallback, built only if D1's desk check finds the canvas scrollable.** A Fit canvas's
  box is then held to the stage, `min(window_extent, stage)` on each axis. The check found it
  scrollable, and found the overflow larger than modelled, so the fallback is built with its
  bound restated ("Wave 3's scrollbar check", near the end).
  - The overflowing cases are squeezed by under half a device pixel. That is the stretch C's
    views already accept ("Every width even", `docs/design/2026-09-29-use-all-screens-follow.md`).
  - A fixed choice larger than the window still scrolls, as it does today.
  - That check runs right after step 3.2, so the fallback, if needed, lands before the
    pointer steps build on the box (Order of work).
- **Why the page tells the wasm the ratio.** The ratio is the one `settleResize` gives when a
  resize confirms a request, or the one Connect asked at. The controller's last request stays
  pending until a resize answers it, and a server may keep another size, so that request is
  not what is on screen. This is the deviation from the "To go" noted in entry 5.
- **Rejected: rounding the box.** Rounding the box to whole CSS px and asking core's
  `device_size` for the pointer space misses the canvas width for 727 of 7,993 widths
  (200..8192) at 110%, and for 5,329 at 300% (the pointer report). R7 is the other half of
  this choice.

**R7. One view over the whole canvas, with a pointer space taken from the box.**
- **What it does.** `OneCanvas.pointer(x, y, box, ratio)` takes:
  - `x` and `y`, a pointer event's CSS position from the box's corner, as C's `viewPoint`
    passes them;
  - `box`, the box's `getBoundingClientRect()`, of which it reads `width` and `height`;
  - `ratio`, `devicePixelRatio`.

  It answers `{ x, y }`, the desktop pixel to send. Before `desktop_shown` has given it a
  desktop, it answers `undefined`.
- **Core's chain.**
  - `pointer_pixel` floors the position at `from_f64(ratio)`, which is computed on every
    call (R14 is withdrawn).
  - The pointer space is the box in device pixels, by a new core rule,
    `PixelRatio::device_extent(self, window: f64) -> u32`. It rounds to the nearest, answers
    0 for NaN or a negative length, and saturates at `u32::MAX`. Rounding `box * ratio` to
    the nearest gives the canvas's width for all 7,993 widths at all ten ratios the pointer
    report ran.
  - `desktop_point` runs over one `WindowGeometry` and one part, `{(0, 0), (width, height)}`,
    which is the canvas's store. `retarget_pointer` leaves that part with view 0.
- **Why one view.** A is one view over the union, not two half-views on a `Desk`. Two
  half-views would:
  - clamp a position into the half it came from;
  - answer nothing over a half the server did not serve;
  - need whole-CSS halves and the `Desk`'s 200 CSS px floor.

  The canvas is the served union whichever monitors were served, and the pointer maps over
  all of it, as it does today.
- **Which ratio.** `ratio` is the window's `devicePixelRatio`, not the desktop's, as it is
  for C's views. It sets the grid that positions are taken on, the finest the event gives.
  With density off, a CSS-px desktop on a 2x display maps `2W` pointer pixels onto `W` desktop
  pixels, and lands where the CSS position does.

**R8. One window takes pointer events, with capture, before its mapping moves.** This is
built only if the wave 0 spike says so.
- **Why.** Core floors a position (`pointer_pixel`). That is right for the position the
  pointer is really at, and no better than the page's rounding for a position already
  truncated. In Chrome 154 on a Mac, a DevTools-dispatched move arrived as `pointermove`
  with `clientX` 120.9453125, and as `mousemove` with 120 (the pointer report, measured).
- **What the spec allows.** CSSOM View 10 lets a `MouseEvent`'s `clientX` be fractional, and
  does not require it. The page's one-window listeners are `mousedown`, `mousemove` and a
  window `mouseup` (`index.html:3236-3268`). Fed whole positions, core reaches only every
  other desktop pixel at 200%, as the page does today.
- **What changes.** `#rdp-canvas` gets C's four listeners, on its own state
  (`pressedButtons`, `lastMouse`):
  - `pointerdown`: cancelled, with `setPointerCapture` (Pointer Events 3, 9).
  - `pointermove`: a chorded button comes as a move whose `button` names it (4.1.1.1 and
    4.2.4). The rule for reading one goes into a pure `pointerChord(e, captured)` in
    `input.mjs`. C's `viewPointerMove` (`index.html:4966`) then calls it too, so the rule
    exists once.
  - `pointerup`.
  - `pointercancel` and `lostpointercapture`: these let go of the buttons, not the keys
    (4.1.3.3 and 4.2.11).

  With them come `touch-action: none` on the canvas (8), and no window `mouseup`, since
  capture brings the release to the canvas. This is a new input rule for one window, so it
  goes into CLAUDE.md in wave 0, after the spike and only if R8 stands.
- **First, a spike** (wave 0), on a page with no session, served on loopback, in the
  harness's Chrome.
  - Every harness caller today rounds to whole points before `desk click`, and the `desk`
    tool has no move of its own. So wave 0 first gives the tool `desk move x y`, which takes
    doubles, and `desk move-by dx dy`. Both post deliberately fractional CGPoints
    (x + 0.25, x + 0.5).
  - Over those moves, on the laptop (2x) and the external display (1x), it records `pointermove` and
    `mousemove` `clientX`.
  - **If OS-made fractional moves give fractional pointer positions:** R8 stands.
  - **If they give whole positions:** synthetic input can differ from a real trackpad, which
    gives positions under a point. So the maintainer moves the physical trackpad over the same
    page for a few seconds, and that one sample decides.
  - **R8 is dropped only if both are integral.** The mapping still moves to core, and the
    page then reaches every other pixel at 200%, as today.

**R9. The cursor is core's, both the cache and the resampling, and the `Desk`'s cursor step
is shared.**
- **The cursor.**
  - `OneCanvas.pointer_update` keeps each image as sent, in a `PointerCache`.
  - `OneCanvas.cursor(idx)` is `show(idx, asked, ratios, ...)` with `window_cursor` as its
    maker. It answers `{ key, width, height, hotX, hotY, rgba }`, as `Desk.cursor` does.
- **Resampling.** Core's alpha-weighted mean replaces `drawImage` at
  `imageSmoothingQuality = 'high'`.
  - HTML names that attribute a preferred quality, not an algorithm, so the page's cursor
    edges are whatever the browser chose.
  - Core's edges come from one tested rule, already shown in C's views at every desk run
    since item 5.
  - Exporting only the size and hotspot while keeping `drawImage` would split the rule, which
    step 2 of the multi-monitor design warned against.
- **The ratios, decided by the wave 0 spike.** `asked` changes mid-session, with the density
  switch or with Fit on a display of another ratio. Whether GNOME Remote Desktop sends its
  pointers again after a scale change has not been measured, and the spike measures it before
  anything is built.
  - **If GNOME Remote Desktop sends its pointers again at the new scale:** `ratios` is `[asked]`, and the
    cache knows only the current ratio.
  - **If it does not:** `ratios` is every ratio the desktop has been asked at this session,
    the current one included.
    - Without that history, an image cached at 64 px for a 200% desktop would be shown at
      64 CSS px on the same desktop at 100%.
    - With 2 in `ratios`, core's `ratio_for` takes the image as drawn for 2 (the "foreign"
      case of `pointer.rs`) and shows it at 32.
    - The cost is Risk 4.
- **Shared with the `Desk`.** The step that makes a cursor moves out of `desk.rs` into a new
  `remo-wasm/src/cursors.rs`, with `Cursor`. That step is the image check, the key counter
  and the `window_cursor` closure (`desk.rs:640-696`).
  - The maker takes its owner's counter as `&mut u32`: the `Desk`'s `made`, or the
    `OneCanvas`'s own. So keys count per owner, exactly as they do today.
  - The `Desk` and `OneCanvas` both use it, so `window_cursor` is called in one place in the
    wasm.
- **Inert for C.** Every `Desk` test passes unchanged, including
  `a_cursor_is_made_once_per_view_and_ratio`, which needs the two views' keys to differ.

**R10. One clip in core.** A negative origin answers the intersection, a visible side of 0
draws nothing, and a picture no part holds is cut to the desktop. The code goes in
`remo-core/src/display/monitors.rs`, beside `DesktopPart` and `window_at`:

```rust
impl DesktopPart {
    /// What of a picture placed at `origin`, `visible` of it surface rather
    /// than codec padding, falls in this part, in desktop pixels; `None` when
    /// nothing does.
    pub fn clip(self, origin: (i32, i32), visible: (u32, u32)) -> Option<DesktopPart>;
}

/// The part a picture belongs to and what it may paint there.
pub struct PictureClip { pub part: Option<usize>, pub area: DesktopPart }

/// The first served part whose half-open rectangle holds the picture's
/// origin (MS-RDPEGFX 2.2.2.15 places a surface's output there, 2.2.2.5 an
/// unmapped one's copy), and the picture's `clip` to it; with no part
/// holding the origin, `part` is `None` and the area is the picture's clip
/// to the whole `desktop`. `None` when it paints nothing.
pub fn picture_clip(
    parts: &[Option<DesktopPart>],
    desktop: (u16, u16),
    origin: (i32, i32),
    visible: (u32, u32),
) -> Option<PictureClip>;
```

- **One half-open test.** `window_at` and `picture_clip` share one private half-open test over
  `i64`. A negative or out-of-`u16` origin is handled, and the rule is written once.
- **The area fits.** The area lies inside its bound, so its size always fits a `u16`.
- **`DesktopPart` is reused** for a rectangle, since that is what it is: an origin and a size
  on the desktop.

The two edge cases CLAUDE.md names, and a third:
1. **A negative origin answers the intersection**, which is the page's shape today. The
   covered pixels are the same either way.
   - The clip-and-desk report's scratch run gives `nv12_dest_rect`
     `Rect(-16, -8, 1280, 808)`, which SDL clips to x 0..1264. `surfaceClip` gives
     `{0, 0, 1264, 800}`.
   - The desktop client's `nv12_blit_rects` already took the source as the destination less
     the origin. So a source that starts inside the frame needed nothing new there, and SDL's
     own clipping was no longer relied on.
2. **A visible side of 0 draws nothing**, which was the desktop client's rule. In core, a
   visible size of 0 always means that none of the picture lies on its surface:
   - an access unit is given its surface's size (`rdpgfx/mod.rs:926`), and a 0 x 0 surface
     is accepted;
   - a decoded frame is cut to what is left of its surface from where it starts (`:866`).

   The page's fallback to the decoded picture's size could not survive the move anyway, since
   that size is not known when the chunk arrives. One test changes on purpose
   (`input.test.mjs:3366`).
3. **A picture whose origin no part holds** has `part: None`, with the desktop as its bound.
   - A frontend with one canvas for the whole desktop draws it there. That is the page's one
     window and A today.
   - A frontend with a window per part draws it nowhere. That is C today (`desk.view_at`
     answers nothing for it), and was the desktop client's `--multimon` from R12 until that
     client's removal.
   - Both of today's behaviours are kept, and both now come from one answer.

**R11. The clip arrives on each `onH264` object**, as two keys: `part` (a number, or `null`)
and `clip` (`{ x, y, width, height }` in desktop pixels, or `null` when there is nothing to
paint).
- **Where it is made.**
  - The session task keeps the last `Resize`'s desktop and parts, the ones it hands
    `onResize` from `resize_parts`.
  - Before a login's first `Resize`, it keeps that login's own size and no parts.
  - For each `H264NalEvent`, it passes `picture_clip` of the event's `dest_*` and `visible_*`
    with the event to the host.
- **Why not an export.**
  - One window and A have no wasm object that holds the parts. An export would have to take
    the parts with every picture, 60 to 144 times a second for each surface.
  - The parts are the ones `onResize` and `desk.set_parts` get, so `part` names the same view
    in C.
  - A clip fixed when its chunk arrives is the right one. Core forgets every surface at every
    ResetGraphics (MS-RDPEGFX 2.2.2.14), and every page path whose size changes drops its
    decoders.
- **The page.** `surfaceDecoders` carries both keys from the chunk to its ledger entry and to
  its picture, as it carries `x` and `y` today. `drawPicture` clips to `p.clip`.
  - In C, `drawInView` takes its view from `p.part`, and its clip from `p.clip` less that
    part's origin.
  - `windowSchedule`'s `viewOf` becomes `(p) => p.part`. The window whose frames present a
    picture and the view that draws it are then one decision, made from the parts the clip
    was made with.
  - `desk.view_at` stays, for bitmaps (`index.html:4858`).

**R12. The desktop client draws a frame in its home window only.** (Built on 2026-10-02
and 03, and gone with that client on 2026-10-18; the record below is history.)
- **The defect.** With `--multimon`, `upload_frames` hands a frame to every window it overlaps
  (`window.rs:633-655`, through `RdpUI::shows`). Each window has one NV12 texture.
  - This was read in the code, and run in the clip report's scratch copy of `nv12_dest_rect`.
    A top monitor of 1280 x 720, whose surface is padded to 768 rows, is shown by the window
    below it as well: `nv12_dest_rect(1280, 800, 1280, 768, 0, -720)` is `Some`.
  - That window's texture is replaced by the top monitor's frame. The window shows 48 rows of
    padding, and loses its own picture until its next frame, which on a still desktop is a
    long time.
  - A monitor beside one with NVENC column padding does the same.
- **First, a spike** (wave 0). Master's desktop client runs with `--multimon` in the stacked
  arrangement, and what the external display's window shows is recorded (Checked at the desk). This shows
  that the wave 2 check can tell the defect from its fix.
  - **If the spike shows no overlap**, R12 rests on the reading alone. The maintainer then
    decides whether it goes in only as the one-rule change, with a desk check that can show
    no regression and nothing more.
- **The fix.** The page's rule, R10's home part, fixes it.
  - `upload_frames` calls `picture_clip` once over the windows' parts, and hands the frame
    to the home window only. With one window, that window takes a picture no part holds, as
    one canvas does.
  - `upload_nv12_frame` and `present_composed` take the area, less the window's part origin,
    as their destination.
  - `fullscreen` is the area equal to the window's part. That differs from today only for a
    negative-origin frame that covers the whole window, which now skips the background blit
    it covers anyway.
  - **What is retired.** `RdpUI::shows` is retired with its two callers, `window.rs:646` and
    `ui.rs:665`, and `nv12_dest_rect` with its own.
- **What it costs.** A server that mapped one surface across two monitors would be cut at the
  first of them. GNOME Remote Desktop sends one surface per monitor, the page's rule already assumes that, and
  CLAUDE.md says so.
- **Not seen in the two-display setup.** Its own arrangement, the laptop and the external display side by side,
  does not trigger the defect. The stacked arrangement does.

**R13. D3's scale lives in `SessionLogin`; 0 still says nothing; core's debug line names no
scale as none.**
- **What it holds.** `SessionLogin` (`remo-wasm/src/login.rs`) gains the scale the
  session's desktop was last asked for:
  - each login's `options.scale`, set at construction and in `follow()`, since a redirected
    login asks for its options' scale and the server's desktop then has it;
  - after each `DesktopSize` request that core accepted and sent, `asked.or(now)`.
- **What does not change it.**
  - A request core refuses before sending (no channel, caps pending, a size refused) changes
    nothing, since nothing was asked.
  - A request sent and then ignored still counts as asked. MS-RDPEDISP has no
    acknowledgement, and nothing later can tell.
- **This deliberately differs from the desktop client** of the time, since removed, which set
  `state.scale = scale.or(state.scale)` when it queued a request, before core could refuse it
  (its `main.rs:509`). That hides a retry defect, found in review by reading:
  1. A desktop at 200% is moved to a 1x display, and its first ask, 100/100, is refused as
     caps pending.
  2. That refusal has already set `state.scale` to 100.
  3. The 250 ms retry computes `scale_to_ask(Some(100))`, which is `None`, so the 100/100
     never goes out.

  It is recorded here, and not changed.
- **Pure, so tested natively.** The rule is two `SessionLogin` methods: one gives the scale
  to ask for a percent, and one records a request that was sent. `send_inputs` already holds
  `&mut SessionLogin`.
- **Percent 0** asks for no scale, whatever the desktop has, as `request_desktop_size`'s doc
  promises ("0 to say nothing").
- **Core's debug line.** `request_desktop_size` logs `at scale 100` for `None`
  (`client/mod.rs:364-367`, and `request_monitor_layout`'s at 396). It will say
  `with no scale` instead. After D3 that is most requests on an ordinary display, and a
  request with no pair does not ask for 100. The desktop client's own line already said
  `no scale`.
- **Docs.** These change in the same commit as the rule:
  - the doc comments of `InputEvent::DesktopSize` (`input.rs:116-129`);
  - the doc comment of `RdpController::request_desktop_size` (`input.rs:413-425`);
  - the comment at `session.rs:601-609`.

**R14. Withdrawn.** It would have cached `from_f64`'s answer in `OneCanvas` for pointer
events. That is a performance-motivated cache, and CLAUDE.md wants a benchmark committed
first, against unchanged code. `from_f64` is one loop of a thousand multiplications and
rounds, `pointer` calls it on every event, and a cache comes only after a criterion bench in
`remo-wasm/benches` shows that `pointer` matters at pointer-event rates.

**R15. Every path that leaves the canvas at a size it already has sets the box again.** Two
paths leave the box styled for something other than the desktop on the canvas. Both were
found by reading, not measured.
1. **`onResize`'s no-change branch** (`index.html:2420-2426`). It calls `sizeSettled`, which
   can set `desktopRatio`, and it returns without sizing the canvas.
   - A request for the same device size at another ratio is possible: density on and
     1024 x 768 on a 2x display, against density off and a Fit stage of 2048 x 1536 CSS px.
   - Once that request is confirmed, the canvas is left styled for the old ratio.
2. **`requestDesktopSize`'s "Already there" branch** (`index.html:1339-1350`), found in
   review.
   - On every window resize, `fitCanvasToWindow` stretches the canvas to the stage
     (`index.html:1397-1407`), before the debounced Fit request.
   - When that request finds the desktop already there (the same device size and ratio), it
     returns before asking. No `onResize` follows, and nothing restores the box.
   - At ratio 1, a stage of 1001 CSS px leaves a 1000-pixel store styled 1001 px. At 110%,
     1000 and 1001 CSS px both give 1100 pixels. The whole picture is resampled until the
     next answered resize. That happens today too.

Both paths, and `applyCanvasSize`, call `showCanvasBox()` (R6). The CSS size and the cursor
then follow whatever desktop and ratio are settled, whether or not a request went out. A run
test written first shows each path. The "already there" branch is the one place every caller
passes, so the fix goes there, and `followWindow` is left as it is.

## Core

Additions only, each with tests and a property.
- **`display::dpi`.**
  - `PixelRatio::window_extent(self, device: u32) -> f64`, the exact quotient.
  - `PixelRatio::device_extent(self, window: f64) -> u32`, rounded to the nearest, a half up,
    as `device_size` rounds.
  - **Properties:**
    - `device_extent(window_extent(v)) == v`, for every `v` up to `u16::MAX`, at ratios that
      `from_f64` gives over a grid;
    - `window_size(d)` equals `window_extent(d)` rounded half up and held to at least 1;
    - `device_extent` of a whole number `v` equals `device_size`'s axis for every `v` with
      `v × ratio ≥ 0.5` below the `u16` clamp. Below that, `device_size` holds a side to 1 and
      `device_extent` does not.
  - **Pins:**
    - 1126 at 11/10 is 1023.636...;
    - 2560 at 4/3 is exactly 1920;
    - NaN and -1 are 0;
    - `device_extent(0)` is 0, where `device_size` gives 1. R7's "box of 0" test depends on
      that difference.
- **`display::monitors`.**
  - `DesktopPart::clip`, `PictureClip` and `picture_clip`, with the half-open test shared by
    `window_at`. `window_at`'s own tests pass unchanged.
  - **Pins.** Every case at `input.test.mjs:3352-3470` is ported as a pin:
    - the surface and canvas clip;
    - the padded left monitor beside a taller one;
    - the padded top monitor off the one below;
    - a monitor not served;
    - no part, and a whole-desktop part.
  - **Properties,** over generated parts, origins and sizes:
    - the area lies inside its bound and inside the picture's visible rectangle;
    - it is non-empty exactly when they meet;
    - `part` equals `window_at` for every origin in `u16` range over served parts;
    - it equals the page's `surfaceClip` wherever R10's edge cases do not apply.
  - **The `surfaceClip` port.** That last property is checked against a port of `surfaceClip`
    kept in the test module only, as a fixture of the old answer. The lead deletes it, with
    its property, in step 4, after the page's copy is gone. The page track owns no Rust file.
- **`client/mod.rs`.** The wording of the two debug lines (R13), in the scale track.

**The guards' lists grow in the same commit as the code they hold.** They are `CORES` in
`remo-wasm/tests/wasm_one_geometry.rs` and `MOVED` in the desktop client's geometry guard,
`sdl2_one_geometry.rs` (that client and its guard since removed).
- `fn window_extent(` and `fn device_extent(` go in with the two lengths.
- `struct PictureClip`, `fn picture_clip(` and `fn clip(` (keyed on `DesktopPart`) go in
  with the clip, together with the private test helper, keyed on `DesktopPart` too.

## The wasm

- **`src/canvas.rs` (new, pure).**
  - The free functions' halves: `desktop_pixels` and `layout_desktop` (R2).
  - `OneCanvas`, which holds:
    - the desktop on the canvas, `Option<(u16, u16)>`;
    - the ratio that desktop was asked at, as a `PixelRatio`;
    - `ratios`, every ratio asked this session, if the R9 spike keeps the history;
    - its cursors and its key counter, through `cursors.rs`.
  - Its methods:
    - `desktop_shown(width, height, ratio) -> (f64, f64)` (R6, R15);
    - `pointer(x, y, box, ratio) -> Option<(u16, u16)>` (R7);
    - `pointer_update(idx, hot, width, height, rgba)`, which refuses bytes that are not the
      image, as the `Desk` does;
    - `cursor(idx) -> Option<&Cursor>`;
    - `clear_pointers()`, after which keys go on counting.
- **`src/cursors.rs` (new).** `Cursor`, the image check and the maker, moved from `desk.rs`
  (R9). The maker takes the owner's counter. `desk.rs` uses them.
- **`src/lib.rs`.**
  - The `OneCanvas` class and the two `#[wasm_bindgen]` functions.
  - A `box` is read with a reader in `options.rs` that names `box.width` or `box.height` when
    either is missing or not a number.
  - `rgba` is read with `desk_pixels`. The page copies an `ImageData`'s pixels first
    (`image.data.slice()`, WASM-04), as C does.
  - Each answer is a fresh object, built with `deliver::object` from a `*_fields` helper, so
    `cargo test` pins the keys.
- **`src/session.rs`, `src/events.rs` and `src/deliver.rs`.**
  - The task keeps the last `Resize`'s desktop and parts, reset at each login (R11).
  - `SessionHost::h264` takes the `PictureClip` as well, so the test host records it.
  - `deliver_h264` sets `part` and `clip` from a pure fields helper beside `h264_fields`.
- **`src/login.rs`, `src/session.rs` and `src/input.rs`.** D3 (R13), in wave 1.
- **`src/input.rs`'s `MouseMove` doc** (line 62) says that the page scales and clamps "with
  `canvasCoords`". It changes in step 3.4, which deletes `canvasCoords`, to name
  `OneCanvas.pointer` and C's `Desk.pointer`. That one comment is wave 3's.
- **The geometry guard.** `wasm_one_geometry.rs`'s `DESK_CALLS` splits by file, each list in
  the commit that makes its file's calls true.
  - **In the commit that creates `cursors.rs`:**
    - `desk.rs` keeps `display_control_monitors(`, `desktop_point(`, `window_at(`,
      `pointer_pixel(` and `.show(`;
    - `cursors.rs` calls `window_cursor(`.

    Without this split, that commit fails `the_desk_takes_its_geometry_from_core`, because
    `desk.rs`'s one library call of `window_cursor(` (line 686) moves out.
  - **In the commit that adds `OneCanvas`:** `canvas.rs` calls `device_size(`,
    `desktop_scale(`, `served_parts(`, `desktop_point(`, `pointer_pixel(`, `device_extent(`,
    `window_extent(` and `.show(`.
  - **In the commit that adds the clip:** the session's clip calls `picture_clip(`.
  - **The module doc.** It lists the page's copies, and it stops listing them in step 4, when
    they are gone (the lead).

## The page

In order, one commit for each step, with what each deletes.
1. **Size** (D1, R2 to R5, `union`). It deletes `displayScalePercent` and `union`.
   - **`store.mjs`.**
     - `displaySize(choice, viewport, ratio, pixels)` and
       `displayLayout(choice, viewport, ratio, pixels)`. `displayLayout` makes A's halves from
       one `pixels` call for the whole stage (R5). `displaySize` has no branch for
       `TWO_MONITORS`, whose size is `layout_desktop`'s.
     - `partsAsAsked` compares onResize's parts with the expected ones.
     - `settleResize(asked, width, height, parts, layout, expected)` returns
       `ratio: asked.ratio`.
     - `screensRows` reads the layout's `desktop` from the page's state.
   - **`index.html`.**
     - `ratioFor()`.
     - `desktopFor` passes `desktop_pixels`, gets A's size from `layout_desktop(monitors)`,
       and answers `ratio`. `desktopRatio = want.ratio`.
     - `requestDesktopSize(choice, want)`. `sizeAsked` and the two "already there" checks
       compare ratios. `applyDisplayScale` returns early on `want.ratio === 1` (R3).
     - One `setSessionLayout(monitors)` sets `sessionLayout` and its `layout_desktop`
       together, at Connect and in `followCheck`.
     - `allScreensDesktop` calls `layout_desktop`.
   - **This step changes C** (Risk 5). C's window-mode settle (`settleResize`, `partsAsAsked`),
     its Connect (`allScreensDesktop`) and its overlay (`screensRows`) take `layout_desktop`.
     Item 7's C run tests in `input.test.mjs` must pass unchanged in this commit.
2. **The CSS size** (R6, R15).
   - `oneCanvas = new OneCanvas()` is made at Connect for one window and for A.
   - `showCanvasBox()` sizes the box from `oneCanvas.desktop_shown(canvas.width,
     canvas.height, desktopRatio)`, and keeps its ratio-1 branch.
   - It is called from `applyCanvasSize`, from both of `onResize`'s branches, and from
     `requestDesktopSize`'s "Already there" branch.
   - Then comes D1's scrollbar check (Order of work, wave 3). R6's fallback, and its CLAUDE.md
     rule, land after this step if that check finds the canvas scrollable, and before step 3.
3. **Pointer events** (R8, only if the spike keeps it). The mapping is still `canvasCoords`,
   so that this commit's change of events is measured apart from the next commit's change of
   mapping. `pointerChord` goes into `input.mjs`, and C's `viewPointerMove` calls it.
4. **The mapping** (R7).
   - It deletes `canvasCoords` and its property test, which moves to Rust.
   - `pointerCoords` becomes `oneCanvas.pointer(e.clientX - rect.left, e.clientY - rect.top,
     rect, devicePixelRatio)`.
   - `remo-wasm/src/input.rs`'s `MouseMove` doc changes with it.
5. **The cursor** (D2, R9). It deletes `cursorFit` and `cursorCss`. `imageCanvas` and
   `cursorValue` stay, since C shares them.
   - `onPointerUpdate` copies the pixels, then calls `oneCanvas.pointer_update`.
   - `pointerCache` becomes a `{ key, css }` map per index, as each C view's `cursors` is.
   - The page keeps the index it shows, and shows it again after a `desktop_shown` that
     changed the ratio.
   - `clear_pointers` runs at a redirect.
6. **The clip** (R10, R11). It deletes `surfaceClip` and `partAt`. `p.part` and `p.clip`
   reach `drawPicture`, `drawInView` and `viewOf`.
7. **The page's geometry guard.** A test in `input.test.mjs`, the page's counterpart of
   `wasm_one_geometry.rs`.
   - **What it reads.** It reads `static/input.mjs`, `static/store.mjs` and `index.html`'s
     module script, and no test file.
   - **What fails it.** It fails when any of these names is declared again (`function name(`,
     `export function name(`, `const` or `let name =`): `canvasCoords`, `cursorFit`,
     `cursorCss`, `surfaceClip`, `partAt`, `union`, `displayScalePercent`. It also fails
     unless each export is called where its step wired it.
   - **Its self-test.** A self-test shows that a comment, a longer name (`unionOf`) and a test
     file's `const union =` are not copies, as `a_comment_is_not_a_copy` does in Rust.
   - **When it is written.** It is begun in step 1 with that step's two names. Each later step
     adds the names it deletes, in the commit that deletes them.

## What changes on the wire and on screen

| step | on the wire | on screen |
|---|---|---|
| wave 1 scale (D3) | one-desktop MS-RDPEDISP requests at percents 1..=100: the last 8 bytes of the 56-byte PDU go from `64 00 00 00 64 00 00 00` to zeros, except the first request while the desktop was last asked for a scale over 100%; login unchanged | nothing, if GNOME Remote Desktop keeps the desktop at 100% for a zero pair (measured at the desk) |
| wave 2 sdl2 (R12) | nothing | a stacked `--multimon` layout's padded monitor no longer paints its padding over the window below, and no longer takes that window's texture |
| 3.1 size | Client Core Data's desktop size, and MS-RDPEDISP's `Width` and `Height`: +2 or 0 at whole percents, and up to 14 either way at other ratios; A's two TS_MONITOR_DEFs +2 or 0 in width, the right one's `left` +2 or 0, the union +4 or 0; every size at ratio 1 unchanged (R5) | the desktop asked for and drawn is the new size; at 4/3 and the like, the picture is no longer stretched once 3.2 lands |
| 3.2 CSS size | nothing | the canvas box at core's exact size, up to half a device pixel over the stage (D1's table, checked at the desk right after this step); R15's two cases shown at the desktop's own size, where today a same-size resize leaves the picture stretched |
| 3.3 pointer events | positions now carry a fraction; with `canvasCoords` still mapping, a value may round to the next pixel where it rounded down | a release outside the canvas arrives by capture; a chorded button is pressed and released |
| 3.4 mapping | each pointer event's `xPos` and `yPos` (MS-RDPBCGR 2.2.8.1.1.3.1.1.3, fast-path 2.2.8.1.2.2.3) is the pixel under the position: about half of positions move one pixel left or up from today's rounding, and at 200% odd pixels are reached | the remote pointer lands under the hotspot |
| 3.5 cursor | nothing | no shrink during a stretch; 0.64% of hotspots one pixel nearer the image's edge at non-integer percents; antialiased edges resampled by core; with the history (R9), an old image after a ratio change shown at the ratio it was drawn for |
| 3.6 clip | nothing | a picture of a 0 x 0 visible surface no longer drawn; otherwise the same pixels |

## Guards and tests, test-first

**Every commit is test, code, docs and guard entry together, and `make check` passes at every
commit.** No failing test is committed on its own. A test is seen failing before its code goes
in, on a `git archive` of the base in a scratch directory (never `git stash`), and the commit
message records that it was seen failing. The exceptions are pins, which hold today's answer,
and tests changed on purpose, which this section names.
- **Core.**
  - The pins and properties under "Core", with the guards' entries, in the commits that add
    `window_extent` and `device_extent` and that add `picture_clip`.
  - `cargo test -p remo-core`. `make fuzz` is not needed, since no parser changes.
- **Scale (D3),** in `remo-wasm/tests/session_loop.rs`, over `display_control_ready()`,
  with each PDU written out by hand as `FOLLOWED_PDU` is:
  - a one-desktop session asking at 100 sends zeros, where today it sends 100/100;
  - logged in at 200, a request at 100 sends 100/100, and a second at 100 sends zeros;
  - a request at 200 is byte for byte today's;
  - percent 0 sends zeros after a 200% login;
  - after a redirect from a session that asked at 100, a request at 100 sends 100/100 again,
    the redirected login's scale being 200;
  - a request refused as caps pending records nothing, and the retry still sends 100/100.

  `SessionLogin`'s two methods get the same cases natively, in `login.rs`, but the refused
  one: whether a refused request is recorded is decided in `session.rs`, where `resize_sent`
  is called only on a request core sent, so only the session test can hold it.
- **The wasm (wave 2), inert for the page.**
  - **`canvas.rs`, natively:**
    - `desktop_pixels(585, 400, 1.1)` is 644 x 440 at 110;
    - (1920, 1080, 4/3) is 2560 x 1440 at 133;
    - (1920, 1080, 2/3) is 1280 x 720 at 100;
    - NaN and 0 are 1:1 at 100;
    - a fractional width is refused, naming `width`.
  - **`layout_desktop`:**
    - A's 1280 x 800 halves give 2560 x 800 and both parts;
    - item 6's layout, with the external display at (3600, -340), gives the union measured from its corner;
    - a forbidden layout names `monitors`.
  - **`pointer`:**
    - 0.6 CSS px at ratio 1 is 0, where `canvasCoords` gives 1;
    - whole positions at 200% give only even pixels, and 120.5 CSS px gives 241;
    - a 2560-pixel store under a 2021 CSS px box at ratio 1 maps by share;
    - outside the box it clamps;
    - a box of 0 floors the position;
    - before `desktop_shown` it answers nothing.
  - **`desktop_shown`:**
    - 1126 x 844 at 1.1 is 1023.636... x 767.272...;
    - ratio 1 is the identity;
    - R15's same-size call changes the ratio.
  - **`cursor`:**
    - 64 becomes 32 at 2;
    - it is made again after a ratio change;
    - with the history, after 2 and then 1, an image of 64 is shown at 32, and one of 32 at
      32;
    - keys survive `clear_pointers`;
    - keys count per owner.
  - **The session:**
    - one desktop's chunk carries part 0 and the whole desktop;
    - A's padded left surface is clipped to 720 rows;
    - visible 0 carries `clip: null`;
    - a chunk before a login's first resize is clipped to the login's size.
  - **In the browser.** `tests/canvas_browser.rs` holds the class's shapes and errors, and
    `deliver_browser.rs` holds the two new keys. Both run with
    `wasm-pack test --headless --firefox` on testhost.
  - **Unchanged.** Every `desk.rs` and `desk_browser.rs` test passes unchanged, and
    `git diff <base> -- static/` is empty.
- **sdl2 (wave 2).**
  - **The stacked case**, as a test seen failing first. It goes inside the one SDL test in
    `tests/sdl2_multimon.rs`, since SDL can be initialised only once at a time. The top
    monitor's 1280 x 768 frame is at (0, 0), and the windows are at (0, 0, 1280, 720) and
    (0, 720, 1280, 800). The frame is uploaded to the top window only, with an area of
    1280 x 720.
  - **Changed on purpose:**
    - `ui.rs`'s nv12 tests (1380-1475, 1576-1581) take the area;
    - the property at 1870-1890 asserts that the area lies in the window and in the picture,
      where it asserted that the origin was kept;
    - `RdpUI::shows`'s assertions at `ui.rs:2017` and `2060-2073` go with it. The padded frame
      at x = 86 with visible width 15, whose origin lies in the other window's part, is no
      longer this window's;
    - `tests/sdl2_ui.rs`'s `nv12_dest_rect_is_the_visible_part_of_the_frame` (lines 17 and
      53-62) is ported to `picture_clip`'s area, or moves into core's pins.
  - **The guard.** `sdl2_one_geometry.rs` gains `fn nv12_dest_rect(` as a removed name.
  - **The decoder.** The `h264.rs` tests are untouched, so the rule about the two FFmpeg
    builds does not bite.
- **The page (wave 3).**
  - **`store.test.mjs`.**
    - `displaySize` and `displayLayout` run over a fake `pixels` that records its calls and
      returns odd, too small and too large sizes, which shows the policy.
    - A 1285-px stage at 250% calls the fake once, for the whole stage, and makes its halves
      from that answer.
    - The pins at 1174-1182 and 1494-1511 (585 at 110% is 642) move on purpose. Their answer
      is core's now, pinned in `canvas.rs`.
    - `settleResize` takes `expected` parts.
    - `screensRows` takes a `desktop`.
  - **`input.test.mjs`.**
    - The fake wasm (`fakeWasm`, 7334-7476) gains `OneCanvas`, `desktop_pixels` and
      `layout_desktop`, each recording its calls. `desktop_pixels` and `OneCanvas` answer from
      a table. `layout_desktop` computes the union and the as-asked parts in test code, as the
      fake `Desk`'s `pointer` already computes, so that C's run tests, whose layouts come
      from `run.follow`, keep working.
    - The one-window runs move to the fake's answers: the cursor at 10055-10082, the pointer
      at 10164-10178, and the CSS size at 10330-10349.
    - New run tests, each seen failing first:
      - a Fit resize to a stage one CSS px wider, with the desktop already there, leaves the
        canvas styled at the desktop's exact size (R15);
      - at ratio 0.9, `applyDisplayScale` still corrects a desktop that is not Fit's size
        (R3);
      - a same-size `onResize` at another ratio restyles the canvas (R15).
    - `WIRING` and the guard at 5877 change to the calls each step makes.
    - The `surfaceClip` entries at 5306 and 5333 become `p.clip` and `p.part`.
    - `pointerChord` has its own tests.
    - The page geometry guard.
  - **The browser loop.** `docs/test-server.md`'s "Verifying a browser change" loop runs after
    every page step, since `make check` sees neither the page nor the server.

## Order of work

CLAUDE.md's parallel-agent rules apply.
- **Worktrees.** One worktree per track, all from one base, the geometry branch, which is made
  from master after wave 0. Each worktree has its own target directory, never the main
  checkout's.
- **Files.** Each track has a disjoint list of the files it owns, and reports a boundary
  rather than crossing it.
- **Every prompt** forbids `git stash`. To test a pre-fix state, an agent runs `git archive`
  on the tree into a scratch directory.
- **Signing.** Agents sign normally. No range is re-signed and no branch is rebased.
- **Merging.** Branches merge into the geometry branch one at a time. After each wave,
  `git log --format='%G?'` over the geometry branch's new commits prints only `G`, and every merged branch is deleted.
  A fixture that another track broke is fixed, never the assertion.
- **The gate.** `make check` passes at every commit. testhost's run, on a fresh `git archive`, is
  the authoritative one.
- **Master** gets the geometry branch after the wave 3 desk check.

0. **Wave 0, on master and at the desk, by the lead.**
   1. **This design**, one commit.
   2. **Harness work**, in the desk harness, outside the repository. The
      `desk` tool gains:
      - `move x y` and `move-by dx dy`, which take doubles (R8);
      - `down <left|right|middle> x y` and `up <button> x y`, posting the matching CGEvents;
      - `drag x0 y0 x1 y1 steps`, posting `leftMouseDragged` (or `rightMouseDragged` or
        `otherMouseDragged` for the button held);
      - `arrange <display> x y`, through CoreGraphics' public `CGConfigureDisplayOrigin`,
        which records the arrangement first and restores it afterwards.

      Each command is self-tested against a page with no session, served on loopback, that
      logs `pointerdown`, `pointermove`, `pointerup`, `lostpointercapture` and `mousemove`
      with their `clientX`. `geom_desk_auto.py` is begun from `c_desk_auto.py` with:
      - the WebSocket byte reader for D3;
      - the zoom routine (set on the card before Connect, `devicePixelRatio` verified);
      - the macOS scroll-bar setting (Checked at the desk).

      It grows with each wave's checks.
   3. **The three spikes**, with no repository change (Checked at the desk, "Wave 0"):
      - R8, fractional OS moves;
      - R9, GNOME Remote Desktop's pointers after a scale change;
      - R12, master's desktop client stacked.
   4. **Then, one commit each, on master:**
      - **This design**, with the spikes' answers, and with R8 and R9 settled accordingly.
      - **CLAUDE.md, the rules first,** once the recommendations are settled:
        - "exists once": each copy's bullet says how it goes and when;
        - the Browser page paragraph: the Size control's rounding, A's split, the CSS size,
          and, if R8 stands, one window's input rule (pointer events with capture, a release
          arriving by capture rather than by the window's `mouseup`, `touch-action: none` on
          the canvas);
        - the Architecture's `request_desktop_size` and H.264 paragraphs: the scale a resize
          asks for, and `onH264`'s `part` and `clip`;
        - "SDL2 window and desktop sizes": the home window.
      - **`todo.md`:**
        - the entries "The pointer's mapping onto the desktop exists twice" and "The page's
          desktop size, pointer shrink and mid-session scale are its own rules" point here;
        - the desktop client's caps-pending retry (R13);
        - a one-desktop redirect's size ("Not in this step").
      - **`tools/browser_repro.py`** gains `--device-scale-factor`, which calls
        `Emulation.setDeviceMetricsOverride`, with a doctest.
1. **Wave 1**, two tracks.
   - **core**, inert. It owns:
     - `remo-core/src/display/dpi.rs`;
     - `remo-core/src/display/monitors.rs`;
     - the core lists of `remo-wasm/tests/wasm_one_geometry.rs` and of the desktop client's
       `sdl2_one_geometry.rs`.

     Its commits:
     1. the two lengths, with their pins, properties and guard entries;
     2. the shared half-open test;
     3. the clip, with its pins, properties and guard entries.

     It needs no desk check, since nothing calls these yet.
   - **scale**, D3. It owns:
     - `remo-wasm/src/{login.rs, session.rs, input.rs}`;
     - `remo-wasm/tests/session_loop.rs`;
     - `remo-core/src/client/mod.rs` (the two debug lines only).

     Its commits:
     1. `SessionLogin`'s scale, with its session tests, its native tests and the docs R13
        names;
     2. the debug lines' wording.

     **Its desk check** runs once it merges, since nothing else changes a request's bytes.
2. **Wave 2**, after both of wave 1's tracks merge, two tracks.
   - **wasm**, inert for the page. It owns:
     - `remo-wasm/src/{canvas.rs (new), cursors.rs (new), desk.rs, lib.rs, options.rs,
       events.rs, deliver.rs, session.rs}`;
     - `remo-wasm/tests/{wasm_one_geometry.rs (the call lists), canvas_browser.rs (new),
       deliver_browser.rs, wasm_page_events.rs, session_loop.rs}`.

     Its commits:
     1. `cursors.rs`, with `DESK_CALLS` split by file and every `Desk` test unchanged;
     2. `desktop_pixels` and `layout_desktop`;
     3. `OneCanvas` natively, with `canvas.rs`'s call list;
     4. the class;
     5. the clip on `onH264`;

     and then `wasm-pack test` on testhost. It needs no desk check.
   - **sdl2**, which changes the behaviour of the desktop client of the time,
     since removed. It owns, in that client:
     - `src/{ui.rs, window.rs}`;
     - `tests/{sdl2_multimon.rs, sdl2_ui.rs, sdl2_one_geometry.rs}`.

     Its commits:
     1. `picture_clip` in `upload_frames` and in the upload, with the stacked test, and with
        `shows` retired and its tests changed;
     2. `nv12_dest_rect` removed, with its tests ported and the guard's removed name.

     **Its desk check** runs `--multimon` stacked and side by side.
3. **Wave 3**, after wave 2: **page**. It is one track, because every step edits
   `index.html` and the wiring guard, and parallel tracks there would not have disjoint files.
   It owns:
   - `static/{index.html, input.mjs, input.test.mjs, store.mjs, store.test.mjs}`;
   - `remo-wasm/src/input.rs` (the `MouseMove` doc only, in step 4);
   - `docs/test-server.md`: "Verifying a browser change", for the new Fit rounding, and "Use
     all screens", for the clip's view.

   Its commits, each with the browser loop run on testhost:
   1. Steps 1 and 2.
   2. **D1's scrollbar check** (Checked at the desk), with the track waiting.
   3. If that check finds the canvas scrollable, the lead commits R6's fallback rule to
      CLAUDE.md on the page track's branch itself, so that no branch is rebased. The track then lands the
      fallback, test first, and the check repeats.
   4. Steps 3 to 7.
   5. The rest of the browser desk check, which also reruns item 7's C run.
4. **Then, by the lead:**
   - the headless checks on testhost;
   - the `surfaceClip` port and its property deleted from core's tests;
   - `wasm_one_geometry.rs`'s doc, which no longer lists the page's copies;
   - this design marked done;
   - CLAUDE.md's "exists once" with no known copy;
   - `todo.md`;
   - master.

## Checked at the desk

The checks are automated, as item 7's were.
- **The harness.** The desk harness, outside the repository: the `desk` tool with wave 0's commands,
  `geom_desk_auto.py`, and the harness's own Chrome, driven over DevTools.
- **The desk.** The checks run against GNOME Remote Desktop 51 on testhost, logged in as the test account, on the
  laptop and the external display. `desk screens`, read on 2026-10-02, gives the laptop's display at 2x
  and the external display at 1x, to its right.
- **The proxy.** The harness's own, as `clip_desk_auto.py` runs it: the branch built on testhost
  in a scratch tree, run on a port of its own behind an SSH tunnel, and stopped by its pid.
  Never `make serve_tls`, which kills whatever listens on its port.
- **What is measured.** Pixels and the page's own numbers, never the UI:
  - each display's screenshot, scanned with Pillow;
  - `getBoundingClientRect`, and `#canvasWrapper`'s scroll sizes and scroll positions, over
    `Runtime.evaluate`;
  - GNOME's logical monitors, over the test account's session bus (`gnome_monitors()`, as
    item 7 read them);
  - testhost's journal;
  - for D3, the bytes sent.
- **Zoom.** Zoom is set before Connect, on the card, with the HID tap's Cmd+= and Cmd+- in
  the harness's own Chrome, where no key can reach the terminal.
  - Never mid-session: with a session live, the canvas cancels the chord and sends it to the
    remote (`index.html:2920-2942`), where Cmd+= arrives as Super+=.
  - `devicePixelRatio` is read over `Runtime.evaluate` before connecting, and a mismatch
    aborts the run.
  - Each run's Chrome has a fresh profile, so a zoom does not outlive its run.
- **Nobody at the keyboard,** except for R8's trackpad sample, if it is needed.

**Wave 0, the spikes**, on master's build, with no repository change.
- **R8.**
  1. A loopback page with no session, with one window at 100% zoom on each display.
  2. `desk move` to positions of x + 0.25 and x + 0.5 points, and `move-by` steps of 0.25,
     with `pointermove` and `mousemove` `clientX` recorded.
  3. If every value is whole, the maintainer moves the trackpad over the page for a few
     seconds, and that sample is recorded too.

  R8 stands if either source gives fractional pointer positions.
- **R9.**
  1. Master's page, one window, `?log=debug`, on the laptop with density on.
  2. After login, density is turned off mid-session, and then a Fit window is dragged to the
     external display and back.
  3. The console's `[fastpath] update_code=0x0b ... size=` lines (at `trace` since 2026-10-23, so `?log=trace`) (FASTPATH_UPDATETYPE_POINTER,
     summed over a FIRST..LAST chain) and `update_code=0x0a` lines (FASTPATH_UPDATETYPE_CACHED,
     `remo-core/src/client/fastpath.rs`) are read after each scale change. A 64 x 64
     colour pointer is about 16.9 KB and a 32 x 32 one about 4.2 KB.

  The outcomes:
  - **New `0x0b` updates at the new scale** for the images shown before the change mean GNOME Remote Desktop
    sends its pointers again, and `ratios` is dropped from R9.
  - **Only `0x0a` updates for indexes sent at the old scale** mean the history stays.
- **R12.**
  1. `desk arrange` puts the laptop above the external display for the run.
  2. Master's `make sdl2_debug` (the desktop client's debug build, a target since removed)
     runs with `--multimon`. The laptop's monitor is 2260 rows at
     2x, padded to 2304, so 44 padding rows meet the external display's window.
  3. The external display window's top 44 rows, and the rest of it, are screenshotted after login on a
     still desktop, and again after a window opens on the laptop's monitor.
  4. The arrangement is restored.

  The defect shows if those rows hold the laptop monitor's padding and the external display window loses
  its own picture. If `arrange` cannot be made to work unattended, the maintainer is asked to
  arrange the displays by hand, and the reason is recorded.

**D3 (wave 1).** One window, Fit, with `?log=debug`.
- **The byte reader.** Before Connect, the harness wraps `WebSocket.prototype.send` over
  `Runtime.evaluate`. The wrapper finds each DISPLAYCONTROL_MONITOR_LAYOUT_PDU by its header,
  as `carries_a_layout` in `session_loop.rs` does, and keeps only that PDU's length and the
  last eight bytes of its monitor.
- **No other bytes are kept or logged.** The frames on that socket carry the password, every
  keystroke and the clipboard in clear, since the proxy terminates the server's TLS.
  Superseded on 2026-10-10 (`docs/design/2026-10-09-browser-tls.md`): the
  browser does the server's TLS, so past the X.224 exchange the socket carries TLS records
  and this byte reader would find no PDU by its header; a rerun of D3 needs another way to
  see the layout.
- **The runs.**
  1. The external display at 1x and Chrome at 100%: three window resizes. Each request's pair is all zeros,
     each is answered within 5 s, and GNOME's scale stays 1.
  2. The laptop with density on: a resize sends 200/100 (`c8 00 00 00 64 00 00 00`: the
     device half is always 100, `DisplayScale::from_ratio`, as master sends it), and
     GNOME's scale stays 2.
  3. On the laptop, density turned off mid-session: the first request sends 100/100, and
     GNOME's scale goes to 1. A resize after it sends zeros, and GNOME's scale stays 1.
  4. A Fit window dragged from the laptop to the external display and resized there: 100/100 once, then
     zeros.
- **The debug line.** Core's request line is read as well (`with no scale`), but the bytes
  are what is judged.
- **The stop.** Any other bytes, any other scale in GNOME, a request not answered, or a
  session ended ("closing connection" or "Terminating session" in the journal).
- **Why the check is enough.** Every zero pair here goes to a desktop last asked for 100%,
  which is the only kind of zero pair the page sends (D3). So the check cannot tell "kept"
  from "reset to 100%", and it does not need to.

**sdl2 (wave 2).** `make sdl2_debug` with `--multimon`.
- **Stacked,** arranged as in the R12 spike. The external display window's top 44 rows show the external display
  monitor's own picture after login, on a still desktop, and after a window opens on the
  laptop's monitor. The spike's screenshots of master are the "before".
- **Side by side,** the two-display setup's own arrangement. Both monitors draw, and a window dragged
  across draws on both. A single window is unchanged.

**The page (wave 3), part 1: D1 and R6, the scrollbar**, right after step 2.
- **Overlay scroll bars.** macOS draws overlay scroll bars by default, which take no room and
  which a scan of the window's edge cannot see. Scrollability is judged by the wrapper's scroll
  sizes and positions instead, which overlay scroll bars do not change, so the run leaves the
  global `AppleShowScrollBars` default alone.
- **The configurations:**

  | display | Chrome zoom | `devicePixelRatio` |
  |---|---|---|
  | the external display | 25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150 and 175% | 0.25 to 1.75 |
  | the laptop | 67, 100, 110 and 125% | 4/3, 2, 2.2 and 2.5 |

- **In each configuration:**
  - **Fit:** the window is stepped by `Browser.setWindowBounds`, and settled before each
    read. The steps are:
    - the widths and heights where D1's model puts the overflow at its maximum for that
      ratio;
    - an equal number the model says do not overflow, as controls;
    - pairs one CSS px apart that give the same device size, so that the "already there"
      path (R15) is crossed. No answer comes for these, so they are read after the debounce
      and a settle, without waiting for an `onResize`.

    Sizes that the 640 x 480 floor or the 8192 ceiling clamps are left out, since they
    scroll today by design.
  - **A:** the model's worst widths at Connect.
- **After each answer, read:**
  - `#canvasWrapper.scrollLeft` and `scrollTop`, after setting both to 1e6;
  - `scrollWidth - clientWidth` and `scrollHeight - clientHeight`;
  - the canvas box against the wrapper's;
  - `rect.width * devicePixelRatio` against `canvas.width`.
- **Recorded, not judged.** Box overflow is recorded against the model, as data. The model
  predicts it, so it is not a stop.
- **The stops:**
  - a scrollable canvas: a scroll position above 0 after the set, or `scrollWidth` above
    `clientWidth`;
  - a canvas not 1:1 within a LayoutUnit (1/64 CSS px) at any ratio, on any path, the
    "already there" steps included.
- **If the canvas scrolls,** R6's fallback is built, test first, and the run repeats. In the
  rerun, the 1:1 stop holds wherever the box was not held to the stage. Where it was held,
  the box may be short of the store by up to half a device pixel.
- **Also measured:** at 4/3, 1920 x 1080 asks for 2560 x 1440 and is styled 1920 x 1080
  CSS px.

**The page (wave 3), part 2**, after step 7.
- **R8 and R7, the pointer.**
  - **Over DevTools and over the HID tap** (`desk move`), at the laptop's 2x and the external display's
    110%: moves at fractional positions.
    - The page's `mouse_move` calls are wrapped through `Runtime.evaluate` to record what was
      sent.
    - The stop is anything other than the floor of the position times the ratio, with the
      expected value computed by the branch's own `OneCanvas`, in the way `deskcalc` computes
      its expectations.
    - Odd pixels must be reached at 2x.
  - **End to end:** a click on GNOME's clock opens the calendar, and Esc closes it, at each
    ratio.
  - **A drag:** `desk down left` on a window title in the canvas, `desk drag` to a point
    outside the browser window, then `desk up left` there. The drag ends with no button left
    down, and GNOME is not left dragging (screenshot).
  - **A chord:** `down left`, `down right`, `up right`, `up left`. The remote's context menu
    comes and goes as it did with the desktop client of the time.
  - **Safari:** one window, driven by `clip_auto.py`'s OS-input mode, does the clock click.
- **D2 and R9, the cursor.**
  - On the laptop at 2x, each cursor's data URL is decoded: 32 x 32 for GNOME Remote Desktop's 64.
  - During a Fit drag, held by `setWindowBounds` steps, the cursor's size is unchanged, where
    today it shrinks with the stretch.
  - Density turned off mid-session: each cursor shown over text, a link and the desktop is
    32 x 32. With the history, an image sent before the change is still shown at 32.
  - The cursor's pixels are recorded, not judged.
- **R10 and R11, the clip.**
  - **A at 2x:** each monitor's picture stays inside its part, with no padding rows or
    columns over the other monitor (a screenshot scan at the border).
  - **One window:** unchanged.
  - **C:** item 7's full `c_desk_auto.py` run on the branch, with its stop conditions
    unchanged.
- **Through all of it:** no `the server kept`, the session live, `queued` at 0 B, and testhost's
  journal free of "Received invalid monitor layout", "Terminating session" and "closing
  connection", apart from the final logout.

**Headless on testhost, on the same build:**
- `make check`;
- `wasm-pack test --headless --firefox remo-wasm`;
- `tools/browser_repro.py --device-scale-factor` at 1, 1.1, 1.25 and 2, each exiting 0;
- with `--display "Use all screens" --expect-refusal`, ending at `needs a second screen`;
- `python3 -m doctest tools/browser_repro.py`.

## Risks

1. **A scrollable canvas for a fraction of a pixel (D1).** The model says a Fit canvas
   overflows by up to half a device pixel: 0.455 CSS px at 110%, and 1 or 2 CSS px at 50%
   and 25%.
   - Whether Chrome makes that scrollable depends on how it snaps scrollable overflow.
     Whether a track shows depends on the platform's scroll bars, which are overlays on macOS
     by default.
   - The desk check judges scrollability itself, with scroll bars set to always show, and
     runs before anything builds on the box.
   - R6's fallback is named in advance.
2. **Pointer events change how input arrives (R8).**
   - A release outside the canvas comes by capture, not by the window's `mouseup`.
   - A chorded button comes as a move.
   - A cancelled stream lets go of the buttons.

   C's handlers are the model, and four desk runs have checked them. Still, one window's
   state (`pressedButtons`, `lastMouse`, `releaseAllInput`) is new to those handlers, and
   Safari runs one window where it never ran C. The harness gains real OS button and drag
   events in wave 0, so this is checked unattended.
3. **R8's premise.** Fractional positions were measured with DevTools input only. The wave 0
   spike decides with OS-made fractional moves, and with the trackpad if those come out
   whole.
4. **The cursor after a ratio change (R9).** The wave 0 spike measures whether GNOME Remote Desktop sends its
   pointers again.
   - **If it does not,** the ratio history is kept, at the price of core's "foreign" rule. That
     rule was tested on the desktop client of the time, but it could take an application's
     own cursor of an unusual size as one drawn at another ratio, and show a genuine 64 px
     cursor at 32. It is held to one pixel, as `ratio_for` is.
   - **If it does,** the history is not built, and the risk goes with it.
5. **C changes too (step 1, R9, R11).**
   - Step 1 rewires C's settle, Connect and overlay through `layout_desktop`.
   - The `Desk`'s cursor step moves.
   - `drawInView` and `viewOf` take `p.part`.

   Wave 2 keeps every `Desk` test unchanged. Step 1 keeps item 7's C run tests unchanged, over
   a fake `layout_desktop` that computes rather than looks up. Wave 3 reruns item 7's harness.
6. **The desktop client's home window (R12).** A server that mapped one surface across two
   monitors would be cut at the first. GNOME Remote Desktop does not do that, and the page already assumes it.
   The desktop client was checked against GNOME Remote Desktop only.
7. **A zero scale pair (D3).** MS-RDPEDISP 2.2.2.2.1 says the server MUST ignore it, and does
   not say what scale the desktop then has.
   - The page sends a zero pair only to a desktop last asked for 100% or for no scale. There,
     "kept" and "reset to 100%" are the same outcome.
   - GNOME Remote Desktop already gets zero pairs from `Desk::follow`, as it did from the desktop client of the
     time.
   - The wave 1 desk check reads the bytes sent and GNOME's scale, and watches for an ended
     session. It cannot see what a server does with a zero pair sent to a desktop at 200%,
     and the page never sends one.
8. **Tests that cannot load the wasm.** `make test_js` runs in node, deno or gjs without the
   built wasm, so the page's tests see fakes, and a fake could drift from the class. Four
   things hold it:
   - the rule, natively in Rust;
   - the class's shapes, in `canvas_browser.rs`;
   - the calls, by the wiring guard;
   - the whole, by the desk loop.

   `layout_desktop`'s fake computes its answer, so C's run tests exercise real layouts.
9. **The wasm's memory.** An `ImageData` from the wasm is a view of its memory, and the next call
   that grows memory detaches it. `onPointerUpdate` copies the pixels first, as C's handler
   does (WASM-04), and the guard checks for `image.data.slice()` before `pointer_update`.
10. **Other work in flight.** As this is written the only other work is the clipboard's spike, a
    spike not meant for master. If another track starts before this one ends, the lead runs
    `git merge-tree --write-tree` before each merge, as item 7 did.
11. **The Mac's settings.** `arrange` changes the display arrangement, for the login session
    only (`kCGConfigureForSession`). A run records the arrangement first and restores it on its
    way out, an early stop included. No other setting of a Mac is changed.

## Not in this step

- **A one-desktop redirect logs in at Connect's size and scale**, not at the last size the
  page asked for. `DesktopSize` never touches `SessionLogin`'s options
  (`session.rs:597-617`), whereas the desktop client's `reconnect_size` asked for the
  current size. Found by reading, and not changed here. R13 resets the scale
  to the redirected login's, which is what that login asks for.
- **The desktop client's caps-pending retry** (R13) never sent a 100/100 whose first ask was
  refused. Found in review by reading; it went with that client on
  2026-10-18.
- **A server that applies a new scale at a size other than the one asked for** leaves
  `desktopRatio` on the old ratio, and so the CSS size and the cursor too. The canvas's CSS
  size has that flaw today.
- **`onResize` at a size the canvas already has** does not drop its decoder (the existing
  open question of step 1 of item 7).
- **A sharper Retina cursor** (`image-set`).
- **Desk passes on Windows and Linux**, and in Edge and Firefox, none of which are at the
  desk.
- **The desktop client's `nv12_blit_rects`**: its scaling while a resize waited was left
  unchanged.
- **A cache of `from_f64` in `OneCanvas`** (R14, withdrawn), unless a benchmark asks for one.

## Settled (2026-10-02)

These were the open questions for the maintainer. The lead settled them as recommended, after
wave 0's spikes, under the maintainer's go-ahead of the same day.
1. **R1:** a sibling class, `OneCanvas`, and not the `Desk` with one view.
2. **R5 and R4:** A's halves are cut from the whole stage's device width. The floor, ceiling
   and even rounding stay the page's.
3. **R6:** the canvas's CSS size keeps its fraction, through core's `window_extent`. A Fit box
   is held to the stage only if the desk check, run right after step 3.2, finds the canvas
   scrollable.
4. **R8:** one window takes pointer events with capture. Built: the spike found fractional
   positions from OS input (below), so no trackpad sample is needed.
5. **R9:** core's resampling replaces `drawImage`, and the cursor cache gets every ratio the
   session's desktop has been asked at, since the spike found that GNOME Remote Desktop does not send its
   pointers again after a scale change (below).
6. **R10:**
   - a visible side of 0 draws nothing;
   - a negative origin answers the intersection;
   - a picture no part holds is cut to the desktop on one canvas, and drawn nowhere when
     there is a window per part.
7. **R11:** the clip arrives on `onH264`, and C's `drawInView` and `viewOf` take `p.part`.
8. **R12:** the desktop client's `--multimon` draws a frame in its home window only. The spike
   shows the defect on master (below).
9. **R13:** the wasm records a scale only once core has sent the request, unlike the desktop
   client, whose retry defect is recorded rather than fixed here.
10. **The desk.** The scrollbar check leaves macOS's `AppleShowScrollBars` alone and judges
    scrollability by scroll sizes and positions. The checks run the harness's own proxy,
    never `make serve_tls`. `arrange` moves the displays for the login session only, and
    every run restores them.

## Wave 0's answers (2026-10-02)

Run unattended at the desk (the desk harness): the `desk` tool's new `move`,
`move-by`, `down`, `up`, `drag` and `arrange`, the R8 spike in `r8_spike.py`, and the R9
and R12 spikes as steps of `geom_desk_auto.py`, against GNOME Remote Desktop 51 on testhost with master as of 2026-10-02.

- **R8: OS-made fractional moves reach `pointermove` with their fraction, and `mousemove`
  without it.** A loopback page with no session in the harness's Chrome at 100% zoom, 900 x
  700, moved to through the HID tap at x + 0, 0.25, 0.5, ... 1.5 points and then in
  `move-by 0.25 0.25` steps. On the laptop (`devicePixelRatio` 2) and on the external display (1) alike,
  15 `pointermove` events gave `clientX` 450, 450.25, 450.5, 450.75, 451, ... 453.5 (11
  fractional), and the 15 `mousemove` events gave 450, 450, 450, 450, 451, ... 453 (none
  fractional), truncated. So pointer events carry what a pointer device gives below a CSS
  px, at 1x as well as 2x, and the page's `mousemove` listeners lose it.
- **R9: GNOME Remote Desktop does not send its pointers again after a scale change.** One window, Fit, density
  on, on the laptop, `?log=debug`, logged in as the test account. The pointer was moved over
  six places of the desktop after each change, and core's `[fastpath] update_code=` lines
  were read from the change to 10 s after it.
  - At login (200%), GNOME Remote Desktop sent its pointer as a 16,401-byte chain (a 64 x 64 image) and then
    cached index updates (`0x0a`).
  - Density off (3600 x 1998 at 200% to 1800 x 998 at 100%): no pointer update at all.
  - Density on again (back to 200%): none.
  - The window moved to the external display (1600 x 868 at 100%): one new `0x0b`, 4,113 bytes (a 32 x 32
    image), 5 s after the resize, then a cached index.
  - Back to the laptop (3600 x 1998 at 200%): none.

  So an image cached at one scale goes on being shown by its index after the desktop's scale
  changes, and a cursor needs the ratio it was drawn for: R9 keeps `ratios`, every ratio the
  desktop has been asked at this session.
- **R12: on master, a stacked `--multimon` layout loses the lower window's picture.** The
  laptop arranged above the external display (`arrange`, for the session), master's desktop client with
  `--multimon` logged in as the test account. It asked for the laptop's 3600 x 2260 monitor
  at (0, 0), primary, and the external display's 3840 x 1600 at (0, 2260). GNOME made the laptop's monitor
  primary, with the top bar and its clock. The external display's screenshot was scanned:
  - after login, on a still desktop: its picture, none of it black;
  - with the overview open, and after it closed: its picture;
  - 62 s later, after the clock in the laptop monitor's top bar had ticked: **all black**
    (every sampled pixel under 8 in each channel), while the laptop's showed the desktop.

  A frame of the laptop's monitor alone, the clock's, is enough: its padded surface overlaps
  the external display's window, which then takes the frame as its own picture. The wave 2 check repeats
  this run on the branch.

## Wave 3's scrollbar check (2026-10-02)

Run right after step 2 (on the page track's branch), unattended: `geom_desk_auto.py`'s
`page-scrollbar`, one window, Fit, density on, logged at GNOME Remote Desktop's greeter. Sixteen
configurations (the external display at 25 to 175% zoom, the laptop at 67, 100, 110 and 125%), each with a
sample right after Connect and 32 window sizes a point apart, each read once the canvas had
settled.

- **1:1 holds everywhere.** In every sample of every configuration the box times
  `devicePixelRatio` was the store within a LayoutUnit, the "already there" sizes of R15 and
  the laptop's 4/3 included. On master the same check found 15 of 32 samples at the external display's 110%
  stretched by the "already there" path and all 32 at 4/3 off by the page's whole percent, so
  steps 1 and 2 fix both.
- **The canvas scrolls.** `#canvasWrapper` was scrollable in some samples at 80% (27 of 33,
  from 0.23 CSS px), 110% (1 of 33, 0.91 CSS px), 125% (2, 0.8), 150% (5, 0.67) and 175% (2,
  0.57) on the external display, and at 110% on the laptop (1, 0.36). None at 25 to 75%, 90%, 100%, 4/3, 2
  or 2.5.
- **More than the model.** D1's model took the stage as whole CSS px and put the overflow
  under half a device pixel. The page measures the stage with `innerWidth` and
  `innerHeight`, which round a zoomed viewport to whole CSS px. So the stage handed to core is
  up to half a CSS px past the real one before core rounds to the nearest device pixel: at
  110% a 1284.55 CSS px stage was asked as 1285, 1413.5 device pixels, rounded to 1414, shown
  at 1285.45 CSS px, 0.91 past the stage.

So R6's fallback is built, with its bound restated. The two roundings add at most half a CSS
px and half a device pixel, so the box is held to the stage on each axis where it exceeds the
stage, fraction included, by less than one CSS px plus one device pixel. That covers Fit and A
at the stage it was made for, and a fixed choice that happens to fit, and leaves a desktop
truly larger than the window to scroll as before. The rule went into CLAUDE.md first, on
the page track's branch, and the track lands it test-first before step 3. The check is run again after
it, and its stop for 1:1 then holds wherever the box was not held.

## Built, and checked at the desk (2026-10-02 and 03)

Built on the geometry branch in four waves, each track in a worktree of its own with a reviewer and
a fixer after it, and merged one branch at a time; `make check` passed on testhost and on the
Mac after each wave (113 test binaries at the end), and `wasm-pack test --headless
--firefox remo-wasm` on testhost after waves 2 and 3 (`canvas_browser` 10, `deliver_browser`
14, `desk_browser` 17 unchanged, `options_browser` 19, `transport_browser` 11). The desk
checks ran unattended (the desk harness's `geom_desk_auto.py`), against GNOME Remote Desktop 51 on
testhost, each judged by the page's own numbers, the bytes sent or the screen's pixels.

- **D3, wave 1.** The bytes of every DISPLAYCONTROL_MONITOR_LAYOUT_PDU the page sent, read
  by a `WebSocket.prototype.send` wrapper that kept the PDU's length and each monitor's last
  eight bytes and nothing else. On master the laptop at 200% sent `c8 00 00 00 64 00 00 00`
  (the design had written 200/200 by mistake; corrected), density off sent 100/100 and so
  did every resize after it, and on the external display every resize sent 100/100. On the branch: 200/100
  at 200%, 100/100 once when density went off and zeros for the resize after, 200/100 when it
  came back on, 100/100 once on the move to the external display and zeros for three resizes there. Every
  request was answered, GNOME's scale followed (2, 1, 2, 1), and GNOME Remote Desktop's journal had no ended
  session or refused layout. Core's line now says `with no scale`.
- **R12, wave 2.** The stacked `--multimon` run of wave 0 on the branch: the external display's window held
  its own picture after login, with the overview open and closed, and a minute later, after
  the clock had ticked in the laptop monitor's top bar (GNOME's primary in that session),
  where master's went all black; side by side, unchanged.
- **D1 and R6, wave 3.** The scrollbar check (above, "Wave 3's scrollbar check") found the
  canvas 1:1 everywhere and scrollable at five zooms, so the fallback was built; run again on
  it, the 12 external display zooms and 10 laptop zooms (1, 4/3, 1.5, 1.6, 1.8, 2, 2.2, 2.5, 3 and 3.5),
  33 samples each, gave no scrollable stage and every box 1:1 or held within its bound.
- **R7 and R8, wave 3.** On the laptop at 2x and the external display at 110%, 24 moves through the HID
  tap at quarter and eighth points and 16 over DevTools at fractional CSS positions: every
  move sent the pixel core's chain gives, and at 2x 20 of 40 reached an odd pixel (master: 0,
  and moves a pixel off). A click on GNOME's clock opened its calendar and Esc closed it, a
  drag released on the other display sent its release by capture, and a left and right chord
  sent `[1 down, 2 down, 2 up, 1 up]`. In Safari, one window, the clock click opened the
  calendar too. (A right click on GNOME's empty desktop shows no menu, so the chord was
  judged by the wire.)
- **D2 and R9, wave 3.** On the laptop at 2x every cursor GNOME Remote Desktop sent (64 x 64) showed as a
  32 x 32 PNG, and after density was turned off mid-session still 32 x 32, the image drawn
  for 2 shown at the ratio it was drawn for.
- **R10 and R11, wave 3.** In A at 2x the right monitor's first columns held its own picture
  (the border scan); the clip on each `onH264` object is what both monitors drew by.
- **Headless, on testhost.** `browser_repro.py --device-scale-factor` at 1, 1.1, 1.25 and 2 each
  connected, `--display "Use all screens" --expect-refusal` ended at `needs a second screen`,
  and `python3 -m doctest tools/browser_repro.py` passed.
- **C, wave 3.** Item 7's whole `c_desk_auto.py` run on the branch, its stops unchanged: 349
  checks passed and none failed in `window`, `changed`, `on-lg`, `redirect`, `during-login`,
  `fullscreen`, `journal` and `verdict`. `density-off` stopped at its Connect on master as on
  the branch: the card had grown taller than spike 2's window since item 7 (the clipboard's
  options), and the harness clicked below the window; with Connect scrolled into view first,
  it passed on the branch, 84 checks.

## What the reviews changed

Every finding was checked against master as of 2026-10-02. Where a count was involved, it was
rerun in node with core's rounding (`from_f64`, then `device_size`'s
`(v × device + window / 2) / window`).

Accepted:
- **A's halves (R5, D1, the 3.1 row).** Flooring each half to whole CSS px before core rounds
  it makes halves 2 device pixels narrower than today's for 3,606 of 81,920 stage widths at
  the ten percents. A 1285 px stage at 250% gave 1606 and would have given 1604. R5 now
  converts the whole stage once and halves the device width. Rerun, that never goes down, and
  6,118 widths go up by 2. D1 and the wire table give A's own counts, and the store test pins
  the one call.
- **The "already there" stretch (R15, step 3.2).** Confirmed. `fitCanvasToWindow`
  (`index.html:1397-1407`) styles the canvas to the stage on every resize, and the "Already
  there" branch (`1339-1350`) returns with nothing undoing it. This is pre-existing at
  ratio 1. R15 now covers both paths through one `showCanvasBox()`, with a run test first,
  and the desk check crosses the path. The suggested alternative, undoing the stretch in
  `followWindow`, was not taken. The "already there" branch is the one place every caller
  passes.
- **`want.scale` below a ratio of 1 (R2, R3).** Confirmed. `applyDisplayScale` returns on
  `want.scale === 100` (`index.html:1419`), and R2's scale is 100 at every ratio up to about
  1.005. The early return is now keyed on `want.ratio === 1`, which keeps today's behaviour,
  with a run test at 0.9.
- **The sdl2 track's files.** `tests/sdl2_ui.rs` imports and tests `nv12_dest_rect` (lines
  17 and 53-62). `tests/sdl2_multimon.rs` holds the only SDL test that can drive two windows.
  `ui.rs:2017` and `2060-2073` assert `shows`' any-overlap rule. All three are now the
  track's, or named as changed on purpose. `input.rs:62`'s `canvasCoords` doc is given to
  step 3.4.
- **`DESK_CALLS`.** Confirmed. `desk.rs:686` is its only library call of `window_cursor(`, so
  the split by file goes into the commit that creates `cursors.rs`. `canvas.rs`'s list goes
  into `OneCanvas`'s commit.
- **Commit lists.** Every commit is now test, code, docs and guard together, seen failing on
  a `git archive` of the base, with `make check` passing at each commit.
- **The scrollbar check's ratios and stops.** The configurations add the external display at 25, 33, 50,
  67, 75 and 80%. The widths are the model's worst cases plus controls. Scroll bars are set to
  always show. Scrollability is the stop, box overflow is data, and the 1:1 stop is restated
  for the fallback. D1's table was rerun with every preset. The draft's "950 of 3,801" could
  not be reproduced and is replaced by per-ratio counts.
- **When the scrollbar check runs.** It now runs after step 3.2, and the fallback with its
  CLAUDE.md rule lands before the pointer steps.
- **R8's spike.** Confirmed. The `desk` tool has no move command, and every caller rounds
  before `click` (for example `clip_auto.py:100`, `c_desk_auto.py:1783`). Wave 0 adds
  fractional `move` and `move-by`. A trackpad sample decides if those come out whole.
- **Drag and chord.** Confirmed. `desk.swift`'s commands are state, cmdtab, click, activate,
  screens, key, modtap and trusted. `down`, `up` and `drag` are now named wave 0 harness
  work, self-tested.
- **Spikes before the design depends on the server (R9, R12).** Both are now wave 0 spikes on
  master. The R9 spike needs no code change: core already logs each fast-path update's code
  and size at `debug` (`client/fastpath.rs:70`).
- **The rule first.** The CLAUDE.md commit now follows the spikes, and includes one window's
  input rule if R8 stands. The fallback's rule has its own lead commit.
- **The `surfaceClip` port.** The page track owns no Rust file, so the lead deletes the port
  in step 4.
- **The cursor key counter (R9).** Confirmed by `a_cursor_is_made_once_per_view_and_ratio`
  (`desk.rs:3146`). The maker takes the owner's counter, and the per-cache latitude is gone.
- **The page guard.** Confirmed: `input.test.mjs:5872` declares `const union` and
  `store.test.mjs:1391` declares `unionOf`. The guard now reads the three page sources only,
  keyed on declarations, with a self-test.
- **`browser_repro.py`.** Confirmed: it has no scale option (lines 1683-1721). The lead adds
  `--device-scale-factor` in wave 0.
- **D3's check.** It now judges the PDU's bytes, read by a `WebSocket.prototype.send` wrapper
  that keeps nothing else, since those frames carry the password and keystrokes. D3 and
  Risk 7 now say the pair "MUST be ignored", rather than that the server keeps its scale.
- **R13 against the desktop client.** Confirmed at `main.rs:487-509`. R13 now states that it
  deliberately differs, a session test pins its own retry, and the desktop client's defect is
  filed.
- **R14.** Withdrawn: a performance cache with no benchmark.
- **Zoom chords.** Confirmed: the canvas `keydown` cancels them and forwards them
  (`index.html:2920-2942`). Zoom is now set on the card before Connect, verified, and reset at
  the end.
- **Step 1 changes C.** Confirmed: `settleResize`, `partsAsAsked`, `allScreensDesktop` and
  `screensRows` serve C. This is added to Risk 5, and the fake `layout_desktop` computes.
- **The `device_extent` property.** Confirmed: `device_size` holds a side to at least 1. The
  property is now stated for `v × ratio ≥ 0.5`, with a pin at 0.

Rejected, in part:
- **Risk 7, "drop the claim that the wave 1 check covers it".** The claim is narrowed, not
  dropped. The check cannot tell "kept" from "reset to 100%", but for every zero pair the page
  sends those are the same outcome. What the check can see, an ended session or another
  scale, is the part of Risk 7 that the page can reach.
- **The `surfaceClip` port as a permanent pin.** Not taken. Once the page's copy is gone, it
  would be a second copy of an old rule in core's tests, with nothing left to compare it to.
