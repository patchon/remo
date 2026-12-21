# Design: the tab's monitor follows its window in "Use all screens"

Date: 2026-09-29
Status: done: built in three waves on 2026-09-29 (and the fix its first desk run
found the same day), checked at the desk on 2026-09-29 and 30 ("Checked at the desk", results);
its two questions settled on 2026-09-29 (last section). Item 7 of `docs/design/2026-09-25-browser-multi-monitor.md`,
kept in a file of its own as item 6 is: "item 5", "spike 2", "decision 2" and "the Desk"
below are that document's, and "item 6", "settled 1" and "check 3" are
`docs/design/2026-09-28-use-all-screens-window.md`'s. Revised the same day after a risk
review and a build review, before building.
Names as built: `remote_monitors` became `place_monitors` and
`display_control_monitors` in `remo_core::display::monitors`.
The desktop client this text leans on for precedent was removed on 2026-10-18: what it says of that client is history and no longer applies, and the
page's parts stand as built.

Scope: `remo-core` (one placement function beside `remote_monitors`, doc comments in
`rdpedisp.rs`, two test builders), `remo-wasm` (the `Desk`, the controller, the session
task), `static/` (two pure helpers, the page's wiring, its texts), docs.

In item 6's window mode the tab's screen is an ordinary window, and a window moved or
resized mid-session shows its monitor stretched into the new room with its proportions
kept, because the layout was fixed at login (decision 2). At item 6's by-hand pass the
maintainer found the way of the desktop client of the time (since removed) nicer: it
asked the server for a new size and filled its window. A spike the same day found that GNOME Remote Desktop takes a changed
two-monitor layout mid-session, and the maintainer decided on 2026-09-29: **the window
mode's tab monitor follows its window, stretched only while a change is pending.**

Two rules shape everything below.
- **Ask the server only for a change the window needs, one request at a time.** GNOME Remote Desktop
  answers every layout it is sent by deleting and re-creating the surfaces of both
  monitors, the untouched one included, and a layout identical to the one running
  included (the spike). So nothing is sent for a layout that would not change a
  monitor's size, a request waits for the answer to the one before it, and nothing is
  asked while the window is still changing, so that a drag of any length is one request.
- **The geometry is core's, through the Desk.** The layout a room asks for is core's
  placement, `remote_monitors`' rule with each width rounded as MS-RDPEDISP 2.2.2.2.1
  asks, reached through one new `Desk` method. The page keeps only what it keeps today:
  its window's own numbers, its timers and its texts.

What it costs:
- A change of the tab window's size resets both monitors. Each shows its last picture
  until its new surface's first frame, 213 to 626 ms after the request in the spike, and
  each costs a full frame.
- A window moved without changing size asks for nothing (a decision, "A move alone asks
  for nothing"), so a drag across the border after a move still steps by however far the
  view moved, as item 6 accepted, until the next change of size.
- Every width in a Use all screens layout is even, at login too. A view an odd number of
  CSS px wide at a ratio of 1 gets a monitor one pixel narrower. At login its view's box
  is the view as measured, so that monitor is drawn stretched one pixel across it, as
  every C view's store is drawn over its box; after the window's first placement
  mid-session it shows at its own size, with one CSS px of the stage's black beside it.

## The decision, and the spike

The spike ran unattended on 2026-09-29 against GNOME Remote Desktop 51.0 on testhost (Fedora 45,
GNOME Remote Desktop, Mutter and GNOME Shell 51.0, libopenh264), with an untracked
example driving `RdpSession` directly; its numbers are below. It sent item 6's window-mode login layout (monitor 0
3600x1998 at 200%, primary at (0, 0); monitor 1 3840x1600 at (3600, -340)), then 21
mid-session layouts through `RdpSession::request_monitor_layout`, at the greeter and in
the test account's logged-in GNOME session. There were three kinds of change:
monitor 0 grown to 3600x2172 (a), monitor 0 shrunk to 2400x1332 with monitor 1 moved to
(2400, -340) (b), and monitor 1 alone moved to (3600, -300) (c). The login layout went
back between them, and once first as a no-op.

What it measured:
- **Every request was answered with exactly the layout asked**, in order, by an RDPGFX
  ResetGraphics 181 to 335 ms after the request returned. The first frame on each new
  surface followed 213 to 626 ms after the request. For comparison, a one-monitor resize
  of the desktop client of the time, since removed, was answered in 110 to 135 ms
  (measured 2026-09-23).
- **The session carried on**: frames on both surfaces and keys on both monitors after
  every change, pointer input after (c), and a full logout after 16 changes. GNOME Remote Desktop,
  GNOME Shell and Mutter logged no error, and no "closing connection" or "Terminating
  session", in any of the 21.
- **Every change tears down every surface**, the no-op and the position-only (c)
  included: `DELETE_SURFACE` for each, the ResetGraphics, `CREATE_SURFACE` and
  `MAP_SURFACE` with new ids, and a full frame on each.
- **Requests in quick succession collapse to the last**: (a) then (b) 150 ms later gave
  one ResetGraphics, for (b), 181 ms after it, and (a), (c) and the login back to back
  gave one, for the login. No resize came for a request that was superseded.
- Which monitor GNOME made primary varied at the greeter from one run to the next, with
  the same layout, a known limit: GNOME's own monitor arrangement need not follow the
  layout sent. The surfaces and parts matched the request every time.

What it read (GNOME Remote Desktop at [8ef46be7](https://gitlab.gnome.org/GNOME/gnome-remote-desktop/-/commit/8ef46be70ff55433576238955c18111eacd756b8), the installed version):
- `disp_monitor_layout` (`grd-rdp-dvc-display-control.c`, 102) terminates the session,
  `ERRINFO_BAD_MONITOR_DATA`, for a layout PDU before the caps, for more monitors than
  MaxNumMonitors, and for a layout its monitor config refuses: a side outside 200..8192
  (`write_sanitized_monitor_data`, `grd-rdp-monitor-config.c` 61), an overlap
  (`verify_monitor_config`, 170), or no monitor at (0, 0) (148). It asks for no even width.
- `submit_new_monitor_config` (`grd-rdp-layout-manager.c`, 541) replaces a config still
  pending, which is why quick requests collapse.

What it did not determine, and this design does not rest on: whether the pictures after
a change are pixel-exact, the pointer's exact mapping after a change, GNOME's own logical
monitors (the scale GNOME Remote Desktop gives monitor 0 after a change among them: the spike's
screenshots suggest the 200% was kept, which nothing measured), a change in the number of
monitors or of the scale, GNOME Remote Desktop's screen-share mode, and the browser path. The browser path
and monitor 0's scale are the desk check's ("Checked at the desk").

### Decision 2, reopened for the window mode only

Decision 2 set the layout up before connecting, because "the greeter never opens display
control, so a layout asked for mid-session would have to be asked for again after every
redirect". The spike's greeter answered every request. What never opens display control
is GNOME Remote Desktop's system connection, the one before the first redirect (found 2026-09-23: "a
resize during its system session (which never opens display control)").
So a layout asked for during that connection cannot go out on it, and goes out with the
redirected login instead ("Redirects", below).

Decision 2 still holds for "Two monitors in this window" (A) and for the fullscreen
choice: neither has a window that changes size mid-session. Only the window mode's tab
monitor follows its window, and the companion's monitor stays as it was measured at
login in both modes ("The companion's window").

## What asks for a new layout

### Which changes of the tab's window

Nothing new is measured. Item 6's `remeasureTab()` already runs whenever the tab's six
window numbers change (`tabWindowChanged()`), and places the tab's view with
`desk.view_measured(0, room)`: at the end of each settle of the tab's `resize`, at
`currentscreenchange`, at the tab's `visibilitychange` to visible, once at go-live, at the
stage's own `pointermove` and `pointerdown`, and at every input event of either view.
Item 7 adds one thing there: every placement that succeeds is reported to the page's
follower (`layoutFollower`, below), which asks the Desk, a little later, whether the
rooms now ask for another layout. A placement that fails takes the view away, as in
item 6, and asks for nothing.

Of the changes item 6 lists, those that change the room's size ask for a new layout:
- the window resized, including maximised, and a resize from the top or left edge, which
  moves the room as well;
- a Chrome bar that pushes the page down, or a side panel: each is a `resize` of the
  viewport, so a new room. With 40 CSS px more above the page, the room is (0, 210, 1800,
  959) and the layout (0, 0, 3600, 1918) and (3600, -420, 3840, 1600), where the view was
  letterboxed at (36, 210, 1727, 959) in item 6.

A window moved without changing its size asks for nothing ("A move alone asks for
nothing"). A window moved off its screen, zoomed, too small, or refused by the Desk
takes the view away, as item 6 has it, and asks for nothing while the view is away.

### When: once the window has stopped changing

A layout is asked for once the tab's window has stopped changing, by rules that exist
already.
- **The settle.** A resize reaches `remeasureTab()` only through `tabWindowSettled()`:
  once `settleWindow` has seen the window quiet for `SETTLE_QUIET_MS` (300 ms), or at
  `SETTLE_MAX_MS` (2 s, `input.mjs`) while it keeps changing (item 6). A quiet settle's
  placement is checked at once (`flush`, below): a second 300 ms on top would leave Use
  all screens a third of a second behind Fit for the same drag.
- **The debounce.** Every other placement, at an input event of either view, at
  visibility, at go-live, after an answer, and at a settle that ended at its cap, starts
  or restarts a check 300 ms later: `RESIZE_DEBOUNCE_MS` in `static/index.html`, the pause
  the one-monitor page's Fit waits, as the desktop client of the time did (its
  `RESIZE_DEBOUNCE`, "change both or neither"; that client was removed since). Item 7
  reuses the constant rather than adding a second 300.
- **Never mid-drag.** A check does not ask while a settle of the tab's window is under
  way (`tabSettling`, item 6's flag) or while a button is held in either view ("Keys,
  buttons and the cursor"): it answers `'later'`, and is tried again 300 ms on, or at
  once when the settle ends quiet. `tabWindowSettled()` ignores `settleWindow`'s `quiet`
  and places the view at a capped settle too, so a drag that outlasts `SETTLE_MAX_MS`
  gives a placement every 2 s, and an input event in either view mid-drag gives one as
  well. Each of their checks finds `tabSettling` set, since the resizes that keep coming
  start the next settle within the 300 ms, and so a drag of any length is one request,
  after its last settle. The one-monitor Fit is debounced on the resize events
  themselves and has no cap, so it never had this case.

From the spike's numbers, the new pictures arrive about half a second to a second after
the window last changed: 300 ms of settle, 181 to 335 ms to the ResetGraphics, and the
first frames 213 to 626 ms after the request. The browser adds the proxy's hop and
WebCodecs' decode, which the desk measures and records rather than judges.

### One request at a time, and the latest wins

One request is in flight at a time, as `resize_plan`'s `Asked` had it in the desktop
client of the time, since removed. While one waits for its answer, a change of the window
only marks a check as due. The answer, or five seconds without one, ends the wait, and
the check that was due runs then, asking for the layout the rooms ask for at that moment.
So the latest window wins, and nothing sent is ever superseded on the server's side,
where the spike measured a collapse only for requests within 150 ms of each other.

**Nothing is asked from Connect until the login's first `onResize`,** nor from a redirect
until the redirected login's first (`Redirects`). The follower starts held, as a redirect
leaves it, and the first `onResize` releases it. `connect()` resolves when the first login
returns and before the task reads its first event (`session.rs`), but the page's own
comment at doConnect has an `onResize` able to come first, and the Desk's go-live
placement can come either side of it. Held, a change made during the login is asked for
after the login's own resize, which is then never taken for the answer to a request made
before it. A session whose server sends no ResetGraphics, one without RDPGFX, is never
released, which is right: MS-RDPEDISP's only answer is a ResetGraphics (below), so such a
server could not answer a layout either, and the view stays stretched as in item 6. It
draws and takes the pointer all the same, by the layout asked for, which the page seeds
its parts with at Connect (item 5, "Before the first `onResize`"; R2-06 of
`docs/audit/2026-11-06-release-review/`).

The answer is the next `onResize`, whatever it holds, since MS-RDPEDISP has no
acknowledgement: its only server-to-client PDU is the caps (2.2.2.1), and a layout
(2.2.2.2) is answered, when it is, by an RDPGFX ResetGraphics on another channel. That is
the page's rule for one desktop, "settle by what comes back" (`settleResize`), as it was
the removed desktop client's `resize_landed`.

In three cases a resize that is not the answer is taken for it. Each costs a status line
that is wrong until the real answer comes, settles the request and clears the line. They
are recorded rather than guarded against:
- A server that sends a ResetGraphics of its own while a request is in flight. GNOME Remote Desktop sent
  none in the spike but for requests.
- A request whose `relayout` reaches the wasm after a redirect began, so that the
  redirected login carries the old layout ("Redirects"): that login's first resize is the
  old layout, `settleResize` holds it to the new one and says `the server chose …`, and
  the request goes out over display control once it is ready and is answered later.
- A late answer to a request whose five seconds ran out, arriving while a newer request
  waits: it ends the newer one's wait, and its parts are held to the newer layout.

### Never an unchanged layout

The Desk answers "nothing to ask" (`undefined`) unless a monitor of the layout the rooms
ask for has another size than the same monitor in **both** of these:
- the layout last asked for, so a server that answered a request with another size, or
  did not answer it, is not asked the same thing again after every `onResize`, which
  would reset both monitors each time. The page's `applyDisplayScale` has no such memory
  for one desktop and, from reading it, would ask again after every resize a server
  answered with another size; C does not copy that;
- the parts last served, so a window put back to the size that is running asks for
  nothing, even when a request for another size was left unanswered.

This was `display_request`'s rule in the desktop client of the time, since removed ("a
server need not answer a request that changes nothing"), over a layout instead of a
size, and it is the Desk's, so the page has no comparison of its own.

### A move alone asks for nothing

A window moved without changing size keeps its monitor, and nothing is sent. This is a
decision of this design, with the maintainer's question below ("For the maintainer", 1).
- **What a move changes.** Only where the monitors meet. `remote_monitors` places the
  companion against the tab's monitor along the edge their screens share, offset by the
  distance between the views' corners, so a move of the tab's window along that edge
  moves the companion's monitor on the remote desktop, and a move across it changes
  nothing at all: side by side, spike 2's window's layout puts the external display at (2400, -384),
  and the same window 20 CSS px lower at (2400, -424).
- **What following it would cost.** A reset of both monitors, 0.2 to 0.6 s without new
  pictures on either screen and a full frame each, for a change nobody sees but at the
  border. And no event reports a move (CSSOM View 13.1 fires `resize` only for a new
  viewport size; Window Management 3.3.4 fires `currentscreenchange` only for a new
  screen), so the move would be noticed at the next input event, and the reset would come
  300 ms after the user started working in the window just moved.
- **What not following it costs.** Item 6's step across the border: after a move, a drag
  carried across lands higher or lower on the other monitor by however far the view
  moved, in that monitor's pixels. The pointer stays under the real one on both screens,
  since `retarget_pointer` moves a position to the view it is over by where the views
  are now. Item 6 accepted the step (settled 1).
- **It is corrected at the next change of size**, which sends the whole layout from where
  the windows are then, positions included. The stretch, which is what the maintainer's
  decision is about, never follows from a move: a moved view keeps its size.

## The layout asked for

### From the Desk, by core's placement

`desk.follow(0)` answers the layout for the tab's room, in the shape of `desk.monitors()`,
or `undefined`. It is core's placement over one `LocalDisplay` per view, as `Desk::new`
builds its layout: each view's screen as given at login as `bounds`, its ratio, and as
`window` its **room**, the rectangle `view_measured` last placed the view in (the view
measured at login, until then). The companion's room is its fullscreen view at login,
since it is never measured again. With the tab as the primary (the page always passes
`primary: 0`), the tab's monitor stays at (0, 0), and the companion's is placed against
it.

The worked numbers below are the real `Desk` at item 6's head (the desk harness's
`deskcalc`) logged in with each room as the tab's view, which is the placement
`follow` makes; the odd widths are then rounded as the next section says. The wasm track
pins them in `desk.rs` after checking them against its own build.
- Item 6's login, the tab maximised on the laptop: (0, 0, 3600, 1998) at 200% and (3600,
  -340, 3840, 1600). At login's room `follow(0)` answers `undefined`.
- Spike 2's window, (22, 61) 1200x1086, room (22, 192, 1200, 955): (0, 0, 2400, 1910) at
  200% and (2400, -384, 3840, 1600), union 6240 x 2294, parts (0, 384, 2400, 1910) and
  (2400, 0, 3840, 1600).
- The same window 20 CSS px lower, room (22, 212, 1200, 955): the placement would put the
  external display at (2400, -424) with every size the same, so `undefined`.
- 40 CSS px more chrome above the page, room (0, 210, 1800, 959): (0, 0, 3600, 1918) and
  (3600, -420, 3840, 1600), which is item 6's own number for that case.
- The tab maximised on the external display and made smaller, room (2000, 200, 1920, 1000) at a ratio of
  1: (0, 0, 1920, 1000) and the laptop's (-3600, -161, 3600, 2260) at 200%, placed to
  the left of the tab's monitor.

### Every width even, and still no overlap

MS-RDPEDISP 2.2.2.2.1 says a monitor's `Width` "MUST NOT be an odd value", and
`build_monitor_layout` refuses an odd width before sending (`rdpedisp.rs`). Client
Monitor Data at login has no such rule (MS-RDPBCGR 2.2.1.3.6.1), which is why
`remote_monitors` rounds nothing and item 6's check 3 found GNOME Remote Desktop drawing odd monitors to
their last row and column. At a ratio of 2 every width is even already. At a ratio of 1
it is the view's CSS width, which can be odd: with "Match display density" off anywhere,
and with the tab on the external display at any density.
- **Core gains `display_control_monitors(displays, primary, high_dpi)`** in
  `remo-core/src/display/monitors.rs`: `remote_monitors`' placement, moved into one
  private function, `place_monitors`, that both call, with each monitor's size passed
  through `nearest_legal_size` (`rdpedisp.rs`, each side clamped to 200..=8192 and the
  width rounded down to even) **before** any monitor is placed.
- **Rounding before placing keeps the guarantees.** Every neighbour is placed against
  the rounded edge, so monitors that touched still touch, and `clear_of` checks overlap
  with the rounded sizes, so the placement's proof that no two monitors overlap in a
  layout `MonitorLayout::new` accepts carries over as it is. Rounding a layout after it
  was placed would instead leave a one-pixel gap beside every narrowed monitor. Overlap
  matters here more than at login: GNOME Remote Desktop terminates the session over one, at login and over
  MS-RDPEDISP alike, and neither core nor `MonitorLayout::new` checks for one. The
  guarantee stays the placement's, as CLAUDE.md has it, proved by its property.
- With "Match display density" off, spike 2's room one CSS px wider, (22, 192, 1201,
  955), gives (0, 0, 1200, 955) and (1200, -192, 3840, 1600), where `remote_monitors`
  gives 1201 and puts the external display at 1201. With the tab on the external display, a room 1921 wide gives a
  monitor of 1920, and the laptop's monitor to its left stays at -3600, since it is
  placed against the tab's left edge.
- **Use all screens uses it at login too.** `Desk::new` builds its layout with
  `display_control_monitors`, so the layout asked for mid-session never differs from the
  login's by parity alone: otherwise a tab window 1201 wide at login, and left at that
  size, would ask for a layout at its first placement that changes a width by one pixel,
  and reset both monitors for it. Item 6's numbers stand, since none of its widths is
  odd (1800, 3600, 3840; its odd sides are heights, 999 and 1439, which MS-RDPEDISP
  leaves alone). What changes is a login whose view is an odd number of CSS px wide at a
  ratio of 1: its monitor is one pixel narrower, drawn over the view's box as measured
  until a placement (the costs, above).
- `remote_monitors` was unchanged then, and the desktop client of the time, since
  removed, kept it for its `--multimon`, whose windows were fullscreen and which never
  sent a layout mid-session.
- `wasm_one_geometry.rs`, and the same guard in that client, gain `fn
  display_control_monitors(` and `fn place_monitors(` in their lists of core's display
  items, in the commit that adds them, so neither frontend could declare a copy.

### The primary, the scale

- The primary is the tab's monitor at (0, 0), as at login, which MS-RDPEDISP 2.2.2.2.1
  and GNOME Remote Desktop both require ("No suitable primary monitor").
- Each monitor's scale is its display's, as at login: `PixelRatio::desktop_scale` with
  "Match display density", none without. A view cannot change its ratio mid-session,
  since the Desk refuses a view that is no longer on the screen it was measured on. So no
  second rule for the scale is written: the page hands the percent over as `connect()`
  does, and the wasm turns it back with `login_scale` through `MonitorRequest::monitor`,
  never through `DesktopSize`'s `DisplayScale::from_ratio`, which is a known copy.
- A monitor with no scale goes out as 0 and 0, which 2.2.2.2.1 says the server "MUST"
  ignore unless both are in range. GNOME Remote Desktop then takes a preferred scale of 1.0
  (`grd-rdp-pipewire-stream.c`, 394, the spike's reading), which for a monitor at a
  ratio of 1 is what login gave it.
- Whether GNOME Remote Desktop keeps monitor 0's 200% after a changed layout was not measured: the spike
  sent it with every request, and only its downscaled screenshots suggest it was kept.
  This design writes no second scale rule on that, and the desk check reads GNOME's own
  scale for monitor 0 before and after every followed change; a lost 200% stops the
  merge ("Checked at the desk").

## Meanwhile, and when the answer comes

**Meanwhile, item 6's stretch.** Between the placement and the answer, the tab's view is
what item 6 makes it: `view_measured` fits the picture the view shows into the room with
its proportions kept, letterboxed in the stage's black, with the pointer mapped through
the stretch. One thing changes in the fit: its proportions are those of the part the view
shows, the last `onResize`'s, not the view's at login; and while the view has no part
(before the first `onResize`, or when the server served no monitor for it) those of the
monitor last asked for. So while a change is pending the view shows the old part
stretched, and once the new part arrives the same room fits it exactly. At item 6's
numbers the two are the same proportions: 3600 x 1998 is 1800 x 999 at a ratio of 2, so
every pin of item 6's fit holds.
- The bar's status line says `resizing the monitor in this window to 2400 × 1910…`, the
  monitor's size in device pixels, as the one-desktop path names its size.
- The overlay's `layout sent` row and its `monitor N` rows show the layout asked for, from
  the moment it is asked.

**The answer is the next `onResize`.** MS-RDPEGFX 3.3.5.14 asks the client only to resize
the Graphics Output Buffer at a ResetGraphics, and says nothing of surfaces. Core forgets
every surface at every ResetGraphics anyway (`on_reset_graphics`, `rdpgfx/mod.rs`), and
GNOME Remote Desktop deletes each one before it and creates new ones after it (the spike). So in C every
`onResize` is new surfaces, and `allScreensResize` does this:
1. `sizeSettled` holds the parts against the layout last asked for, not the login's
   (`sessionLayout`, below): parts as asked clear the `resizing…` line, and anything else
   says so with `settleResize`'s texts (`the server chose W × H for the 2 monitors`, `the
   server gave 1 of 2 monitors, W × H`).
2. `desk.set_parts(parts)`, as today.
3. Each view's canvas store takes its part's size. A view whose store changes size from
   one it had **keeps its picture with its proportions**: the old picture is drawn into
   the new store at `desk.carry(i, oldWidth, oldHeight)`, the Desk's fit of the old
   store's size into the new part, with the stage's black around it, and nothing else of
   it is drawn. Once step 5 has made the view's box fill its room, that rectangle is
   where the letterboxed view was, to within a device pixel, so nothing moves until the
   first new frame lands: at spike 2's numbers the old 3600 x 1998 picture goes into the
   new 2400 x 1910 store at (0, 289, 2400, 1332), which in a box of 1200 x 955 CSS px is
   where the view showed it, 144 CSS px down. A stretch over the whole store, as
   `applyCanvasSize` carries the one-desktop canvas, would instead have squashed it by
   43% for up to about 0.4 s, since the one desktop's canvas was already stretched to its
   window by `fitCanvasToWindow` and this box was letterboxed. The carry is one function
   the two share, `carryPicture(canvas, width, height, rect)`, `rect` the whole store for
   one desktop and the Desk's rectangle for C, and its temporary canvas is made by the
   canvas's own document. The companion's part keeps its size in every case above, so
   its store is untouched and its old picture stays until its new surface's first frame.
   A store of 0 x 0 carries nothing: at login, and for a view the server served no
   monitor.
4. **Every decoder is dropped, at every `onResize`**, not only when a store changed size,
   as item 5 wrote it. With today's condition a position-only change would leave the old
   surfaces' decoders open for the rest of the session, their rows in the overlay with a
   last picture growing older, and a late picture of an old surface drawn at its old
   origin through the new parts. `video.dropAll()` reports every chunk still pending through
   its ledger, which core needs, since it keeps waiting for a deleted surface's frames
   (`awaiting_decode` is not cleared at a reset). At login there are no decoders yet, and
   at a redirect they were dropped at `redirecting`, so the drop costs nothing there. The
   new surfaces configure themselves from GNOME Remote Desktop's full frame on each, which the spike saw,
   so nothing asks for a keyframe.
   - Read, not measured: core queues a ResetGraphics' resize before every H.264 chunk of
     the same drdynvc message (`queue_drdynvc_events`, `client/mod.rs`), including a
     chunk whose WTS1 came before the ResetGraphics on the wire, and `surfaceDecoders`
     opens a decoder for any surface it does not know. Such a chunk would open a decoder
     for a deleted surface after the drop. The spike saw `DELETE_SURFACE` before every
     reset but did not look at message boundaries. The desk check counts the surfaces
     the overlay lists after each answer (two, both new); if an old one ever shows, core
     delivers the chunks that precede a reset before its resize, in a commit of its own
     with its test first. Read since, in grd-51's `grd-rdp-dvc-graphics-pipeline.c`:
     `reset_graphics` asserts the surface table is empty (`g_assert
     (g_hash_table_size (graphics_pipeline->surface_table) == 0)`), so GNOME Remote Desktop deletes every
     surface before a reset, and it ends each frame before it deletes; core's hold of an
     unplaced frame (below, "Found at the desk") hands on what it held at the END_FRAME,
     so with GNOME Remote Desktop no held frame reaches the page after the reset's resize. A server that
     deletes a surface inside an open frame would reach this note's case again.
5. When the tab's store changed size from one it had, the tab's view is placed again,
   through item 6's `remeasureTab()`: `tabMeasure` is cleared and `tabWindowChanged()`
   called, so item 6's one test of the mode, the live session and the visible tab still
   guards it. The same room now fits the part exactly, and the box fills the room; a part
   the server did not serve places the view by the monitor last asked for. With the tab
   hidden, `tabMeasure` stays cleared, so its `visibilitychange` to visible places it. A
   part of the same size fits as it did, so a position-only change or a redirect's
   repeated layout places nothing. **A store that was 0 x 0 places nothing**: at the
   login's first `onResize` the view's box is the view as `measureWindows` measured it,
   or as the go-live placement put it, both for the monitor as asked, and item 6's runs,
   whose fake Desk has no fit for a run that gives it none, keep their counts of
   `view_measured`. The comparison is the one the store's already makes, of the server's
   two numbers, and no geometry. An answer that lands while the tab's view is away leaves
   the picture under its note in the old box's proportions until the view is placed
   again, at its next measure; accepted, since the note covers it (found by the page
   track's review).
6. The follower is told (`answered`), which ends the wait, releases a hold, and runs a
   check that was due. When step 5 placed the tab's view again, that placement was a
   `changed()`, so the due check runs `debounceMs` after the answer, not at it.

**The scaled line.** Item 6's standing line said the monitor was scaled whenever the
view was not its size at login. It now says so only while the view shows its part at
another size than the part's own, which is the Desk's to say (`desk.view_scaled(0)`:
the fitted view against `PixelRatio::window_size` of the part at the ratio the monitor
was asked at), and nothing is pending (the follower is idle). Its text changes, since a
reconnect is no longer the way to a monitor the window's size: `the monitor in this window
is scaled to fit it: the server did not give it the window's size`, which states what the
server did, not why. At a ratio of 2 the fit of a served part into the room it was asked
for is exact, and at a ratio of 1 with an odd width it is the part's own size, one CSS px
narrower than the room, so neither reads as scaled. A room whose device size core clamps
to 8192 is not scaled either: the part is all the server may give, and the view shows it
at its own size with black beside it. At ratios whose device sizes do not come back to
the same CSS size (1.5, say) the fit can be a CSS px off the part and read as scaled; the
displays in the two-display setup are at 1 and 2, and no other ratio has been tried.

## A server that ignores or refuses

The page cannot tell a refusal from silence. The wasm refuses before sending what core
refuses (an area over the caps, a layout the session has no channel for), and logs it at
`warn`, as it does for one desktop; it holds a request display control cannot take yet
("Redirects"); and a server that drops the PDU says nothing. So every failure is the same
five seconds (`RESIZE_WAIT_MS`, "long enough that anything past it is a server that is
not going to answer at all"):
- the console warns `no resize from the server for the layout asked`, and the status line
  says `no answer for the monitor in this window; it stays 3600 × 1998`, the tab's part as
  served. It names no server decision, since the request may never have left the wasm;
- the view stays stretched, which is item 6's behaviour, and the standing line says so
  after the next writer that clears the status line (a redirect's `connected`);
- the Desk does not ask for that layout again ("Never an unchanged layout"). The next
  change of the window's size asks for its own, and a window put back to the size served
  asks for nothing;
- there is no fallback to a reconnect, where the desktop client of the time (since
  removed) had one: the page never
  reconnects on its own, and a reconnect is the user's (the bar's Disconnect, then
  Connect).

## Redirects

A layout asked for goes out at the next redirected login as well, **from the moment the
page asks**, whether or not it was sent or answered. That was the desktop client's rule
for a resize, "a pending resize wins" (`reconnect_size`, in that client, since removed),
and the lesson CLAUDE.md records of
2026-09-22, when a desktop the user had resized snapped back to the login size at the next
redirect.
- **In the wasm**, the session task keeps its login whole and gains
  `SessionLogin::relayout(&[MonitorRequest])`: checked by `MonitorLayout::new`, it replaces
  both `requested`, which every `onResize`'s parts are matched to, and the options every
  redirected login is made from (`monitors`, the union as `width` and `height`, the
  primary's scale), by the same code `login_options` uses at connect. `LoginOptions::follow`
  then clones it into each redirected login, unchanged.
- **Held until display control is ready.** GNOME Remote Desktop terminates a session on a layout PDU before
  its caps (`disp_monitor_layout`), and core refuses to build one then. So a request made
  while `RdpSession::display_control()` answers `NotOpened` or `CapsPending` is held, the
  latest replacing an older one, and sent once it answers `Ready`, checked after every
  event the session reads, since the caps arrive through `recv_event` like any other PDU
  and frames follow them. `NoDynamicChannels` is a `warn`, as for one desktop. The browser
  task has no clock of its own, and needs none for this (the desktop client of the time,
  since removed, answered the same states with a 250 ms retry).
- **A redirect drops a held request**: the redirected login's Client Monitor Data already
  carries it. Whether GNOME Remote Desktop's system connection sends a resize at all is not something this
  rests on: if it does, a window changed during it is asked for, held there, and carried by
  the redirect into the greeter's login; if not, the follower is still held at the
  redirect and asks after the greeter's first resize.
- **In the page**, `allScreensRedirect` tells the follower (`redirected`): the wait for an
  answer ends without the no-answer line, since the answer would belong to a closed
  connection, and checks are held until the redirected login's first `onResize`, as at
  Connect. Any change made meanwhile is asked for then. Item 7 edits `allScreensRedirect`
  and not `onStatus`, whose lines the clipboard's wave 4 edits.
- Input queued during a redirected login is read after it. With the clipboard's
  decision 7 (`docs/design/2026-09-28-clipboard.md`, its Browser > wasm bullet "Input
  queued during a login") that drops key and button presses and passes everything else on;
  the layout request is not a press, and is passed on. Its `relayout` then comes too late
  for that login's Client Monitor Data, and it is held until that session's display
  control is ready, which is the second of the wrong lines above.

## Keys, buttons and the cursor

- **Keys** are untouched by a layout change: the spike's keys reached both monitors after
  every change, and nothing the page holds refers to a surface.
- **No request goes out while a button is held** in either view (`inputRecord`, which
  gains `heldButtons()` beside `heldKeys`). A reset under a drag moves what the drag
  carries: the parts change under the held button and the next move maps through them. A
  check that finds a button held tries again 300 ms later, until it is let go. A drag of
  the window's own edge holds no button in a view, since the press is on the window's
  frame, not on a canvas; it is the settle that holds that check back.
- **The cursor** keeps its image and its size. `desk.cursor` sizes an image by the ratio
  the view's monitor was asked at, which a follow does not change, and the Desk's cursor
  caches and their keys are untouched: `follow` is a method on the same Desk, never a new
  one, which would start the keys over and let the page take a data URL it kept for an old
  key for a new cursor. Whether GNOME Remote Desktop sends its pointer images again after a ResetGraphics
  was not measured; if it does, they replace the kept ones by index as any update does.
- **The pointer** maps through the old parts until the answer, stretched (item 6), and
  through the new ones after it. After a followed change the view fills its room, so the
  one-in-three columns item 6 recorded for a view shrunk below its part are gone once the
  answer lands.

## The follower's clocks

CLAUDE.md keeps what C needs off the tab's own clocks: with the tab hidden its timers wake
once a minute after the first. In the window mode the tab is often hidden: covered,
minimised, or behind another tab, while the companion is in use. The follower's debounce,
its 300 ms retries and its five-second wait are all timers, and on the tab's clock alone a
check armed just before the tab was hidden, or a retry while a button is held in the
companion, could run up to a minute late; so could the five seconds, and with them the
next request, since a request in flight holds every check behind it.

So the follower's timers run on either clock: `eitherClock(clocks)` (`input.mjs`) sets
each timer on the tab's clock and, while the companion is open, on the companion's as
well, called as a method (`popup.setTimeout`), and whichever fires first runs it and
clears the other. That is the ledger sweep's rule, a second clock on the companion
(item 5, "The ledger sweep"), for one-shot timers: the sweep can tick on both because it
reports each chunk once, and a timer is made to run once by clearing its twin. A
companion closed with a timer pending leaves the tab's to fire. The follower reads no
time of its own, so the two windows' time origins do not meet.

## The companion's window

The companion's monitor follows nothing, as in item 5: its window is fullscreen, so its
size changes only when it leaves fullscreen, which takes its view away with `click to
return to fullscreen` until it measures as at login again (`view_back`), or when its
screen changes. `follow(0)` places the companion by its room, its view at login, gone or
not: a companion out of fullscreen comes back only where it was measured, so a layout
asked for meanwhile is right for it. `follow(0)` answers nothing while the tab's own view
is gone.

The screens changing mid-session is item 5's, said and nothing else. In the fullscreen
choice its line stays `the screens changed; this session keeps its layout until you
disconnect`. In the window mode that is no longer true of the tab's monitor, which follows
its window as long as its screen is the one it was measured on (a screen that changed
takes the tab's view away at its next measure, with item 6's notes). So the window mode's
line says only what holds whatever changed: `the screens changed; the monitor on <label>
stays as it was measured until you reconnect`, `<label>` naming the companion's screen as
`allScreensOther` does.

## The fullscreen choice is item 5's, and A is step 3's

- In the fullscreen choice nothing here asks: `remeasureTab()` is reached only through
  `tabWindowChanged()`, whose first line returns outside the window mode, and it is the
  one place a placement is reported to the follower. So `desk.follow` and
  `request_monitor_layout` are never called, and every item 5 run holds with its mode
  stated and none of its assertions changed. Three changes reach it, none of which its
  runs read: the unconditional drop of decoders at `onResize` (the item 5 runs that send
  a second `onResize` hold what reaches the wire); the carry, which there happens only
  when a server serves a part at another size mid-session, which nothing there asks for,
  and which keeps the old picture where the store would have been cleared; and C's login
  rounding an odd width, which item 5's fullscreen views never have on the two-display setup (1800 and
  3840 CSS px).
- "Two monitors in this window" (A) keeps decision 2: its layout comes from `displayLayout`,
  whose sizes are even already, and no window change asks for anything.
- One desktop is unchanged, but for `applyCanvasSize` carrying through `carryPicture` with
  the whole store as its rectangle, which draws what it drew.

## The wasm

The wasm's part is built in two waves ("Build order"): the methods nothing calls yet, and
then the two changes to what the page already calls.

### The Desk (`remo-wasm/src/desk.rs`, `lib.rs`)

Added in wave 2, called by nothing on the page until wave 3:
- **It keeps** `primary` and `match_density`, which it was given and did not keep, and each
  view's **room**: the view at login, and the room `view_measured` was given each time it
  placed the view since. Recording the room changes none of `view_measured`'s answers,
  which item 6's tests, unchanged, show.
- **`monitors`** becomes the layout last asked for: the login's, then each layout `follow`
  has answered. `desk.monitors()` answers it, and its doc says so.
- **`Desk::follow(view) -> Option<Vec<MonitorRequest>>`**, glue `desk.follow(view)`,
  an array like `monitors()`'s or `undefined`:
  - `None` while `view` is gone (`windows` differs from `measured`, as `pointer` reads it);
  - otherwise the layout `display_control_monitors` makes of every view's room, with
    `primary` and `match_density`, checked by `MonitorLayout::new` (`None` if it refuses,
    logged at `debug`);
  - `None` when every monitor has the size of the same monitor in the layout last asked
    for, or in the parts last served, all of them served;
  - otherwise that layout, which becomes the layout last asked for.
  - A `view` that is not the index of a view throws, naming `view`, as every method does.
- **`view_scaled(view) -> bool`**, glue `desk.view_scaled(view)`: whether the view's last
  placement shows its part at another size than `PixelRatio::window_size` of the part at the
  ratio its monitor was asked at. False for a view with no part or a view that is gone.
- **`carry(view, width, height) -> Option<(i32, i32, u32, u32)>`**, glue
  `desk.carry(view, width, height)`, `{ left, top, width, height }` or `undefined`: where a
  picture of `width` x `height` goes in the view's store once the store is its part, the
  Desk's `fit` of that size into `(0, 0, part)`. `None` for a view with no part, or a size
  with a side of 0. It is `fit`, the one geometric rule the Desk has that core does not, so
  it adds no rule.

Changed in wave 3, since the page calls them today:
- **`Desk::new`** builds with `display_control_monitors` ("Every width even").
- **`view_measured(view, room)`** changes in two ways, for the same reason, that the view
  becomes its room once the change lands:
  - its fit takes the proportions of the view's part, or, while it has none, of its monitor
    in the layout last asked for (`fit` itself is unchanged). `login_sizes` goes;
  - the room, not the fitted view, is held to 200 CSS px (`MIN_SIDE`) and must lie inside the
    view's screen at login and clear of the other views. A tall, narrow window after a wide,
    short one could otherwise fit an old part's proportions under 200 CSS px and take the
    view away, and with it the request that would have given it a monitor its own shape.
    The fitted view may be under 200 while a change is pending. Its answers are item 6's:
    a rectangle, `undefined` for a room under 200, a throw for the rest, the view gone
    after either of the last two.
  - It still never changes the layout, the parts, the ratios or the cursors. The tests that
    pin decision 2 for it stay true, and `follow` is the one method that changes the layout.

### The controller and the session task (`input.rs`, `options.rs`, `login.rs`, `session.rs`)

All wave 2.
- **`RdpController::request_monitor_layout(monitors)`**, which the page calls with what
  `desk.follow(0)` answered. It reads the array with the reader `connect()` uses for its
  `monitors` (`Fields::monitors` in `options.rs`, made one function both call), and queues
  `InputEvent::MonitorLayout { monitors }` on the one input queue, so it cannot race
  `recv_event`, as `DesktopSize` does. A value that is not a layout throws, naming the key
  (`monitors[0].width`), as `connect()` does: the controller's doc, "None of them can fail",
  gains that one exception, which is a programming error and never a race. A non-exported
  `queue_monitor_layout(Vec<MonitorRequest>)` beside `traffic()` is what native tests call,
  since a method taking a `JsValue` aborts off wasm32.
- **The task**, on `MonitorLayout`: `relayout` ("Redirects"), refusing with a `warn` a
  session that asked for no layout (`monitor layout request for WxH not sent: this session
  has one desktop`) or a layout `MonitorLayout::new` refuses; then send it if display control
  is `Ready`, hold it if `NotOpened` or `CapsPending`, `warn` if `NoDynamicChannels`; a
  refusal from core is `monitor layout request for WxH not sent: …` at `warn`, W x H the
  union, and the session goes on. After every event the task reads, a held request is sent
  if display control is now `Ready`. A redirect drops it.
- `wasm_page_input.rs` gains the variant's arm in its exhaustive replay.

## Core

- `display_control_monitors` and the private `place_monitors` in
  `remo-core/src/display/monitors.rs`, above.
- `rdpedisp.rs`'s doc comments, which item 7 is the first to exercise and which overclaim:
  the module doc's "This client drives one monitor ... `NumMonitors` is always 1";
  `build_monitor_layout`'s "The length is 56 by construction", true only of one monitor
  (two are 96: 8 of header, 8, and 40 each); its two `# Errors` sections, made one; and
  `Monitor::width`'s "MUST be 200..=8192 and MUST NOT be odd", which is the rule for a
  layout sent mid-session, while the same struct carries login monitors that
  `MonitorLayout::new` lets be odd.
- `remo-core/src/testing.rs` gains `display_control_open()` and `display_control_caps(max,
  a, b)`, beside `gfx_channel_open`, the bytes core's own test builds inline, so the wasm's
  session tests can open display control.
- Nothing else: `RdpSession::request_monitor_layout`, `display_control()` and
  `LoginOptions::follow` are used as they are, and `client/mod.rs` is not touched, which the
  clipboard's core-channel and core-session tracks both edit.

## The page

### `layoutFollower` (`static/input.mjs`)

When to ask, as a pure helper with its timers injected, as `debounce` takes them, so
`make test_js` tests it with a hand-driven clock. It is the Use all screens counterpart of
`followWindow` and `requestDesktopSize`'s ask and timer, and reuses their constants rather
than defining its own.

`layoutFollower({ timers, debounceMs, waitMs, check, kept, idle })` answers an object with:
- `changed()`: the tab's view was placed. A check runs `debounceMs` after the last change,
  and a change made after a check has come due starts its `debounceMs` over;
- `flush()`: the window has been quiet for the settle. A check that is waiting for its
  `debounceMs`, or for a retry, runs now; while held, or with a request in flight, it comes
  due instead, and the next `answered()` runs it at once, with no second `debounceMs`;
- `answered()`: an `onResize` came. A request in flight is over, a hold is released, and a
  check that came due meanwhile runs now, unless its own `debounceMs` has not passed yet;
- `redirected()`: the request in flight is dropped with its wait, without `kept`, and
  checks are held until the next `answered()`;
- `stop()`: every timer cleared, nothing pending and held again, as at the start, for
  `closeWindows`, so nothing fires into the next session's bar; it calls nothing, `idle`
  included;
- `busy()`: a check is waiting (for its debounce, a retry, or a release), or a request is
  in flight.

It starts held: a check that comes due before the first `answered()` waits for it. `check()`
is the page's, and answers `'asked'` (a layout went out: a request is in flight, and `kept()`
runs if `waitMs` passes with no `answered()`), `'later'` (the window is settling or a button
is held: try again after `debounceMs`, or at `flush()`), or anything else (nothing to ask). A
check that comes due while a request is in flight, or while held, waits for `answered()`.
`idle()` runs each time `busy()` turns false, except at `stop()`: after a check that asked nothing, after
`kept()`, and after an `answered()` or a `redirected()` that leaves nothing pending, so the
page says its standing line then and nowhere in `check()`.

Nothing makes it ask but `changed()`, and only `remeasureTab()` calls that, so it needs no
test of the mode of its own.

### `eitherClock` (`static/input.mjs`)

`eitherClock(clocks)` answers `{ set, clear }` for `layoutFollower`'s `timers`. `clocks()`
is called at each `set` and lists the `{ set, clear }` pairs to arm, the tab's first; the
handle holds each clock's own handle; the first to fire clears the others and runs the
function once; `clear` clears every one ("The follower's clocks").

### The wiring (`static/index.html`)

- `const tabFollow = layoutFollower({ timers: eitherClock(followClocks), debounceMs:
  RESIZE_DEBOUNCE_MS, waitMs: RESIZE_WAIT_MS, check: followCheck, kept: followKept, idle:
  showStanding })`, in the window mode's section. `followClocks()` lists the tab's clock,
  each browser function wrapped as `followWindow`'s are, since a bare `setTimeout` throws
  Illegal invocation, and while `popup && !popup.closed` the companion's, called as
  methods, its `clear` skipping a window that has closed.
- `followCheck()`: `'later'` while `tabSettling` or while `allScreensInput.heldButtons()` is
  not 0; otherwise `desk.follow(0)`, and if it answers a layout,
  `controller.request_monitor_layout(layout)` in a `try`, whose `catch` warns and asks
  nothing more (a throw is a programming error). `desk.follow(0)` has already taken that
  layout as the last asked for, so a layout the controller refused is not asked again
  until a monitor's size changes from it, which is accepted for a programming error and
  pinned by a run; then `sessionLayout = layout`, the
  `resizing …` line, a `debug` line for the desk harness (`Use all screens: asking for
  2400 × 1910 at 0,0 and 3840 × 1600 at 2400,-384`), and `'asked'`.
- `followKept()`: the console's warning and `no answer for the monitor in this window; it
  stays W × H`.
- `remeasureTab()`: `tabScaled = desk.view_scaled(0)` in place of the comparison with
  `deskViews[0]`, and `tabFollow.changed()` after a placement.
- `tabWindowSettled()`: `tabFollow.flush()` after `tabWindowChanged()`, when
  `settleWindow` says the window was quiet.
- `allScreensResize()`: the carry through `carryPicture` and `desk.carry`, the unconditional
  `video.dropAll()`, `tabMeasure = null; tabWindowChanged()` when the tab's store changed
  size from one it had, and `tabFollow.answered()` ("When the answer comes").
- `applyCanvasSize()`: its carry through `carryPicture`, with the whole store.
- `allScreensRedirect()`: `tabFollow.redirected()`.
- `closeWindows()`: `tabFollow.stop()`.
- `showStanding()`: `scaled: tabScaled && !tabFollow.busy()`.
- `sessionLayout` is the layout the session asks for: `connect()`'s `monitors` at login,
  then each layout `desk.follow` answered. That one change makes `settleResize` hold every
  resize to the layout last asked for, and the overlay's `layout sent` show it, with no
  other edit; `sizeLocked`, `twoMonitorsOption` and `allScreensOption` read only its length,
  which a follow does not change. Its doc comment (`index.html` 1164-1170) says so, and so
  does doConnect's comment (2163-2167, "nothing changes it until the session ends"), which
  becomes "(sessionLayout's doc says what changes it)", one line inside the doConnect
  region the clipboard's wave 4 edits ("Meeting the clipboard's branch").
- `onScreensChange`'s line in the window mode ("The companion's window").
- `layoutFollower` and `eitherClock` join the import from `./input.mjs` on a line of their
  own after `debounce, connectAttempts, …` (852), in the middle of the list, since the
  clipboard's wave 4 extends it too.
- Docs that said the layout is fixed, in the commits that change it: `tabScaled`'s (2536,
  "not its login size"), `showStanding`'s ("a reconnect sizes it"), the window mode's
  section comment (3498-3506, "The layout stays as it was sent at login"), and
  `allScreensResize`'s (3439-3443, "the only time the decoders are dropped").
- The page adds nothing to the never-call list: it asks the server and never moves or
  resizes a window, whose calls stay on the list as house policy.

### Texts (`static/store.mjs`)

- `standingLine`'s scaled text: `the monitor in this window is scaled to fit it: the server
  did not give it the window's size`, and its doc (420-427), which said "the tab's view not
  at its login size".
- `sizeLocked`'s reason, which becomes the Size control's title and the density switch's
  hint in any session of several monitors: `this session has 2 monitors, which the Size
  control cannot change; a reconnect can`, since `only a reconnect can change them` is no
  longer true in the window mode. It stays true of A.
- `settleResize`'s doc ("The layout asked for at login is the only request such a session
  makes") and `screensRows`' ("the monitors given to connect()"): the layout last asked for.
- The status texts are in the page, as the one-desktop path's are: `resizing the monitor in
  this window to W × H…` and `no answer for the monitor in this window; it stays W × H`.
- Quoted elsewhere, changed in the same commit: `docs/test-server.md` 239 (the `sizeLocked`
  text, in "Verifying a browser change") and 527 (the scaled line), and the desk harness's
  `SCALED_LINE` (`c_desk_auto.py`, 1580), which is the desk check's edit.

## Guards and runs, test-first

Each is written and seen failing before the code it holds, in the commit that adds that
code, except where it says it is a pin or is changed on purpose.
- **Core** (`monitors.rs`):
  - `display_control_monitors` equals `remote_monitors` wherever every width is even: the
    existing fixtures, item 6's included, as a property over generated displays and as pins;
  - density off, a view 1201 wide beside the external display: (0, 0, 1200, 955) and (1200, -192, 3840,
    1600), touching; the tab on the external display 1921 wide: 1920, and the laptop's monitor to its
    left at -3600;
  - a property over any displays: every width even, every side in 200..=8192, the primary at
    (0, 0), no two monitors overlapping in any layout `MonitorLayout::new` accepts, and
    `build_monitor_layout` under GNOME Remote Desktop's caps (16, 8192, 8192) accepting every layout
    `MonitorLayout::new` accepts;
  - the two guards' lists gain both names, in the same commit.
- **The Desk, wave 2** (`desk.rs`), native, against `windowed()` and `windowed_on_lg()`:
  - `follow(0)` at login's rooms is `None`; after `view_measured(0, (22, 192, 1200, 955))`
    it is spike 2's layout above, and again `None`;
  - a move alone, room (22, 212, 1200, 955), is `None`; the 40 px infobar is (0, 0, 3600,
    1918) and (3600, -420, …);
  - a request left unanswered, then the room put back: `None`, since the parts served have
    those sizes; the unanswered layout asked again: `None`;
  - the tab gone is `None`; the companion gone is not;
  - `monitors()` changes only through `follow`, and `view_measured`'s tests that pin it
    unchanged stay; `cursor(0, idx)` keeps its `key` and size through a follow;
  - `view_scaled(0)`: false at login with the login's parts, true after item 6's
    (22, 336, 1200, 666), false for a view with no part or gone;
  - `carry(0, 3600, 1998)` after `set_parts` of spike 2's parts is (0, 289, 2400, 1332);
    `None` for a view with no part and for a size of 0;
  - a proptest: no rooms and no index panic; whatever `follow` answers passes
    `MonitorLayout::new` and has even widths; a second `follow` with nothing changed is
    `None`.
- **The Desk, wave 3** (`desk.rs`):
  - with `set_parts` of spike 2's parts, `view_measured` at spike 2's room gives
    (22, 192, 1200, 955) and `view_scaled(0)` false, where before `set_parts` it gave
    item 6's (22, 336, 1200, 666) and true;
  - the pointer through the followed view: `(0, 600, 477.5)` gives (0, 1200, 1339), `(0,
    1199.5, 954.5)` gives (0, 2399, 2293), and `(1, -100, 400)` gives (1, 2400, 400), held at
    the external display's edge since the view no longer reaches the laptop's;
  - a part the server did not serve: `view_measured` fits the monitor last asked for;
  - density off, the odd room: `follow` gives the even layout, and once served a view
    (22, 192, 1200, 955) that `view_scaled` calls unscaled;
  - the C login with an odd-width view: its monitor even, and `follow(0)` at its room `None`;
  - a room core clamps: on a screen of 5000 x 3000 CSS px at a ratio of 2, room (0, 0,
    4200, 2000) asks for 8192 x 4000, and once served places (52, 0, 4096, 2000), black
    beside it, with `view_scaled` false, the part shown at its own size;
  - a proptest: after `set_parts` of `follow`'s answer's parts, `view_measured` at the same
    room is within one CSS px of the room at a ratio of 1 or 2, for rooms whose device
    sides lie in 200..=8192;
  - changed on purpose, in the commit that moves the floor to the room:
    `a_room_the_view_does_not_fit_at_200_css_px_gives_no_view` (the room (0, 192, 300,
    955) now places a view 300 x 166; (0, 192, 1800, 150) still gives none),
    `a_view_fitted_at_exactly_200_css_px_is_one_and_at_199_is_none` (the room 360 wide now
    places a view 360 x 199; the narrow tab's room 199 wide still gives none), and
    `desk_browser.rs`' `view_measured_answers_undefined_for_a_room_too_small` (its room
    becomes 199 wide), with `wasm-pack test` run in that commit; and the proptest
    `a_room_gives_the_logins_view_scaled_into_it_or_no_view`, whose numbers hold since the
    served parts have the login's proportions, renamed and its doc to the part;
  - the switch of `Desk::new`: `the_login_asks_for_cores_layout_of_this_desk` expects
    `display_control_monitors`, and `wasm_one_geometry.rs`' call list names
    `display_control_monitors(` for `remote_monitors(`, since otherwise that guard passes
    only through the test module's call. The rename alone did not close that, since the
    test module calls `display_control_monitors(` as well (found by the desk track's
    review): the guard reads `desk.rs` only up to its unit tests' `#[cfg(...)]`, with a
    test of the cut.
- **The wasm**, native (`login.rs`, `tests/session_loop.rs`, `tests/wasm_page_input.rs`):
  - `relayout` replaces `requested` and the options as `login_options` makes them, refuses a
    one-desktop login and a layout `MonitorLayout::new` refuses, and changes nothing then;
  - a layout asked mid-session goes out on the drdynvc channel as `build_monitor_layout`'s
    bytes for it;
  - a redirect after it logs in with the new Client Monitor Data, and that login's resize is
    matched to the new layout by position;
  - a layout asked before display control opens is held, and goes out once the caps arrive,
    once; two asked meanwhile send only the later; a redirect drops a held one and the
    redirected login carries it;
  - a refusal is a `warn` naming the request, never an `error`, and the session goes on; a
    one-desktop session refuses with a `warn`;
  - `wasm_page_input.rs` replays the variant.
- **The wasm**, in a browser (`tests/desk_browser.rs`, `tests/options_browser.rs`, run with
  `wasm-pack test --headless --firefox remo-wasm` on testhost): `desk.follow(0)` answers
  `monitor_fields`' keys or `undefined`, `desk.view_scaled(0)` a boolean, `desk.carry`
  `rect_fields`' keys or `undefined`, each throwing naming `view` for a bad one;
  `controller.request_monitor_layout` throws naming `monitors[0].width` for a bad entry.
- **The page's helpers** (`input.test.mjs`):
  - a new section, "Use all screens: the layout follower (item 7)", before "Use all screens:
    the windows phase": `layoutFollower` with a hand-driven clock: held from the start, a
    change checks nothing until `answered()`, and then after its 300 ms; a run of changes
    checks once, 300 ms after the last; `flush` checks at once, and only with a check
    waiting; a change while a request is in flight waits, and `answered` runs it once its
    300 ms have passed; no answer in 5 s calls `kept` once and then runs a waiting check;
    `'later'` checks again every 300 ms until it asks or finds nothing, and at `flush`;
    `redirected` never calls `kept`, and a change during it waits for `answered`; `idle`
    runs each time `busy()` turns false and at no other time; after `stop` nothing fires,
    `busy()` is false, and a change waits for `answered` again;
  - in the same section, `eitherClock` with two hand-driven clocks: the function runs once
    whichever fires first, the other cleared; `clear` clears both; a clock not listed at
    `set` is not armed, and the tab's alone fires;
  - `inputRecord`'s `heldButtons()`: after the test "a pointer stream that ends without its
    pointerup lets go of that view's buttons, and not its keys" (874-892), before the
    wheel's, not at the section's end, where the clipboard's page-helpers track changed
    the `clear` test and `gated`.
- **The texts** (`store.test.mjs`, `input.test.mjs`), changed on purpose in their commit:
  `store.test.mjs`' `SCALED` (1378) and the two `sizeLocked` lines (797, 799), and
  `input.test.mjs`' `SCALED` in item 6's runs (5906).
- **Guards**, each an `ALL_SCREENS_WIRING` entry with its `C_WIRED` line and a reverted
  mutation that must fail, as each of item 6's has, inserted beside item 6's entries
  rather than at the arrays' ends, where the clipboard's wave 4 appends:
  - `desk.follow(` is called once, in `followCheck`, and `request_monitor_layout(` once,
    there; mutants: either called outside `followCheck`, or twice;
  - `followCheck` answers `'later'` on `tabSettling` and on `heldButtons()`; mutants: either
    test gone;
  - `remeasureTab` reports a placement (`tabFollow.changed()`) and takes `tabScaled` from
    `desk.view_scaled(0)`; mutants: the report gone, `tabScaled` from `deskViews[0]` again;
  - `tabWindowSettled` calls `tabFollow.flush()` on a quiet settle; mutants: no flush, and
    a flush whatever the settle said;
  - `allScreensResize` calls `video.dropAll()` at the top level of its body, and calls
    `tabWindowChanged()`, `desk.carry(` and `tabFollow.answered()`; mutants: the drop inside
    `if (changed) { … }`, and each call gone;
  - `allScreensRedirect` calls `tabFollow.redirected()`, and `closeWindows`
    `tabFollow.stop()`; mutants: each gone;
  - the follower's timers are `eitherClock`'s, with the companion's clock called on
    `popup`; mutants: `timers` built on a bare `window.setTimeout`, and the companion's
    clock gone.
  - "At the top level of its body" needs a helper the file does not have: `functionBody`
    finds a function and `topLevel` splits at commas. The guard commit adds
    `outsideBlocks(body)`, the body with every nested `{ … }` removed, counting brackets and
    skipping strings as `topLevel` does, with its own test: `a();` is found in
    `{ a(); if (x) { b(); } }` and `b();` is not.
- **The fake**: its `Desk` gains `follow`, `view_scaled` and `carry` beside `view_measured`,
  logging their calls. Unless a run gives them other answers, `follow` answers `undefined`, a
  server's layout that nothing asks to change; `view_scaled(0)` answers whether the view last
  placed differs in size from the view at login, which is what item 6's page computed; and
  `carry` the whole new store. Its controller records `request_monitor_layout` in a list of
  its own (`run.layouts`), not in `WIRE_CALLS`, which the clipboard's runs may extend.
- **Item 6's runs that change on purpose**, each in the commit that changes it, and no
  others:
  - `SCALED`'s text (above);
  - "the window mode's tab resized during the login is measured once, after the flow's
    live" (6233): the go-live placement is a change the held follower keeps, so the scaled
    line is not said at go-live nor at the login's `onResize`, but once the follower's
    300 ms have run with the fake's `follow` answering nothing; its count of placements
    stays 1, since the login's `onResize` finds the store 0 x 0. The run gains that
    last step, and is the go-live run below with the fake answering nothing.
  - Every other run of item 6 sends the login's parts again, which place nothing, and whose
    settles are quiet, so its scaled line comes at once through `flush`, as it did.
- **Page runs**, in a new part of item 6's run section, after its mid-session runs and before
  its hidden-window runs (before `COMPANION_HIDDEN`), not at the end of the file:
  - resized to spike 2's window: after the settle, `view_measured` then one request with the
    fake Desk's layout, the `resizing …` line, the overlay's `layout sent` the new union, no
    scaled line meanwhile; then `onResize` with the new parts, the fake's `carry` answering
    (0, 289, 2400, 1332): the tab's store 2400 x 1910 with the old picture drawn into that
    rectangle and nowhere else, every decoder dropped, `view_measured` again at the same
    room, the box 1200 x 955 with margins of 0, the line cleared;
  - a drag: resize events 50 ms apart for 5 s, the window's size changing at each: no
    request while they come, `view_measured` at each capped settle, and one request, after
    the last settle; an input event in either view in the middle of it adds none;
  - no answer: 5 s later `no answer for the monitor in this window; it stays 3600 × 1998`,
    the stretch kept, and after a redirect's `connected` the scaled line;
  - a move alone (the fake Desk answering `undefined`): no request, and no line;
  - two resizes inside one settle: one request; a resize while a request is in flight: none
    until `onResize`, then one for the last;
  - a button held in the companion when the check comes: no request until it is let go,
    then one;
  - go-live: the window changed during the login and placed at go-live, no request at go-live
    nor at the login's `onResize`, and one 300 ms after it; with `onResize` coming before
    go-live, one 300 ms after go-live's placement;
  - `redirecting` while a request waits: no no-answer line five seconds on, and a change
    during the redirect asked for only after the first `onResize` after `connected`;
  - `onResize` with the same sizes at new places drops every decoder;
  - the tab's part not served, then served again: placed by the monitor last asked when it
    goes, and nothing placed when it comes back to a store of 0 x 0;
  - `onResize` while the tab is hidden: nothing placed until it is visible, then placed once;
  - a check armed, then the tab hidden: the companion's timers run it and the tab's do not
    need to; with the companion closed, the tab's do;
  - Disconnect with a check waiting and with a request in flight: nothing fires after, the
    next session's bar has no line from the last, and its follower is held until its own
    first `onResize`;
  - the screens changing: the window mode's line, and the fullscreen choice's item 5 line;
  - the fullscreen choice: a resize of the tab out of fullscreen and back calls neither
    `follow` nor `request_monitor_layout`.

## Build order, and how it meets the clipboard

CLAUDE.md's parallel-agent rules apply: one worktree per track from one base, a disjoint file
list each, agents sign normally and report a boundary rather than cross it, `git stash` is
forbidden in every prompt (to test a pre-fix state, `git archive` the tree), branches merge
one at a time into item 7's branch, and after each wave `git log --format='%G?' <base>..HEAD |
sort -u` prints only `G` and every merged branch is deleted. `make check` passes on testhost at
every commit. Master gets item 7's branch only after the desk check.

**Waves 1 and 2 are inert, by rule**: they add what nothing on the page calls, and change no
answer of anything it calls today. Every item 6 test in `desk.rs`, `desk_browser.rs` and
`input.test.mjs` passes unchanged through them, and `git diff master -- static/index.html
static/store.mjs static/store.test.mjs` is empty on item 7's branch until wave 3. That is what
lets the clipboard's branch take them early (question 2), and what the clipboard's branch would bring to master
if it got there first. Everything that changes what a session does is wave 3's.

1. **On master first**, one commit each:
   - this item;
   - CLAUDE.md, the rule first, merged into the sections it names (ten replacements, their
     old texts checked against the tree as it then is);
   - `docs/design/2026-09-25-browser-multi-monitor.md`: item 7 in "Order of work", and
     decision 2's reason corrected (the system connection, not the greeter, and reopened for
     the window mode only);
   - `docs/design/2026-09-28-clipboard.md`, its Browser > wasm bullet "Input queued during a
     login" (about 1265-1272), which lists what is passed on after a login: `MonitorLayout`
     joins `DesktopSize` there, so the clipboard's wave 3 reads it from the file it builds
     from, whichever of the two wasm tracks comes first;
   - `todo.md`: the entry points here.
   Then item 7's branch is made from master.
2. **Wave 1**, inert, two tracks:
   - **core**: `remo-core/src/display/monitors.rs`,
     `remo-core/src/protocol/rdpedisp.rs` (doc comments only),
     `remo-core/src/testing.rs` (the two builders, beside `gfx_channel_open`),
     `remo-wasm/tests/wasm_one_geometry.rs` and the same geometry guard in the desktop
     client of the time, since removed (their lists of core's items only). Commits: the builders; `place_monitors` shared and
     `display_control_monitors`, with its tests first; the doc comments.
   - **helpers**: `static/input.mjs` (`layoutFollower` and
     `eitherClock` after `UNPLACED`, before `inputRecord`'s doc; `heldButtons` after
     `releaseButtons,` and before `clear()`, with its line in the doc) and
     `static/input.test.mjs` (the helpers' tests only, where "The page's helpers" puts
     them). No text, and no `store.mjs`: those change what a session shows, and are
     wave 3's.
3. **Wave 2**, inert, after core merges: **wasm**:
   `remo-wasm/src/{desk.rs,lib.rs,options.rs,login.rs,session.rs,input.rs}`,
   `remo-wasm/tests/{session_loop.rs,desk_browser.rs,options_browser.rs,wasm_page_input.rs}`.
   Commits: the Desk's `primary`, `match_density` and rooms kept, with `view_measured`'s
   tests unchanged; `follow`, `view_scaled` and `carry`, native first, then the class;
   `relayout`; the variant, the controller method and the task's arm with the held
   request; `wasm-pack test` on testhost. The helpers track needs nothing from it and may
   merge before or after it.
4. **The early-merge point**: item 7's branch once waves 1 and 2 have all merged, before any
   wave 3 track branches, so that it holds the inert waves and nothing else. If the
   maintainer says yes to question 2, it is merged into the clipboard's branch before the
   clipboard's wave 3 branches.
5. **Wave 3**, the behaviour, two tracks after wave 2 and the helpers merge:
   - **desk**: `remo-wasm/src/desk.rs` (`Desk::new` through
     `display_control_monitors`, `view_measured`'s fit of the part and the room's floor),
     `remo-wasm/tests/desk_browser.rs`, `remo-wasm/tests/wasm_one_geometry.rs` (its
     call list). Commits: the switch of `Desk::new`, with the odd-login pins and the guard's
     call list; the fit of the part, with its fallback; the room's floor, with the three
     tests changed on purpose and `wasm-pack test` run in it.
   - **page**: `static/index.html`; `static/input.test.mjs` from "Guard:
     the page connects through connectAttempts" down (the fake, the guards, the runs, item
     6's `SCALED`); `static/store.mjs` and `static/store.test.mjs` (the texts and docs);
     `docs/test-server.md` ("Verifying a browser change" at 239 for the `sizeLocked` text,
     and "Use all screens"). Commits: the fake Desk's and controller's additions; the
     unconditional drop and the carry; the follower's wiring with its runs and guard
     entries, and 6233 changed on purpose; the texts, with every test quoting them. Its runs
     use the fake Desk, so it does not wait for the desk track.
6. **Then** the headless checks on testhost, the desk check, this item marked done, `todo.md`,
   master.

**Found at the desk, and fixed before master (2026-09-29).** The first desk run (report
`c7-desk-20260929T191128`) found the tab's view left on its carried picture after every
answer that gave the tab's monitor a height GNOME Remote Desktop pads to a multiple of 64 (2800 x 1738,
2000 x 1538, 1800 x 999, the external display case's 1920 x 1000): such a monitor is drawn on an unmapped
render surface and SurfaceToSurface'd into its mapped one, GNOME Remote Desktop sends that copy in a DVC
message of its own after the frame's, and core placed a frame only when its copy came in
the same message, so the first frame after every reset went out at the unmapped origin,
which lay in no view's part, and the page dropped it; on a still desktop no second frame
came. Older than this item (items 5 and 6 and the `--multimon` of the desktop client of
the time, since removed, had it, a login's own animation hiding it), and exposed by it, since a followed layout is the first
reset of a still desktop. Fixed by two tracks on item 7's branch, after the rule was written
into CLAUDE.md's H.264 paragraph:
- **gfx** (`remo-core/src/protocol/rdpgfx/mod.rs`,
  `tests/core_channels_drdynvc.rs`): core holds a frame of an unmapped surface no copy has
  placed across messages, and hands it on at its copy, its END_FRAME, when the surface
  goes, or at the next START_FRAME, in order, within a bound of 16 raw events and 16
  decoded frames. The first test is the two-display setup's own surfaces, one PDU a message.
- **count** (the page): a surface's frames and last picture in the
  overlay are pictures a view painted, where they counted one decoded and dropped for want
  of a place (the overlay showed `surface 9  1, 0 dropped, last picture 7s ago` for a
  picture no view showed), and a picture in no view's part is said at `debug` once a
  surface. In one monitor and A a picture wholly off the canvas no longer counts either;
  accepted, since it was not shown.

The same run's other stops were the harness's: from a maximised window its
`Browser.setWindowBounds` un-maximised first and slept a second before the case's bounds,
two window changes the page rightly asked for one by one (its requests 1,005 ms apart),
and the harness now restores the window and lets it settle before its mark. Its
fullscreen-note click went to a window macOS had not made key; the harness now clicks for
the focus first and judges the click made with it.

**Meeting the clipboard's branch.** Read on 2026-09-29 against the clipboard's branch as it then stood, which has
master of that day merged in and all five of the clipboard's wave-1 tracks (core-cliprdr,
core-channel, api, page-helpers, proxy); its waves 2 to 4 are to come
(`docs/design/2026-09-28-clipboard.md`, "Build plan"). What each of item 7's tracks shares
with them:
- **core**: `testing.rs` only, where the clipboard branch's hunks are after `impl Script` (master 864)
  and after `block_on` (880) and item 7's beside `gfx_channel_open` (621); the clipboard's
  wave 2 (core-session) adds to it again, by its plan to `Script` and in functions of its
  own whose place is not written yet, which a `git merge-tree` will show. Item 7 does not
  touch `client/mod.rs`, which core-channel and core-session rewrite, and calls
  `request_monitor_layout` as it is: core-channel keeps its signature and changes only its
  send path (`display_control_chunks`). `monitors.rs`, `rdpedisp.rs` and both geometry
  guards are as on master in the clipboard's branch.
- **helpers**: `input.mjs` and `input.test.mjs`, which the clipboard's page-helpers track
  has changed. Item 7's hunks were placed away from theirs and checked by `git merge-file`
  of master, the clipboard's branch and master with item 7's hunks stubbed in at the places this
  section names: no conflict. `layoutFollower` and `eitherClock` after 1124, where
  the clipboard branch's nearest hunks are at 927-950 and at `metaGate`'s doc (1280); `heldButtons`
  after 1237, 43 lines above that; the doc line at 1174; the `heldButtons` tests after 892,
  where theirs start at 928; the new section before 2609, where their nearest is at 1147.
- **wasm (wave 2)**: nine files with the clipboard's wave 3 (`options.rs`, `login.rs`,
  `session.rs`, `input.rs`, `lib.rs`, `desk.rs` for its test's `LoginRequest`,
  `session_loop.rs`, `options_browser.rs`, `wasm_page_input.rs`), and none with its waves 1
  and 2 (wave 1's one wasm file, `events.rs`, item 7 leaves alone). **So the two wasm tracks
  never run at once**: either item 7's branch at the early-merge point goes into the clipboard's branch
  before the clipboard's wave 3 branches (question 2), or they do not meet until master,
  and the second to get there merges the other's changes to those nine files.
- **desk (wave 3)**: `desk.rs` again, where the clipboard's wave 3 adds fields to the
  `LoginRequest` literal of `the_login_asks_for_cores_layout_of_this_desk` (976-985).
  As built, item 7's nearest hunk is the test module's imports, the line beside the one
  where the clipboard adds `ClipboardControls`: `git merge-tree` of item 7's desk track and
  the clipboard's wasm track gives that one conflict, resolved by keeping both lines, and the literal
  merges cleanly.
- **page (wave 3)**:
  - `index.html`: the clipboard's wave 3 edits the `connect()` call's keys (2205-2213),
    which item 7 does not touch, and its wave 4 the page's regions (doConnect and the
    `connect()` keys, `onStatus`, `drawDebug`, the bar and its marker including
    `showSizeLock`, `viewKey`, `watchCompanion`'s paste listeners, `installGuards`,
    `releaseView` and `takeTabAway`). Item 7 keeps to its window mode's section
    (`allScreensRedirect`, `allScreensResize`, `closeWindows`, `remeasureTab`,
    `tabWindowSettled`, `showStanding`, the new functions beside them, and their docs),
    `applyCanvasSize` and `sessionLayout`'s doc, `onScreensChange`, one new line in the
    import from `./input.mjs`, and **one comment line inside doConnect** (2167), in wave 4's
    region; a conflict there is one comment, resolved by keeping both.
  - `input.test.mjs`: the clipboard's wave 3 adds a `wiringGuard` entry for the new
    `connect()` keys, in the guards above `ALL_SCREENS_WIRING`, and its wave 4 its guards and
    runs below "Guard: the page connects through connectAttempts", appended at the arrays'
    ends; item 7's guard entries sit beside item 6's, the fake's additions beside its
    `view_measured`, and the runs inside item 6's section.
  - `store.mjs` and `store.test.mjs`: checked by the same `git merge-file` against
    the clipboard's branch, no conflict: `sizeLocked`'s line (315), `settleResize`'s doc (460-464),
    `standingLine`'s doc and body (424-425, 432, where the clipboard's branch inserts before 421, three
    unchanged lines above), `screensRows`' doc (801); the tests at 797, 799 and 1378 (theirs
    insert after 1373).
  - `docs/test-server.md`: the clipboard's wave 4 adds a section of its own; item 7 edits
    239, 527 and "Use all screens".
- **CLAUDE.md**: item 7's replacement 9 and the clipboard's part B4
  (`2026-09-28-clipboard.md`'s rule text) both edit the one line that holds "The page enters
  the wasm through one call" (538). Item 7's goes to master first, before any building.
  Part B is written when the clipboard's branch goes to master, and is applied as a text replacement
  against CLAUDE.md as it then is: B4's OLD, the `connect({ … })` signature, is untouched by
  item 7's NEW, and every one of B1 to B7 still occurs once after item 7's ten replacements
  (checked). If the clipboard's branch commits part B before it merges a master that has item 7's
  rule, git sees one line changed twice, and both are kept.
- Before each merge `git merge-tree --write-tree` runs on the two heads, and what it names is
  resolved, a fixture another track broke by fixing the fixture, never the assertion.

## Checked at the desk

Automated, as item 6's was, with the desk harness's `c_desk_auto.py` (kept outside the repository) extended and
nobody at the keyboard, against GNOME Remote Desktop on testhost, logged in at the greeter as the test account
(`RDP_TEST_USER` and `RDP_TEST_PASSWORD` in testhost's `.env`, the account and the reason kept
outside the repository). Its setup is item 6's: a proxy built from this item's code on testhost with `make
serve_tls LISTEN=<testhost's address>`, after asking the maintainer, since it kills whatever
listens on 9000; the harness's own Chrome with spike 3's flags; the grant and the
certificate over the protocol; the account checked for no running session before the run
and logged out through its own session at the end. Its `SCALED_LINE` becomes the new text.

- **`deskcalc` gains ops** for `follow` (`f0`), `set_parts` of a follow's answer (`s`),
  `view_scaled` (`k0`) and `carry` (`c0`), so every expected layout, view, part and
  rectangle is the branch's own Desk's answer for the geometry the harness read, not a
  transcription.
- **`step_changed`**, item 6's window changes, now expects item 7's answers:
  - spike 2's size and place: after the settle, the console's `asking for` line within a
    second, one request, and within 5 s the overlay's `layout sent` `6240 × 2294, 2
    monitors`, `monitor 1` `2400, -384, 3840 × 1600` and `part 0` `0, 384, 2400 × 1910`;
    the `debug` line `the tab's view is now 22,192, 1200 × 955`, the view canvas's store
    2400 x 1910 and its box 1200 x 955 at (0, 0) in the stage, with no black around it in
    the display's screenshot; both views' pictures rising after it; no scaled line. The
    times from the request to the resize and to each view's first picture are recorded
    against the spike's, not judged below 5 s;
  - after every answer, the overlay's video rows name two surfaces, both new: a decoder
    per new surface and no old one;
  - a click on GNOME's clock where the followed view shows it opens the calendar, and Esc
    closes it;
  - moved 20 px down with its size kept: no `asking for` line in the 2 s after the next
    click, the layout as before, the view (22, 212, 1200, 955), and the step across the
    border recorded;
  - a drag, as `Browser.setWindowBounds` steps 50 ms apart ending at another size, once
    for 1 s and once for 5 s, past `SETTLE_MAX_MS`: one request each, for the last size;
  - hanging below the laptop, and onto the external display: item 6's notes, and no request; moved back:
    no request, since its size is the one served;
  - as small as Chrome allows (500 x 375 on the two-display setup in item 6): the layout `deskcalc`
    gives for its room, served, and the view filling it; maximised again: the login's
    layout asked and served, and the login's view;
  - through all of it: no no-answer line, the session live, `queued` at 0 B.
- **GNOME's own monitors**, in the logged-in session, through the harness's
  `gnome_monitors()` (`org.gnome.Mutter.DisplayConfig.GetCurrentState` over the test
  account's session bus, as item 6 read them): before and after each followed change,
  monitor 0's logical scale, which must stay 2, and which monitor GNOME made primary,
  recorded. At the greeter, which has no such bus for the
  harness, which screen shows the greeter and the top bar is recorded from the screenshot.
- **Density off**, in both of its cases: a session started with the tab's window 1201 CSS px
  wide, where `layout sent` has a monitor 1200 wide, drawn over the view's 1201 CSS px
  with no black and view 0's last row drawn; and a window reaching 1201 by a resize, where
  one CSS px of black shows at the view's right in the screenshot.
- **The tab maximised on the external display**, then made smaller: the laptop's monitor to its left at
  `deskcalc`'s place.
- **A redirect**: the window resized at the greeter, the request answered there, then the
  login: after GNOME Remote Desktop's redirect the overlay's `layout sent` and parts are the followed layout
  and no second `asking for` line, which is the redirected login carrying it. Then the
  window resized in the logged-in session, answered there too.
- **During the login**: the window resized between Connect and go-live, which the harness
  can cause but not time against GNOME Remote Desktop's redirects, so it records what came: the final parts
  matching the window, how many requests went out, and that none went out before the
  first resize the page saw.
- **The fullscreen choice**: the tab out of fullscreen and back, and a resize of it: no
  `asking for` line, item 5's note, and item 6's regression list as it ran.
- **GNOME Remote Desktop's journal** on testhost, since the run began: no "Received invalid monitor layout", no
  "Terminating session" and no "closing connection" but at the final logout.
- **What stops the merge**: a request for an unchanged layout or for a move alone; more than
  one request in flight; more than one request for one drag, of either length; a followed
  layout other than `deskcalc`'s; a session ended by a layout; a view left stretched after
  an answer as asked; a click through the followed view that misses the clock; monitor 0's
  GNOME scale other than 2 after a followed change; an old surface in the overlay after an
  answer.

**No pass by hand.** Nothing here depends on input a script cannot make the way a person
does: the window changes go through `Browser.setWindowBounds`, as item 6's did, and item 6's
by-hand pass found them as its automated run had. Cmd+Tab, where spike 3 found a scripted
press more pessimistic than a physical one, is not touched by this item. The maintainer's
own use afterwards is not a check.

**Headless on testhost, on the same build**: `make check`; `wasm-pack test --headless --firefox
remo-wasm`; `tools/browser_repro.py` exiting 0, and with `--display "Use all screens"
--expect-refusal` ending at `needs a second screen`; `python3 -m doctest
tools/browser_repro.py`.

### Results (2026-09-29 and 30)

Five runs of `c_desk_auto.py` against GNOME Remote Desktop 51 on testhost, the laptop and the external display, reports
`c7-desk-*` (kept outside the repository):

- **Run 1** (`c7-desk-20260929T191128`, before the fix): found the tab's view left on its
  carried picture after every answer that gave its monitor a padded render surface, fixed
  before master ("Found at the desk" in the build order). Its other stops were the
  harness's: `setWindowBounds` from a maximised window un-maximises first, two changes a
  second apart that the page rightly asked for one by one.
- **Run 2** (`c7-desk-20260929T220351`, the fix merged): spike 2's window and
  both drags each asked once, drew a new picture within half a second and never the
  carried letterbox; stopped by the maintainer at the external display step. Its one failure was the
  harness's sample of density off's one-CSS-px gap, on the window's blended edge.
- **Run 3** (`c7-desk-20260930T200850`, the same build, every design step): every stop
  condition held but the clock: its three clicks through the followed view reached GNOME Remote Desktop
  at the clock and opened nothing, because GNOME Software in the test account's new
  session had asked polkit for fwupd's `refresh-remote` and put an admin prompt on the
  screen, which is modal (testhost's journal). The harness now presses Esc through
  the view before each clock click, which cancels such a prompt and does nothing else.
- **Run 4** (`changed`, `fullscreen`, `journal`, `verdict`): the clock clicks through the
  followed view open GNOME's calendar and Esc closes it; nothing stops the merge.
- **Run 5** (`fullscreen`): item 5's "click to return to fullscreen" returns the tab to
  fullscreen (`requestFullscreen` on its screen, with the click's activation, resolved).
  Its failures in runs 1, 3 and 4 were the harness's click at the note's centre, which
  the `?debug=1` panel covers in a 1200 x 900 window.

Measured along the way: GNOME Remote Desktop answered each layout in 170 to 313 ms, as the spike's 181 to
335; GNOME kept monitor 0's scale at 2 after every followed change; which monitor GNOME
makes primary still varies between sessions.

## Not in this step

- Following a move alone ("A move alone asks for nothing", and the question below).
- The companion's monitor following its window or its screen, and the fullscreen choice's
  tab following anything: both are fullscreen.
- A change in the number of monitors, or of a monitor's scale, mid-session.
- The `--multimon` of the desktop client of the time, since removed, which ignored
  resizes and kept `remote_monitors`.
- GNOME Remote Desktop's screen-share mode, which reads one monitor (CLAUDE.md), where a layout request was
  never tried; there the five seconds apply.
- GNOME's own primary and arrangement, which varied at the greeter with the same layout;
  the desk check records them and changes nothing.
- The three transient wrong status lines ("One request at a time, and the latest wins").
- A held layout's timing. The session task holds a layout asked for before display control
  is ready, and sends it from the top of its loop once it is; core's `recv_event` consumes
  the caps itself and returns only with the next event, so a server that sent the caps and
  then nothing would leave the request waiting for its next event or the page's next input.
  GNOME Remote Desktop sends frames straight after the caps, so it did not arise; fixing it would need
  `recv_event` to return after the caps, in core's `client/mod.rs`, which this item leaves
  alone (found by the wave 2 wasm track's review, 2026-09-29).
- Seen while designing, read and not measured: the one-desktop `onResize` returns early for a
  size it already has without dropping its decoder, though core forgets every surface at
  every ResetGraphics. A server that reset graphics at the same size with new surfaces would
  leave the old decoder open. Not fixed here.

## Settled on 2026-09-29

1. **A move alone asks for nothing**, as above: settled by the maintainer. Following it
   would remove item 6's step across the border at the price of a reset of both monitors
   at the first input after every move, and the decision of 2026-09-29 was about the
   stretch, which a move never causes.
2. **Item 7's branch goes into the clipboard's branch early**, once item 7's waves 1 and 2 have merged
   and before the clipboard's wave 3 branches: settled without the maintainer, being a question of
   branch order and not of what a session does. Those two waves are inert by rule
   (core's `display_control_monitors`; `layoutFollower`, `eitherClock` and
   `heldButtons`; the Desk's `follow`, `view_scaled` and `carry` and the rooms it keeps;
   the controller's `request_monitor_layout`, `InputEvent::MonitorLayout`, `relayout` and
   the held request), so if the clipboard's branch reached master first, master would carry that
   code unused and every session would behave as it does now. It removes the only large
   overlap between the two plans, nine files in `remo-wasm`.
