# Clipboard sharing: questions for the maintainer

Only what the design (`2026-09-28-clipboard.md`) could not settle from the six decisions, the spikes
and the sources, and what changes behaviour a user sees. Each question has the default
the design and its CLAUDE.md text are written with; a different answer
changes both before wave 0. Everything else the first draft left open is settled in the
design ("Open questions", last paragraph).

## 1. Input queued while a session logs in

**Why it comes up.** Decision 5 says core never fetches the list that answers our empty
first list, which GNOME Remote Desktop sends +13 ms after `Ready` when the remote clipboard has an owner
(spike A). Core recognises it as a list that arrives before the server has answered that
empty list. But the browser replays input queued during a login: the wasm's input queue
lives across a redirect's re-login (`session.rs:235, 425-449`). A replayed click normally
goes out before the server's answer and is not counted, but nothing guarantees it; one
that went out after the answer would make core fetch the pull list and write the remote
clipboard over the local one at connect.

**Options.**
- (a) The browser drops key and button presses queued during a login, in every session,
  clipboard or not; releases, moves and everything else go on. Deterministic.
- (b) The same, only in sessions that share the clipboard.
- (c) Nothing is dropped; core's rule alone, with a race of a few milliseconds.

**Default and recommendation: (a).** A key typed before the session showed lands wherever
the remote focus is, which is spike A's near miss, so dropping it is safer in every
session, and one rule for all sessions is simpler than one that depends on a setting.

**Cost.** A behaviour change outside the clipboard, test-first in the wasm: keys typed
during GNOME Remote Desktop's 2.7 s greeter-to-session handover no longer reach the new session.

## 2. Copy intent: which remote lists are fetched

**Why it comes up.** Decision 5 fetches every server list that offers text, except the
one at connect. A list also comes when the remote clipboard changes with no copy by the
user: a remote clipboard manager, a script, a program that clears the clipboard after a
timeout. In automatic mode that text would replace the local clipboard at once; in the
key-driven route at the next key or click.

**Options.**
- (a) Fetch only a list that follows a key or button event the session sent (press or
  release) by at most 2 s (`COPY_INTENT_WINDOW`), with the frontend's injected clock. A
  copy through the session follows its key or click by 20 to 100 ms (spike A).
- (b) The same with another window.
- (c) No such rule: every list after the answer to our empty list, as decision 5 reads.

**Default and recommendation: (a).** It keeps a remote clipboard that changes on its own
while the user is idle off the local one, in every frontend, and is one rule in core.

**Cost.** A remote copy that lands more than 2 s after the user's last key or click (a web
application's asynchronous copy button, `sleep 5; wl-copy`) does not come here; the user
copies again. It is no defence while the user types: every key opens the window again,
and the design says so.

## 3. Control characters in remote text

**Why it comes up.** A remote copy can carry an escape sequence into a local terminal:
`ESC [201~` ends bracketed paste, and what follows runs as typed. CF_UNICODETEXT carries
any character, and the protocol has no opinion.

**Options.**
- (a) Remove C0 controls but TAB and LF, DEL and the C1 controls (U+0080 to U+009F) from
  every remote text before a frontend sees it; keep the bidirectional formatting
  characters.
- (b) (a), and remove the bidirectional embedding, override and isolate characters
  (U+202A to U+202E, U+2066 to U+2069) too.
- (c) Keep the text as the remote application put it.

**Default and recommendation: (a).** It takes out every escape sequence and C1 control,
which is what a terminal acts on, and leaves right-to-left text as it was copied.

**Cost.** A text that holds a control character on purpose (a form feed in a log, colour
codes copied out of a terminal) arrives without it. (b) would also change right-to-left
text; (c) leaves the pastejacking path open. A newline stays under every option, and in
a terminal without bracketed paste it runs what came before it.

## 4. A local text offered before the channel is ready

**Why it comes up.** Monitor Ready comes +5 to +12 ms after `Ready`, and a paste during
a redirect's handover reaches the new session before its Monitor Ready.

**Options.**
- (a) Refuse it as `NotReady` and keep nothing.
- (b) Keep the latest and send it right after the empty first list.

**Default and recommendation: (a).** The empty first list exists because an offer at
connect overwrites the user's remote clipboard (measured); (b) would do exactly that a
millisecond later.

**Cost.** A Cmd+V during a handover is not offered; the user pastes again.

## 5. No longer applies

Question 5 was whether a client since removed should send Cmd+C, Cmd+X and Cmd+V on macOS
to the remote as Ctrl, as the browser does. The maintainer answered (a), its keys unchanged
(below); it stopped mattering when that client went, and the number is kept so that
references stay stable.

## 6. The Command gate in one window and in "Two monitors in this window"

**Why it comes up.** Decision 2 needs Command held back until the letter is known, and
today only Use all screens holds it back (settled 2026-09-27, item 5's open question 5).

**Options.**
- (a) One monitor and A go through the gate only in sessions that share the clipboard on
  macOS.
- (b) Always on macOS, whether or not the clipboard is shared.

**Default and recommendation: (a).** It leaves every session without sharing exactly as
the 2026-09-27 settlement has it.

**Cost.** Command behaves a little differently with sharing on (a bare Command waits for
the next key or pointer event before it goes); (b) would be one rule everywhere at the
price of changing every Mac session now.

## Answered by the maintainer on 2026-09-28
1. (a): the browser drops key and button presses queued during a login, in every session.
2. (a): fetch only a list within COPY_INTENT_WINDOW (2 s) of a key or button event.
3. **A setting**, not a fixed rule: the user chooses how control characters in remote text are treated. Designed as a per-connection choice beside the clipboard's switch and direction, three values: strip C0 but TAB/LF, DEL and C1 (the default, the old option a); also strip the bidirectional embedding/override/isolate characters (option b); keep the text exactly (option c).
4. (a), settled by the design's recommendation: refuse an offer before Monitor Ready as NotReady and keep nothing.
5. (a): a client since removed keeps its keys in this step. No longer applies.
6. (a), settled by the design's recommendation: the Command gate in one monitor and A only in sessions that share the clipboard on macOS.
