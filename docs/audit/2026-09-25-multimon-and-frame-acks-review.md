# Review: the multi-monitor fixes and the browser's frame acknowledgements

Date: 2026-09-25
Scope: the then uncommitted fixes from checking multi-monitor on two real displays
(`remo-sdl2`: `main.rs`, `monitors.rs`, `foreground.rs`, `events.rs`, `window.rs`,
`ui.rs`), the browser's half of acknowledging a frame when it is decoded (`remo-wasm`,
`static/`), and core's half as already committed. Seven review dimensions, each
finding put to three independent verifiers told to refute it; kept on a majority.
10 findings survived, 8 once duplicates are merged; 12 were refuted.

Every finding against uncommitted code was fixed before that code was committed. The
one against committed code, FAK-01, was fixed on its own.

## Findings

### MMR-01. An external display above a notched Mac laptop was laid out beside it (medium)

- [x] The monitors were built from the full-screen windows' bounds, and the laptop's
  window starts 39 points below the display's top, under the notch. Displays are placed
  against a neighbour whose edge they share exactly, so an external display above the laptop (bottom
  edge 0) touched nothing (window top 39) and went to the right. Fixed:
  which displays touch is read from the displays' bounds, the size and the offset along
  the edge from the windows'. Pinned by `a_display_above_a_notched_one_is_still_above_it`.

### MMR-02. A swipe into the client's Space on one display raised every window (medium)

- [x] The raise rule was "a return no click on our window made", so a trackpad swipe,
  which puts down neither a key nor a button, counted as a switch and pulled the other
  display back to the session. Fixed: only positive evidence of a switch
  raises, a recent key or a click off our windows. Ctrl+arrow still cannot be told
  from Cmd+Tab. Pinned by `a_return_no_input_made_is_a_gesture_on_one_display`.

### MMR-03. Retargeting rounded every pointer position through points (low)

- [x] `retarget_pointer` converted each position to screen points and back even when it
  stayed in its own window, so on the Retina window odd pixels and the last row and
  column could not be reached. Fixed: a position inside the reporting
  window is returned as it is. Pinned in `a_position_inside_its_own_window_stays_there`.

### MMR-04. A switch away and back while connecting was never seen (low)

- [x] Nothing pumped events while a session connected or waited to retry, and the watch
  started over each session, so a switch made then left the other display elsewhere.
  Fixed: one watch for the run, and the waits pump.

### MMR-05. The re-check before raising could not see a switch away (low)

- [x] `raise_windows` read `isActive` again to skip raising once the user had left, but
  with no event pump in between it read the same value, so the protection its comment
  claimed did not exist. Fixed: the watch is read straight after the pump,
  and the re-check and its claim are gone.

### MMR-06. `pointer_at` recorded a move the input channel had dropped (low)

- [x] The position was recorded before `try_send`, whatever it returned, so a move lost
  to a full channel could name a monitor the server's pointer never reached. Fixed:
  only a move that went out is recorded. The neighbouring comment, which said
  `try_send` keeps the latest position, is corrected too: it drops the newest.

### MMR-07. Nothing pinned which window a pointer is sized for (low)

- [x] The order that fixed the tiny pointer (where the client put the pointer, then
  SDL's window, then the first) was inline in `SdlDisplay`, and reverting it passed
  every test. Fixed: `monitors::pointer_window` and
  `WindowIntent::pointer_position`, each with tests.

### FAK-01. A decode report before its frame's END_FRAME was dropped (medium)

- [x] `frame_decoded` looked only at frames already ended, so a report for the frame
  still open was ignored and that frame never acknowledged, which stops GNOME Remote Desktop. It happens
  when END_FRAME comes in a later message than the frame's H.264 and the page drops the
  chunk at once. GNOME Remote Desktop sends a frame in one message, so it was not seen against it. Fixed:
  such reports count against the open frame.

## Refuted

Listed so they are not raised again without new evidence. The verifiers' reasons were
not kept.

- A drag is retargeted onto our window even when that display shows another app.
- The `objc_msgSend` wrappers are safe functions whose soundness depends on the caller.
- `shared_application` creates the application rather than returning `None`.
- The cursor cache freezes whatever ratio it guessed at the first update.
- The `[cursor]` debug line claims more than it knows.
- The multi-monitor design doc lists as unseen what was measured (it was updated
  regardless).
- `FrameDecoded` reports split up mouse-move coalescing.
- `browser_repro`'s latency now counts two more round-trips.
