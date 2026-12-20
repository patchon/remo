# Every step of a connection, on the card

Status: decided 2026-10-19 by the maintainer, built the same day.

## What was asked

Connect turning into a spinner while it connects, and a Details box under it printing every step, from the DNS lookup and the TCP connects to TLS and everything else, which turns red with a clear message about what is wrong when an error occurs.

Today the card says `Connecting…` and then either goes away or says
`Connection failed: <text>`, where the text is whatever the layer that failed
wrote: a close code, a TLS alert, `CredSSP: the server refused the login`.
What happened before the failure is in the browser console at `?log=debug`
and in the proxy's journal, neither of which a person at the card looks at.

## The shape

- **Connect becomes a spinner** while an attempt is in flight: the button
  keeps its place and size, shows a spinner and `Connecting`, and is
  disabled; a `Cancel` button beside it ends the attempt (`attempts.cancel()`,
  which aborts the attempt's `AbortSignal`, by which the wasm ends the open
  or the login in flight and closes the socket: COR-002 of
  `docs/audit/2026-10-30-full-review/`, 2026-10-30; until then Cancel moved
  the page on and the attempt ran to its end) and brings the card back as
  it was. Under `prefers-reduced-motion` the
  spinner does not turn.
- **Details** is a disclosure (`<details>`) under the Connect row, shown from
  the first Connect on. Its summary line names the step in progress while
  connecting. Opened, it lists every line of the attempt, oldest first, each
  with the time since Connect was pressed, where it came from (`page`,
  `proxy`, `tls`, `core`, `wasm`) and its level. Debug lines are muted,
  warnings amber and errors red. A `Copy` button copies the lines as text,
  under the click's own activation. It keeps 2,000 lines. *Amended
  2026-10-23 (BUG-006 of the audit of 2026-10-22):* past that it keeps the
  first 500 and the newest, and one line where the others were says how
  many went, so a flood cannot push out how the attempt began (before, the
  oldest went first).
- **A failure turns Details red**: its border and summary take the danger
  colour, and the summary says what is wrong in the page's words with what to
  do about it (`explainFailure` in `static/input.mjs`, below). The raw text
  stays the last line inside, so nothing is lost by the rewording. It opens
  by itself only if the person had it open.
- A session that comes up hides the card, Details with it. A session that
  later ends brings the card back with that session's lines, red when it
  ended with an error, so a drop after an hour away shows its last lines too.

## Where the lines come from

Every line is a log record or a proxy step. Nothing writes a second account
of a step for the card: the card shows what the log says, so the two cannot
disagree.

### The wasm forwards its log records (one sink)

- `remo-wasm` installs a logger of its own in `start()`, in place of
  `console_log::init_with_level`. It writes to the console exactly as
  before, through `console_log::log`, for records at or under the `?log=`
  level, and it also hands every record **from `remo_core`,
  `remo_tls` and `remo_wasm`** (each name alone or followed by `::`)
  **at `debug` or above** to the page's sink when one is set. `trace` never
  goes to the sink: it is per-PDU and byte-level. (Since 2026-10-29,
  `docs/design/2026-10-29-one-log.md`, the console is silent unless `?log=`
  names a level, so a line is in Debug or, asked for, in the console too.)
- The page sets the sink once, at start-up, with a new export
  `set_step_sink(fn)` (`null` removes it). It is called as
  `fn(level, source, text)`: `level` is `error`, `warn`, `info` or `debug`;
  `source` is `core`, `tls`, `wasm` or `proxy`; `text` is the record's
  message. A sink that throws is ignored.
- One global sink, not one per `connect()`: log records are global, so a
  per-call sink could not be told which session a record belongs to. The page
  decides which attempt the lines are for, as it does for every other
  callback (`connectAttempts`).
- With a sink set the log facade's maximum level is at least `debug`, so the
  login's debug lines are formatted even when the console shows `info`; the
  console filter is the logger's own. Debug lines are protocol steps and
  state transitions (Logging conventions), not per frame, so this costs a
  function call per line.
- **Privacy is the log's**: no line at any level carries a password, a
  clipboard's contents or a redirect's user name, and the tests already hold
  core and the wasm to that at `trace`. The sink adds no new kind of content:
  it shows the person at the page the same lines their console would. The
  page stores none of it.
- The login path's debug lines are reviewed so each step says what it did
  with the facts a person needs (which protocol the server chose, which
  channels were joined, how the certificate was trusted, what TLS settled
  on), without changing behaviour. Where a step logs nothing today it gets
  one line.

### The proxy says what it did before the relay

- Before the policy frame the proxy sends its own steps as WebSocket Text
  messages, each `STEP: <text>`, at most 16 a session and 200 bytes each, the dial's
  at most 15 so the outcome always has its line (2026-10-23, audit).
  The wasm's `onmessage` logs each one at `info` under the target
  `remo_wasm::proxy` as it arrives, which the sink hands on with source
  `proxy`. A page from before this change ignores Text messages that are not
  `ERROR:` (it logs them at `debug`), so no version bump is needed.
- **PRX-02 stands by default.** The proxy has never told the browser why a
  dial failed, since the difference between refused, unreachable and a name
  that does not resolve is a port-scan oracle; the browser gets the class
  (`target unavailable`, `target not allowed`), the journal the rest. So by
  default the proxy sends one line, and only on success: `connected to
  <address> in <n> ms`.
- **`--show-dial-steps`** (off by default) is the operator's choice to let
  the browser see the dial as the journal does: `resolving <host>`, `<host>
  resolved to <addresses> in <n> ms`, `connecting to <address>`, each
  attempt's failure with the OS's reason, `connected to <address> in <n> ms`,
  and before a close for `target not allowed` or `target unavailable` the
  reason the journal gets. It is for a deployment whose users may learn what
  the allowlist's names resolve to and which of its addresses answer; the
  allowlist still bounds what can be asked.
  Since 2026-11-06 (R3-05 of `docs/audit/2026-11-06-release-review/`) a name
  no `--allow` rule names for its port is told less: a rule of addresses for
  the port, an `--allow` of an address among them, lets such a name be looked
  up, and the steps and the refusal told the browser what any name resolved
  to and which names exist. It is said resolved only once every address it
  resolved to is allowed, and its refusal only as matching no rule, in the
  same words whether it resolved outside the rules or did not resolve
  (`TargetPolicy::shown_refusal`); the journal keeps the whole reason.
- The startup line names the flag when it is on. The steps are sent under
  `--idle-timeout`, like everything from the dial on, and a browser that does
  not take them fails the frame's send that follows, as today.

### The page's own lines

The page adds lines for what only it sees: the target it parsed and the URL
of the proxy, the clipboard permission it waited for, the WebSocket's close
code, a reconnect's attempt number, and the end. They are formatted as the
others, with source `page`.

## Saying what is wrong

`explainFailure(text)` in `static/input.mjs` turns the raw end of an attempt
into `{ title, hint }`, one sentence each, in the page's words
(`docs/design/2026-10-19-wording.md`). It reads the text by the same
spellings the layers write (each spelling held by a guard against the
crate's own source, as `describe_close` is): the proxy's close reasons, the
TLS client's refusals, core's CredSSP refusal, core's lost ZGFX stream (added
2026-10-23 with the session end it names, DEC-REQ-004), core's refusal of a
changed protocol echo (added 2026-10-23, DEC-REQ-003; its guard is
`remo-core/tests/page_spellings.rs`), the connect timeout and the
WebSocket's close codes. Unknown text gets a plain `Couldn't connect` and
the text itself as the hint. The table is pure and tested case by case.

## What is not done

- No step timings are computed by the page beyond the time since Connect;
  durations come from the layer that measured them.
- Details is not shown during a session; the debug overlay (`?debug=1`)
  stays the place for a running session's numbers.
