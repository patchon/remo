# Review: the clipboard's work before it landed

Date: 2026-09-30
Scope: the clipboard's work before it landed: the
clipboard's waves 1 to 4 and their follow-ups. Five lenses (privacy, protocol, plumbing,
page, rules). Each finding then went to a verifier told to refute it, who ran an
experiment wherever one could settle it: a mutation or a new test on a scratch copy of
the branch, never on the branch itself. 17 findings raised, 16 confirmed (3 major, 13
minor), 1 refuted. Severity is the verifier's; where the lens rated a finding otherwise,
its heading says so.

Where a verifier checked a finding against wave 5's five follow-ups, it
was not one of them.

Nothing here is fixed yet (Since, noted 2026-10-17: every box below is ticked). Each finding is fixed in its own commit, test-first where it
is a defect, and ticked here when it lands.

## Major

### protocol-1. The 5 s request timeout abandons an answer that is still arriving (major)

- [x] Fixed on 2026-09-30: the wait is now time without progress, a late answer is matched before the time is checked, and an answer is only ever its own (an abandoned request is still owed its answer). **Where:** `remo-core/src/protocol/cliprdr/handler.rs:531-552` (`expire`) and
  `:170` (`on_message` expires before it parses);
  `remo-core/src/client/mod.rs:490-493` (`tick_clipboard` at every `recv_event`) and
  `:887-908` (a `Partial` chunk never reaches the handler); `mod.rs:60-70`
  (`CLIPBOARD_REQUEST_TIMEOUT`'s doc).

  **Evidence:** `Fetch::InFlight.since` is set once, in `request()`
  (`handler.rs:512-523`), and nothing moves it while chunks arrive, so the timeout
  measures the time to the whole Format Data Response, not the time without progress.
  With video streaming `recv_event` runs many times a second, so any answer whose last
  byte lands more than 5 s after the request is reported as `NotCopied::Failed`; when it
  does complete it meets `Fetch::Idle` and is dropped with "a Format Data Response with
  no request in flight, ignored". The log first says "the server did not answer a
  request for 5 s; abandoned", which is false. The rationale in `mod.rs:60-70` and the
  design's "The handler" ("GNOME Remote Desktop answers FAIL at 4 s ... so an answer not in by 5 s is not
  coming") covers when GNOME Remote Desktop starts to answer, not how long the transfer takes: spike A's
  100 kB copy came as 13 chunks of 16,256 bytes, and at the 1 MiB cap finishing in 5 s
  needs about 1.7 Mbit/s for the clipboard alone, on the TCP stream H.264 shares, after
  GNOME Remote Desktop's own read of up to 4 s. Reproduced on a scratch copy
  (`tests/core_channels_cliprdr.rs`, `FakeClock`): request at 20 ms, then a 200,010-byte
  response in 13 grd-sized chunks 450 ms apart from 100 ms; at chunk 11 (5,050 ms)
  `not_copied == [Failed]` and there is no `RemoteText`. A whole answer read at 5,021 ms
  gives the same, since `on_message` expires first. The verifier found a worse effect: a
  second copy's list at 1,050 ms waits behind the first request; the expiry at 5 s sends
  its request while the first answer is still streaming (3,000 to 6,000 ms); the older
  answer then completes against the new request and is delivered as the newer copy's
  text, and the real answer is ignored. That is the stale write over the local clipboard
  that the design's "Offering" and the `Fetch` doc work to prevent. It needs a transfer
  spanning 5 s, so a large text on a constrained link; over a LAN it does not happen.

  **Fix:** measure time without progress: restart `since` whenever a chunk arrives on
  `cliprdr`, or do not expire while the channel's `Reassembly` holds an open chain. A
  server whose cliprdr thread dies mid-message still expires, since nothing arrives for
  5 s. Run the expiry after a Format Data Response has been matched, not before it is
  read. Failing tests first, at session level: chunks spread past 5 s, and a second copy
  waiting behind a first that is still streaming. Correct the rationale in
  `CLIPBOARD_REQUEST_TIMEOUT`'s doc and in the design.

### plumbing-1. The desktop client drops every key and click once a session has been up 24.9 days (major)

- [x] Fixed on 2026-09-30 (`LoginBacklog::pass`: the first pass after `Ready` alone). **Where:** `remo-sdl2/src/events.rs:221-232` (`queued_input`), used at
  `remo-sdl2/src/main.rs:275-276` and `:312`.

  **Evidence:** `ready_ticks = timer.ticks()` is read once, at `client ready`, and the
  `while running` loop checks every polled KeyDown, KeyUp, MouseButtonDown and
  MouseButtonUp against it for the life of the session. `queued_input` returns `ahead !=
  0 && ahead <= u32::MAX / 2` with `ahead = ready_ticks.wrapping_sub(made_at)`. For an
  event made d ms after ready, `ahead = 2^32 - d`, which is at most `u32::MAX / 2`
  exactly when d >= 2^31 + 1. With ready = 5000, d = 2^31 - 1 and d = 2^31 give false,
  and d = 2^31 + 1 (24.855 days) through 2^32 - 1 give true. So from 24.9 days into one
  session `admit` returns `None` for every key and button, for the next 24.9 days, and
  the only trace is the `debug` count at `main.rs:430-433`. SDL2 and sdl2-compat both
  stamp events with the same wrapping u32 milliseconds. Nothing ends such a session: an
  idle but live connection gets `Watchdog::Rearm` (`reconnect.rs:66-75`), and the loop
  leaves only through quit, a resize reconnect, a watchdog reconnect after the I/O
  thread has ended, or `Flow::Stop`. The tests stop short of the range:
  `keys_and_buttons_made_before_the_session_was_ready_are_dropped` goes to `u32::MAX /
  2` with ready = 10,000, and the proptest bounds `ago` to `0..=u32::MAX / 2`, while
  `the_tick_count_wrapping_does_not_turn_before_into_after` says "a client can stay up
  that long". Decision 7 (the design, near line 1390) is about the events queued during
  the connect, not the rest of the session. A regression: `queued_input` is new on this
  branch, and before it a session of any length kept its input.

  **Fix:** apply the check only to the events already queued when the session became
  ready: a per-session flag in `main.rs` cleared after the first `poll_iter()` pass
  after `client ready` (or after the first key or button stamped at or after
  `ready_ticks`), or compare ages measured back from the time the event is polled
  (`now.wrapping_sub(made) > now.wrapping_sub(ready)`). Failing test first: an event
  stamped at `ready + 2^31 + 1` reaches the session. It has to test the gating the fix
  adds, since `queued_input`'s signature alone cannot express it.

### page-1. A clipboard status line hides Use all screens' way back for the rest of the session (major)

- [x] Fixed on 2026-09-30. **Where:** `static/index.html:4406-4416` (`showStanding`); the clipboard's writers
  at `:2621` (`clipboardNote`), `:2880` (`pasteRefused`), `:2914` (`onClipboard`) and
  `:2999` (`clipboardSettled`).

  **Evidence:** `showStanding` writes a standing line only while the status line is `''`
  or still holds the last standing line (`now === '' || now === standingShown`). Each
  clipboard writer puts its own text in `sessionStatusEl`, and nothing clears it: in
  fullscreen C only `connected` (a redirect) and a settled resize do, in the window mode
  a settled follow. On a scratch copy a `pageRun` built `cSharing` in `TAB_WINDOW` and
  in `TAB_FULLSCREEN`, sent `onClipboard({ kind: 'offer', outcome: 'not-ready', bytes:
  10 })` and hid the companion: the line stayed "clipboard: not ready yet" with the
  companion hidden, shown and hidden again, where the existing run "the companion hidden
  with the tab on screen puts the way back in the bar, in both modes" expects
  `COMPANION_HIDDEN`. A refused paste (Cmd+V of 1.2 MiB) did the same with "clipboard:
  1.2 MiB is over the 1.0 MiB limit; not pasted". The trigger is common: core emits
  `NotCopied::NoText` for any Format List with copy intent and no CF_UNICODETEXT
  (`handler.rs:425-432`), so copying an image in the remote is enough. Item 6's design
  (`use-all-screens-window.md:919-922`) lets another writer's line stay until a clearing
  writer runs, but every writer it listed is cleared by the flow or reports something
  that lasts the session. The clipboard's writers came later, report one transient
  outcome and are never cleared, and the clipboard design does not mention the standing
  line. It breaks CLAUDE.md's "while the companion's document is hidden and the tab's is
  not, the bar's status line names the companion and the Dock's window list as the way
  back", for the whole session, in the stranding that line exists for (item 6's check 1,
  4 of 4). The scaled monitor's line is hidden the same way.

  **Fix:** make the clipboard's lines give way to the standing lines: write them through
  one helper that records them as `standingShown` records the standing line, so that
  `showStanding` may replace them, or give the hidden-companion line priority over any
  line that is not standing while the companion is hidden. A run in both modes first: a
  clipboard line, then the companion hidden, shows `COMPANION_HIDDEN`, and the scaled
  line comes back the same way.

## Minor

### privacy-1. On X11 the desktop client offers another application's copy at once, from the background (minor; lens: major)

- [x] Fixed on 2026-09-30: a local change is read only while a window of the client has the focus, or at the next focus gained (`ClipboardFocus`), and the session's own write is not sent back (`OwnWrite`). **Where:** `remo-sdl2/src/main.rs:413` (the `WindowIntent::ClipboardChanged`
  branch); `remo-sdl2/src/events.rs:146`;
  `docs/design/2026-09-28-clipboard.md:2099-2103` (Security, "What a server with the
  channel can do").

  **Evidence:** every `Event::ClipboardUpdate` becomes `WindowIntent::ClipboardChanged`
  (`events.rs:146`), and `main.rs:413` reads the clipboard and pushes
  `InputCmd::ClipboardText`, gated only by `uses.reads` and
  `ClipboardWatch::should_offer`, which holds back only the launch text until the first
  key or click. Nothing asks whether a client window has focus, and GNOME Remote Desktop fetches an offer
  as it arrives. On macOS that is the designed behaviour, since SDL's Cocoa driver
  checks `changeCount` only in `-windowDidBecomeKey:`. X11 differs: in the SDL 2.26
  vendored in `sdl2-sys-0.38.0`, `SDL_x11events.c:689-702` calls
  `SDL_SendClipboardUpdate()` on a `SelectionClear` of CLIPBOARD or PRIMARY with no
  focus check, and `SDL_SetClipboardText` takes CLIPBOARD
  (`SDL_x11clipboard.c:141-142`). So once the client has written a remote text, the next
  copy made in any local X11 application, a password manager's for one, goes to the
  remote at once with the client in the background, and the manager's 30 s clear does
  not help. The same SDL on Windows checks only at focus (`SDL_windowsevents.c:446`),
  and Wayland sends a selection only with keyboard focus. The SDL3/sdl2-compat runtime's
  X11 code was not read here, though `SDL_ClipboardEvent`'s `owner` and `mime_types`
  (`SDL3/SDL_events.h:949-957`) point the same way. The verifier rated it minor: the
  design asks for exactly this ("it reads the local clipboard on every `CLIPBOARDUPDATE`
  seen after connect while the direction lets text go to the remote"), calls X11,
  Wayland and Windows unmeasured, and the README and CLAUDE.md already limit the
  when-a-window-becomes-key claim to macOS. What overclaims is the design's Security
  bullet, which says for every platform that the offer goes "when its window becomes key
  ... as soon as the user comes back to it".

  **Fix:** offer only while a client window has keyboard focus: an update seen while
  `SDL_GetKeyboardFocus()` is null is marked pending, then read again and offered at the
  next `FocusGained`, which is the macOS behaviour the design accepted, with a pure test
  of the rule in `events.rs`. At the least, qualify the Security bullet per backend.

### privacy-2. `marker_forms` misses the `{:x?}` and `{:X?}` renderings (minor)

- [x] Fixed on 2026-09-30. **Where:** `remo-core/src/testing.rs:1193` (`marker_forms`); used by
  `remo-core/src/client/mod.rs:1696`,
  `remo-core/src/protocol/cliprdr/handler.rs:1697`,
  `remo-core/tests/core_channels_cliprdr.rs` and
  `remo-wasm/tests/session_loop.rs:2660`.

  **Evidence:** `marker_forms` searches for the text and for the first 8 UTF-8 and
  UTF-16LE bytes as `hex_dump` (`63 00 6c 00`), `{:02x?}` (`63, 00, 6c, 00`) and `{:?}`
  (`99, 0, 108, 0`), which is the design's list (line 1239). `{:x?}` prints a zero byte
  as `0`, so UTF-16LE comes out as `63, 0, 6c, 0`, and `{:X?}` prints UTF-8 as `6C`.
  With the handler test's marker `clipmarkerZ9åäö` neither matches any form (checked in
  a standalone build of the same form logic). The no-log tests (`handler.rs:1664` and
  `:1691`, `client/mod.rs:1698`, the wasm's `session_loop`) search for nothing else, so
  a `trace` line printing response bytes with `{:x?}` would pass all of them. Nothing in
  the tree logs that way today. The lens also said the proxy's list had drifted from
  core's; the verifier refuted that part: `remo-proxy/tests/clipboard_marker/mod.rs`
  has the same `marker_forms`, and its unseparated hex and lossy UTF-8 are the separate
  `websocket_forms`, added on top as the design specifies.

  **Fix:** add the `{:x?}` and `{:X?}` renderings of both encodings to
  `testing::marker_forms`, and the `{:?}` of a lossily decoded UTF-16 buffer
  (`"c\0l\0i\0p\0"`), each pinned by `each_form_is_found_in_what_its_printer_writes`,
  and keep the proxy's copy equal to core's.

### privacy-3. `clipboardGuard` reads only `index.html` (minor)

- [x] Fixed on 2026-09-30. **Where:** `static/input.test.mjs:6215-6276` (`clipboardFunctions` and
  `clipboardGuard`, reading `pageCode(html)`); `static/input.mjs:1094` (`pasteHold`) and
  `:1269` (`remoteWrites`).

  **Evidence:** the design ("no `console.*` in a clipboard function (`clipboardGuard`)")
  and CLAUDE.md rely on the guard, but it parses only `index.html`'s `<script>` blocks,
  and the functions that hold the text, `pasteHold.paste(text)` and
  `remoteWrites.remote()` with `event.text`, live in `input.mjs`. The page runs capture
  the console only through the fake injected into `index.html`'s script; `input.mjs` is
  imported as a real module (`input.test.mjs:6966`) and writes to node's own console,
  which nothing reads. On a scratch copy, `console.debug` of `text` in `pasteHold.paste`
  and of `event.text` in `remoteWrites.remote` and at its resolve printed 53 lines, and
  `node static/input.test.mjs` still ended "all input.mjs tests passed" with exit 0;
  `store.test.mjs` passed too. Nothing logs today (`input.mjs` and `store.mjs` have no
  `console.*`), so this is a gap in the guard, not a leak.

  **Fix:** extend the guard to `input.mjs` and `store.mjs`: no `console.*` and no
  storage in them, or at least in the functions that take a text. Or give the imported
  module an injected console in the page runs and search it for the marker.

### protocol-2. The connect-time list is kept out by an order GNOME Remote Desktop does not use (minor; lens: major)

- [x] Answered on 2026-09-30 by stating the rule GNOME Remote Desktop's order gives, tested in that order: intent, not the answer, keeps the pull list out, and a key sent in the milliseconds between GNOME Remote Desktop's OK and its list fetches it, decision 8's cost. The settle window that would close it is not taken, since it changes the wasm's session fixtures with the rule; the design says so. **Where:** `remo-core/src/protocol/cliprdr/handler.rs:450-462`
  (`Skip::NotAnswered`), `:200-212` (`on_input`'s comment) and `:832-852` (its test);
  `remo-core/tests/core_channels_cliprdr.rs:561-588`
  (`the_list_that_answers_the_empty_list_is_not_fetched`);
  `remo-core/src/protocol/cliprdr/mod.rs:20-25`; CLAUDE.md's clipboard bullet.

  **Evidence:** decision 5 and CLAUDE.md say the list GNOME Remote Desktop sends in answer to our empty
  first list "is never fetched", and the mechanism is `answered`: a list that arrives
  before the server's Format List Response is `NotAnswered`. Spike A measured the other
  order, "OK at +2 ms, then GNOME Remote Desktop's own Format List for the current owner at +13 ms after
  Ready", and the design's handler rules repeat it. `answered` goes true at the OK
  (`handler.rs:381-384`), so `NotAnswered` never matches GNOME Remote Desktop's list; only the absence of
  a key or button in the few ms between the OK and the list keeps it out, and
  `on_input`'s comment that a press "cannot make the list that answers it look like the
  user's copy" does not hold for a press in that gap. Both pinning tests send the list
  before the OK, and their doc comments say GNOME Remote Desktop does, against spike A; nothing tests
  GNOME Remote Desktop's order. On a scratch copy, in GNOME Remote Desktop's order (caps, Monitor Ready, OK at 0, a press
  at 5 ms, the list `[1,1,13,13]` at 11 ms) the client sent `[OK, 4.4.1]` and the answer
  came out as a `RemoteText`; without the press it sent only the OK. The design admits
  this near line 1390 ("would count as a copy"), and decision 7 covers only replayed
  input, not live input. The verifier rated it minor: live input has to land in a gap of
  about 6 ms, around 10 ms after Ready and usually before the first frame shows, and the
  result is the remote clipboard as it stood at connect written over the local one,
  which a hostile server can do after any key anyway (decision 8's cost). What is wrong
  is the docs' "never", and tests pinned to an order GNOME Remote Desktop does not use.

  **Fix:** tests first in GNOME Remote Desktop's measured order (caps, Monitor Ready, OK, key, list) at
  handler and session level. Then recognise the pull list by where it falls in the init
  sequence (the first server list within a settle window after the answer is not
  fetched, whatever the intent), or count intent only from input after that window or
  that list, or state what the rule really guarantees. Correct the two existing tests
  and the wording in CLAUDE.md and `mod.rs` ("the list GNOME Remote Desktop sends before that answer").

### protocol-3. Two of the handler's skip rules are unpinned (minor)

- [x] Fixed on 2026-09-30. **Where:** `remo-core/src/protocol/cliprdr/handler.rs:450-462` (the skip order)
  and `:425-433` (`supersede` for a list that is not fetched).

  **Evidence:** each mutation below passed, on a scratch copy, the 124 `cliprdr` unit
  tests (proptests included), the 42 session tests in `tests/core_channels_cliprdr.rs`
  and `tests/cliprdr_allocs.rs`. (a) `!has_text` moved ahead of the answered and intent
  checks in `skip()`: a list without CF_UNICODETEXT before the answer, or with no
  intent, then gives `NotCopied::NoText` (confirmed with a new session test), where the
  design says NoText applies only "when the rest hold". A remote program copying an
  image would then report to the frontend with no copy intent. (b) `supersede()` called
  only for `Skip::NoText`: with a key at 1,000, a list `[1,13]` at 1,050 (request sent),
  a newer `[1,13]` with no intent at 3,500 and then the answer, the older answer is
  delivered where it should be dropped, so the remote clipboard's older text is written
  after the remote has moved on. The only test,
  `a_newer_list_without_text_makes_the_answer_in_flight_stale`, covers the NoText case
  alone; the invariant proptest, the wasm's `session_loop` tests and the fuzz target
  assert neither rule.

  **Fix:** add, before anything relies on the rules: a list without 13 and with no
  intent, and one before the answer, give no event; with a fetch in flight, a newer list
  with 13 and no intent drops the answer in flight. Only the no-intent case kills (b):
  the direction case is already superseded by `set_direction` (`handler.rs:271-273`),
  and `NotAnswered` with a fetch in flight cannot happen, since Monitor Ready resets the
  fetch (`:371`).

### page-2. The Connect-time note on automatic mode is erased at once in A and C (minor)

- [x] Fixed on 2026-09-30. **Where:** `static/index.html:2620-2630` (`clipboardNote` in `live`), `:1402-1412`
  (`sizeSettled`) and `:4204-4206` (`allScreensResize`); `static/store.mjs:504-522`
  (`settleResize`).

  **Evidence:** `live()` writes `clipboardDecision.status` to the bar, such as
  "clipboard: automatic mode is off (not in this browser), so Cmd+V and Cmd+C share it
  this session" or "... was not allowed ...". For a layout of several monitors
  `settleResize` returns `status: ''` rather than `null` when the parts are served as
  asked, and `sizeSettled` writes it, which empties the line. On a scratch copy a
  `pageRun` took automatic mode to "not allowed" (the first Connect asks with
  `readText`, the second connects): with Fit the note survived the login's `onResize`;
  with `Two monitors in this window`, and in C in both `TAB_WINDOW` and `TAB_FULLSCREEN`
  (`onResize(7440, 2338, parts)`), it went to `''`. That is not an artefact of the fake:
  `connect()` resolves when the login is sent, and ResetGraphics comes several drdynvc
  and RDPGFX round trips after Ready, so the note is erased within one frame's resize.
  The design ("Chrome's automatic mode", Connect) says the status gives the reason. This
  is not wave 5's item about where the Automatic option's text lives.

  **Fix:** keep the note pending and say it again after the login's first settle in a
  session with a layout, or have `settleResize`'s `''` clear only a line the size logic
  wrote. Runs for A and C that read the note after the login's `onResize`.

### page-3. The write-failure line reports a refusal for a write the page never made (minor)

- [x] Fixed on 2026-09-30. **Where:** `static/index.html:2972` (`copyChordWrite`), `:2986-2991`
  (`writeClipboardText`) and `:3009-3014` (`clipboardGesture`);
  `static/input.mjs:1351-1361` (`remoteWrites.settled`) and `:1202`
  (`REMOTE_WRITE_FAILED`).

  **Evidence:** (1) Without `navigator.userActivation`, a remote text with no promise is
  held. At the next key `clipboardGesture` goes ahead ("A browser without
  navigator.userActivation cannot say, and the write answers"), but `writeClipboardText`
  computes `active` as false and calls `clipboardSettled(c, id, false)` without calling
  `writeText`, so `failed` is counted and the line says "clipboard: the browser did not
  take the copied text ..." for a write never attempted (reproduced: `run.clip = []`).
  (2) Without `ClipboardItem`, `copyChordWrite` settles the chord's promise as failed at
  the keydown and the same line shows. The remote text then arrives with no promise
  pending and `writeText` writes it under the key's activation (`run.written =
  [['tab','copied there']]`), while the line still says it was not taken and the overlay
  reads "1 made, 0 held, 0 dropped, 1 failed". CLAUDE.md: never claim more than the page
  knows. The reach is small: only Firefox 120-126 has `userActivation` without
  `ClipboardItem`, and only Firefox before 120 or Safari before 16.4 lacks
  `userActivation`, all of them without WebCodecs, so against GNOME Remote Desktop their canvas is black
  anyway.

  **Fix:** tell "not attempted" from "refused", and count or report a failure only for a
  call the page made. For (1), let `writeClipboardText` call `writeText` when
  `userActivation` is absent, as `clipboardGesture`'s comment intends, or never hold for
  a gesture in such a browser. For (2), report nothing at the keydown and let the
  activation route write.

### page-4. The Share clipboard hint says Cmd+V pastes this computer's clipboard with the direction To this computer only (minor)

- [x] Fixed on 2026-09-30. **Where:** `static/store.mjs:624-627` (`clipboardSwitchHint`);
  `static/index.html:1455` and `:1579` (set once at load) and `:2756-2758`
  (`pasteShared`).

  **Evidence:** on a Mac the hint always reads "offered text goes to the remote as soon
  as it is shared; Cmd+V pastes this computer's clipboard, Ctrl+V the remote's". It is
  set once and never follows the Direction select beside it; `showCardClipboard` and
  `showDraftClipboard` leave it alone. With `to-local`, `pasteShared()` is false, so the
  Cmd+V keydown is cancelled and sent as Ctrl+V, and the run "text going to this
  computer only leaves Cmd+V a plain Ctrl+V, read from nowhere" (`input.test.mjs:9110`)
  shows that Cmd+V then pastes the remote's clipboard. The design specifies the same
  fixed text, so the gap is in the design as well.

  **Fix:** `clipboardSwitchHint(mac, direction)`, updated in `showCardClipboard` and
  `showDraftClipboard`; with `to-local`, say that Cmd+C and Cmd+X bring the remote's
  text here and that Cmd+V pastes the remote's clipboard. A case per direction in its
  test, and the design's text to match.

### page-5. `make test_js` passes with real key-path regressions in C and after a blur (minor)

- [x] Fixed on 2026-09-30. **Where:** `static/input.test.mjs` (its runs, and the `pasteHold` and `metaGate`
  unit tests), against `static/index.html:4734`, `:2768`, `:2712` and `:4778` and
  `static/input.mjs:1099`.

  **Evidence:** each mutation left `node static/input.test.mjs` and `node
  static/store.test.mjs` passing on a scratch copy. (a) `meta: e.metaKey` removed from
  C's `commandGate.key` (`index.html:4734`): a Cmd+Tab-back Cmd+V in the companion sends
  the offer and then a plain V (`key_down 47`) with no Ctrl, so the remote types "v".
  That is spike 2's case, tested for one window (`:9029`) and not for C. (c) `if
  (k.down) dropped.delete(k.code)` in `pasteHold.pass` made a no-op (`input.mjs:1099`):
  after a blur drops a held chord, V pressed and released leaves V down on the server
  (`key_down 47`, no `key_up`). (d) The tab blur's `clipboardAwayUnlessFocused(window)`
  removed (`index.html:4778`): in C a text held in the tab is written after the tab
  blurs to another application and comes back, against the design's "dropped when the
  page loses the focus before a gesture came". For (a), (c) and (d) the verifier wrote a
  run that passes on the reviewed tree and fails under the mutation, so they are not
  equivalent mutants. (b) `oneWindowChords()` changed to `isMac && !desk` (`:2768`) only
  delays a bare Command's `key_down` in one window and in A without sharing, against
  decision 12; the battery cannot see it because it reads the wire after both events.
  (e) `pasteKeys.clear()` or `commandGate.clear()` removed from `resetInputState`
  (`:2712`) is close to equivalent: the key's own `metaKey` rule gives the same wire,
  and a hold matters only if a redirect lands within its 250 ms, while the wasm drops
  keys queued during a login. Smaller survivors: `viewKey`'s `focused` dropped from the
  paste test, the one-window keyup's `meta`, the copy chord's 5 s timer moved to the
  tab's clock, the companion paste listener's `inputView` check, the tab paste
  listener's target check, `forgetInput`'s `pasteKeys.clear()`, `metaGate`'s `drop()`
  keeping `chord` or `under`, Command-up keeping `under`, unfocused letters taken as
  chords, `remoteWrites.gesture` skipping `expired()`, and `pasteChord` accepting
  `metaKey` off a Mac. The one-window paths are well covered (43 of 44 `index.html`
  mutations there were killed); C, blurs and redirects are where a defect passes.

  **Fix:** runs for: C with a Command whose keyup was lost (`meta: false`) and a
  Cmd+Tab-back Cmd+V (`meta: true`, no Command heard), in each view; a Mac session
  without sharing that sends Meta at its keydown, in one window and in A; a blur-dropped
  chord followed by a new Ctrl+V or Cmd+V all of whose keys are released on the wire; a
  held text dropped when the tab blurs to another application in C; a redirect during a
  pending Cmd+V and during a held-back Command, sending nothing to the new session. Unit
  cases for `metaGate`'s `drop` and `under`, and for `pasteHold`'s press clearing
  `dropped`.

### rules-1. CLAUDE.md still describes the tree before this branch (minor)

- [x] Fixed on 2026-09-30 by CLAUDE.md's part B and wave 6's rules. **Where:** `CLAUDE.md:383`, `:394`, `:521` and `:51`.

  **Evidence:** `:383` says "Five targets today: zgfx, rle, rdpgfx_dispatch, ts_request,
  spki", but `Makefile:257` has `FUZZ_TARGETS := zgfx rle rdpgfx_dispatch ts_request
  spki cliprdr`, and `readme.md:335` and `docs/audit/inventory.md:454-455` say six;
  the branch fixed the README's sentence and left CLAUDE.md's. `:394`'s "Two targets
  already drive a private parser through the public API" misses `cliprdr`, a third,
  which `fuzz/Cargo.toml:23-25` says the `testing` feature now reaches as well as
  TSRequest. `:521`'s `remo.connections` schema lacks `clipboard`,
  `clipboardDirection`, `clipboardAuto` and `clipboardControls`, which
  `normaliseConnection` (`static/store.mjs:693-722`) stores; it lacks `density` too, but
  that was already so before the branch. The Commands block (`:51`) lists `make live_login` and
  not `make live_clipboard` (`Makefile:162`), which logs a test account in and out of a
  real server. This is "CLAUDE.md part B" of the design's build plan step 6, planned and
  not yet done.

  **Fix:** six fuzz targets, with `cliprdr` named as the third target that drives a
  private parser through the public API (the second through `testing`); the four
  clipboard fields, and `density`, in the connections schema; `make live_clipboard` in
  Commands next to `live_login`, with what it does to the server.

### rules-2. todo.md, the design's Status and the web-client-ui schema still say waves 3 and 4 are unbuilt (minor)

- [x] Fixed on 2026-09-30. **Where:** `todo.md:20`; `docs/design/2026-09-28-clipboard.md:3-6`;
  `docs/design/2026-09-22-web-client-ui.md:101`; `docs/test-server.md:653`.

  **Evidence:** `todo.md:20` is still an open "No clipboard sharing ... the clipboard
  channel (cliprdr, MS-RDPECLIP) is not implemented", whose last sentence stops at waves
  1 and 2 "built and merged". The design's Status line says "waves 1 and 2 built ...
  before wave 3 is built", though this tree merges waves 3 and 4.
  `web-client-ui.md:101` still has
  `{"v":1,"items":[{id,name,host,port,user,domain,display,audio}]}`.
  `test-server.md:653` hedges "with `make live_clipboard` where the Makefile has that
  target", and `Makefile:162` has it. The build plan's step 6 ("CLAUDE.md part B;
  web-client-ui.md's schema line; todo.md; this file's status; the release") names these as
  the last step, and none is done in the reviewed tree or in wave 5's follow-ups. It overlaps
  rules-1, the CLAUDE.md part of the same step.

  **Fix:** do step 6 before the merge: close or rewrite the TODO item, update the
  design's Status line and `web-client-ui.md`'s schema line, and drop the hedge in
  `test-server.md`.

### rules-3. The desktop client's configuration-error help keeps its own list of core's spellings (minor)

- [x] Fixed on 2026-09-30. **Where:** `remo-sdl2/src/main.rs:76-79`; the clap docs in
  `remo-sdl2/src/config.rs:59-89`.

  **Evidence:** on a configuration error `main.rs` prints "RDP_CLIPBOARD - share the
  clipboard: both, to-remote or to-local (optional)" and "RDP_CLIPBOARD_CONTROLS -
  control characters in remote text: strip, strip-bidi or keep (optional)", and the clap
  doc says "DIRECTION is both (the default), to-remote or to-local". The design settles
  the opposite (`clipboard.md:612`, and again at `:2748`): "FromStr's error prints the
  three spellings, and the desktop client's and the wasm's refusals print that error, so
  no Rust frontend writes the list itself"; core's `ParseClipboardDirectionError` and
  `ParseClipboardControlsError` exist for that (`cliprdr/mod.rs:254-256` and
  `:335-337`). `clipboard_from_var`'s refusal does quote the error, so only the help
  keeps a copy. The `RDP_CLIPBOARD` line also leaves out words `clipboard_from_var`
  accepts (`config.rs:608-609`: empty, `0` and `false` for off; `1` and `true` for
  both), which the README documents. The lens also named the page's `DIRECTION_NAMES`
  (`store.mjs:588-592`) a third copy; the verifier refuted that part (see below).

  **Fix:** build the two help lines from the parse errors' `Display`, and add "1 or true
  for both; 0, false or empty for off" to `RDP_CLIPBOARD`'s.

### rules-5. The branch's review findings, and the ones left open, are recorded nowhere in the tree (minor)

- [x] Fixed on 2026-09-30 by this file and its last section. **Where:** `docs/audit/` (no file for the clipboard waves' reviews).

  **Evidence:** CLAUDE.md's Working rules: "Audits and reviews record their findings in
  docs/audit/ (one markdown file per audit, dated) rather than fixing everything at
  once." About 40 of the branch's changes cite a review, and under
  `docs/audit/` only PRX-TRACE-1's status and `inventory.md` change. One page track's
  review leaves four page mutants "without a run": "the overlay's clipboard group in a
  session without the channel, an ended session's write failure on the status line, and
  two that no reachable state tells apart". They are recorded nowhere in the tree: not in
  `docs/audit/`, `todo.md` or the design, and not in wave 5's work, whose own record
  holds only its follow-ups. Two of the four are, by that review's own account,
  equivalent mutants, and the multi-monitor items 5 to 7 reviews put their open findings
  in `todo.md` rather than here; even by that practice the two real leftovers belong in
  one or the other.

  **Fix:** a dated `docs/audit/` file for the clipboard waves' reviews, listing each
  finding with what fixed it, the two real leftover mutants as open and the
  two equivalent ones as such.

## Refuted or not confirmed

- rules-4, "Constants spelled again: a fourth literal 0xFFFF fast-path sentinel, and
  CLIPRDR_HEADER's 8 next to `pdu::HEADER_LEN`": refuted. No written rule is broken and
  the behaviour is correct: 0xFFFF was a bare literal three times before the branch, the refusal
  is recorded in the design and tested
  (`a_clipboard_on_the_fast_path_marker_is_refused`), the worst drift is a clipboard
  that is never ready with nothing leaked, and the 8 is MS-RDPECLIP 2.2.1's fixed
  header, named in `MAX_CLIPRDR_MESSAGE_LEN`'s doc. "Exists once" covers parsers and
  rules, not constants.
- privacy-2, in part, "the proxy's marker list has drifted from core's": refuted. The
  proxy's `marker_forms` equals core's; its extra forms are `websocket_forms`, added on
  top as the design specifies.
- rules-3, in part, "the page's `DIRECTION_NAMES` is a third copy of core's direction
  words": refuted. The rule binds Rust frontends, the design prescribes those option
  texts (`clipboard.md:1905`), and core's `words()` was made private on purpose.
- rules-1, in part, "`density` is missing from CLAUDE.md's connections schema": not this
  branch's. It was already missing before the branch (`store.mjs:561` there); only the clipboard
  fields are new staleness.

## Also open, from the waves' own reviews (rules-5)

The clipboard waves were reviewed track by track, and those reviews' findings were
fixed on the branch as they were raised. What they left open is recorded here, so it is in the tree:

- [x] Held to runs on 2026-09-30. Two page mutants no fake-DOM run kills (from the page track's review): the overlay's clipboard group
  in a session without the channel, and an ended session's write failure reaching the
  status line. Both are cosmetic; wave 5's channel report may already cover
  the first. Held to a run in wave 6's page track, or recorded there as equivalent.
- Two more that review named are equivalent mutants and need nothing: the paste listener's
  target check (a hold starts only at the canvas's own keydown, so no reachable state
  tells the mutant apart) and a closed companion's `clipboardchange` (a closed window
  fires no events).
