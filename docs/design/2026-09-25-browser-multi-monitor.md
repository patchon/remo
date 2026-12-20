# Design: multiple monitors in the browser client

Date: 2026-09-25
Status: built through item 7, the last, by 2026-09-30. Spike 1 done (A is viable at full density); step 2's
prerequisites all done: core's, the wasm's and the page's built and
checked in a browser against GNOME Remote Desktop on 2026-09-26 (the end of
step 2); the page's two geometry copies measured there and kept, since core's rules
differ; step 3 (A, "Two monitors in this window") done: built and
checked against GNOME Remote Desktop on 2026-09-26; spike 2 done on 2026-09-27 (the windows hold, on
macOS a change of screen costs a click and Cmd+Tab strands one display, and a hidden
tab throttles only what C can move off it); C decided the same day, designed in
detail (item 5), built and checked at the desk in Chrome on macOS on
2026-09-28 (no Edge pass: there is no Edge at the desk); spike 3 done the same day
(Cmd+Tab back brings both screens back only with the tab's screen an ordinary window),
and that window decided as C's default on macOS (item 6, designed in
`docs/design/2026-09-28-use-all-screens-window.md`). Superseded in part by
`docs/design/2026-10-02-page-geometry-onto-core.md`: the page's geometry copies
this text keeps (`cursorFit`, `canvasCoords`) moved onto core and are gone. The desktop
client this text measures against and changes was removed on 2026-10-18:
what it says of that client is history and no longer applies, and the page's parts stand
as built.
Scope: `remo-core` (the H.264 event, geometry moved out of the desktop client of the
time),
`remo-wasm` (a layout at login, the server's monitors to the page), `static/`
(one decoder per monitor, composing, a second window).

## Who it is for

Written for machines where the desktop client of the time could not be installed. Where
it could, its `--multimon` was then the better way to use two physical displays: it
needed no permission, no second click and no browser. Since that client's removal on 2026-10-18 the page is the only client.
The browser page is used in Chrome, Edge, Safari and Firefox.

## What a second monitor can be from a tab

- **A. Several remote monitors in one tab.** The server's monitors are drawn side by
  side on the one canvas, or one wide window is split into two remote monitors, so
  GNOME maximises and snaps per half. Windows App on the web ships the split as
  "Optimize for ultra-wide displays". Every browser that has `VideoDecoder` can do
  it (Chrome 94, Firefox 130, Safari 16.4), with no permission and no popup. It
  never puts anything on a second physical display.
- **B. A second browser window that the user drags to the other display.** The tab
  keeps the one session; the second window only shows its monitor and forwards
  input. Every browser has the parts, but nothing can list the screens, so the user
  places the window and names its side.
- **C. One fullscreen window per screen, placed by the page.** B with placement,
  through the W3C Window Management API (`getScreenDetails()`,
  `requestFullscreen({ screen })`, and the Fullscreen Companion Window). Chrome and
  Edge only: Firefox has no implementation (standards-positions #542 open, bug
  1928070 NEW) and neither has Safari (WebKit standards-positions #117, labelled
  privacy and annoyance concerns). This is how Windows App on the web does it.

Ruled out: one browser window stretched over both displays. On macOS with separate
Spaces (the default) a straddling window is drawn on one display only, and a window
has one `devicePixelRatio`, so a Retina panel and a 1x display cannot both be right.
(On Windows and X11 a window can span displays of equal density; that is not macOS,
and it is not in scope.) Also ruled out: a second window with a connection of
its own. One RDP session is one transport through the proxy, owned by the tab's wasm.

## Decisions (made 2026-09-25)

1. **A, then C.** A first, in every browser, because it exercises all the plumbing a
   second window needs (a decoder per monitor, a layout at login, the server's
   monitors crossing into JavaScript) with none of the window problems. Then C for
   Chrome and Edge. B is not planned: Safari and Firefox get A.
2. **The layout is set up before connecting** and goes out at login
   (`LoginOptions::monitors`), as the desktop client of the time did it. GNOME Remote Desktop honours a
   login layout through its system-to-user redirect (measured 2026-09-23), and GNOME Remote Desktop's system
   connection, the one before the first redirect, never opens display control, so a
   layout asked for mid-session would have to be asked for again after every redirect.
   (This read "the greeter" until 2026-09-29, when item 7's spike found the greeter
   answering every layout request; it is the system connection that never opens display
   control.) Adding or removing a monitor during a session is not in scope. Reopened on
   2026-09-29 for "Use all screens"' window mode only (item 7): its tab monitor follows its
   window mid-session; A and the fullscreen choice keep the layout of their login.

Defaults the decisions leave open, to revisit once it runs: at most two monitors (the
number shipping web clients support in practice); the screen that holds the tab is the
primary, as the desktop client of the time made the display it started on the primary;
"Match display density" stays one switch per connection, applied to each monitor at its own
ratio; what closing the second window mid-session does (see Open questions).

## What the server does

Known already, from `docs/design/2026-09-23-multi-monitor.md` and GNOME Remote Desktop's source
(GNOME Remote Desktop main, `src/grd-rdp-dvc-graphics-pipeline.c`, read 2026-09-25):

- One RDPGFX surface and one H.264 stream per monitor; a monitor whose height is not
  a multiple of 64 is encoded into an unmapped, padded surface and copied into place.
- **One RDPGFX frame per surface**, and **acknowledgements paced per surface**: the
  frame controller that throttles is the surface's own. So a monitor whose chunks are
  not all reported back freezes on its own while the other carries on, which the page
  has to be able to show rather than look healthy.
- The SPS does not crop to the monitor: the 1800x2098 monitor decodes to 1808x2112
  (`remo-core/src/avc.rs`). The page clips each frame to the surface's visible size;
  `VideoFrame.visibleRect` does not.
- GNOME Remote Desktop ends the connection on a layout with overlapping monitors or one outside
  200..8192 (`grd-rdp-monitor-config.c`), at login and over MS-RDPEDISP. Our
  `MonitorLayout::new` checks neither.

## What the browser does

From the specs and the browsers' own records; the research sources are the W3C
Window Management draft (8 September 2026), the Fullscreen and HTML standards,
chromestatus and Chromium's source:

- `getScreenDetails()` asks once for the `window-management` permission. It lists
  each screen's position, size, `devicePixelRatio`, `isPrimary` and `label`, and
  `screen.isExtended` says whether there is more than one screen without asking.
- `requestFullscreen()` and `window.open()` each use up the click's activation. The
  Fullscreen Companion Window (Chrome 104) lets exactly one popup open right after
  `requestFullscreen({ screen })`. That popup needs **its own click** before it can go
  fullscreen, and Chrome does not focus it until the tab leaves fullscreen. So C is
  two clicks. On macOS it is three, measured in spike 2 with no DevTools attached:
  the first click on the popup only makes it the key window and never reaches the
  page. Chrome lets a click through to an unfocused window only while DevTools is
  attached, which is how this list was seen.
- Chrome drops fullscreen across the whole opener chain on `window.focus()`, a
  dialog, or a popup opened or moved onto the opener's display
  (`ForSecurityDropFullscreen`). The page must never call `focus()` or `alert()`
  while fullscreen.
- A same-origin popup shares the tab's event loop, so the tab's script can draw into
  the popup's canvas directly. That, the popup's own `requestAnimationFrame` rate, and
  the companion flow were seen during the research with **synthetic input and the
  permission granted in advance** (Chrome 153 driven over DevTools), not with real
  clicks. Spike 2 confirms them.

## Order of work

0. This file, and the TODO entry.
1. **Spike 1, A's risk: can one page decode two full-size streams?** Done
   2026-09-25, and the answer is yes; see "Spike 1" below. Had it been no, A would
   have shipped at 1x density only, or with a size cap per monitor as Amazon DCV's web
   client does (1920x1080 by default).
2. **The prerequisites**, test-first, one commit each:
   - Core, **done**: `H264NalEvent` carries `surface_id` and the surface's visible
     size, and is `#[non_exhaustive]`, built with `H264NalEvent::new(data)` (on the
     release list). The origin is not a key: an unmapped surface sits at (0, 0) until
     a copy places it. The visible size is the surface's, so for a padded surface it
     includes the padding rows.
   - Core, **done**, and not per surface as first written: a keyframe request is one
     suppress/allow pair, which names no surface, so there is nothing per surface to
     send. Instead a request the page makes inside the 2 s window is deferred to the
     next `recv_event` after it rather than dropped, so a second decoder that fails
     within 2 s of the first still gets its keyframe. Core's own decoder asks again
     with every packet, so its requests inside the window are dropped as before. Core
     has no timer: a deferred request goes out with the next `recv_event`, which both
     frontends start again after every event and every input.
   - Core, **done**: the geometry of the desktop client of the time moved into
     `remo_core::display` (`dpi::PixelRatio`, `monitors::remote_monitors`,
     `served_parts`, `DesktopPart`, `window_at`, `pointer_window`, `retarget_pointer`,
     `pointer::PointerCache`), with a guard test against a second copy in that client. `PixelRatio::from_f64`
     takes a browser's ratio. `remote_monitors` now keeps every side in 200..=8192 and
     never overlaps two monitors in a layout `MonitorLayout::new` accepts (an L-shaped
     desk with mixed ratios did). Even widths are not needed at login: only
     MS-RDPEDISP asks for them, mid-session. The browser had three copies of its
     own: `displaySize` in `static/store.mjs`, the 100% filter in `connect`
     (`remo-wasm/src/lib.rs`), and `cursorFit` in `static/input.mjs`. The wasm
     bullet removed the second. The other two stay, because core's rules give other
     sizes and other pointers; see the last page bullet, which also found a third.
   - wasm, **done** (checked in a browser 2026-09-26):
     - `onH264({ x, y, isKey, data, frameId, surfaceId, visibleWidth,
       visibleHeight })`, one object rather than eight positional arguments. Its
       keys other than `data` are listed by `events::h264_fields`, where `cargo
       test` pins them, since the browser test of the built object needs a
       browser.
     - `connect()` takes an optional `monitors`, an array of `{ left, top, width,
       height, primary, scale }` in device pixels, `scale` the percent `scale`
       already is. `remo-wasm/src/login.rs` turns the request into
       `LoginOptions` (it used to be built inside `connect`, which only a browser
       reaches) and holds the layout to `MonitorLayout::new` before any socket
       opens. **A layout replaces `width`, `height` and `scale`**: the desktop is
       the union, which core's login asks for anyway, and Client Core Data's scale
       is the primary's, as the desktop client of the time sent it, so a server without
       `EXTENDED_CLIENT_DATA_SUPPORTED` is asked for exactly the primary. **One
       monitor is not sent as Client Monitor Data**: it is the single desktop it
       is, and its Connect Initial is byte for byte the one `connect` sent before,
       which `tests/session_loop.rs` checks against a server that would take
       monitor data. The layout is in `LoginOptions::monitors`, so `follow` keeps
       it; the same file checks that it goes out again after a redirection. The
       login scale is `PixelRatio::desktop_scale`'s now (`login::login_scale`),
       the same for every percent 0..=1000 as the copy it replaced; a percent
       past 1000, which `connect` now reads rather than refusing (any whole
       number a `u32` holds, `scale_percent` in `options.rs`), asks for 500%
       like one past 500.
     - `onResize(width, height, parts)`: one entry per requested monitor, `{ x, y,
       width, height }` or `null`, matched by core's `served_parts` through
       `events::resize_parts`, which `session::run` calls before it hands the
       host the parts, so a test's host is handed what the page is; with no
       layout asked for, the served monitors themselves. The page keeps
       `parts` and draws nothing from it yet.
     - Left open: `MonitorLayout::new` still takes overlapping monitors, which GNOME Remote Desktop
       refuses; the page's own layouts (the split in step 3, and the screens in
       step 5) must not overlap until that is decided.
   - Page, **done** (checked in a browser 2026-09-26): one
     `{ VideoDecoder, decodeLedger, framePresenter }` per surface, from
     `surfaceDecoders` in `static/input.mjs`.
     - A surface's first chunk opens its decoder, configured from that surface's
       first keyframe with an SPS and PPS; it has its own timestamps, ledger and
       presenter. A ledger belongs to one decoder **instance**: a decoder that
       errors or is dropped has its ledger reported as it goes, the surface's next
       chunk opens a fresh one, and the old one's callbacks check that it is still
       current, so a late picture reports nothing of its successor's and is closed
       undrawn. Operations: `accept` (the `onH264` object), `dropAll` (resize,
       redirect), `sweep`, and `close`, after which every chunk is reported at
       once; the debug overlay reads `codecs` and `counts`. There is no operation
       to drop one surface: a decoder's error drops its own surface from inside
       its error callback, and nothing else in the page drops one. A test pins
       that list, so an operation the page does not call is not added unnoticed.
       The page makes one per session.
     - Each picture is drawn at its chunk's origin, clipped by `surfaceClip` to the
       surface's visible size and the canvas. With one monitor that clip is the
       canvas, so the picture is unchanged. A padded surface's visible size still
       counts its padding rows, so the clip to the served monitor is step 3's.
     - A decoder error drops only its surface and asks for a keyframe; core defers
       one asked for inside its 2 s window, so two surfaces failing together both
       get one. A `configure()` that throws now reports its chunk; in the page it
       escaped `onH264`, and wasm dropped it with the frame's acknowledgement.
     - Except a `NotSupportedError`, which is the browser refusing the
       configuration asked for (WebCodecs 4.5: `configure()` returns, and the
       control message it queues closes the decoder when Check Configuration
       Support says no). Trying it again at every keyframe, with a keyframe asked
       for after each refusal, had the server send a full refresh at every chance
       for as long as the browser refused. So `surfaceDecoders` does not ask for
       that configuration again this session, keyed by its codec string and avcC
       description: it reports at once every chunk that would need it on any
       surface, tells the page again at each such keyframe, and tries a keyframe
       whose SPS differs. That is a choice, not something WebCodecs promises: 7.1
       notes that support for a configuration can change with load and
       resources, and the configuration includes the `hardwareAcceleration`
       asked for. The page asks for no keyframe and says in the status line that
       this browser refused to decode the picture, Logs naming the codec string
       and that preference (the status line in the page's words since R4-09 of
       `docs/audit/2026-11-06-release-review/`); being told again at each
       keyframe puts the line back after a redirect's `connected` has cleared
       it.
     - The tests drive fake decoders: a seeded run of random chunks, outputs,
       errors, drops and sweeps reports every chunk once and closes every picture
       once; one surface's error reports only its own chunks while the other
       decodes; an idle surface's last picture is drawn while the other keeps
       presenting; a late output from a replaced decoder takes nothing.
     - The debug overlay sums frames and drops over the surfaces, and they start
       over with each session, like its other rows; its codec row lists each live
       surface's codec. A monitor frozen on its own does not show there yet: that
       wants counts per surface, for step 3 to add when there are two to show.
     - The ledger sweep stays on the tab's 500 ms timer, never the chunk path, which
       a monitor frozen for want of acknowledgements no longer runs. That timer
       belongs to a visible window only while the tab is one; which window runs it
       once a popup covers the tab (step 5) is spike 2's question about timer
       throttling.
   - Page, **done** (checked in a browser 2026-09-26): with several
     monitors, Size, Fit, Density and the rescale on every resize stop asking for a
     one-monitor desktop, and a resize is confirmed against the served monitors, not
     the union's size.
     - The page keeps `sessionLayout`, the `monitors` it passed to `connect()`. It
       is `null` until step 3 gives the card a layout to build, and `null` reads as
       absent, so the login block is the one it was.
     - The decisions are pure, in `static/store.mjs`, and take the layout as input
       so the tests can cover what the page cannot start yet. `sizeLocked(layout)`
       is `''` for no layout or one monitor, and otherwise the reason the controls
       show. `followsWindow(choice, layout)` is Fit in a session whose size the
       page may change: the resize handler, the debounced follow and the rescale
       ask it, so with several monitors the canvas is not stretched to the window
       either, since no request would answer the stretch. `requestDesktopSize`,
       which every size path passes, asks for nothing while `sizeLocked` gives a
       reason.
     - Off, the Size control and the density switch say why: the switch in its
       hint, as Mute does without audio, and the select as its own title and its
       row's, since a browser need not show a disabled control's title.
     - `settleResize(asked, width, height, parts, layout)` is `sizeSettled`'s
       decision. One desktop, a layout of one monitor included, is settled by its
       size exactly as before, pinned by three tests. Several monitors are held to
       the login's layout by onResize's parts, the layout moved to its own union's
       corner first because the parts are measured from there; the choice and the
       ratio do not move, so a union that a fixed choice names (two 960-wide
       monitors are 1920 x 1080) is not named after it, and the status line says
       when the server gave fewer monitors than asked or sized or placed them
       otherwise.
     - Left for step 3: what the disabled Size control names. It shows the card's
       choice, which is right once the layout comes from a Display choice of its
       own ("Two monitors in this window"), and a session of several monitors
       started any other way would need a name for it.
   - Page, **measured, not moved**: `displaySize` and
     `cursorFit` stay the page's. They were to move onto core only where nothing the
     page asks for or draws would change, and core's rules change both. Measured
     2026-09-26 by running the page's own functions in node over inputs the page can
     give them, and holding every output against core's in a scratch crate:
     - `displaySize` against `PixelRatio::from_f64(p / 100)`'s `device_size` and then
       `rdpedisp::nearest_legal_size`: 1,199 of the 1,904 fixed-choice sizes (four
       choices at every percent 25..=500) and 10,197 of the 40,960 Fit widths
       (1..=4096 at 100, 110, 125, 133, 150, 175, 200, 225, 250 and 300%) differ. Most
       of that is the page's 640x480 floor, where MS-RDPEDISP's is 200 (1024 x 768 at
       25%: 640 x 480 in the page, 256 x 200 in core), and the page's even height.
       With the page's own clamp and even kept after core's `device_size`, 588 and
       6,124 still differ, which is the rounding: the page floors and core rounds to
       the nearest (1920 x 1080 at 38%: 728 x 480 against 730 x 480; 585 CSS px at
       110%, 643.5 device pixels: 642 against 644). An exact floor gives the page's
       answer for all 139,264 Fit widths and heights at 17 common ratios from 25 to
       300%, and misses it in 50 fixed-choice sizes and in 70 of 200,000 at random
       widths and percents, which are the page's float: 800 x 1.13 is
       903.9999999999999 in a double, so 1280 x 800 at 113% asks for 902 rows where
       904 is exact. The ratio is a whole percent before any of this
       (`displayScalePercent`, `static/index.html`), so a ratio of 2/3 asks for 1286
       of a 1920 choice, where `from_f64(2/3)` gives 1280.
     - `cursorFit` against `PixelRatio::from_f64(1 / k)`'s `window_length` and the
       hotspot `window_cursor` gives, at 1,000 densities `k`: 300 as the page's own
       canvas sizing gives them (`cw` pixels styled `cw / ratio` px wide, read back
       rounded to 1/64 px), 300 as a drag stretches the canvas (the window's CSS
       width over the canvas's pixels), and 400 exact (`100 / p`, p 101..=500). At
       eight pointer sizes from 32 to 384 every size agrees and 3,445 of 1,200,000
       hotspots do not; at every length 1..=384, 68 of 384,000 sizes differ (33 px at
       0.37878644572235676: 12 against 13). A 2560-pixel canvas stretched over 2021
       CSS px puts hotspot 19 at 14.9996 CSS px: 14 in the page, 15 in core, which
       takes 2560/2021 as 19/15. The page uses the density it measured; core rounds
       it to the nearest fraction with a denominator up to 1000 first. At the exact
       densities core is exact, and the 91 hotspots and 4 sizes that differ there are
       the page's float (145 x 100/116 is 125; the page gets 124).
     - Moving the size alone would leave the hotspot's rule in the page and the
       density in both, more places rather than fewer, and it is not identical
       either. So neither function moved. `store.test.mjs` and `input.test.mjs` pin
       one case of each rule where core's differs (585 at 110%, and the stretched
       hotspot), never a float artefact, so a later move fails there and has to be
       decided. What each would take is in CLAUDE.md ("exists once"): for
       `displaySize`, choosing floor or nearest and handing core `devicePixelRatio`
       rather than a percent; for `cursorFit`, the pointer following the ratio the
       desktop was asked at rather than the layout (and so not the stretch during a
       drag), and core's resampling or the canvas's.
     - Also found: a mid-session resize's scale is `DisplayScale::from_ratio` of the
       page's percent (`DesktopSize`, `remo-wasm/src/session.rs`), not
       `PixelRatio::scale_to_ask`. For every percent 1..=100 it asks for a 100% pair
       where `scale_to_ask` asks for none, unless the desktop had a scale over 100%.
       Left as it is and listed with the others; changing it changes the bytes.
     - Found by review afterwards, and listed in CLAUDE.md too: the canvas's CSS
       size in `applyCanvasSize` (`static/index.html`) is the page's copy of
       `PixelRatio::window_size`, and does not scale at all below a ratio of 1, a
       defect filed in `todo.md`; and `surfaceClip` repeats the clip in the desktop
       client's `nv12_dest_rect`.
   - **The browser check, done 2026-09-26.** `make check` sees neither the page nor
     the server, and the per-surface decoders carry the H.264 path and the frame
     acknowledgements of every one-monitor session, where one chunk never reported
     stops GNOME Remote Desktop, so the wasm and page bullets were built first and checked afterwards
     by the loop in `docs/test-server.md`: headless Chrome on testhost through a proxy
     built from that code, against GNOME Remote Desktop, and scripted with `tools/browser_repro.py`'s
     `Cdp` and `Page`. Nothing here can start a session of several monitors yet, so
     it is all one monitor. Every item below passed, with the numbers after it:
     - The picture's right and bottom edges, including after Fit resizes to odd
       sizes: no pixel of the last column or row unpainted at 1280x800, 1024x768, and
       Fit at viewports of 1283x897, 1101x777 and 1400x1000 (canvases 1282x852,
       1100x732, 1400x956).
     - Frame acknowledgements flowing: frames 5 to 378 over three minutes of pointer
       movement with `?debug=1`, `queued` at 0 B throughout, and rising again after
       every resize, reconnect and hidden spell below.
     - Size: `resizing to 1024 × 768…`, then the control moved and the status line
       cleared once the server confirmed. Fit followed each viewport. On a 2x display
       (`deviceScaleFactor: 2`) 1280 × 800 was asked for as 2560x1600 and shown at
       1280x800 CSS px, the same apparent size; the density switch turned off
       mid-session gave the literal 1280x800 and back on 2560x1600. Size and the
       switch enabled with no tooltip, and the switch's hint as before.
     - GNOME Remote Desktop's system-to-user redirect followed (`redirects 1`); one `H.264 decoder
       for surface N configured as avc1.…` line per stream start, seven in the
       longest session; `[wasm] desktop resized to WxH, 1 monitors` at each resize,
       and `onResize` given one part each time, `{x: 0, y: 0}` and the whole
       desktop (read with a logpoint, since the page keeps it to itself).
     - Disconnect and connect again; and a session ended from the far side (the
       proxy killed: `Disconnected: … websocket closed with code 1006`), then
       connected again once it was back. Frames flowed in each new session.
     - The tab hidden behind another for a minute (`visibilityState` `hidden`):
       frames flowed again once it was shown, and nothing was logged at error.
     - `tools/browser_repro.py` exits 0 (`window.toggleConnect()` and `#status`).
     - Connect pressed twice with two sizes, 30 ms apart while the first still read
       `Connecting…`: both attempts reached GNOME Remote Desktop, and the first, freed once its login
       settled, closed 164 ms after it opened, having received 337 KiB, about what a
       whole session receives before GNOME Remote Desktop's redirect; the session came up at
       the second's 1280x800, no page line named the first's size, and frames rose
       from 4 to 127 over the next minute.
     - The wasm-bindgen suites on testhost, `wasm-pack test --headless --firefox
       remo-wasm`: every suite passes, and a scale capped at 1000 again where the
       page's value is read fails `a_scale_past_500_is_read_and_asks_for_500`.
     - Not exercised: `the server kept …`, since GNOME Remote Desktop answers every request a size
       control can make (`settleResize` and its timer are covered by
       `store.test.mjs`); and a configuration refused with `NotSupportedError`,
       which needs a browser that refuses the one the page asks for GNOME Remote Desktop's stream,
       covered by the fake decoders only.
3. **A**, **done** (built and checked against GNOME Remote Desktop on 2026-09-26): a
   per-connection Display choice, "Two monitors in this window", splitting
   the viewport at the centre into two even-width monitors, sent at login. The
   surfaces are drawn on the one canvas at their origins, clipped to their monitor's
   area from the served monitors (a padded surface's visible size includes rows below
   its monitor), and the pointer is mapped over the union. In detail, decided
   2026-09-26 before building it:
   - **The choice.** `TWO_MONITORS`, "Two monitors in this window", after
     `FIT_TO_WINDOW` in `DISPLAY_CHOICES` (`static/store.mjs`), so the card, the
     saved-connections dialog and a connection's stored `display` take it like any
     other; `normaliseDisplay` keeps it and an older build reads it as the default.
     `displayChoiceFor` never names it, as it never names Fit: it is not a size.
   - **The layout** is a pure function of the choice, the viewport and the ratio, in
     `store.mjs`: `null` for every one-monitor choice, and for `TWO_MONITORS` two
     monitors, each `displaySize(FIT_TO_WINDOW, half the viewport, ratio)`, so the
     split takes Fit's rounding, even widths, 640x480 floor and 8192 ceiling rather
     than growing a third copy of them. The left one is the primary at (0, 0) and
     the right one sits against it at (width, 0), both at the scale the page asks
     for at that ratio, which is the percent `connect()`'s `scale` already takes.
     That holds everything GNOME Remote Desktop and MS-RDPBCGR 2.2.1.3.6 need: each side 200..=8192,
     no overlap, the primary at the origin, and a union at most 16,384 x 8,192. The
     left is the primary because it is where a reader starts; GNOME puts its top bar
     and the greeter's dialog there. The page's `desktopFor` gives the union for
     `connect()`'s `width` and `height`, which the wasm ignores once `monitors` is
     given but still checks.
   - **At connect** the page sets `sessionLayout` to that layout, the one
     `connect()` is given, so everything stage 3 keyed on it (`sizeLocked`,
     `followsWindow`, `settleResize`) applies from the login on. A server that
     gives fewer monitors than asked is named in the status line by `settleResize`
     already (`the server gave 1 of 2 monitors`).
   - **Mid-session** nothing changes the layout (decision 2): Size and the density
     switch are off and say why, the Size control shows `TWO_MONITORS`, and a
     window resize asks for nothing, so the canvas keeps its size and scrolls in a
     window too small for it. In a one-monitor session the bar's `TWO_MONITORS`
     option is disabled: going from one monitor to two is a reconnect.
   - **Drawing.** `surfaceClip` also clips a picture to the monitor its origin falls
     in, from onResize's parts; with one monitor whose part is the whole desktop,
     as GNOME Remote Desktop's is, the clip is what it was, and with no part containing the origin
     it falls back to the canvas as today. The pointer needs nothing: the canvas is the union,
     and `canvasCoords` already maps over the canvas.
   - **The overlay** shows frames per surface as well as summed, and how long since
     each surface's last picture, so a monitor that stops on its own shows rather
     than hiding in a sum that still rises. With one surface it reads as before.
   - **Checked against GNOME Remote Desktop** on 2026-09-26, in the loop of `docs/test-server.md`
     ("Two monitors in this window" there lists what it looks at), headless Chrome
     on testhost through a proxy built from that code, at a ratio of 1 and 2: two
     parts to `onResize`, `{0, 0}` and `{W/2, 0}` a half each (700x956 in a
     1400x1000 window, 1400x1912 at 2x), the same after GNOME Remote Desktop's redirect; decoders
     configured for two surfaces, every pixel of both halves painted, the
     greeter's dialog on the left; Size and the density switch off with the reason,
     a window resize asking for nothing, and both outer edges of the canvas
     reachable in a narrower window once the canvas was centred by its margins
     (257.5 px of the primary out of reach before); in a one-monitor session the
     bar's option greyed with `(needs a reconnect)`. The primary's frames rose from
     6 to 81 over a minute with nothing queued. At GNOME Remote Desktop's greeter only the primary
     changes, so this does not show the second stream's acknowledgements: those are
     the fake decoders' to prove, and a desktop session where both monitors change
     is what shows them live. The one-monitor loop of step 2 ran again on the same
     build and passed as before, 70 checks in all.
   - Not in this step: resizing the two monitors with the window over MS-RDPEDISP
     (`RdpSession::request_monitor_layout` exists, but the greeter opens no display
     control, so it would have to be asked again after the redirect), and GNOME Remote Desktop's
     screen-share `extend` mode, which reads a union and closes the connection over
     8192 (`todo.md`).
   - **Built**, in three tracks merged one at a time, as written above. What the
     text above left open was decided while building:
     - `displayLayout(choice, viewport, ratio, scale)` (`static/store.mjs`) takes
       the ratio and the percent both, rather than working one out from the other,
       since a percent turned back into a ratio in floating point could move where
       Fit rounds down. The percent goes to each monitor unchecked; the wasm refuses
       one that is not a whole number and names `monitors[i].scale`.
     - A window the page cannot measure gives each half Fit's default, 1280 x 800,
       so a union of 2560 x 800: the literal reading of "Fit of half the viewport".
       The union is the one choice that can be wider than 8192, up to 16,384, which
       `connect()`'s 16-bit `width` still holds.
     - `surfaceClip` (`static/input.mjs`) takes a part to hold the points from its
       origin up to, not including, its far edges, so a picture at the right
       monitor's origin is the right monitor's; were two parts to overlap, which no
       layout the page asks for does, the first listed wins. A picture's origin is
       where core places it: a mapped surface's output origin (MS-RDPEGFX
       2.2.2.15), or for an unmapped one where the latest SurfaceToSurface (2.2.2.5)
       showed it. That it and the parts (from the union's corner) share one space
       when a monitor sits left of or above the primary is not verified; in this
       layout the primary is at (0, 0) and the two coincide. The rule takes one
       surface per monitor, which is what GNOME Remote Desktop sends: a surface a server mapped
       across two monitors would be cut at the first, where the old clip drew all
       of it. The padding it removes is rows below the monitor and, on GNOME Remote Desktop's NVENC
       path (`grd-hwaccel-nvidia.c`, width rounded up to 16), columns past it.
     - `surfaceDecoders.counts()` adds a row per surface of the current desktop, by
       id, from its first chunk (0 frames and no picture while it waits for a
       keyframe). A decoder error keeps its surface's row, and the next decoder adds
       to it, so a surface stuck after a refused configuration shows how long it has
       been stuck rather than vanishing; `dropAll` (a resize, a redirect) and
       `close` end every row, while the sums keep what the dropped decoders drew.
       The age runs from when a picture was drawn, not decoded, so it matches the
       frames the row counts.
     - The overlay (`debugGroups`) adds two rows a surface only when there are two or
       more: `surface N` (`F, D dropped`) and `surface N last picture` (`Xs ago` in
       whole seconds, `none yet` before the first). None warns, since at GNOME Remote Desktop's
       greeter an old picture on the second monitor is normal.
     - The page (`static/index.html`): `desktopFor` measures the stage once for the
       union and the layout. In a one-monitor session the bar's option is disabled
       and reads `Two monitors in this window (needs a reconnect)`, with where to
       choose it in its title: the text carries the reason because an open select
       is a native menu on macOS, which shows no title. In a two-monitor session the
       option reads as the plain choice, since the whole control is off and shows
       it. That rule is `twoMonitorsOption` in `store.mjs`, moved out of the page
       after review, when the option set to always enabled failed no test; and
       `wiringGuard` in `input.test.mjs` reads the page and fails unless each
       piece of the wiring it lists is there, after the review reverted five of
       them at once and `make test_js` still passed, and a check of the first
       guard found three more it let through. Every option's value is set to its choice, so relabelling one changes
       nothing it stands for, and the Size control's change handler returns on a
       choice with a layout, a backstop for the disabled option. The bar's select
       is `width: auto`, so in a one-monitor session that label is now its widest
       option and the control is wider than before.
     - Found by review and measured before it was fixed: `#canvasWrapper` centred
       the canvas with `justify-content: center`, and a centred canvas wider than
       the window overflows past its start edge as well, where Chrome scrolls to
       nothing (CSS Box Alignment 3 asks a scroll container to keep it reachable;
       Chrome, measured, did not).
       A two-monitor session gives that as soon as the window narrows, or at
       connect in a window under 1280 CSS px at a ratio of 1, where each half is
       raised to Fit's 640 floor (a fixed choice bigger than the window had it
       already). In headless Chrome, two monitors of 700 CSS px in an 885 px window
       scrolled fully left left 257.5 px of the primary's left edge out of reach.
       The canvas is centred by its auto margins now (CSS Flexbox 1, 8.1), which
       take only space there is: 0 out of reach, and a canvas that fits sits where
       it did (x = 60 for 1280 px in 1400, before and after). `wiringGuard`
       checks the page's style for both.
     - `tools/browser_repro.py --display` picks a choice by its text: its
       `--width`/`--height` default is itself a choice, 1280 x 800, and replaced
       any other set before Connect.
4. **Spike 2, C's risk: do two fullscreen windows hold together?** A scratch page on
   `http://localhost`, a fresh Chrome profile (so the permission prompt really shows),
   real clicks, the laptop and the external display. Record: whether the tab stays fullscreen once
   the popup goes fullscreen, and a minute later; which window gets the keys after a
   click in each; whether the first click on the unfocused popup reaches the page;
   what Cmd+Tab away and back restores; a drag from one window into the other; and
   the tab hidden behind the popup for over five minutes (timer throttling, and
   WebCodecs' background reclamation of the tab's own decoder). If the windows do not
   hold together, C becomes Citrix's model: the popup opens sized to its screen and
   the user makes it fullscreen with the browser's own control. If focus or throttling
   also misbehave, C is shelved and A is the browser's multi-monitor. **Run on
   2026-09-27** ("Spike 2" below): the windows held together, and focus misbehaved on
   macOS, a case the rule does not name; step 8, run again alone, found the tab hidden
   for six minutes throttles its own timers and frames but nothing C needs on the
   popup. C is not decided yet.
5. **C, "Use all screens"**, **done** (checked at the desk in Chrome
   on macOS on 2026-09-28; not in Edge, which the desk does not have): the session's tab goes
   fullscreen on its own screen, and a
   companion window goes fullscreen on the other screen. The tab builds the companion
   from `about:blank`. The tab runs the session and decodes. The companion shows its
   monitor and forwards input. Chrome and Edge only.

   The maintainer chose to build it on 2026-09-27, after spike 2. That is the first of
   spike 2's three readings: the two macOS focus costs are explained to the user, not
   fixed. The detail below was drafted on 2026-09-27, before building, the way step 3
   was. It was revised the same day after a risk review and a build review. The choices
   it left open were settled by the maintainer the same day, each as the default this
   text assumes ("Open questions", below).
   - **Already measured: where a fullscreen window's viewport sits on its screen.**
     Spike 2's snapshots (`snap` in the harness) record `screenX`, `screenY`,
     `outerWidth` and `outerHeight` next to the inner size. The two reports hold 88
     snapshots of a window in fullscreen, and every one agrees:
     - the tab's 49 read (0, 39), 1800x1130, with the outer size equal to the inner
       size; 20 of them were taken while the tab was hidden;
     - the companion's 39 read (1800, 0), 3840x1600.

     The pointer events' `screenX - clientX` and `screenY - clientY` gave the same
     corners. Before a window settles the values are wrong. At the open, the companion
     read (0, 384) with an inner size of 0x0. At +100 ms it read (0, 1169), 0x0. So
     C reads `screenX`/`screenY` only in a settled window, and `Desk` checks what it is given (see the layout).
   - **Two checks come first.** Both are done at the desk, because parts of this item
     depend on them.
     - **Keyboard Lock on macOS.** Spike 2's harness has no Keyboard Lock code. It gets
       some first, in that scratch harness, not in this repository:
       - a "lock Esc" control in each window, used once that window is fullscreen. It
         calls `navigator.keyboard.lock(['Escape'])` and logs how the promise settles;
       - a log line of what `navigator.permissions.query({ name: 'keyboard-lock' })`
         resolves to, or that it throws;
       - every Escape `keydown` and `keyup` with its time, and every
         `fullscreenchange`.

       The maintainer notes whether a bubble or prompt appeared. The check passes if:
       - no prompt appeared;
       - a short Esc gives a `keydown` and a `keyup` while both windows stay
         fullscreen;
       - an Esc held for about 2 s ends that window's fullscreen and leaves the other
         window fullscreen (WICG Keyboard Lock 4.1 and 4.2).

       A prompt fails the check. Chromium can route `lock()` through a permission
       prompt (`kKeyboardLockPrompt`, off by default, `keyboard_lock_controller.cc`),
       and a prompt shown during fullscreen drops fullscreen across the opener chain.
       - If the check passes, C locks Esc in both views, under the condition the log
         shows gives no prompt.
       - If it fails, Esc is left to the browser. Every Esc then ends fullscreen, and a
         C session never sends the remote an Esc.
       - **Passed on 2026-09-27** (a scratch page beside spike 2's harness, Chrome 153,
         the laptop and the external display, no DevTools). `keyboard.lock(['Escape'])` resolved in
         both windows, in 0 and 2 ms, once each was fullscreen; `permissions.query({
         name: 'keyboard-lock' })` read `granted` at load and before and after each
         lock; no permission request appeared, only Chrome's notice about holding Esc;
         and neither window left fullscreen at the lock. Two short Escs in the tab (44
         and 73 ms) each reached the page as a `keydown` and a `keyup` with both windows
         still fullscreen 500 ms later. A held Esc ended that window's fullscreen 1.55 s
         (the companion) and 1.54 s (the tab) into the hold, and left the other window
         fullscreen; the held Esc's `keyup` never reached the page, which the release
         on a view's fullscreen exit (Input, below) covers. Not tried: a short Esc in
         the companion. So C locks Esc in both views.
     - **A monitor left of the primary, checked with the desktop client of the time.**
       C makes the tab's screen the primary wherever that screen is. With the tab on the external display, the
       laptop's monitor therefore lands at a negative left.

       Nobody has checked against a server that picture origins and the parts share
       one space in that layout. The parts are measured from the union's corner. That
       client had checked a monitor above the primary: the external display at (3600, -78),
       honoured by GNOME Remote Desktop on 2026-09-24. Step 3 had the primary at (0, 0).

       The browser relies on this rule in the same way that client did, since
       `view_at` below is core's `window_at` over `served_parts`.

       The check needed no code, and ran in that client:
       1. The external display was made the main display in macOS's Displays settings, which made it
          SDL's display 0, and so that client's primary.
       2. That client ran with `--multimon` against GNOME Remote Desktop with a user logged in.

       It was to pass if all of these held:
       - the logged layout has the laptop at a negative left;
       - each display shows its own monitor, with GNOME's top bar on the external display;
       - the pointer sits under the real one on both displays;
       - a window dragged across in either direction does not jump.

       Had it failed:
       - C would have refused any layout with a monitor at a negative left, saying
         `Use all screens: press Connect from the left-hand screen`.
       - That client's defect would have gone in `todo.md`.

       **Passed on 2026-09-27.** With the external display as macOS's main display, that client made
       it the primary, `3840x1600` at (0, 0), and put the laptop at
       (-3600, 39), `3600x2260` at 200%: a union of 7440 x 2299. GNOME Remote Desktop honoured it
       through both of its redirections (to the greeter, and to the user's session at
       login). The maintainer saw each display show its own monitor with GNOME's top
       bar on the external display, the pointer under the real one on both, and windows dragged
       across in both directions without a jump. So C does not refuse a monitor left
       of the primary. One thing seen and not explained: at the greeter, before
       logging in, some mouse presses did not register; after login everything
       worked. That run logged at `info`, so it holds nothing about input
       (`todo.md`).
   - **The choice.** `ALL_SCREENS`, "Use all screens", goes after `TWO_MONITORS` in
     `DISPLAY_CHOICES` (`static/store.mjs`).
     - It is stored in a connection's `display`, like any other choice. There is no new
       stored key, so `CONNECTION_KEYS` and the no-password property stay as they are.
       `normaliseDisplay` keeps it. An older build reads it as the default.
       `displayChoiceFor` never names it.
     - It goes after `TWO_MONITORS` because `store.test.mjs` pins `TWO_MONITORS`
       directly after Fit.
     - `ALL_SCREENS` breaks one existing test. `store.test.mjs`'s "every fixed choice
       parses to the pair it names" loops over `DISPLAY_CHOICES` and skips only Fit
       and `TWO_MONITORS`. The test is changed on purpose, in the same commit that adds
       `ALL_SCREENS`: `FIXED_CHOICES` is exported, and the test loops over it.
     - The screen that holds the tab is the primary (the default above). To make the
       other screen primary, the user moves the browser window there before pressing
       Connect.
     - It needs exactly two screens, and with three or more it is not offered (below).
       Choosing which screen is "the other" would take geometry the page does not get
       from core, and the decisions' default is two monitors.
   - **When it is offered.** (Revised 2026-10-29,
     `docs/design/2026-10-29-screens-choices.md`: the option is hidden, not shown off,
     where the browser has no API, in a frame, under a disallowing policy and with one
     screen, unless a saved connection has it chosen; in a session it shows only as the
     session's own choice.) The page checks without prompting. It checks when the card
     is filled, again on `screen`'s `change` event, and again on the permission status's
     `change` event. The reason goes in the option's own text, as it does for
     `twoMonitorsOption`, because an open select on macOS is a native menu that shows
     no title. The checks are `allScreensUnavailable(env)` in `store.mjs`, a pure
     function of what the page read, and its tests are written first.
     - `window.getScreenDetails` must exist. Firefox and Safari have no implementation
       ("What a second monitor can be from a tab"). There the option is disabled and
       reads `Use all screens (not in this browser)`, and A remains their
       multi-monitor. Phones and tablets get the same.
     - `window.top === window`. Keyboard Lock needs a top-level context, and a frame
       would need `allow="window-management; fullscreen"`. The label is
       `(not inside a frame)`.
     - `document.fullscreenEnabled` must be true (Fullscreen LS: it is false when the
       policy disallows `fullscreen`). Where `document.featurePolicy` exists, it must
       also allow `window-management`. The label is `(not allowed on this page)`.
       `screen.isExtended` also reads false when that policy disallows
       `window-management` (Window Management 3.1.1). This check is what tells a
       policy apart from a single screen.
     - `screen.isExtended` must be true. The label is `(needs a second screen)`.
     - The `window-management` permission must not be `denied`. The label is
       `(blocked in this site's settings)`. The reset is under the site-information
       icon to the left of the address bar (spike 2's `permissionAdvice`).
     - Once the permission is granted, `ScreenDetails.screens` must hold exactly two
       screens. The label is `(more than two screens)`.
     - The tab's zoom is checked at Connect (below), where the screens are known.
     - A connection saved with C may be opened when C is not available, for example
       with the external display unplugged. It keeps the choice. Connect refuses, puts the reason in
       `#status` and opens nothing. This is decided, and not an open question: falling
       back to another Display would give a session of a kind the connection did not
       ask for.
   - **The flow**, from Connect to a running session. The counts are for macOS as spike
     2 measured them, with no DevTools attached. DevTools is what lets the first click
     through (`acceptsFirstMouse:`, `render_widget_host_view_cocoa.mm`). Every refusal
     C writes to `#status` starts with `Use all screens: `, a fixed prefix that
     `tools/browser_repro.py` matches.
     1. **Connect, the first time on this origin.**
        - Connect calls `getScreenDetails()`. Chrome prompts only for a call made with
          transient activation, and the call does not consume it.
        - `#status` reads `Use all screens: allow window management in the browser's
          prompt`.
        - Allow is a click in the browser's own UI and gives the page no activation. In
          spike 2 the call resolved 2.6 s after the click.
        - `#status` then names the two screens found and asks the user to press Connect
          again.
        - The flow stops at this point for two reasons:
          - Allow can come after Connect's activation has lapsed.
          - A prompt shown during fullscreen drops fullscreen for the whole opener
            chain (`permission_request_manager.cc`).
        - Chrome keeps the grant: the second run resolved in 1 ms with no prompt. Once
          the permission is `granted`, the page gets its `ScreenDetails` quietly when it
          loads and keeps that object live.
     2. **Connect.**
        - First, before anything goes fullscreen, the page checks:
          - the host and the secure origin, as it does today;
          - that there are exactly two screens;
          - that the tab is not already fullscreen. Blink then never asks the browser,
            so there is no companion allowance;
          - that the tab's zoom is 100%, meaning its `devicePixelRatio` equals its
            screen's (see the layout).
        - Then, in the same click:
          - `await document.documentElement.requestFullscreen({ screen:
            details.currentScreen })`. It resolved in 22 and 29 ms in the two runs.
          - Straight after that, `window.open('', <a name new for each attempt>,
            'popup,left=…,top=…,width=…,height=…')`, from `companionFeatures(screen)`:
            - The rectangle is half the other screen's usable area, centred, and no
              value in it is ever 0. Chrome reads a 0 as unspecified and places the
              window on the opener's display, which drops the tab's fullscreen
              (`web_contents_impl.cc`).
            - It is never opened with `noopener`.
            - It is exactly one call. The allowance covers one `NEW_POPUP` within 5 s
              of the browser's grant (`render_frame_host_impl.cc`).
            - The name is new for each attempt, so an old companion is never reused.
          - The tab shows the session screen: the bar, and the stage with the tab's
            view in it, filling it. The card is hidden, as in a session. The view has to
            be laid out before anything measures it. A hidden stage measures 0x0,
            because `[hidden]` is `display: none`, and today `showSession` runs only
            from `live`.
          - The runtime guards go on both windows (see "Never called in either
            window").
        - The bar's status line then reads:
          - on macOS: `click the window on <label>: once to bring it forward, then again
            to make it fullscreen`;
          - elsewhere: `click the window on <label> to make it fullscreen`.

          `<label>` is the screen's `label`. Until login, Disconnect reads `Cancel`.
     3. **The companion appears.** It appeared 559 and 568 ms after the open in the two
        runs.
        - It does not take the focus. Chrome shows it inactive, and waits for the tab's
          fullscreen transition to end before creating it.
        - The tab builds its DOM at once. The `about:blank` document is the same
          document the window keeps; spike 2 checked this at +1 s in both runs.
        - Every element is styled with CSSOM property setters, not a `<style>` element
          (see Deployment).
        - Its document cancels `dragover` and `drop`. A link or file dropped on it would
          otherwise navigate it, and it would keep `window.opener`.
        - It is one full-window button: `click to show <who> on this screen`. On macOS
          the button adds `the first click only brings this window forward`.
        - Its position is read only after its first `resize` or `currentscreenchange`,
          never at the open (see "Already measured").
     4. **The first click on the companion (macOS)** only makes it the key window. The
        page sees nothing but the companion's `focus` event, as measured in both runs.
        The button then reads `click again to make this window fullscreen`.
     5. **The second click.**
        - Its `pointerdown` calls `requestFullscreen({ screen })` on the companion's
          own `documentElement`. So does a `keydown` that is not a modifier and arrives
          with `document.hasFocus()` true (a key other than Esc activates, HTML 6.4).
          Spike 2 saw modifier keydowns reach the companion while no page had the
          focus, and those must not start anything.
        - The screen comes from the companion's own `ScreenDetails`, which it got
          quietly once the permission was granted.
        - Chrome checks activation on the frame of the element's own document, so the
          tab's function, running for that click, is allowed to do this.
        - The companion was fullscreen 7 to 100 ms after the click.
        - If its `requestFullscreen` rejects, nothing ends. The button stays and reads
          `click again to make this window fullscreen`.
        - Both windows then read `connecting…`.
     6. **Settle and measure.**
        - `fullscreenchange` fires before the final size:
          - the tab read 1200x1086 at the event, and 1800x1130 3 ms later;
          - the companion read three sizes within 62 ms.
        - So the page waits until neither window has had a `resize` for 300 ms, and at
          most 2 s. That was the `settle` of the desktop client of the time.
        - It then reads each window's `screenX`, `screenY` and its view's
          `getBoundingClientRect()`, builds the `Desk` (the layout, below), and runs the
          existing `attempts.attempt(connect, …)` with `monitors: desk.monitors()`.
     7. **Live.**
        - The session bar and the tab's monitor are on the tab's screen, and the
          companion's monitor is on the other screen.
        - The companion has the keys, because it was clicked last.
        - In C, `live()` focuses nothing. The companion's canvas already has the focus
          from its own click. What `element.focus()` on the tab's view does while the
          companion is key was not measured.

     From Connect that is three clicks on macOS, and the page never sees one of them.
     On first use it is five, counting Allow and the second Connect.

     On Windows it would be two. Chrome's source delivers the first click on an inactive
     window there (`hwnd_message_handler.cc`: `OnMouseActivate` returns
     `MA_ACTIVATE`). This was not measured.
   - **Failures before the session is live.** Every failure does three things:
     - it closes the companion, if it is open;
     - it takes the tab out of fullscreen, if it is fullscreen;
     - it brings the card back with the reason in `#status`.

     None leaves a window behind. The failures:
     - The prompt is dismissed or denied. `NotAllowedError` gives `Use all screens:
       window management was not allowed`, plus the site-settings reset.
     - The tab's `requestFullscreen` rejects, because of a policy or because Connect
       came with no activation. The second case is how `tools/browser_repro.py` presses
       Connect, through `toggleConnect()`. The page says `Use all screens: the browser
       refused fullscreen: <name>` and opens nothing.
     - `window.open` returns `null`. The cause is no allowance, or a CSP `sandbox`
       without `allow-popups`. The page says `Use all screens: the browser blocked the
       second window`.
     - The companion lands on the tab's screen, judged by its own `currentScreen`. On
       Wayland the compositor places windows itself (w3c/window-management#68), and any
       window manager may move one. The page says `Use all screens: the browser put the
       second window on this screen, so windows cannot be placed here`.
     - Either window leaves fullscreen before login, through Esc or anything else that
       drops it. The flow stops, so in this phase Esc means stop.
     - The companion closes, which the page sees as its `pagehide`. That came 1 ms after
       a Cmd+W in spike 2, while `popup.closed` trailed by 404 ms. The flow stops.
     - The screens change (`screenschange`), or the companion's zoom is not 100%. The
       flow stops.
     - `Desk` refuses the measured layout (the layout, below). The page shows `Desk`'s
       message.
     - The login fails. The page shows `Connection failed: …` as today, after the
       windows are closed. The card is hidden during C's connect, so `failed` brings it
       back in C.
     - The session ends before `connect()` settles: the flow cancels the attempt, so a
       late controller is freed, and the card says `Connection failed: <reason>`
       (decided in wave 3a, after its review found the page wedged by that race).
     - The user gives up, by pressing Cancel, pressing Esc in either window, or closing
       the companion.
       - A second Connect in this phase (only `toggleConnect()` can reach it, since the
         card is hidden) cancels the flow rather than starting a new one. The tab is
         already fullscreen, so Chrome would give no allowance for a second companion.
       - There is no timeout. It would take the tab out of fullscreen while someone is
         still reading the instruction.

     A companion `requestFullscreen` that rejects is not a failure (step 5).
   - **The layout** is core's `remote_monitors`, reached through a new wasm class,
     `Desk` (below). It is not a branch of `displayLayout` or `displaySize`, which would
     copy it.
     - One `LocalDisplay` per window:
       - `bounds` is the screen's `left, top, width, height` from `ScreenDetails`, in
         CSS px.
       - `window` is the **view**: where the canvas showing that monitor sits on the
         screen. It is `(screenX + rect.left, screenY + rect.top, rect.width,
         rect.height)`, read in the settled window. In the tab, `rect` is the stage's
         (`#canvasWrapper`). In the companion it is the whole window.
       - `ratio` is `PixelRatio::from_f64` of that window's `devicePixelRatio`.
     - `primary` is 0, the tab. `high_dpi` is Match display density. The result then
       goes through `MonitorLayout::new`.
     - `Desk` refuses what a wrong measurement looks like, and its message names the key
       at fault:
       - a value that is not a whole number, as `connect()` does for
         `monitors[i].scale`;
       - a view or screen with a side under 200 CSS px. A view that was never laid out
         measures 0x0, which `remote_monitors` would otherwise turn into a 200x200
         monitor, without a word, by its clamp to 200..=8192;
       - a view that does not lie inside its own screen's rectangle;
       - two views that overlap. On Wayland `screenX`/`screenY` are 0, and a
         companion fullscreen on the external display would read as sitting on the laptop.

       The page does not guess a corner another way; it refuses.
     - `sessionLayout = desk.monitors()`, exactly as `connect()` is given it. So
       `sizeLocked`, `settleResize` and `partsAsAsked` apply unchanged, and
       `partsAsAsked` already moves the layout to its union's corner.
     - `connect()`'s `width` and `height` are the union, and `scale` is the primary's
       percent.
     - Numbers for the two-display setup, with the bar kept (open question 3):
       - The tab's view is (0, 83, 1800, 1086) at ratio 2, and the external display's is (1800, 0,
         3840, 1600) at ratio 1.
       - That gives `(0, 0, 3600, 2172)`, primary, at 200%, and `(3600, -166, 3840,
         1600)` with no scale. The union is 7440 x 2338.
       - Without the bar it is core's own fixture, `(0, 0, 3600, 2260)` and `(3600,
         -78, 3840, 1600)`, which GNOME Remote Desktop honoured on 2026-09-24.
       - With density off it is `(0, 0, 1800, 1086)` and `(1800, -83, 3840, 1600)`, a
         union of 5640 x 1600, with no scales.
     - Mixed densities: each monitor is its screen at its own ratio.
       - The external display's monitor sits 166 laptop pixels above the primary's top. Its screen's
         top is 83 points above the view's, counted in the placed display's pixels.
       - That puts a monitor above the primary, a case step 3 never asked for.
       - The page relies on the rule the desktop client of the time relied on: picture
         origins and parts share one space. GNOME Remote Desktop has been checked with a monitor above the primary
         (the two-display setup, 2026-09-24 and 25). A monitor left of the primary is the second
         check above.
     - Page zoom. A window's `devicePixelRatio` includes page zoom (CSSOM View), while
       `ScreenDetailed` values and screen coordinates do not (Chromium,
       `screen_detailed.cc`). A zoomed window would therefore mix units, so C requires
       both windows at 100%, checked as a window's ratio equal to its screen's.
       Otherwise the page says `Use all screens: set the page zoom to 100% (Cmd+0 on
       macOS, Ctrl+0 elsewhere; if that does not give 100%, Settings → Appearance →
       Page zoom)`. Cmd+0 resets to the default zoom, not to 100% (`page_zoom.cc`). The
       `about:blank` companion opens at the default zoom too.
   - **The session bar** stays (open question 3).
     - The tab makes `documentElement` fullscreen, as spike 2 did. Disconnect, Mute and
       the status line stay on the tab's screen. The status line carries the windows
       phase's instructions and C's own messages.
     - The tab's monitor is the stage under the bar: 1800 x 1086 CSS px, which is 88
       device rows shorter than the window.
     - The view is measured from the stage, so C does not use `stageViewport`'s literal
       44.
     - With two monitors in `sessionLayout`, Size and the density switch are off and say
       why, with no new code, and Size shows `Use all screens`.
     - In one-monitor and A sessions, `allScreensOption(sessionLayout, unavailable)`
       disables the bar's option. It is a sibling of `twoMonitorsOption`, which stays.
       Its label gives the availability reason, or `(needs a reconnect)`.
     - The Size control's change handler returns on `ALL_SCREENS` before calling
       `desktopFor`.
     - The density switch's handler calls `desktopFor(sizeChoice)` unconditionally.
       The switch is off in a C session (`sizeLocked`), and `requestDesktopSize`'s
       `sizeLocked` backstop makes any call harmless anyway. `desktopFor(ALL_SCREENS)`
       touches no screen and no fullscreen: it gives `displaySize`'s fallback, 1280 x
       800, and no layout.
     - The companion has no bar.
     - Titles: the tab becomes `<who> — remo` and the companion `<who> on <label> —
       remo`, so Chrome's window list in the Dock tells them apart. Both are
       `remo — web client` today. The tab's title is restored at the end.
   - **Drawing.**
     - **Views.** One `buildView(document, container)` makes a view in either window.
       - A view is a focusable canvas plus an overlay for the page's notes. The canvas's
         backing store is the monitor's part, in desktop pixels. Until the settle it
         fills its container. After the settle its CSS size is fixed to the measured
         view, so a window that leaves fullscreen scrolls rather than rescales.
       - `buildView` attaches what `#rdp-canvas` has today and a view would otherwise
         lack: `focus` sets `syncPending`, and `contextmenu` is prevented, so a right
         click does not open Chrome's menu.
       - In the tab, the view goes in `#canvasWrapper` beside `#rdp-canvas`, which C
         hides and sets to 0 x 0. A union-sized backing store would take about 70 MB for
         nothing.
       - Outside C, `#rdp-canvas` is the whole desktop, as before, which
         `tools/browser_repro.py` reads.
       - In the companion, the companion's own document makes every element, so its own
         frame's activation counts. Styles are set through CSSOM.
       - There is no new static file, so the four-edit rule does not apply.
     - **Which view draws a picture.** It is `desk.view_at(x, y)` of the picture's
       origin: core's `window_at` over the served parts, which come in the requested
       monitors' order, the same order as the views.
       - The view draws the picture at `(x - part.x, y - part.y)`, clipped by
         `surfaceClip(local, view.canvas.width, view.canvas.height, null)`. That clips
         to the surface's visible size and to the view. The laptop's surface, 2172
         rows coded as 2176, therefore paints no row past its monitor.
       - With no parts yet, or no view at that origin, the picture is closed undrawn.
         Its chunk was already reported at decode.
     - **Each surface's presenter runs on the animation frames of the window that shows
       it.**
       - `framePresenter` calls `schedule(present, picture)`, one argument more than
         today. The one-window `(fn) => requestAnimationFrame(fn)` ignores it. In C,
         `windowSchedule` picks the view's window.
       - The measurement behind it: with the tab hidden for 383 s, the tab's animation
         frames stopped for the whole time. The companion's kept 144 Hz (1,439 to
         1,441 per 10 s) and drew all 300 pictures per 10 s that the tab's decoder
         made.
       - Nothing goes on the companion's frames except its own monitor's pictures. The
         companion was hidden twice (for 2.3 s and 4.7 s), and it can be closed.
       - A callback queued on a window that goes away never runs. `framePresenter`
         would then never draw that surface again, because `scheduled` stays true. So
         `windowSchedule` keeps each window's pending callbacks, and at that window's
         `pagehide` hands them to the tab's `requestAnimationFrame`. `present` then
         runs, draws nothing and closes the frame. The failing test for this is written
         first.
     - **Acknowledgements need nothing new.**
       - A chunk is reported in its decoder's output callback, not when it is drawn.
       - Decoder output, WebSocket data and posted messages are not throttled in a
         hidden page (Chromium `decoder_template.cc`, `websocket_channel_impl.cc`).
       - Measured: 11,957 chunks decoded in the tab's realm with the tab hidden, with
         no error and no reclamation under `prefer-software`.
       - The decoders stay in the tab. A decoder made in the companion's realm would die
         with it, silently.
     - **The ledger sweep.**
       - The tab's 500 ms `setInterval` stays exactly as it is, in every session.
       - C adds a second clock on the companion:
         `popup.setInterval(() => video.sweep(performance.now()), 500)`.
         - It is called as a method on `popup`, because a detached `setInterval` throws
           `Illegal invocation`.
         - It uses the tab's `performance.now()`, because the ledgers' times are the
           tab's and each window has its own time origin.
       - A popup timer was chosen over a worker for three reasons:
         - it was measured for exactly this: 99 to 100 runs per 10 s through the 383 s
           the tab was hidden;
         - the sweep reports each entry once, so a second clock costs nothing;
         - when the companion goes, its clock goes with it, and what remains is what a
           one-monitor tab has.
       - A worker also kept its rate: 625 per 10 s, with its messages reaching the
         hidden tab 30 times a second and a largest gap of 48 ms. It would outlive the
         companion. Against that, it would be a Blob-URL script subject to a gateway's
         `worker-src`, a new moving part that helps only when neither window is on
         screen.
     - **Bitmaps.**
       - In C, `onBitmap(x, y, image)` puts the image into every view that has a part,
         at `(x - part.x, y - part.y)`, and makes no wasm call until those calls have
         returned. The `ImageData` is a view of wasm memory (WASM-04, `deliver.rs`).
       - A canvas keeps only the pixels that land in it (HTML, the `putImageData`
         steps). So a rectangle across the border is split, and one that misses a view
         costs nothing there. The page needs no rule of its own for which views a
         rectangle meets.
       - After those calls, the overlay's bitmap count for `desk.view_at(x, y)`'s view
         goes up by one.
       - Web IDL allows a tab-realm `ImageData` in the companion's canvas, because it
         checks the interface, not the realm. Spike 2 did the same with `VideoFrame`s
         but not with `ImageData`, so a bitmap on the external display is a desk check.
     - **Pointer images are sized per view by core.**
       - In C, `onPointerUpdate` first copies the pixels with `image.data.slice()`,
         before any wasm call. Handing the `ImageData` itself to the wasm would allocate
         on the wasm side before copying (`passArray8ToWasm0`). That allocation can grow
         memory and detach the view. It then calls `desk.pointer_update(index, hotX,
         hotY, width, height, pixels)`, which keeps the image as sent, in one
         `PointerCache` per view.
       - `desk.cursor(view, index)` gives that view's cursor through `show`,
         `ratio_for` and `window_cursor`. It returns `{ key, width, height, hotX, hotY,
         rgba }`, with `rgba` a copy that JavaScript owns. The page turns it into the
         view's CSS `cursor` with the same PNG step as `cursorCss`, split out of that
         function without changing what `cursorCss` returns.
         - The ratio is the one the view's monitor was asked at: the screen's with
           density on, and 1 with it off.
         - The ratios of both views are considered together.
       - So GNOME Remote Desktop's 64x64 image at 200% is 32 CSS px on both screens. An image drawn for
         the other monitor is not shrunk twice (the terminal case,
         `2026-09-23-multi-monitor.md`).
       - There is one cache per view, because one cache alternating between two ratios
         would remake the cursor at every switch.
       - `pointer_window` is not needed, since each view has its own CSS cursor.
       - In C, `onPointerHide` sets `cursor: none` on every view's canvas. The next
         update or cached pointer restores each one.
       - `cursorFit` and the page's `pointerCache` stay for one monitor and A.
       - Not measured: whether macOS shows a view's CSS cursor while its window is not
         the key window. The desktop client of the time met the system arrow there,
         through SDL.
   - **Input.**
     - **One record for both views.**
       - The tab's script attaches each view's pointer, wheel and key listeners. They
         feed one record shared by the two views: `inputRecord` in `input.mjs`. Its
         entries (keys by `keyId`, and buttons) carry the view that pressed them.
       - It is separate from the one-window record, so the tab's window-level `mouseup`
         handler can never release a C button a second time.
       - C's `pointerdown` calls `preventDefault()`, so the compatibility `mousedown`,
         and the `mousemove` and `mouseup` of that press, do not follow, though
         `mouseover`, `mouseout`, `mouseenter` and `mouseleave` still do (Pointer Events
         3, 11). It focuses its canvas with `element.focus()`.
     - **Pointer events with `setPointerCapture`**, as spike 2 measured them. Every move
       and release of a drag went to the window it was pressed in, past its edge, about
       every 8 to 9 ms, all in one screen space. The page's capture-less mouse events
       were never measured across two windows, and the one-window path keeps them.
     - **Mapping.** A position is `desk.pointer(view, e.clientX - rect.left, e.clientY
       - rect.top)`, which returns `{ view, x, y }` in desktop pixels, or `undefined`.
       - Core moves a position past the view's edge to the view it is over
         (`retarget_pointer`), scales it onto that view's part (`Viewport`), clamps it,
         and adds the origin.
       - A view that is gone (closed, or out of fullscreen) is not a target. Its
         geometry is emptied (`desk.view_gone`), so a drag that leaves the live view
         clamps at that view's edge instead of landing on a monitor nobody can see.
       - The whole mapping is in core, once. `canvasCoords` stays for one monitor and A.
     - **Button ownership.**
       - A button belongs to the view whose `pointerdown` pressed it, and its release
         goes out from that view.
       - A move from another view while a button is held is dropped. That is the move
         that leaked into the companion at 664.9 s, 10 px behind the drag.
       - A move's `buttons` never makes a press. Chromium fills `buttons` from the live
         button state at a `mouseenter`.
     - **The swallowed click.** On macOS the first click on the view that is not key
       reaches the page only as a `focus`, with no position (measured). The page does
       nothing with it. The remote pointer stays where the last event left it, often at
       the border, until that window's next event. A page cannot fix this. The desktop
       client makes the window under the pointer key through AppKit, and a page could
       only do that with `focus()`.
     - **Keys.**
       - In the tab, the key listeners are on the view's canvas, as today, so the bar's
         controls keep their keys.
       - In the companion they are on its document. Nothing else there takes keys: in
         spike 2 one letter landed on the fullscreen button. C removes the button once
         the companion is fullscreen, and focuses the canvas with `element.focus()`.
       - A `keydown` that arrives in a document without `hasFocus()` is dropped. That
         was 4 of 1,076 in spike 2, all modifiers after a Cmd+Tab back, and their
         releases never came. A `keyup` for a held key always goes out.
       - When Command comes up, `inputRecord` releases the non-modifier keys that view
         pressed, then Command. macOS sends no keyup for a key pressed while Command is
         held, and the one-window page has this rule already (`index.html`, the canvas
         `keyup`). Without it, Cmd+C would leave C held on the server. The test comes
         first: Meta down, KeyC down, Meta up gives `key_down(Meta)`, `key_down(C)`,
         `key_up(C)`, `key_up(Meta)`. Since the release review of 2026-11-06 (R2-02 in
         `docs/audit/2026-11-06-release-review/`) a key whose keydown says Command is
         down (`metaKey`) goes whole at its press, one `key_tap`, so this release
         sends nothing of it: held until Command came up, the remote desktop repeated
         it. With the event's `metaKey`, as a Mac sends it, the run gives
         `key_down(Meta)`, `key_tap(C)`, `key_up(Meta)`.
       - Cmd+W is the browser's in both views: its keydown (`metaKey` with the
         layout's letter W, as Chrome matches it, since 2026-10-01; by the physical
         `KeyW` before, which on AZERTY is Z; a layout whose letter is not Latin keeps
         the physical key) is neither cancelled nor sent, and a Command held back in that view is
         forgotten, or its release would be a Super tap. Chromium reserves no shortcut
         from a fullscreen page but fullscreen and exit
         (`BrowserCommandController::IsReservedCommandOrKey`, Chromium main, read
         2026-09-27; on macOS while the toolbar is hidden), so a cancelled Cmd+W would close nothing
         and reach GNOME as Super+W. Every other Command chord stays cancelled and goes
         to the remote, Cmd+T and Cmd+N among them, which the browser would otherwise
         take to open a tab or a window. That Chrome closes the window it is pressed in
         is pass B's to confirm.
     - **A bare Command is held back.** `metaGate` in `input.mjs` works on the physical
       `MetaLeft`/`MetaRight` codes, whatever Swap Alt/Meta maps them to.
       - It sends the press when another key comes with it, and also before a
         `pointerdown` or a wheel event in either view. GNOME drags a window with Super
         held (`mouse-button-modifier` `<Super>`), and with Swap Alt/Meta on the same
         holds for Alt-click. The test comes first: with Command down, a `pointerdown`
         gives `key_down(Super)` before `mouse_button`.
       - On Command's own `keyup` with nothing in between, it sends a press and a
         release, which is a Super tap.
       - If Command is dropped by a blur, nothing is sent.
       - Every Cmd+Tab in spike 2 left a Command press with no release (12 from step 6
         on). This applies to C only (open question 5), and since 2026-10-02 to every
         session on macOS (decision 12 of `docs/design/2026-09-28-clipboard.md`, as
         amended, under open question 5's answer below).
     - **Releases.** What a view pressed is released on:
       - its window's `blur`;
       - its document becoming hidden;
       - the companion's `pagehide` (nothing pressed there gets its release once it
         closes);
       - its window leaving fullscreen.

       The tab's hide releases only the tab's entries. Spike 2 never saw a hide coincide
       with typing in the companion, but nothing prevents it. The tab's `blur` fires at
       every click into the companion and releases what the tab held, which matched SDL
       resetting the keyboard when a window stopped being key, in the desktop client of
       the time.

       A `pointercancel` or `lostpointercapture` on a view lets go of that view's
       buttons, not its keys (Pointer Events 3, 4.1.3.3, 4.2.11). Each view canvas has
       `touch-action: none`, since a pan cannot be stopped by cancelling a pointer event
       (4.1.3.1, 8).
     - **Wheel and lock keys.**
       - The wheel listeners are on each view's canvas. Page mode uses that canvas's
         height, and there is one shared `wheelAcc`.
       - The wheel carries no position (`mouse_wheel`, `remo-wasm/src/input.rs`). On
         macOS, a window that is not key gets no moves. So C maps the wheel event's own
         position with `desk.pointer` and sends `mouse_move` first whenever that
         differs from the last position sent.
       - Lock keys and `syncPending` work as today, shared.
       - Not measured: whether the wheel reaches a view whose window is not key.
     - **Decided while building (wave 3b).**
       - The tab's view is released at its canvas's `blur` too: its keys come off that
         canvas, so once the focus is in the bar their keyups never reach the page.
       - Chorded buttons. Pointer Events 3 fires no `pointerdown` or `pointerup` for a
         button pressed or let go while another is held, only a `pointermove` whose
         `button` names it (4.1.1.1, 4.1.1.2, 4.2.4); unhandled, a chord left the first
         button held on the server. The page takes such a move as that press or release
         only under the view's own pointer capture, and a Command held back goes out
         before a chorded press as before any other. It was built as a change of
         its own, so that it could be dropped.
       - Every key a C view takes is cancelled, the companion's document's included, as
         the one-window canvas's are, but Cmd+W's keydown ("Keys" above).
       - Input from a view out of fullscreen, and any input before the session is live,
         is dropped without being cancelled: that window scrolls, and the companion's
         activating click or key in the windows phase is left alone.
       - A lock keydown without the focus sends no sync; a lock keyup always does.
       - The input group's `held keys` row reads the record's sum in a C session, where
         the one-window map would read 0.
       - Each view caches its cursors' CSS by pointer index as `{ key, css }`, one entry
         an index, made again only when `desk.cursor`'s key changes (the key check
         pinned by a run of its own). A pointer image the Desk refuses is logged and
         leaves the cursors as they were.
       - A release whose position maps to nothing, its view's part gone since the
         press, still goes out, where the pointer last went, and so does a chord's; a
         chord's press that maps to nothing is dropped (revising the wave's
         first answer, which sent nothing and left it to the view's releases). A
         `setPointerCapture` that throws, as 9.2 has it do with `NotFoundError` or
         `InvalidStateError`, is caught and leaves the press as it is.
       - The record and the gate are cleared at `closeWindows` and at a redirect, not at
         go-live, since nothing enters them before the session is live.
       - A `pointercancel` or `lostpointercapture` releases every button that view
         holds, whichever pointer it came from: the record tracks one pointer's buttons,
         as the server has one pointer. The touch and pen path it serves
         cannot be tried in the two-display setup.
       - Cmd+W in the tab is left to the browser as in the companion, and is to close
         the tab, and the session with it, as Cmd+W does to one window outside
         fullscreen, where Chromium reserves it. The test is `metaKey`, so
         Ctrl+W on Windows or Linux is not exempt and goes to the remote (not measured;
         neither platform is in this step).
       - Test-after, recorded here: the gate that drops a view's input out of
         fullscreen and the lock-key branch shipped with no run that failed first. Their
         runs came after, and three more were added for wiring no run held: a lock keyup
         without the focus syncs (the keyup half of the lock-key rule above), a view's
         first press syncs the lock keys before its `mouse_button`, and an auto-repeat
         press keeps `KBDFLAGS_DOWN`. Each was checked by mutation instead of a red
         first, as were two pins: the cursor cache's key check, and a run of one window's
         and A's input, fresh and after a C session, against the wire the page gave
         before wave 3b.
   - **Lifecycle.**
     - **Disconnect, and the session closing from either side.** `closeWindows()` does
       the following, then shows the card as today:
       - closes the companion, whose canvas would otherwise keep the last session's
         screen on the other display;
       - takes the tab out of fullscreen;
       - frees the `Desk`;
       - removes the runtime guards;
       - resets both views' input and cursors.

       It runs from `disconnect()` and from `onStatus('closed')`.

       One exception: the session may end while the tab is hidden (stranded by Cmd+Tab,
       below). Closing the companion then would remove the only window on screen and
       leave the reason in a card on a hidden Space. So the companion is kept, its
       canvas is cleared, and it shows the reason and the Dock hint. It closes when the
       tab is next visible, or on a click in it.
     - **Redirect.** Core keeps the layout (`LoginOptions::follow`, checked by
       `session_loop.rs`), so the companion stays. `onStatus('redirecting')` also clears
       the Desk's pointer images (`desk.clear_pointers()`), both views' cursors, and
       C's input record. The next `onResize` brings the parts again.
     - **Before the first `onResize`** (R2-06, `docs/audit/2026-11-06-release-review/`).
       At Connect the page seeds the parts with the layout asked for, `layout_desktop`'s
       (`allScreensSeedParts`): `desktopParts`, `desk.set_parts` and each view's store,
       and nothing else, no settle and no release of item 7's follower. A server without
       RDPGFX sends no ResetGraphics (MS-RDPEGFX 2.2.2.14), so no `onResize`, and its
       bitmaps and pointer went nowhere, both windows black. Its first paint can come in
       the poll that finished the login, before go-live, hence Connect. The first
       `onResize` replaces the seed as one from 0 x 0 would: nothing carried, the tab's
       view not placed again.
     - **`onResize` in C.**
       - It keeps `desktopParts = parts`, then branches for C before today's union
         comparison.
       - It calls `sizeSettled`, whose status line names a missing monitor, and then
         `desk.set_parts(parts)`.
       - It resizes a view's canvas only if that part's size changed, and only then
         calls `video.dropAll()`. In C the tab's canvas is not the union, so today's
         comparison would treat the login's repeated size as a change.
       - A `null` part leaves its view blank, with `the server gave this screen no
         monitor`.
     - **The companion closed mid-session (Cmd+W).**
       - At the companion's `pagehide`, the page releases what the companion pressed,
         calls `desk.view_gone(1)`, and hands the companion's pending frame callbacks to
         the tab.
       - The session and its layout stay (open question 1). The companion's monitor's
         chunks go on being decoded and reported, so GNOME Remote Desktop goes on sending and nothing
         stalls, but nothing draws them.
       - The tab's status line reads `the window on <label> was closed; its monitor
         stays in this session until you disconnect`.
       - Spike 2: the tab stayed fullscreen and had the keys 15 ms after the
         `pagehide`.
     - **The tab reloading or closing.**
       - The tab's `pagehide` calls `popup.close()`. A window opened by script may be
         closed by its opener (HTML, script-closable).
       - There is no `beforeunload` handler, because its confirm drops fullscreen
         (Chromium source).
       - Whether `close()` works during `pagehide` is a desk check. If it does not, the
         companion keeps its last picture until the user closes it. A reloaded page has
         no handle on it, and getting one would need a second `window.open`.
     - **Esc.** This follows the first check. With Keyboard Lock, a short Esc goes to the
       remote and a held Esc ends that view's fullscreen. Without it, every Esc ends
       fullscreen.
     - **A view out of fullscreen mid-session.**
       - The page releases that view's input, drops its input until the view is back,
         and calls `desk.view_gone(i)`, since the Desk's geometry for that view no
         longer holds.
       - It covers the view with `click to return to fullscreen`. That click calls
         `requestFullscreen({ screen })` again; on macOS a first click may be swallowed.
         The note lies over what the view's window shows (`position: fixed`), not
         over its box, which keeps the size it was measured at in fullscreen: the
         window back at its own size, the companion at the half of its screen it
         opened at, showed the box's corner alone and the words centred out of view
         (R1-45 of `docs/audit/2026-11-06-release-review/`). So does the note of a
         companion kept after the session's end.
       - When the view is back, the page waits for it to settle and measures it again.
         If it measures as it did at login, the page calls `desk.view_back(i)`, which
         restores the login's geometry. Otherwise the view stays gone, and the status
         line reads `the window on <label> came back at another size; reconnect to use
         it`. The layout does not change (decision 2).
       - When the tab leaves fullscreen, Chrome activates the companion (source,
         `PopunderPreventer`).
       - Whether going fullscreen again leaves the other window's fullscreen alone is a
         desk check.
     - **Cmd+Tab strands the tab's screen.** From the tab, Cmd+Tab can leave that screen
       on another app (2 of 3 times in spike 2), and Cmd+Tab back does not bring it
       back.
       - The companion then shows a hint, without taking the focus: `the session's
         window on <label> is hidden: to bring it back, right-click Chrome in the Dock
         and choose "<tab title>"`. That is the one recovery measured, used in both
         runs. On other platforms the hint reads `… is hidden`.
       - The tab's `visibilitychange` drives it. That handler ran promptly while the tab
         was hidden. The hint clears when the tab is visible again.
       - It never calls `focus()`.
     - **The screens change mid-session** (unplugged, asleep). The status line says so,
       and nothing else happens, because the layout is fixed.
   - **Never called in either window.** The page never calls:
     - `window.focus()`, `popup.focus()` or `opener.focus()`, nor a bare `focus()`;
     - `alert`, `confirm`, `prompt` or `print`;
     - `moveTo`, `moveBy`, `resizeTo` or `resizeBy`;
     - a file picker, or `input type=file`;
     - a `beforeunload` handler;
     - anything that asks for a permission once a window is fullscreen. That includes
       `keyboard.lock()` wherever the first check shows it prompts.

     Each of these drops fullscreen in both windows (`ForSecurityDropFullscreen`,
     Chromium source; none was tried). `element.focus()` is not one of them.

     The rule is enforced twice:
     - A static guard reads the page (below).
     - Runtime guards, spike 2's `installGuards`, go on the tab and on the companion
       right after the open. Each overrides the calls above to log at `error` and not
       call through, so a call the static guard cannot see, through another name or
       from a library, fails loudly instead of dropping both fullscreens. `window.open`
       is itself guarded once the companion exists. `closeWindows()` removes the tab's
       guards, so a later one-window session runs untouched.
   - **Deployment.**
     - Nothing in the proxy changes. It sends only `Content-Type` and `Cache-Control`,
       and checks `Origin` on `/ws`. C makes no request of its own.
     - The card names two ways a gateway can disable C:
       - a Permissions-Policy that disallows `window-management` or `fullscreen`;
       - framing the page.
     - A CSP `sandbox` without `allow-popups` and `allow-same-origin` cannot be seen
       beforehand. It shows only as `window.open` returning `null`, once the tab is
       already fullscreen, and the page says `the browser blocked the second window`.
     - COOP does not cut the page off from an `about:blank` popup, which inherits the
       creator's origin (HTML). A gateway that sends COOP `same-origin` also cuts off a
       companion that something navigated away, which then can no longer reach the tab.
     - CSP: the companion has no script of its own, and it is styled through CSSOM
       property setters, which `style-src` does not govern. So a hash or nonce
       `style-src` that allows the page's own `<style>` block does not stop it.
     - Edge policies can deny or pre-grant window management
       (`DefaultWindowManagementSetting`, `WindowManagementAllowedForUrls`).
     - The grant belongs to one origin: host and port. The HTTPS origin and a tunnel's
       `http://localhost` are two separate grants.
     - All of this goes in `remo-proxy/readme.md`.
   - **One monitor and A do not change.**
     - **How.** Every C path is chosen by `ALL_SCREENS` at Connect, and by a live `desk`
       after that. It branches off before the one-window code, never inside it.
       - These stay as they are: `onResize`'s union comparison, `applyCanvasSize`,
         `drawPicture`, `onBitmap`'s single `putImageData`, `onPointerHide`'s one
         canvas, the canvas listeners and their record, `pointerCache`, `cursorFit`,
         `cursorCss`'s output, the 500 ms timer, and `desktopFor`.
       - `live()` and `failed` each gain a branch on a C flow. Their one-window lines do
         not change.
       - `doConnect` gains no `await` on the one-window path. Only the C branch of a
         conditional awaits the windows phase. So a second Connect 30 ms later behaves
         as step 2 measured.
       - `displaySize`, `displayLayout`, `surfaceClip`, `partAt` and `canvasCoords` are
         untouched.
     - **Tested.**
       - Every existing test in `store.test.mjs` and `input.test.mjs` passes, including
         the pins: 585 at 110%, the stretched hotspot, `TWO_MONITORS` right after Fit,
         and the `displayLayout` and `settleResize` cases.
       - Two tests change on purpose, each in the same commit as what it pins. "Every
         fixed choice parses" loops over the exported `FIXED_CHOICES`. `wiringGuard`
         changes as described below.
       - `connectGuard` is unchanged.
       - In `session_loop.rs`, the one-monitor Connect Initial is unchanged byte for
         byte, and A's layout through a redirect is unchanged.
       - The last item of the desk check runs step 2's and step 3's loops again.
   - **Core** (`remo_core::display`) already has every rule C needs except mapping a
     pointer onto the desktop. The last steps of that mapping were then still the
     desktop client's own: `events::Viewport` and `scale_axis`, the clamp in
     `input::clamp_to_extent` (reached through `handle_mouse_event_motion`), and the
     shift in `events::on_desktop`. todo.md already lists it ("The pointer's mapping
     onto the desktop exists twice").
     - **What moves or is added.**
       - `Viewport` moves to `display::monitors` unchanged, rounding toward zero, with
         `to_desktop` made public.
       - `DesktopPart::clamp(self, x: i32, y: i32) -> (u16, u16)` holds a position to
         the part, `[0, size - 1]` on each axis.
       - `DesktopPart::shift(self, local: (u16, u16)) -> (u16, u16)` adds the origin,
         saturating to the `u16` range.
       - `DesktopPart::point` is `shift` after `clamp`.
       - `desktop_point(windows, parts: &[Option<DesktopPart>], from, x, y) ->
         Option<(usize, u16, u16)>` runs `retarget_pointer`, then `Viewport` (the
         window's pointer space onto its part), then `point`. It returns `None` for a
         window with no part.
       - `PixelRatio::pointer_pixel(self, v: f64) -> i32` turns a CSS position into a
         pointer pixel. It floors, maps NaN to 0 and saturates. It floors so that odd
         Retina pixels stay reachable, which rounding in points would lose (see
         `retarget_pointer`'s doc).
     - **The desktop client of the time** (since removed) called the moved pieces and
       kept no copy.
       - Its `handle_mouse_event_motion` became `DesktopPart::clamp` over a part at
         (0, 0) the desktop's size.
       - Its `on_desktop` still mapped intents, but its shift became
         `DesktopPart::shift`.
       - Its `clamp_to_extent` and `shift` closure went.
       - Its geometry guard's `MOVED` list gained `struct Viewport`, `fn scale_axis(`
         and `fn clamp_to_extent(`.
       - `Viewport` and `DesktopPart::point` got native tests in core. That client's
         `window_intent` tests drove SDL `Event`s, which core cannot compile, so they
         stayed there and imported `Viewport` from core. Its `on_desktop` tests stayed
         too.
       - Its bytes on the wire did not change.
     - **Tests**, against the existing fixtures `desk()` and `served_desk()`:
       - `desktop_point(0, 3800, 200)` gives `(1, 3700, 139)`;
       - `(1, -100, 139)` gives `(0, 3400, 278)`;
       - `(0, 21, 41)` gives `(0, 21, 119)`;
       - `(0, 200, 2400)`, over no window, gives `(0, 200, 2337)`;
       - an unserved window 1 gives `None`;
       - a part served at half the pointer space halves the position.

       For `pointer_pixel`: 10.5 at ratio 2 is 21, -0.25 at ratio 2 is -1, NaN is 0,
       and infinity and 1e300 saturate. A proptest checks that no combination of
       windows, parts, index and positions panics, and that a `Some` result lies in its
       part.
     - **Decided while building (waves 1 and 2).**
       - A window with no part is not a target. A drag from a served window onto one
         stays with its own window, clamped to its part, so a release there still has
         a pixel, as after `view_gone` (review). An event *from* one is `None`
         wherever its position is (the wasm track found it retargeted past the
         edge). `None` too from a window missing from `windows`.
       - The order is pinned: the `Viewport` scales before the clamp, so a part larger
         than its pointer space is reached to its last pixel.
       - The desktop client of the time kept `window_intent` and `on_desktop` and ran
         the chain itself; its events tests held it to `desktop_point` for served
         windows. An unserved one differed on purpose: that client kept
         that window's old part.
       - `retarget_pointer` scales a position past a window's edge in an `i128`. The
         property found the `i64` product overflowing for geometry past 2^31 points.
       - `Viewport` gained a `desktop()` getter for `window_intent`'s clamp, and the
         desktop client of the time named it from core, with no re-export.
   - **wasm: `Desk`**, one exported class. Its pure half is a new
     `remo-wasm/src/desk.rs`, like `login.rs`. The JavaScript glue follows the style
     of `options.rs` and `deliver.rs`. `deliver.rs`'s private `object` is made
     `pub(crate)` and reused, not copied.
     - **Methods.**
       - `new Desk({ displays: [{ screen: {left, top, width, height}, view: {…},
         ratio }], primary, matchDensity })` throws a string naming the key at fault
         (`displays[1].view.height`) or the layout rule broken. It refuses what the
         layout section lists.
       - `monitors()` returns exactly `connect()`'s `monitors`, with the scale as a
         percent (`DisplayScale::desktop()`, or 0), in `login.rs`'s own
         `MonitorRequest`.
       - `set_parts(parts)`.
       - `pointer(view, x, y)`.
       - `view_at(x, y)`, where an origin outside the `u16` range is none.
       - `view_gone(i)` and `view_back(i)`. `view_gone` empties that view's
         `WindowGeometry`, so `retarget_pointer` finds no window there. `view_back`
         restores the geometry from login.
       - `pointer_update(index, hotX, hotY, width, height, rgba)`, where `rgba` is a
         copy that JavaScript owns.
       - `cursor(view, index)`, which returns `{ key, width, height, hotX, hotY, rgba }`.
         `key` changes only when core remade the cursor, so the page makes a data URL
         once per key.
       - `clear_pointers()`.
       - `free()`.
     - **Native tests**, with the two-display setup's numbers:
       1. Layout.
          - The inputs `{ screen (0,0,1800,1169), view (0,83,1800,1086), ratio 2 }` and
            `{ screen = view = (1800,0,3840,1600), ratio 1 }` give `[{0,0,3600,2172,
            primary,200}, {3600,-166,3840,1600,false,0}]`.
          - Density off gives `[{0,0,1800,1086,true,0}, {1800,-83,3840,1600,false,0}]`.
          - Without the bar, the result is core's own numbers.
       2. Login. `LoginRequest { monitors: Some(desk.monitors()), .. }.session_login()`
          gives `MonitorLayout::new(&remote_monitors(..))`, a union of 7440 x 2338 and a
          scale of 200%. A proptest checks that `login_scale(s.desktop()) == Some(s)`
          for every scale core makes from a ratio.
       3. Refusals:
          - a ratio of NaN, 0, -1 or infinity names `displays[i].ratio`;
          - a 0x0 view, meaning a stage not laid out, names `displays[0].view.width`;
          - a side under 200 CSS px is refused;
          - 1086.5 names its key;
          - a companion view of `(0, 0, 3840, 1600)` on the screen at (1800, 0) is
            refused as not inside its screen;
          - overlapping views are refused;
          - 17 displays, or a union past 32,766, gives `MonitorLayout`'s message;
          - a `primary` out of range is refused.
       4. Pointer, with parts `(0,166,3600,2172)` and `(3600,0,3840,1600)`:
          - `pointer(0, 1900, 100)` gives `(1, 3700, 183)`;
          - `pointer(1, -100, 183)` gives `(0, 3400, 366)`;
          - `pointer(0, 10.5, 20.5)` gives `(0, 21, 207)`;
          - `pointer(0, 100, 1200)` gives `(0, 200, 2337)`;
          - after `view_gone(1)`, `pointer(0, 1900, 100)` gives `(0, 3599, 366)`, and
            after `view_back(1)` it gives `(1, 3700, 183)` again;
          - no parts gives `None`;
          - a proptest runs over any `f64` and any index.
       5. `view_at`: `(3600, 0)` gives 1, and `(3599, 2337)` gives 0. `(100, 20)`,
          `(-1, 0)` and `(70000, 0)` give none.
       6. Cursor:
          - a first 32x32 image on view 0 is 32x32, not 16;
          - a 64x64 image is 32x32 on both views;
          - with density off, a 32x32 image on view 0 stays 32x32;
          - a cursor is made once per view and ratio.
     - **Other tests and guards.**
       - `session_loop.rs` connects with `desk.monitors()` and serves `(0,0,3600,2172)`
         and `(3600,-166,3840,1600)`. It checks that the host is handed `(0,166)` and
         `(3600,0)`, the parts `set_parts` is then fed, and that the same happens after
         a redirect.
       - A new guard, `remo-wasm/tests/wasm_one_geometry.rs`, fails if the wasm
         declares any of core's display items.
       - `tests/desk_browser.rs` (wasm-bindgen-test) reads the JavaScript keys. It also
         checks that `pointer_update` keeps its pixels when it is given a copy made from
         a heap-view `ImageData`, with wasm memory grown after the copy. It is compiled
         by `check_wasm`, and run with `wasm-pack test --headless --firefox`.
     - **Decided while building (waves 1 and 2).**
       - The pure half is `desk::Desk` and checks every number, so a refusal naming its
         key is a native test; the class in `lib.rs` only reads and builds JavaScript
         values. Errors start `Desk:`, `Desk.set_parts:`, `Desk.pointer_update:` or
         `Desk.<method>:`.
       - `left` and `top` are whole numbers in the `i32` range; sides are whole, from
         200 CSS px (the Desk's own constant, not core's). A view past 8192 device px
         is not refused: core clamps it and the `Viewport` scales.
       - Each view's pointer space is its size in device pixels at its own ratio, with
         density on or off; with it off the `Viewport` scales onto the CSS-px part.
       - An event from a view that is gone, or that the server gave no monitor, maps
         to nothing wherever its position is (review; core agrees). `view_gone` sets
         the view's geometry and pointer space to zero. A gone view still draws:
         `view_at` ignores it.
       - `view_at` of a position that is not a whole number in 0..=65535 is none.
       - A `view` argument to `pointer`, `view_gone`, `view_back` or `cursor` that is
         not the index of a view throws, naming `view` (review): as a `u32`,
         `undefined` would read as 0, the tab.
       - `key` is one counter for the whole Desk and goes on counting across
         `clear_pointers` (pinned after review). `cursor().rgba` is a
         `Uint8ClampedArray`; an empty image or a length mismatch is refused.
       - `pointer_update` refuses an `rgba` that is a view of the wasm's own memory,
         and copies without js-sys's `to_vec`, which can return uninitialised bytes if
         its allocation grows memory.
       - `desk_browser.rs` has been compiled, not yet run.
   - **The page's helpers**, each written test-first, with no DOM:
     - In `store.mjs`:
       - `ALL_SCREENS`, and `FIXED_CHOICES` exported;
       - `allScreensOption`;
       - `allScreensUnavailable(env)`, which returns `''` or the reason. Its inputs
         include the screen count and each window's ratio against its screen's;
       - `debugGroups` gains a `screens` group, only when it is given one. The group
         shows whether the companion is open; each window's fullscreen, visibility and
         keys; how long the tab has been hidden; the layout sent; the last parts; and
         pictures and bitmaps drawn per view. Without it, the pinned shapes stay as they
         are.
     - In `input.mjs`:
       - `inputRecord`, including the release under Command and per-view ownership;
       - `metaGate`, including the send before a `pointerdown` or wheel;
       - `windowSchedule`, whose failing test comes first: a presenter whose window
         closed with a callback queued draws the next picture;
       - `framePresenter`, which now passes the picture to `schedule`;
       - `companionFeatures(screen)`, spike 2's rectangle, never with a 0;
       - `allScreensFlow`, the windows phase as a pure reducer from (state, event) to
         (state, actions, status). The page performs the actions. Every failure above
         is a test, and so are these rules:
         - the session screen is shown before anything is measured;
         - the companion goes fullscreen on a `pointerdown`, or on a non-modifier key
           with focus, and never on a modifier or a key without focus;
         - a rejected companion fullscreen keeps the button;
         - a second Connect cancels;
         - if the second early check fails, a negative-left layout is refused.
     - **Decided while building (waves 1 and 2).**
       - `allScreensOption` in any session of several monitors, A's included, reads as
         the plain choice, not disabled as "The session bar" above has it for A: the
         whole control is off there (`sizeLocked`), and a layout cannot tell A's from
         C's. So only a one-monitor session disables
         it, and there a reason C cannot run wins over `(needs a reconnect)`. The card
         has its own `allScreensChoice(unavailable)`.
       - The zoom check takes a ratio within 1e-6 of its screen's as equal, and one
         that is not a positive number as zoomed; 90% is refused like 110%. The reset
         advice follows the `blocked in this site's settings` reason, not a denied
         permission (review). These strings live in `input.mjs`, which
         `store.mjs` imports.
       - `metaGate` passes a Command press that came without the focus straight
         through, for `inputRecord` to drop; held, it swallowed the next focused
         Command, and Cmd+A reached the server as `a` (review). Another
         key's release while Command is held back cancels its tap, as Mutter's
         `process_special_modifier_key` does.
       - A refresh follows its surface to the window of its next picture: `schedule`
         returns a function `framePresenter` hands each later picture of that refresh,
         a picture of another live window queues it there too, and it runs once,
         wherever first (review). Wave 3a's `schedule` must be
         `ws.schedule` itself, or return its result.
       - Esc is locked only once both windows are fullscreen, at `companionFullscreen`,
         the companion first (review). Check 1 locked each window from a
         click in it, so desk pass A confirms that these locks prompt nothing and keep
         fullscreen.
       - In `inputRecord` a keyup for a key not held sends nothing, a view's release
         goes keys first and then buttons at the last position sent, and a dropped
         move from the other view does not move that position.
       - `allScreensFlow` settles by `wake` and `tick` events, not timers; Esc cancels
         only with its document focused; a fullscreen, window or Desk reported after
         the flow moved on is undone; a measurement with no ratios, or with neither
         monitors nor an error, stops with `the windows could not be measured`.
       - Until wave 3a, item 5's build offers Use all screens in the card and the Size
         control, and in a one-monitor session the bar's choice resizes to
         `displaySize`'s fallback; the Size handler's return lands with 3a.
   - **Guards** in `input.test.mjs`. Each is checked to fail on a page without its
     wiring.
     - **`allScreensGuard`** checks that:
       - nothing on the never-called list appears. That means `.focus(` and `.moveTo(`
         on the window globals, `opener`, `defaultView` and every name the page binds
         a window to; a bare `focus(`, `alert(`,
         `confirm(`, `prompt(` or `print(`; the `move`/`resize` calls; `beforeunload`;
         and file pickers;
       - `installGuards(` is called for both windows;
       - there is exactly one `open(` on any of those names, which is `window.open(`,
         called with `''`, a `popup` feature string and no `noopener`, and performed in
         the flow's `openCompanion` action, with the tab's
         `document.documentElement.requestFullscreen({ screen })` in its
         `tabFullscreen` action; `allScreensFlow`'s tests order the two;
       - C uses `desk.pointer(`, `desk.cursor(`, `desk.view_at(`, `desk.monitors()` and
         `desk.view_gone(`;
       - C's `onPointerHide` branch sets every view's cursor;
       - `canvasCoords(` and `cursorFit(` are still called exactly once each;
       - the sweep's second clock is `popup.setInterval(` around `video.sweep(`;
       - C's presenter goes through `windowSchedule`, whose `viewOf` and `draw` call
         `desk.view_at(` and whose `frames` are the tab's and the companion's
         `requestAnimationFrame`;
       - `buildView` attaches `focus` and `contextmenu`;
       - the companion's document cancels `dragover` and `drop`.
     - **`wiringGuard`** changes on purpose, in the same commit as the wiring.
       `surfaceClip` is called twice: once with A's arguments, and once as
       `surfaceClip(local, view.canvas.width, view.canvas.height, null)`. The Size
       handler's return on `ALL_SCREENS` joins the list.
   - **Build order.** Each track below owns a disjoint set of files, and the tracks
     are merged one at a time, the whole only after the full desk check. `make check`
     runs on Linux (testhost).
     1. **On master first.**
        - This item.
        - CLAUDE.md, rules first, merged into "Browser page" and "exists once":
          - the never-called list and the runtime guards;
          - the views, and what stays in the tab;
          - a view is measured only once it is laid out and settled;
          - the presenter and sweep moved off the tab;
          - the input record;
          - an `ImageData` from the wasm is copied in JavaScript before any wasm call;
          - `partAt` added as a known copy of core's `window_at` (the same half-open,
            first-match rule), which goes when one monitor and A move onto core's
            geometry.
        - The todo.md entry.
        - Then the two early checks: Keyboard Lock in spike 2's harness, and the left
          monitor with the desktop client of the time.
     2. **Wave 1**, two tracks:
        - **core**: `remo-core/src/display/{dpi,monitors}.rs`,
          and in the desktop client of the time, since removed, its events, input and
          main modules, its geometry guard and its events tests. Its task was to
          change `window_intent` and `on_desktop` inside, keeping their signatures.
        - **page helpers**: `static/{input,store}.mjs` and their two `.test.mjs` files,
          including the `FIXED_CHOICES` test change.
     3. **Wave 2**, after core merges:
        - **wasm**: `remo-wasm/src/{desk,lib,options,deliver}.rs` and
          `remo-wasm/tests/{session_loop,wasm_one_geometry,desk_browser}.rs`.
        - It can run beside the page helpers, since the files are disjoint.
        - `wasm-pack test` runs after it.
     4. **Wave 3a**, after both. **page, windows and pictures**:
        - `static/index.html`: the flow, the views, the layout, drawing, the sweep, the
          lifecycle, titles and the runtime guards;
        - the guards in `static/input.test.mjs`;
        - `tools/browser_repro.py`: it selects a choice by `option.value`. It fails,
          without connecting, when the chosen option is disabled, unless given
          `--expect-refusal`. With that flag it presses Connect, exits 0 when `#status`
          starts with `Use all screens: `, and exits non-zero on `Connected`;
        - `docs/test-server.md` (a "Use all screens" section);
        - `remo-proxy/readme.md`.

        Then desk pass A (below).
     5. **Wave 3b**, branched after 3a merges. **page, input**: `static/index.html`'s
        input record, `metaGate`, `desk.pointer`, cursors, keys and wheel, plus their
        guards. Then desk pass B.
     6. **Then**:
        - testhost's headless loops;
        - the full desk check;
        - this item marked done, CLAUDE.md's "exists once" updated (the browser now
          calls core's geometry for C), and todo.md.
   - **Checked at the desk.** The maintainer runs it with the laptop and the external display, on
     macOS, in Chrome, against GNOME Remote Desktop on testhost, through a proxy built from that code.
     - It goes over HTTPS (`make serve_tls`), or over an SSH tunnel to
       `http://localhost` if the grant does not hold on HTTPS.
     - The user is logged in to GNOME, so that both monitors change.
     - DevTools is never attached, since it lets the first click through. What the
       check reads comes from the screens themselves and from `?debug=1`'s `screens`
       group.
     - A terminal runs `watch -n1 date` on the external display's monitor, as a clock.

     **Pass A** (after wave 3a):
     - **The grant.** First use prompts once, then Connect again, then three clicks. A
       reload gives no prompt. Not verified yet: whether Chrome keeps the grant on a
       self-signed HTTPS origin reached through a certificate warning.
     - **The layout.** The overlay shows the layout sent (7440 x 2338, two monitors)
       and the parts `{0,166,3600,2172}` and `{3600,0,3840,1600}`. The same appears
       after GNOME Remote Desktop's redirect, and the status line stays empty. With density off the
       union is 5640 x 1600.
     - **Pictures.**
       - Each monitor is on its own screen at one desktop pixel per device pixel.
       - Text is sharp on the laptop at 200%.
       - GNOME's top bar is on the laptop.
       - No padding rows show below the laptop's monitor.
       - The external display's bitmap count rises. If it stays at 0 all session, GNOME Remote Desktop sent the external display no
         bitmap, and that is recorded as not exercised.
     - **Placement.**
       - With the tab on the external display, a monitor left of the primary works as it does with the
         tab on the laptop. If the second early check failed, it is refused with its
         message instead.
       - With a default page zoom of 110%, the zoom message appears.
     - **Six minutes with the tab stranded by Cmd+Tab.**
       - The hint shows on the external display.
       - The external display's clock keeps ticking. That is its stream's acknowledgements leaving a
         hidden tab.
       - Back through the Dock, `queued` reads 0 B and the laptop's monitor is current
         at once.
       - With a user logged in, both streams are seen acknowledged live, which step 3
         could not show at the greeter.
     - **Endings.**
       - Cmd+W on the companion: the status line says so, the tab's monitor stays live,
         and `queued` stays at 0 B.
       - Disconnect: the companion closes, the tab leaves fullscreen, and the card
         shows.
       - The proxy killed: the same.
       - The proxy killed while the tab is stranded: the companion shows the reason and
         the hint, and closes when the tab comes back.
       - The tab reloaded: whether the companion closes.
       - A file dragged onto the companion does nothing.
       - "Fullscreen again" from each window.

     **Pass B** (after wave 3b):
     - **Pointer.**
       - Over each view, the remote pointer is under the real one.
       - A remote window dragged from the laptop onto the external display, and back, crosses with no
         vertical jump.
       - A drag that starts on the external display, in the companion, crosses onto the laptop the
         same way. Spike 2 logged one such drag with nothing drawn; here the capture is
         the page's own, set on the companion's canvas by the tab's script.
       - No drag across the border ends early. A `lostpointercapture` mid-drag, with the
         button still down, would now let go of it; spike 2's one came after a move
         with no button.
       - After Cmd+W, a drag in the tab stops at its edge.
       - The first click on the other window is swallowed, as expected.
       - Scrolling over the window that is not key scrolls what is under the pointer.
       - The right and middle buttons, which spike 2 never exercised.
       - A chord in each view: left held, right pressed and let go, then left let go,
         leaves nothing held.
       - The cursor's size on both screens, whether it shows over the window that is not
         key, and that it disappears on both when the server hides it.
     - **Keys.**
       - Typing in each window after its click.
       - Typing in the tab after Cmd+W on the companion, and after using the bar. The
         tab's keys come off its view's canvas and nothing focuses it, so it may need a
         click on the view first; after one, typing reaches the remote.
       - Cmd+W closes the window it is pressed in. On the companion the status line
         says so, and Command's release after it opens no Activities; in the tab it
         closes the tab, and the session with it.
       - Cmd+T in either view keeps both windows fullscreen and reaches the remote as
         Super+T.
       - A Cmd+Tab away from each window sends no Super, so Activities does not open.
       - A lone Super tap does open it.
       - Super-drag moves a GNOME window from either view.
       - Cmd+C and Cmd+V leave nothing held: a terminal shows no repeated letter.
       - Esc, following the Keyboard Lock result.

     **Then, the full check**: pass A and pass B again on the merged build, and one pass
     of the grant, the layout and the pictures in **Edge**.

     **Headless on testhost, on the same build:**
     - step 2's one-monitor list and step 3's "Two monitors in this window" list from
       `docs/test-server.md`;
     - `tools/browser_repro.py` exits 0;
     - `--display "Use all screens" --expect-refusal` exits 0 with `#status` starting
       `Use all screens: ` (headless Chrome has one screen), and the proxy's log shows
       no session.
   - **Checked on 2026-09-28.** At the desk: Chrome 153 on macOS 26, the laptop
     and the external display, a fresh profile, no DevTools, over HTTPS to a proxy on testhost built
     with all three waves, logged in to GNOME. Passes A and
     B were run in one sitting, and the maintainer reported every item working, with
     these notes:
     - Reloading the tab mid-session closed the companion and brought back the card,
       so `close()` from the tab's `pagehide` works.
     - A drag across the border works. After the release, the first click on the
       window it ended over only makes that window key: spike 2's cost of a click at
       every change of screen, met here at the end of a drag.
     - Cmd+Tab back to Chrome does not bring the tab's screen back; the Dock's window
       list does, as the companion's hint says. This is the second macOS cost C was
       built with; spike 3 tried the two ways `todo.md` named, and item 6 follows.
     - Alt+Tab inside the session does not reach it: on a Mac it arrives as
       Cmd+Tab, which macOS keeps for its own switcher and Keyboard Lock does not
       reach.
     - Paste from a Mac into the session does not work in any mode: no clipboard
       channel is implemented (`todo.md`).
     - Logging in at GNOME Remote Desktop's greeter as a user with a session already running on testhost
       asked to log that session out. GDM then closed the new remote session as well
       (session 213 closed 2 s after it opened, with session 117), leaving a grey
       greeter display; a second Connect logged in cleanly (`docs/test-server.md`).

     Headless on testhost, on the same build: step 2's and step 3's lists passed (70
     checks), `tools/browser_repro.py` exited 0, and `--display "Use all screens"
     --expect-refusal` ended at `Use all screens: needs a second screen` with no
     session. Not run: the Edge pass; there is no Edge at the desk.
   - **Not in this step.**
     - Windows and Linux desk passes. By Chromium's source, Windows takes one click
       fewer and has no Spaces. On Wayland the compositor places windows, so the
       companion may land on the tab's screen, and `screenX` is 0. The runtime checks
       and `Desk` refuse both with a message.
     - More than two screens: C is refused there.
     - A monitor left of the primary, if the second early check fails: refused.
     - A sharper Retina cursor (`image-set`).
     - Page zoom other than 100%: refused with a message.
     - Reopening a closed companion.
     - Changing the layout mid-session (decision 2).
     - Drops onto the tab's page. They navigate it in every mode today.
     - Moving one monitor and A onto core's geometry, which would retire `partAt`,
       `canvasCoords`, `cursorFit` and `displaySize`.

6. **The tab's screen as an ordinary window**, decided by the maintainer on
   2026-09-28 after spike 3 (below), and designed the same day in a file of its
   own for its size, `docs/design/2026-09-28-use-all-screens-window.md`, and
   **done**: built and checked at the desk on 2026-09-28 and 29. On macOS "Use all screens" leaves the tab's screen an ordinary, maximised
   window by default, with only the companion fullscreen, because Cmd+Tab back
   brings back only a fullscreen window's own Space (spike 3); item 5's tab
   fullscreen stays as a choice this browser remembers, and stays the default off
   macOS until a desk pass there. When the tab's window is moved or resized
   mid-session, its monitor is shown scaled into it with its proportions kept.
   Its three checks ran the same day and are recorded there: Cmd+Tab still leaves
   a screen behind when the other application has a Space of its own (check 1,
   scripted, to be confirmed by hand), the companion opens with the focus and
   takes one click to go fullscreen (check 2), and GNOME Remote Desktop takes a monitor with an odd
   side at login (check 3).

7. **The tab's monitor follows its window**, in "Use all screens"' window mode, decided
   by the maintainer on 2026-09-29 after item 6's by-hand pass and a spike, and designed
   the same day in a file of its own, `docs/design/2026-09-29-use-all-screens-follow.md`,
   and **done**: built and checked at the desk on 2026-09-29 and 30. A resized tab window asks GNOME Remote Desktop, once it has settled, for a new layout over
   MS-RDPEDISP, which GNOME Remote Desktop was measured to answer with exactly that layout in about 0.2 to
   0.3 s without ending the session; item 6's stretch shows only while a change is
   pending. This reopens decision 2 for the window mode only; a move alone asks for
   nothing.

## Spike 1: two full-size streams in one page (2026-09-25)

Measured with the decoders alone rather than through a two-monitor session, which
needs the prerequisites first: GNOME Remote Desktop's per-surface frames and pacing are already known
from its source, and what was unknown is whether one page can decode both streams.
GNOME Remote Desktop's own stream, captured at the login screen, is High profile with CABAC, the 8x8
transform, three reference frames, P slices only and picture order count type 2. x264
encoded 12 s at 60 fps with those settings at the two-display setup's two sizes (3600x2304, the
laptop's monitor padded to 64 rows, and 3840x1600), in two kinds: a desktop picture
with a 1200x800 moving region (about 10 Mbit/s each), and full-screen motion
(`testsrc2`, 60 and 41 Mbit/s), the worst case. A scratch page configured each
`VideoDecoder` exactly as `static/index.html` does (`h264AvcConfig`,
`optimizeForLatency`, `prefer-software`), fed chunks at 60 fps or as fast as the
decoder took them, and drew every frame to a canvas.

| | desktop, both at once | full motion, one | full motion, both at once |
|---|---|---|---|
| Chrome 153, Mac | 60 fps each, 4-8 ms | 60 fps, 9-12 ms | **48 fps each** |
| Safari 27, Mac | 60 fps each, 6-7 ms | 60 fps, 7-8 ms | 60 fps each, 8 ms |
| headless Chrome 155, testhost, no drawing | 60 fps each, 6-7 ms | 56-60 fps | 57 and 60 fps |

- Two monitors of desktop work decode in software at 60 fps with room to spare: as
  fast as they would go, 115 fps each in Chrome and 136-160 in headless Chrome.
- Full-screen motion on both monitors, about 100 Mbit/s together, is the one case
  Chrome on a Mac cannot hold: both streams drop to 48 fps together, drawing or
  not, so its two software decoders share something. That is not a lag: GNOME Remote Desktop paces
  each monitor by its own acknowledgements, so each would run at 48 fps.
- Safari decodes in hardware whatever the page asks, about 200 fps per stream at the
  limit; WebCodecs lets a browser ignore `hardwareAcceleration`.
- Chrome's main thread kept 120 Hz animation frames throughout.
- Not representative, and not counted: headless Chrome drawing a 3600x2304 frame, which
  paints on the CPU and managed 14 fps. Not tested: Firefox (not installed here) and a
  slower machine than these two.

So A goes ahead at full density, with no size cap.

## Spike 2: two fullscreen windows (2026-09-27)

The maintainer ran this at the desk with real clicks and keys. Setup: a laptop's
built-in Retina display at 2x and an external display
at 1x to its right. macOS 26 with "Displays have separate Spaces".
Chrome 153.0.8010.54 in a fresh profile, no DevTools, no policies, on the charger.

A scratch page on `http://localhost` walked through item 4's list. It logged every
focus, visibility, fullscreen, key and pointer event in both windows. It also recorded
each window's fullscreen, visibility and focus every 500 ms on a worker's clock (1,754
samples, none more than 608 ms apart).

The result is one complete run, 877 s long. Two earlier runs
stopped at step 0 and do not count. Times below are seconds since that page loaded.
The page's own verdicts were checked against its raw log. Where they were wrong, the
bullet says so.

- **Permission and screens.** `getScreenDetails()` showed the prompt once and resolved
  2.6 s later with both screens:
  - the laptop at (0, 0), ratio 2, primary, usable area 1800x1130 from y = 39;
  - the external display at (1800, 0), ratio 1.

  The popup's own call returned the same list without asking again.
- **The companion window.** One click on Go did the following:
  - `requestFullscreen({ screen })` on the laptop resolved 22 ms after the click;
  - the `window.open` right after it returned a window (the call itself took 127 ms);
  - the tab was fullscreen 6 ms after that.

  The popup appeared on the external display 568 ms after the open. It was at the position asked for,
  1920x784 inside where 785 was asked, and it did not take the focus: the tab kept the
  keys until the user clicked the popup 67 s later. That matches what the research saw
  with synthetic input.
- **The popup's own click takes two clicks.**
  - The first click only focused the popup: the tab's `blur` and the popup's `focus` at
    182.9 s, and no `pointerdown`. It focused the popup while the tab stayed
    fullscreen.
  - The second click pressed its button at 185.6 s, and the popup was fullscreen 0.1 s
    later. The tab logged nothing and stayed fullscreen.

  So from Go on, C takes three clicks, one of which the page never sees. "What the
  browser does" counted two. On first use, Get screens and the prompt's Allow come
  before them. The page scored this step as disagreeing with the maintainer's count;
  that was its parser, which read "one to select ... and one to click ..." as 1.
- **The windows held together.**
  - Both were fullscreen from 185.7 s until the popup was closed at 856.6 s, which is
    671 s. The tab was fullscreen from 115.7 s to the end of the run, 761 s.
  - The run has two `fullscreenchange` events, both entering fullscreen, and no
    `fullscreenerror`. No sample taken after a window entered fullscreen shows it out
    of fullscreen: 0 of 1,524 for the tab, 0 of 1,342 for the popup.
  - This held through every click, Cmd+Tab and drag below, and through the tab being
    hidden. A hidden tab stayed fullscreen.
  - Settled sizes: the tab was 1800x1130 at (0, 39), 39 points short under the notch,
    as the desktop client of the time found (`2026-09-23-multi-monitor.md`). The popup
    covered the whole external display, 3840x1600, with its menu bar gone.
- **The first click on a window that is not key never reaches the page.**
  - After the popup opened there were 26 focus events across the two windows. None had
    a `pointerdown` within 0.3 s; the nearest was a second click 0.68 s later.
  - All 64 `pointerdown`s in the run came to a window that already had the focus.
  - The focus event carries no position and no user activation.
  - Hover does not reach that window either. It gets the one move the pointer enters
    with and nothing after: 14 of the popup's 508 counted moves, one per entry. In
    step 3 the pointer rested on the unfocused popup for 14 s and produced no move.
  - The desktop client of the time met the same key-window rule on the two-display setup, where
    macOS showed its own arrow over a window that was not key until a click made that
    window key, and solved it by making the window under the pointer key. A page could
    only do that with `focus()`.
- **Keys go to the key window.**
  - In step 5, each of six letters went to the window last clicked. Three of them came
    after a click that had only focused that window.
  - Over the run, 1,072 of 1,076 `keydown`s arrived with `document.hasFocus()` true.
    The other four were modifiers that came to the popup while no page had the focus,
    after a Cmd+Tab back (413.1, 437.2, and 823.7 to 823.8 s).
  - A key goes to whatever element has the focus in that window: one letter landed on
    the popup's fullscreen button.
- **Cmd+Tab from the tab loses the laptop's monitor.** What the maintainer pressed as Alt+Tab
  reaches the page as Option pressed and released, then Command pressed 1 to 12 ms
  later: a remapped Cmd+Tab. The Tab itself never reaches the page.
  - With the tab holding the keys, Cmd+Tab to the terminal put the laptop on its desktop
    Space (the tab went hidden at 408.5 s) and left the external display on the popup.
  - Cmd+Tab back made Chrome active, since two Command presses came to the popup. But
    no page got the focus, and the laptop stayed on the terminal.
  - The tab came back 73.8 s after it left, when the maintainer chose it from the
    window list on Chrome's Dock icon.
  - Step 8 repeated this. The tab went hidden at 821.8 s. The Cmd+Tab back at 823.8 s
    went to an unfocused popup and changed nothing. The tab came back at 828.3 s after
    nothing the page could see.
  - A third Cmd+Tab from the tab (782.2 s) hid nothing, and the tab had the keys again
    1.2 s later.
  - With the popup holding the keys, no display changed in either direction. On return
    the popup had the keys again four times out of five; the fifth ended in a click on
    the tab. This matches the maintainer's account that nothing came to the front on
    either display.
  - Twice while the tab was hidden, the popup was hidden too: for 2.3 s from 445.7 s and
    for 4.7 s from 456.9 s. The page cannot see why. During those seconds neither
    display showed the session.
  - The desktop client of the time met this on the same desk, where an application
    brought back to the front shows only the Space of the window it focuses, so Cmd+Tab
    back left its other display elsewhere, and solved it by raising every window on
    return. A page can raise its
    other window only with `focus()`. The research says that drops fullscreen across the
    opener chain; it was not tried here.
  - Every Cmd+Tab left a Command press whose release never came to either window. There
    were 12 from step 6 on: 3 pressed in the tab and 9 in the popup, 3 of those while no
    page had the focus. Forwarded as they came, each would leave Super held down on the
    remote side.
- **A drag stays with the window it was pressed in.**
  - The maintainer saw nothing to drag because the page drew nothing. The drags were
    logged anyway: five crossed the border, four from the tab onto the external display and one from
    the popup onto the laptop.
  - Every move and every release went to the window pressed in, past its edge, at a
    median of one move every 8 to 9 ms on either screen.
  - All positions are in one screen space: `screenX` minus `clientX` was 0 in the tab
    and 1800 in the popup, and `screenY` minus `clientY` was 39 and 0. SDL behaved the
    same way in the desktop client of the time, which handled it with
    `retarget_pointer`.
  - No delivered press lost its release. The page's one "release lost" is its own
    error: a `lostpointercapture` and a move with no button at 651.405 s, with the
    `pointerup` 3.8 ms later.
  - A press on the window that was not key only made it key. Neither window got a press
    or a release. The only trace was one move with the button held, in the popup, as
    the pointer entered it.
  - Four moves in the run carried a button with no press seen in their window. Each had
    the same timestamp as a `mouseenter`: two were a real press's own first move, one
    leaked from the tab's drag, and one was all a swallowed press left behind.
    Chromium's Mac event builder fills `buttons` for those from the live button state
    (`web_input_event_builders_mac.mm`).
  - The leaked move came to the popup during the tab's own drag (664.9 s), 10 px behind
    where the tab had put the pointer.
  - The drag with pointer capture off was not done.
- **Closing the popup with Cmd+W.**
  - The popup's `pagehide` came 1 ms after the W.
  - The tab stayed fullscreen and had the focus 15 ms after the `pagehide`. Its
    decoders kept running with no error.
  - The W's release never reached either window. The Command's release reached the
    tab.
  - The tab's polling of `popup.closed` saw the close 404 ms after the `pagehide`.
- **The tab hidden for six minutes (step 8 again, alone).**
  The first run's step 8 never hid the tab for more than 6.5 s: it assumed a
  `chrome://discards` window that was never opened, Ctrl and Cmd with the arrow keys
  did not change Space on a Mac, and nothing showed when a hide had worked. The
  step was rewritten around what step 6 had shown and run again the same day: both
  windows fullscreen as before, the measurement started, then Cmd+Tab to the terminal from
  the tab, and back 383 s later through the Dock's window list. The tab was hidden
  383.2 s in one stretch and the popup visible and fullscreen the whole time. Per 10 s
  while hidden, against 100 when visible:
  - In the tab, `setInterval(100)` and a chained `setTimeout(100)` woke once a second
    for the first minute (10 per 10 s, gaps of 1,000 ms), then from about 65 s once a
    minute: single wake-ups with gaps of 59,999 to 60,001 ms, never none. That is
    Chromium's intensive throttling, from 60 s on a loaded page as the research read,
    not the five minutes the Chrome 88 announcement gave.
  - A `setTimeout(100)` armed afresh from a worker's message each time was never held
    to once a minute: 10 per 10 s throughout, at most 171 ms late (1 ms when visible).
    Aligned to the second, but not intensively throttled.
  - The tab's animation frames stopped for the whole 383 s.
  - Everything that ran on the popup kept its visible rate for the six minutes, set up
    by the tab's own script: a `setTimeout(100)` chain on the popup's window (99 to 100,
    largest gap 102.6 ms), the popup's animation frames (1,439 to 1,441, largest gap
    9.4 ms, 144 Hz) and the pictures the tab drew into its canvas (300, every one
    of the stream's 30 a second).
  - A heartbeat posted from the popup to the hidden tab arrived in at most 0.8 ms, 99 to
    100 per 10 s. A worker's `setInterval(16)` kept 625.
  - Both fed decoders, in the tab's realm with `prefer-software`, decoded all 11,957
    chunks, at most 8.7 ms each, with no error. The idle decoder, fed one keyframe
    and then nothing for the whole run, decoded a burst of 30 at the end without an
    error: no reclamation, as Chromium's source says for a software decoder. The page
    logged no `freeze`.

Still open:

- Whether `focus()` on the tab, called from a click in the popup, brings the hidden
  tab's Space back, and whether it drops fullscreen in both windows as the research
  says.
- Whether Cmd+Tab back restores the tab's Space when the popup is closed or not
  fullscreen. That would show whether the visible popup is what stops it.
- What hid the popup twice in step 6, and what brought the tab back at 799.0 s and
  828.2 s.
- Not exercised: the drag with pointer capture off, Esc in one window, closing the tab
  before the popup, a display asleep or unplugged, and the right and middle buttons.
- This is one run, on one Mac, in Chrome.

**What it means for C.** Item 4's rule has two outcomes:

- the windows do not hold together, and C becomes Citrix's model;
- they do not hold together and focus or throttling misbehaves as well, and C is
  shelved.

This run is neither:

- The windows held together, so the Citrix fallback is not needed on the two-display setup.
- Focus misbehaved.
- Throttling did not misbehave for what C needs, provided C's periodic work does not
  run on the tab's own timers or animation frames (below). Step 6 shows a tab hidden
  for over a minute is ordinary use, and step 8 shows what that costs.

The rule does not name this case, and this section does not decide it. What the
evidence supports:

- **The fullscreen half of C works as item 5 describes it**, measured from the settled
  windows. The laptop's monitor is 1800x1130 at 2x, which is 3600x2260 device pixels,
  not 1169 rows. Login waits for the popup's click and for both sizes to settle.
- **The input costs fall into two groups.**
  - The page can fix some of them, and nothing here says it cannot:
    - keep one record of held keys and buttons for both windows;
    - release them on either window's `blur` and on the popup's `pagehide` (today the
      page releases only on the tab's `blur`, `static/index.html`);
    - hold back a bare Command until another key comes with it;
    - let the window that got a button's `pointerdown` own that button, and never
      create a press from a move's `buttons`;
    - map positions through `retarget_pointer`.
  - Two come from macOS's key-window rules. The desktop client of the time got round
    them with AppKit; a page could only get round them with `focus()`:
    - a click is lost at every change of monitor, and the remote pointer stays at the
      edge until that click;
    - Cmd+Tab takes the laptop's monitor away and does not give it back, and the
      session runs in a hidden page meanwhile.
- **Throttling: C's periodic work has to leave the tab.** Decoding, messages and the
  WebSocket's data are not throttled, but the page today draws from the tab's
  animation frames and sweeps its decode ledgers from a 500 ms `setInterval` on the
  tab (`static/index.html`). In C, with the tab hidden:
  - the presenter would draw nothing at all, since the tab's frames stop; it has to
    run on the popup's animation frames, which kept 144 Hz for six minutes;
  - the sweep would run once a minute after the first, so a chunk a decoder dropped
    would go unreported for up to a minute and GNOME Remote Desktop would hold that monitor back as
    long; it has to run on a timer set on the popup's window, or in a worker, both of
    which kept their rate;
  - the wasm's own timers are only the connect and login deadlines
    (`remo-wasm/src/timer.rs`), which run while the tab is visible.

Three readings fit this evidence, and it rules out none of them:

1. Build C with those costs, telling the user on the external display how to get the laptop's monitor
   back.
2. Spike a variant first, such as the tab as an ordinary window on the laptop with only
   the popup fullscreen. Nothing here tested that.
3. Treat the focus results as the rule's "misbehave", shelve C, and keep A (done in
   step 3) as the browser's multi-monitor.

The maintainer chose to run step 8 again before deciding (2026-09-27), since every
reading but the third needed to know what a tab hidden for minutes does. It did not
rule C out: throttling costs C a move of the presenter and the sweep off the tab, and
leaves the two macOS focus costs as the question. The decision is the maintainer's.

## Spike 3: Cmd+Tab back, and what brings both screens back (2026-09-28)

The question: after Cmd+Tab to an application on the tab's screen (the terminal on the
laptop) and back, which of C's windows are showing, and can any layout or call bring
both back? A scratch page next to spike 2's harness (`cmdtab.html`) sets up four
layouts, the tab being the session's window and the companion the one it opens:

1. both fullscreen, the tab on the laptop: item 5 as built;
2. both fullscreen, swapped: the tab on the external display, the companion on the laptop, so that
   the window left behind is one the tab opened, which it may raise;
3. the tab an ordinary maximised window on the laptop, the companion fullscreen on
   the external display;
4. both ordinary windows, the companion filling the external display.

Each can "auto-raise": when Chrome comes back with one window hidden, the one showing
calls `focus()` on the other.

**Method.** The maintainer ran layout 1 by hand once;
then a harness ran every layout with nobody at the keyboard. It drives its own Chrome
over the DevTools protocol, where an evaluation with `userGesture` counts as the click
that `requestFullscreen` and `window.open` need, and presses Cmd+Tab through macOS's
HID event tap. It judges each round from macOS itself: the window list
(`CGWindowListCopyWindowInfo`, on screen or not) and the Space each display shows
(SkyLight's `CGSCopyManagedDisplaySpaces` and `CGSCopySpacesForWindows`, which no
public API offers), with Chrome's own visibility and focus beside them. Before each
round it brings the terminal forward, then both of its windows back (DevTools'
`Page.bringToFront`), clicks the window the round leaves from, and checks that window
has the keyboard; a round then is Cmd+Tab, 2 s, Cmd+Tab, 3.5 s, and a reading. The
harness and its desk tool, like spike 2's, are not kept in the repository.

**Is a scripted Cmd+Tab a real one?** With one Chrome window, ordinary or fullscreen,
every variant brought it back with the keyboard, 5 of 5 each: Command held 60 ms or
400 ms (long enough for the switcher's panel), the HID or the session tap, System
Events. The first full run was void: with another Chrome running too,
Cmd+Tab's previous application was not the terminal, and it came back to a Chrome with no
key window; bringing the terminal forward before each round fixed it. With two fullscreen
windows (layout 1) the scripted press still never brought the laptop back, leaving
from either screen, under every variant and with 8 s away, where the maintainer's
physical press did 3 times of 3 leaving from the laptop. So in that one layout the
scripted press is more pessimistic than a real one, for a reason not found; the
decision rests on layout 3, which passed under the scripted press.

| Layout | Left from | Cmd+Tab back shows | Fullscreen afterwards |
|---|---|---|---|
| 1, by hand | the laptop | both, 3 of 3 | kept |
| 1, by hand | the external display | the external display only, 2 of 2 | kept |
| 1, scripted | either | the external display only, 4 of 4 | kept |
| 2, scripted | either | the external display only, 2 of 2 | kept |
| 2, scripted, auto-raise | either | both, 2 of 2 | **ended in both windows** |
| 3, scripted, with or without auto-raise | either | both, 4 of 4 | kept (the external display) |
| 4, scripted | either | both, 2 of 2 | none to keep |

**`focus()`, measured.** On the tab, from the companion, whether called by the tab's
script or by a function made in the companion's realm: nothing, the tab stayed hidden
and both windows fullscreen (by hand once, by the harness once). On the companion,
from the tab (layout 2's auto-raise): the companion came back and fullscreen ended in
both windows, which is `ForSecurityDropFullscreen` as item 5's never-call list reads it
from Chromium's source. After both windows had left fullscreen, three calls on the
companion from the tab did not bring it back within 2 s (by hand; not looked into).

**What layout 3 costs.** The tab's viewport was 1800x1043 CSS px, maximised on the
laptop, against 1800x1130 fullscreen; the external display kept 3840x1600. Layout 4 cost the external display 97
more rows (3840x1503). Keyboard Lock and Chrome's reserved shortcuts are item 6's.

**Decided by the maintainer on 2026-09-28:** layout 3 by default on macOS, with
the tab fullscreen still offered as a per-browser choice and the default elsewhere
(item 6).

## Open questions

- **Settled for C by the maintainer on 2026-09-27**, each as item 5's default:
  - The companion closed mid-session keeps the layout: its monitor's chunks go on being
    reported and nothing draws them, and the status line says so. Reconnecting with
    one monitor was the alternative; an accidental Cmd+W would have been a reconnect.
  - "Use all screens" is offered wherever `getScreenDetails` exists, with the runtime
    checks refusing, with a message, what cannot work (on Wayland, likely every time,
    until a desk pass there).
  - The session bar stays on the tab's screen, at 88 device rows of the laptop's
    monitor.
  - The permission is asked by the first Connect, which then stops; no new control.
  - A bare Command is held back in C only; one monitor and A keep their Super tap.
    Amended by the maintainer on 2026-10-02: on macOS every session holds a bare
    Command back for `TAP_GRACE_MS`, since in an ordinary window a Cmd+Tab away
    arrives as a whole tap before the blur and opened GNOME's Activities
    (`docs/design/2026-09-28-clipboard.md`, decision 12).
- Deployment headers, which this list used to hold as a question, are answered in item
  5 ("Deployment"): nothing in the proxy changes, and what a gateway can do to C goes
  in `remo-proxy/readme.md`.
- Phones and tablets. `window.open` opens a tab there, and the session's tab goes to
  the background; C is already off (no Window Management API), and A is fine.
- Testing. `make test_js` has no DOM and the wasm browser tests cannot open or place
  windows, so the pure helpers are gated and the windows are checked on the desk
  (`docs/test-server.md`). `tools/browser_repro.py` keeps working through
  `window.toggleConnect()` and `#status`.
