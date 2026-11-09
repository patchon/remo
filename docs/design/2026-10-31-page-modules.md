# Splitting the page's script into modules (design note, no code)

Decided 2026-10-31 as D-6 of `docs/audit/2026-10-30-full-review/decisions.md`
(the review's first architecture proposal): a design note first, no code in that batch.
This is the note. It says what the page's script is today, what it would be
in modules, what stands in the way, in what order the work would go and how
it would be checked, so the maintainer can decide whether and when to do it.
Nothing here is built.

## What it is today

`static/index.html` holds the markup, the style block and one module
script of 9,750 lines (lines 2816 to 12561): 392 functions and 392
top-level `let` and `const` declarations, in 41 sections each under a
`// ── name ──` header, from Screens and the loading view to the floating
bar, the phone's keyboard, Connecting and Details, Preferences, the session
window and Pop out, the card's window, Display size, Saved connections and
their colours, the clipboard (its settings, Chrome's automatic mode, the
session's clipboard, its keys, files, the streamed Save, a drop, remote text
written here), the pointer, Web Audio, the decoders and the video worker,
Statistics, keyboard, mouse and touch input, and seven sections of Use all
screens. The pure helpers already live beside it in `input.mjs` (6.2k lines,
268 exports) and `store.mjs` (2.1k lines), tested by `make test_js`; the
video worker and the service worker are files of their own.

What holds the script together is its shared state: the 392 top-level
bindings are read and written across sections (`controller`, `sessionSettings`,
`reconnecting`, `lastEnd`, `desk`, `video`, `upload`, the bar's and the
window's elements, the loading view's timers), and a section's functions call
the others' freely. A reader of one topic reads around the whole script, and
every edit of the page changes the one hash the proxy's policy carries for it
(D-2).

## What it would be

`index.html` keeps the markup, the style block, the first-paint script (which
must stay inline to beat the first paint) and a short module script: the
imports, the one `connectAttempts()`, the shared state object, and the wiring
of each topic's `install(ctx)`. Each topic is a module of its own under
`static/`, each the four-edit rule (CLAUDE.md, Browser page: a copy rule in
the Makefile and `PROXY_ASSETS`, the name in `build.rs`'s `ASSETS`, a route
and `serve_*` in `lib.rs`), fetched by the browser as `'self'` under the
page's policy, so the inline hash covers the bootstrap alone:

| module | sections it takes (today's headers) | lines |
|---|---|---|
| `page-connect.mjs` | What the page says while it connects; Connecting, and Details; the card's form and `connectAttempts`' use; Reconnect automatically | ~900 |
| `page-window.mjs` | Preferences; The window More options opens; it moves by its title row; A ? on a group's heading; Display size; Saved connections; Saved: every connection; A connection's colour; Focus rings | ~1,900 |
| `page-bar.mjs` | The floating bar; the phone's keyboard; Keys | ~1,300 |
| `page-session.mjs` | The session window; Pop out; The session's numbers (Statistics); The desktop size during a session | ~1,100 |
| `page-clipboard.mjs` | The clipboard's settings; Chrome's automatic mode; The clipboard during a session; The clipboard's keys; Files through the clipboard; A Save that streams to disk; A drop pastes; remote text written here | ~2,300 |
| `page-video.mjs` | Server-side mouse pointer; Web Audio; the decoders; The video worker | ~1,000 |
| `page-input.mjs` | Keyboard input; Input state the server may still hold; Mouse input; Touch gestures and zoom | ~700 |
| `page-screens.mjs` | the seven Use all screens sections | ~2,000 |

Eight modules, each around a topic a design doc already names, each with
its own `install(ctx)` that takes the shared state and the elements it owns
and returns what the others call.

## What stands in the way

1. **The shared state.** The 392 bindings are the real work: each must
   become a field of one `ctx` object (`ctx.controller`, `ctx.session`), or
   an export with a setter, and every read across topics named. A first
   census (grep of each binding's uses by section) decides which are a
   topic's own (most) and which are shared (perhaps 40); the shared ones go
   into `ctx` first, before any module moves. Without that step the modules
   would import each other in circles.
2. **The guards that read `index.html` by text.** `connectGuard`,
   `visibleSelects`, `POLICY_GUARD`, `wiringGuard`, `cookieUses`,
   `geometryCopies`, `allScreensGuard`, `clipboardGuard`,
   `settingsOnTheBar` and the window-calls guard read `index.html` (and two
   helpers) as text. Each would read the modules too: `sibling()` already
   reads a list of files (`GEOMETRY_FILES`), so the change is the list and,
   where a guard's rule is "exactly one call in the page", "exactly one call
   across the page and its modules".
3. **The page runs** in `input.test.mjs` (`runPage`): they evaluate the
   page's script in a fake DOM with fake `connect`, `Desk`, `VideoDecoder`,
   windows and clipboard. With modules, `runPage` imports the modules
   through the same fakes (a `--import` map or a loader that rewrites the
   bootstrap's imports to the test's fakes); the runs themselves keep their
   assertions. This is the part to prototype first, since the runs are what
   make the split safe.
4. **The harness.** `tools/browser_repro.py` drives `window.toggleConnect()`
   and reads `#status` and element ids; the bootstrap keeps `toggleConnect`
   on `window` and the ids stay, so the harness needs nothing.
5. **The proxy's embedding.** Eight more files is eight more copy rules,
   `ASSETS` entries and routes, each served no-store, brotli and gzip; the
   `every_asset_has_its_copy_rule_its_embed_and_its_route` test holds the
   four edits to one list. The page's bytes do not change; the requests do
   (one more round trip per module on a cold load, all under HTTP/1.1 with
   no push), which `tools/perf_session.py`'s navigation timing measures:
   the time to the first frame is the number to hold (0.5 s client today,
   performance_worklog.md).

## The order

1. The census of the shared bindings, and `ctx`: one commit that introduces
   the state object inside the one script and moves the shared bindings into
   it, with no module yet. Every page run passes as before; the guards see
   one file still.
2. `runPage` learns to load the bootstrap plus modules through its fakes,
   proven on one small module first: `page-input.mjs` (the fewest shared
   bindings, well tested by the key gates' unit tests).
3. The leaves, one module a commit, each with its guards' lists widened:
   `page-screens.mjs` (self-contained, its own guard and runs),
   `page-video.mjs`, `page-clipboard.mjs`.
4. The topics around the card and the bar last (`page-window.mjs`,
   `page-session.mjs`, `page-bar.mjs`, `page-connect.mjs`), since they share
   the most state with everything else.
5. After each: `make check` (the page runs and guards), the headless harness
   against the test server (`docs/test-server.md`'s loop), and at the end a
   `tools/perf_session.py` run for the load time and the per-message cost,
   which must not move.

## Risks

- A binding missed in the census becomes an implicit global at run time, in
  a browser only: the runs in a fake DOM catch most, not all. The policy
  (D-2) does not help here, and `'use strict'` in modules makes the miss a
  `ReferenceError` rather than a silent global, which is what we want.
- Module evaluation order: a topic's `install` that reads another's elements
  before that one has installed. The bootstrap installs in one fixed order
  and nothing runs at import time; a test holds that.
- The Rust guards that read the page's files (`page_spellings.rs` in core,
  tls and the wasm, `wasm_stage_words.rs`, `socket.rs`'s grammar guard,
  `desk.rs`'s and `input.rs`'s) read `input.mjs`, `store.mjs` and
  `input.test.mjs`, never the script in `index.html`, which Rust names only
  in comments; they are unaffected.

## Open for the maintainer

- Eight modules as above, or fewer (the clipboard alone is 2,300 lines and
  could be two: the session's and the files').
- Whether to take step 1 (the state object) on its own soon, since it pays
  by itself: it names what the page shares, which is what every reader of
  the script today reconstructs.
