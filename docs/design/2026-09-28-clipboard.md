# Design: sharing the clipboard

Date: 2026-09-28
Status: decided; waves 1 to 5 built (waves 1 and 2 on 2026-09-29,
waves 3 and 4 the same day, wave 5 on 2026-09-30), and this text brought into line with what each built; reviewed on 2026-09-30 (`docs/audit/2026-09-30-clip-main-review.md`), whose findings
wave 6 fixed; in use since 2026-10-02. Spikes
A and B done on 2026-09-28; the maintainer's six
decisions made the same day, before and after them (below). Revised the same day after a
protocol-security review and a build review ("What the reviews changed"), and again after
the maintainer answered the six questions this text had left (`2026-09-28-clipboard-questions.md` beside it,
its last section): the third, control characters in remote text, as a per-connection
setting ("What the answers changed"), and the rest as this text assumed. Nothing is open.
Scope: `remo-core` (a new `protocol/cliprdr`, the static channel plumbing, the
transport's trace dumps, three login options, one event, three session methods, `plugin`
removed), `remo-wasm` (three `connect()` keys, the `onClipboard` callback among them,
controller methods, a clock, input queued during a login), `static/` (the paste route,
the macOS keys, the writes, Chrome's automatic mode, the settings), in `remo-proxy` its
tests, its README and its logger's install, and in `remo-log` a cap on third-party
libraries' log levels.
Specs: [MS-RDPECLIP] v20240423 (Clipboard Virtual Channel Extension) and [MS-RDPBCGR]
for the static channel under it. Format 13 is Win32's "Standard Clipboard Formats"
(CF_UNICODETEXT: UTF-16, CR-LF line ends, a NUL at the end), which MS-RDPECLIP names but
does not define. Browser claims cite the W3C Clipboard API and events Editor's Draft of
24 June 2026 ("the ED"), HTML's user activation, or the Chromium and WebKit sources named
beside them. The control-character setting cites Unicode's general category Cc
(`UnicodeData.txt`), UAX #9 revision 52 for the bidirectional characters, ECMA-48 for
the controls and xterm's control sequences for bracketed paste. Where a claim rests on a
spike it says so. "Item 5" and "item 6" are
`docs/design/2026-09-25-browser-multi-monitor.md`'s item 5 and
`docs/design/2026-09-28-use-all-screens-window.md`, the tab's screen as an ordinary window.

## Who it is for

Anyone copying between the machine in front of them and the remote desktop: a command
into a remote terminal, a password from a local password manager into the greeter, a log
line back out. The browser page, by a setting on the connection. Today it cannot, either
way: the clipboard channel is not implemented (`todo.md`), and the desk check of "Use all
screens" on 2026-09-28 recorded that paste from a Mac into the session does not work in
any mode.

The server is GNOME Remote Desktop 51.0 with FreeRDP 3.32.0 and Mutter 51.0 on
Fedora 45, in system mode: a greeter, then the user's session after a redirect. This
step is text only, CF_UNICODETEXT (13), both ways.

## Decisions (made by the maintainer on 2026-09-28)

1. **A switch plus a direction, per connection, off by default.** The directions are
   both ways, to the remote only, and to this computer only.
   - The switch is fixed at login. The channel is named in Client Network Data
     (MS-RDPBCGR 2.2.1.3.4), and GNOME Remote Desktop creates its clipboard only for a client that
     joined `cliprdr` (`grd-session-rdp.c:2088`), so turning it on is a reconnect, as
     audio is.
   - The direction is a filter this client applies, as FreeRDP's
     `/clipboard:direction-to` is (`client/common/cmdline.h:131-139`), so it can change
     mid-session.
2. **Mac keys in the browser, with sharing on.** Cmd+C, Cmd+X and Cmd+V go to the remote
   as Ctrl and the same letter, Shift kept, and Cmd+V also carries the local text
   through the page's paste event. Accepted costs: the three chords Command stands for
   (Super+C/X/V, or Alt+C/X/V with Swap Alt/Meta) are out of reach while sharing is on,
   and Cmd+C in a remote terminal is Ctrl+C, an interrupt.
3. **Chrome's automatic mode, an option per connection.** The permission is asked at
   Connect, before any window is fullscreen. While the page has focus, copies on either
   side sync both ways on their own. The key-driven route stays the default, and in
   Safari and Firefox the option is off, with the reason.
4. **Writing remote text locally, outside automatic mode.** A promise-valued
   `ClipboardItem` write is started in the copy chord's keydown and resolved with the
   next remote text. Failing that, `writeText` under the activation of a key or a click.
   Never without a gesture outside automatic mode.
5. **Core's fetch policy.** Core fetches CF_UNICODETEXT (13) at once when a server list
   offers it, a departure from MS-RDPECLIP 1.3.1.4 that the code states, except the list
   that answers our first, empty Format List at connect. The first Format List is always
   empty. Core reads only 13, never CF_TEXT (1). A cap of 1 MiB each way, a named
   constant, logged when it bites, and a reassembly cap per channel.
6. **API.** `plugin::Plugin` and its test are deleted, and `RdpEvent` becomes
   `#[non_exhaustive]`, both in the 0.2.0 that `RdpEvent::Clipboard` forces anyway.

Settled by the data (spike A in a session, below): offering is sending, the first list
is empty, there is no paste race over loopback, and only 13 is read.

### Settled by the maintainer's answers (2026-09-28)

The six questions this text could not settle from the decisions, the spikes and the
sources are in `2026-09-28-clipboard-questions.md`, with the options and costs the maintainer weighed. The
answers, numbered on from the decisions and cited by these numbers below:

7. **Input queued while a session logs in** (question 1, option a). The browser drops
   the key and button presses it queued during a login, a redirect's re-login
   included, in every session, clipboard or not, and, made exact on
   2026-09-29, the releases queued with them: every such release belongs to a press the
   new session never saw, and a release replayed after the server's answer would count
   as copy intent, so dropping presses alone left the rule to timing. Moves and
   everything else go on in order.
8. **Copy intent** (question 2, option a). Core fetches a server list only within
   `COPY_INTENT_WINDOW`, 2 s, of a key or button event the session sent, by the
   frontend's injected clock.
9. **Control characters in remote text are a setting per connection** (question 3, not
   one of the options offered): beside the clipboard's switch and direction, three
   values:
   - `strip`, the default: remove the C0 controls but TAB and LF, DEL and the C1
     controls, and keep the bidirectional formatting characters (the old option a);
   - `strip-bidi`: that, and the bidirectional embedding, override and isolate
     characters, U+202A to U+202E and U+2066 to U+2069 (the old option b);
   - `keep`: the text exactly as it was decoded (the old option c).

   Designed in "The control-character setting" below and in every place it reaches.
10. **A local text offered before the channel is ready** (question 4, option a) is
    refused as `NotReady`, and nothing is kept.
11. **No longer applies:** a client since removed kept its keys on macOS in this step, the
    remote's chords the physical Ctrl ones (question 5, option a). The number is kept so
    that references stay stable.
12. **The Command gate in one monitor and A** (question 6, option a) runs only in
    sessions that share the clipboard on macOS; without sharing, a bare Command is held
    back in C only, as settled on 2026-09-27. **Amended by the maintainer on
    2026-10-02:** the gate runs in every session on macOS, one monitor and A included,
    sharing or not, with `ctrlChords` only where the clipboard is shared. The desk had
    found (2026-10-01) that an ordinary window gets Command's press and release before
    its blur, so a Command sent as it comes made every Cmd+Tab away a bare Super tap
    and GNOME opened Activities; the clipboard review since wave 6 found the sessions
    this decision kept out of the gate still doing it.

## What the reviews changed

Two reviews read the first draft on 2026-09-28. Every blocker and major finding is fixed
below; the minor ones are folded in. In short:

- **The transport's trace dumps printed clipboard text** (blocker). `Tpkt` and `X224`
  hex-dump the first 64 bytes of every frame at `trace`, and only Client Info was
  redacted, so a cliprdr frame printed about 16 UTF-16 characters of its text. They now
  print a Send Data PDU's user data only for the I/O channel ("The transport's trace
  dumps"), and every no-log test looks for the text in the forms a dump or a `{:?}`
  prints it, not only as text.
- **Recognising the list that answers our empty first list** no longer counts a press a
  frontend replays from before `Ready`: core counts only input sent after the server
  answered that list, and the browser drops key and button presses queued while a
  session logged in (decision 7).
- **A lost Format Data Response no longer stalls remote-to-local for the session**:
  every loss core can see ends the request, and a request older than 5 s, by a clock the
  frontend injects, is abandoned.
- **The security section says plainly what a server can do**, scopes the page's
  gesture rules to the page, adds copy intent (a list is fetched only within 2 s of the
  user's own key or button, decision 8) and control-character stripping (a setting since
  the answers, decision 9), and no longer claims more for automatic mode than it does.
- **"No `{:?}` can print clipboard text" is now true by construction**: PDU payloads and
  the offer are a redacting type too, `Reassembly` has a hand-written `Debug`, and
  `ClipboardText` has no `Display` and no `Deref`.
- **The build plan** waits for item 6, fixes every track's file list the
  reviewers found short, keeps every commit passing clippy (one stated `allow` on three
  private modules until wave 2 calls them), lands the page's `connect()` keys with the
  wasm, and names the test scaffolding. The CLAUDE.md text is requoted as it then stood.
- Smaller: a second Monitor Ready resets the recognition; the echo rule hashes the
  normalised text and covers the frontend's own echo for 1 s; `pasteHold` drops the chord
  on a blur and sends nothing; the page checks a JavaScript bound before handing a text to
  the wasm; the automatic mode's permission is asked once, on a Connect of its own, before
  Use all screens' grant; the journal check counts what GNOME Remote Desktop logs at `warning`; two
  citations are corrected.

## What the answers changed

Five answers confirmed what this text already said, and their "open question" marks are
now decisions 7, 8, 10, 11 and 12. The third made the fixed clean-up of remote text a
setting (decision 9), which reaches every layer:

- **Core** keeps the one clean-up function and gives it the mode:
  `clean_remote_text(text, ClipboardControls)`, applied by the handler before a
  `RemoteText` event is made ("The control-character setting"). The mode comes in as
  `LoginOptions::clipboard_controls`, kept by `follow()`, and changes mid-session through
  `RdpSession::set_clipboard_controls`, as the direction does.
- **The wasm** takes a third required `connect()` key, `clipboardControls`, and a
  controller method, `set_clipboard_controls`.
- **The page** stores `clipboardControls` with the connection (absent or unknown reads
  `strip`), shows it on the card, in the saved-connections dialog and in the session
  options menu only while the clipboard is shared and text can come here, and says in
  its hint what each value costs.
- **Security** says plainly what `keep` costs, and what `strip` still lets through.
- **The build plan and the desk checks** gain a track owner for each piece and one case
  per mode.

## The spikes

### Spike A: GNOME Remote Desktop's cliprdr, with hardcoded bytes (2026-09-28)

A throwaway hack that named `cliprdr` at login and sent MS-RDPECLIP section 4's bytes,
never merged. It ran headless on testhost against `127.0.0.1:3389`: first 15 runs (30
logins) at the greeter, then 3 logins into a GNOME session as the test account, driving
GNOME Text Editor, Ptyxis and Firefox through the session. Versions: GNOME Remote Desktop 51.0,
freerdp-libs 3.32.0, Mutter 51.0, GDM 51.0, gnome-text-editor 51.0, Fedora 45. Tags as
in the reports: **measured** (on the wire, in the journal or in pixels), **source**,
**inferred**.

- **Which connections carry the channel (measured).**
  - The system daemon's hop: GNOME Remote Desktop assigns the channel (id 1006) and sends nothing on it
    in the ~2.55 s before its Server Redirection, in all 15 runs. By source, GNOME Remote Desktop starts
    the clipboard only when the session is ready (`grd-session-rdp.c:2088-2097,
    2117-2131`), which that hop never is.
  - The greeter's hop, 15 of 15, and every user-session connection, 3 of 3: Clipboard
    Capabilities (7) then Monitor Ready (1), each one chunk with flags `0x03`, in the
    same millisecond, +5 to +12 ms after `Ready`.
  - Nothing on cliprdr during login, on any hop: both login loops were instrumented and
    logged `0 chunk(s) arrived during login` in all 30 logins at the greeter and on each
    of the 3 user-session connections.
- **GNOME Remote Desktop's capabilities (measured, on all 15 greeter and 3 user-session connections):**
  `07 00 00 00 10 00 00 00 01 00 00 00 01 00 0c 00 02 00 00 00 3e 00 00 00`, one General
  set, version 2, generalFlags `0x3E`, as GNOME Remote Desktop's source predicts (`grd-clipboard-rdp.c:
  2444-2448`). GNOME Remote Desktop read ours, `0x02`, as `Client capabilities: long format names`.
- **Offering is sending (measured).** After a non-empty Format List, GNOME Remote Desktop answered OK in
  2 to 6 ms and then, with no key pressed, sent a Format Data Request for 13, +13 to
  +26 ms after `Ready`. Every new list got exactly one request, 2 to 3 ms after it,
  whether or not anything pasted (30 of 30 in the session). A Ctrl+V caused no request:
  two pastes 4 s apart in Text Editor were both served from the one fetch. By source the
  requester is Mutter's clipboard manager, which copies text as soon as the owner
  changes (`meta-clipboard-manager.c`, `owner_changed_cb`), and GNOME Remote Desktop caches per MIME type
  until the next list (inferred; GNOME Remote Desktop's debug log was not on).
- **What connecting does to the remote clipboard (measured, in the session).**
  - A non-empty first list, with Text Editor owning the remote clipboard: GNOME Remote Desktop sent no
    list of its own, fetched our text, and the next Ctrl+V in Text Editor pasted our
    text, not the user's copy. **A first offer overwrites the remote clipboard.**
  - An empty first list, with Firefox owning it: OK at +2 ms, then GNOME Remote Desktop's own Format List
    for the current owner at +13 ms after `Ready` (`1, 1, 13, 13, 0xD010 "HTML
    Format"`). **An empty first list pulls the remote clipboard.** Mutter pushes the
    current owner when EnableClipboard carries no MIME types
    (`meta-clipboard-session.c:287-322`, source).
  - With no owner (the greeter, a fresh session) no list comes at all: 16 s of nothing
    after an empty first list.
- **Remote to local (measured).** Every copy made GNOME Remote Desktop send a Format List at once (20 ms
  after the keys at the greeter); the data came 2 to 16 ms after our request for a few
  kB, and 5 to 80 ms after it for 128 to 200 kB. Text Editor and Ptyxis listed `1, 13`;
  Firefox listed `1, 1, 13, 13, 0xD010 "HTML Format"`, once as two lists 1 ms apart.
  Every entry was unnamed but "HTML Format". Id 13 always carried the right text. **Id 1
  did not**: requested by hand, Firefox's CF_TEXT was Latin-1 (`åäö` as `e5 e4 f6`) and
  Text Editor's was ASCII with backslash escapes (`\C3\A5\C3\A4\C3\B6`).
- **Sizes (measured).**
  - Out, 5 kB: a 9,888-byte message in 7 chunks of at most 1,600 bytes, flags `0x11`,
    `0x10`, `0x12`. Out, 100 kB: 202,668 bytes in 127 chunks, pasted into Text Editor.
  - In, 5 kB: 9,890 bytes in one chunk at the greeter; 19,766 bytes in 2 chunks (16,256
    + 3,510) in the session, flags `0x01` and `0x02`, **never SHOW_PROTOCOL**. In,
    100 kB: 202,668 bytes in 13 chunks (12 x 16,256 + 7,596), 5 ms after our request,
    matching the text exactly. The 65,539-byte `MAX_CHANNEL_MESSAGE_LEN` of the day drops it.
  - Line ends: GNOME Remote Desktop sent CRLF for every line and Text Editor showed the pasted document as
    LF, which is GNOME Remote Desktop's CRLF-to-LF conversion (source: WinPR's synthesizer).
- **The paste race (measured, loopback).** A new Format List on Ctrl+V's keydown with
  the keys sent at once: 20 of 20 pastes at the greeter and 20 of 20 in Text Editor
  showed the new offer. With the keys held until GNOME Remote Desktop's Format List Response (1 to 2 ms):
  1 of 1 and 10 of 10. **No race was seen.**
- **The greeter (measured).** Ctrl+V pasted into GDM's password field (read off the
  screen with the field's peek icon, emoji intact), and a copy out of the "Not listed?"
  field came back exact. Nothing was ever submitted.
- **GNOME Remote Desktop's journal (measured):** 0 `Possible protocol violation`, 0 `Timeout reached`, 0
  `CheckEventHandle failed` and 0 `Converting clipboard content failed` in both windows.
  Two of GNOME Remote Desktop's sequence complaints, an overlapping client Format List and an overlapping
  Format Data Request, are `g_debug` (`grd-clipboard-rdp.c:1235`, `:1659`) and reach the
  journal only with GNOME Remote Desktop's debug output on, which it was not, so their absence was not
  observed; the third, an unexpected Format List Response, is a `g_warning` (`:1306`)
  and did not appear.
- **A near miss (measured).** At the first Ctrl+V in the session a GNOME polkit dialog,
  raised by GNOME Software for a firmware metadata refresh, had just taken the focus and
  asked for an administrator's password. The spike text was pasted into its password field;
  Escape cancelled it, nothing was submitted, and there is no PAM record of an attempt.
  A paste lands wherever the remote focus is ("Security", below).

The spike's harness was two throwaway example programs and a few instrumented login
and channel paths, never part of the tree; `remo-live/tests/live_clipboard.rs` was
later built from it against the real API. Its raw runs were not kept. This section is
the record.

### Spike B: the local clipboard APIs (2026-09-28)

A one-file test page driven by OS-level keys and clicks on a Mac, with
`pbcopy` standing in for another application; Chrome 153 and Safari 27.2 on macOS 26,
no DevTools attached: S1 and S3 in Chrome with a fresh profile, S1 and S2 in Chrome,
S1 and S3 in Safari.

- **S1, the paste event.** The page's canvas is focused (`tabindex=0`) and its keydown
  handler cancels every key but Cmd+V.
  - Chrome and Safari fire `paste` on the canvas with the text on Cmd+V: in the tab,
    with the canvas's box fullscreen, and in an `about:blank` companion the tab built
    and wired. Text another application copied arrives the same way.
  - `paste` came 3 to 33 ms after V's keydown in Chrome (33, 4, 3, 6, 5; 27, 3, 3, 6: the
    first in each run is the slow one) and 5 to 9 ms after it in Safari.
  - Ctrl+V fires no `paste` in either (AppKit's `StandardKeyBinding.dict` binds `^v` to
    `pageDown:`). A Cmd+V whose keydown is cancelled fires none either.
  - Safari does **not** need a cancelled `beforepaste`; it fires `beforepaste` twice per
    paste, and pastes with or without the listener.
- **S3, late writes.**
  - `writeText` 0.1, 1 and 4.9 s after a key: written, in both.
  - 6 s after: Safari rejects with `NotAllowedError`. In Chrome the page blurred 16 ms
    after the call and the promise settled "written" 66 s later, right after the
    harness's next click. That fits a permission prompt: Chromium sends a write without
    activation to the clipboard read-write permission (`permission_utils.cc`). Inferred;
    nobody saw the prompt.
  - `navigator.clipboard.write([new ClipboardItem({'text/plain': promise})])` called in
    a keydown the page had cancelled (a plain digit), the promise resolved with a Blob
    0.1, 1, 4.9 and 6 s later: written, in both. Of overlapping writes, the last to
    settle is what the clipboard kept.
- **S2, Chrome's grant**, given over DevTools as Allow would give it.
  - `readText` and `writeText` from a timer, with no gesture: they work while the
    document has focus, and reject with `NotAllowedError: Document is not focused`
    otherwise. With the canvas's box fullscreen, fullscreen was kept (5 of 5).
  - `clipboardchange` on `navigator.clipboard` (Chrome only): it fires 3 to 7 ms after
    the page's own writes, and once when the page is focused again after another
    application copied, with `types` empty then. It fired in the tab and in the
    companion.
  - Safari: `permissions.query({name: 'clipboard-read'})` throws `TypeError`, and it has
    no `clipboardchange`. `readText` on a click resolved at once with the page's own
    earlier write and showed no Paste callout; another application's text was not tried.

### Where the research, the spikes and the code disagreed

The spikes and the code win, and this design follows them.

- The research outline guessed that Safari needs a cancelled `beforepaste`, from WebKit's
  `canDHTMLPaste` (`Editor.cpp:525-548`). Measured: it does not.
- The outline inferred that GNOME Remote Desktop's CF_TEXT is UTF-8, from GNOME Remote Desktop passing bytes through.
  Measured: Latin-1 from Firefox, escapes from Text Editor. Only 13 is read.
- The outline recommended fetching every server list and replaying the last offer after
  each redirect. Measured: a first offer overwrites the remote clipboard, so the first
  list is empty and nothing is replayed; and the list an empty first list pulls is not
  fetched (decision 5), unless a key or button goes out in the milliseconds before it
  ("The handler", what keeps GNOME Remote Desktop's pull list out).
- The research expected GNOME Remote Desktop to request data at a paste, as MS-RDPECLIP 1.3.2.2.3 has it.
  Measured: at every list, at once. That also retires the research's advice to read the
  local clipboard lazily, at GNOME Remote Desktop's request: the request follows the offer within
  milliseconds, so the read is at the offer.
- The research left the greeter's clipboard unverified. Measured: it works both ways.
- The outline planned an "offer taken" event in case of a race. Measured: no race, so
  none is added; the one input queue orders the offer before the keys.
- The task's list of code put `virtual_channel_pdu`, `reassemble_channel_pdu` and
  `MAX_CHANNEL_MESSAGE_LEN` in `protocol/mod.rs`. They are in `client/mod.rs:51-135`,
  and the plumbing below starts there.

## The protocol as used

### The sequence

1. **Login.** With the setting on, the client names `cliprdr`, lower case, options
   `0xC0A00000`, in Client Network Data (MS-RDPBCGR 2.2.1.3.4.1). FreeRDP's server opens a
   static channel by a case-sensitive `strncmp` against what the client sent
   (`libfreerdp/core/server.c:1490`) although MS-RDPECLIP 2.1 spells it `CLIPRDR`. The
   options are FreeRDP's own (INITIALIZED, ENCRYPT_RDP, COMPRESS_RDP, SHOW_PROTOCOL) and
   worked in spike A. MS-RDPBCGR 2.2.1.3.4.1 has the server ignore INITIALIZED,
   ENCRYPT_RDP and SHOW_PROTOCOL; COMPRESS_RDP, which drdynvc's options carry today too,
   asks for compression only "if RDP data is being compressed", and this client asks for
   none (no INFO_COMPRESSION in Client Info, `VCCAPS_NO_COMPR`). The channel's id is
   paired with the name as rdpsnd's is (`static_channel_id`).
2. **Server init** (MS-RDPECLIP 1.3.2.1, 3.3.5.1): Clipboard Capabilities (2.2.2.1), then
   Monitor Ready (2.2.2.2). GNOME Remote Desktop sends both +5 to +12 ms after `Ready`, never during
   login (spike A).
3. **Client init**, on Monitor Ready (3.2.5.1.2): Clipboard Capabilities (3.2.5.1.3) with
   CB_USE_LONG_FORMAT_NAMES only when the server set it, then a Format List that is
   **always empty**. No Temporary Directory PDU (2.2.2.3): GNOME Remote Desktop only logs one at `debug`
   (`cliprdr_temp_directory`, `grd-clipboard-rdp.c:946-955`) and there are no files here.
4. **Every server Format List** (2.2.3.1) is answered at once with a Format List Response
   OK (2.2.3.2; 3.1.5.2.3). GNOME Remote Desktop serves our Format Data Request only for formats of a list
   we answered OK: our OK is what moves them into its allowed set
   (`handle_format_list_response`, `grd-clipboard-rdp.c:1271-1290`), and a request for a
   format still pending gets FAIL (`request_server_format_data`, `:1541-1575`). Without an
   answer it waits; after 4 s, and only when a newer list of its own is queued behind the
   pending one, it warns `Possible protocol violation` and drops the pending list
   (`:377-424`).
5. **Remote to local.** When the list offers 13, the direction lets text come here, the
   server has answered our empty first list, and this session sent a key or button event
   within the last 2 s (below), core sends a Format Data Request for 13 (2.2.5.1) and
   delivers the Format Data Response's text (2.2.5.2) as an event, after removing the
   control characters the connection's setting names (decision 9).
6. **Local to remote.** When the frontend offers text and the direction lets it go,
   core sends a Format List of one entry, 13 unnamed; GNOME Remote Desktop fetches it at once (spike A)
   and core answers from the text it kept (3.1.5.4.2, 3.1.5.4.3). A request for anything
   else, or after the offer is gone, is answered FAIL with no data (3.1.5.4.3).
7. **A redirect** ends the session and every bit of this state with it. The next hop
   starts again at step 2 and offers nothing until the user copies or pastes again.

### The bytes this client sends

Every message goes in one or more CHANNEL_PDU_HEADER chunks (MS-RDPBCGR 2.2.6.1.1): the
message's total length, then flags `0x13` (FIRST, LAST and SHOW_PROTOCOL) for a message
that fits in 1,600 bytes, or `0x11`, `0x10` ... `0x12` for one that does not, with at
most 1,600 bytes of data a chunk (3.1.5.2.1).

| When | Message | Bytes (CLIPRDR_HEADER, 2.2.1, first) |
|---|---|---|
| Login | CHANNEL_DEF | `63 6c 69 70 72 64 72 00` `00 00 a0 c0` |
| Monitor Ready, server has long names | Capabilities (2.2.2.1.1.1) | `07 00 00 00 10 00 00 00 01 00 00 00 01 00 0c 00 02 00 00 00 02 00 00 00` |
| Monitor Ready, server has not | Capabilities | `07 00 00 00 10 00 00 00 01 00 00 00 01 00 0c 00 02 00 00 00 00 00 00 00` |
| After the capabilities | the empty Format List | `02 00 00 00 00 00 00 00` |
| An offer, long names (2.2.3.1.2.1) | Format List `[13, ""]` | `02 00 00 00 06 00 00 00 0d 00 00 00 00 00` |
| An offer, short names (2.2.3.1.1.1) | Format List `[13, ""]` | `02 00 00 00 24 00 00 00 0d 00 00 00` then 32 x `00` |
| Every server Format List | Format List Response OK (4.1.6) | `03 00 01 00 00 00 00 00` |
| A server list with 13, fetched | Format Data Request (4.4.1) | `04 00 00 00 04 00 00 00 0d 00 00 00` |
| GNOME Remote Desktop asks for our 13 | Format Data Response OK (4.4.2) | `05 00 01 00` dataLen, then UTF-16LE with CR-LF and `00 00` |
| Anything else asked | Format Data Response FAIL | `05 00 02 00 00 00 00 00` |

"hello world" offered and fetched is 4.4.2's 32 bytes behind `20 00 00 00 13 00 00 00`.

### Fixtures

The builders' and parsers' tests start from section 4's annotated dumps, as literal
bytes, per CLAUDE.md's rule on annotated dumps. They live once, in `remo_core::testing`
(behind the `testing` feature, which the unit tests, the integration tests and
`fuzz/src/bin/seed.rs` all reach):

- 4.1.1 and 4.1.3, capabilities with flags `0x0E`: the parser reads `0x0E`; the builder
  given `0x0E` writes 4.1.3's bytes exactly, and a second test pins what this client
  actually sends (`0x02`, the table above).
- 4.1.2, Monitor Ready.
- 4.1.5, a 44-byte long-name list (`0xC004 "Native"`, 3, 8, 17), and 4.2.1, a 232-byte
  one (`"Rich Text Format"` ... 1, 13, `"Native"`, `"Object Descriptor"`, 3, 16, 7): both
  parse to those entries and build back to the same bytes.
- 4.1.6 and 4.2.2, the Format List Response OK.
- 4.4.1, the request for 13.
- 4.4.2, the response with "hello world": printed from offset `0x10`, and the test uses
  the bytes, not the offsets. The text codec decodes it to `hello world` and encodes
  `hello world` back to it.
- 4.5.1, the `"FileGroupDescriptorW"` list: parsed, and ignored by a text client. Its
  annotation reads `7a 00 00 00 -> dataLen = 0x2e` over dump bytes `2e 00 00 00`; the
  bytes are right (46 = 4 + 42), and the test comment says so.
- GNOME Remote Desktop's measured capabilities (`... 3e 00 00 00`, spike A), labelled as measured and not
  as spec.
- There is no short-name dump. That path rests on 2.2.3.1.1.1 and two examples: a name
  block of all zeros (unnamed), and FreeRDP's note that Windows sends 16 UTF-16
  characters with no NUL (`cliprdr_common.c:452-461`), which the parser accepts.

### Departures from MS-RDPECLIP, stated in the code where they are made

- **Eager fetch.** 1.3.1.4 keeps data back until "a paste operation is executed", and
  3.1.4.2 sends the request on a local paste. A browser cannot hand the local clipboard a
  promise to render later (outside Chrome's automatic mode, and then only while focused),
  so core fetches when the list arrives. The cost: every remote copy of text the user
  makes crosses the link once, needed or not. Local to remote is delayed rendering on the
  wire already, since core answers GNOME Remote Desktop's request from text it holds; GNOME Remote Desktop just asks at
  once.
- **Not every server list is fetched.** Beyond the spec's own choice of what to paste,
  core fetches only a list that follows the user's own key or button event in this
  session by at most 2 s, and not the list that answers our empty first list unless
  a key or button went out between the server's answer and that list (decision 8;
  "The handler", what keeps GNOME Remote Desktop's pull list out).
- **The first list is empty whatever the local clipboard holds.** 3.2.5.1.2's list
  "ensures that the peer system clipboards are in sync", and 3.1.5.2.1 lists what is
  "currently available". Measured, it overwrites the user's remote clipboard.
- **Not every local change is announced.** 3.1.4.1 says a local update MUST send a
  Format List. The browser's default route announces only what the user pastes, and
  automatic mode announces text changes seen after connect, never a change to something
  with no text (an image). An empty list would not clear the remote clipboard in GNOME Remote Desktop,
  which after init sets no selection for a list with no formats
  (`update_server_format_list`, `grd-clipboard-rdp.c:989-1029`, and
  `grd_clipboard_update_server_mime_type_list`, `grd-clipboard.c:140-155`, source), but
  it would still abort GNOME Remote Desktop's requests in flight, and another server could read it as
  "the clipboard is empty".
- **OK for every list, fetched or not.** 3.1.5.2.2 sends OK only for a list whose
  formats were all "placed on the local system clipboard", which a text-only client
  never does. xfreerdp answers OK and keeps what it maps (`xf_cliprdr.c:2122-2227`),
  every list in spike A got OK, and GNOME Remote Desktop serves a request only for a list we answered OK
  (step 4).
- **Capabilities are sent even without the server's.** 3.2.5.1.2 sends them "if it
  received the capabilities from the server". FreeRDP's server assumes long names from a
  client that sends none (`cliprdr_main.c:453-494`) where 2.2.2.1 defaults to short, so
  a client that stays silent is misread. Sending them with `0x00` makes both ends agree.
- **Remote text loses the control characters the connection's setting names**
  (decision 9): by default the C0 controls other than TAB and LF, DEL and the C1
  controls, with `strip-bidi` the bidirectional embedding, override and isolate
  characters as well, and with `keep` none. They are removed before a frontend sees the
  text. MS-RDPECLIP and CF_UNICODETEXT carry them; unless the user chose `keep`, this
  client does not hand them on.
- **Unexpected PDUs are ignored** (3.1.5.1): Lock, Unlock and File Contents Requests,
  which GNOME Remote Desktop sends only for files this client never offers, and unknown types.

### Traps

- **FreeRDP's server is stricter than the spec.** The client's General set must be
  exactly 12 bytes and the only set (`cliprdr_main.c:462-469`); an unknown type or a PDU
  it cannot parse ends its cliprdr thread for the session
  (`channels/cliprdr/server/cliprdr_main.c:1133-1176, 1243-1247`), GNOME Remote Desktop does not notice,
  and the clipboard is dead with no error. So every builder is pinned to bytes.
- **A request can go unanswered.** GNOME Remote Desktop answers every Format Data Request within about
  4 s: it gives up reading Mutter's selection after `MAX_READ_TIME_MS` and then sends
  FAIL (`grd-clipboard.c:29, 262-277, 303`; `grd-clipboard-rdp.c:890-891`). It sends
  nothing when its clipboard is not enabled (`handle_read_result`, `grd-clipboard.c:
  64-75`), or when FreeRDP's cliprdr thread has ended (above). So a request can be lost,
  and core must not wait for it for ever ("The handler").
- **Chunks of at most 1,600 bytes, although GNOME Remote Desktop advertises VCChunkSize 16,256.** FreeRDP
  3.30.x ended the cliprdr thread on a client chunk over 1,600 (issue #13102, fixed in
  3.31.0); testhost runs 3.32.0, and 1,600 is legal whatever the server says (2.2.7.1.10:
  at least `CHANNEL_CHUNK_LENGTH`).
- **SHOW_PROTOCOL on every chunk we send**, the single one included (`0x13`), as
  FreeRDP's client does for a channel whose options carry SHOW_PROTOCOL
  (`libfreerdp/core/channels.c:82-110`). 3.1.5.2.1 requires it only on chunked data; a
  third-party report has a Windows 11 host ignore cliprdr PDUs without it (not checked
  here). GNOME Remote Desktop's own chunks never carry it, so reassembly must not require it.
- **dataLen and what follows.** 3.1.5.1: dataLen MUST match the data read. Product note
  <1>: Windows Server 2003 to 2012 R2 append four uncounted bytes. So a message is
  accepted with at least 8 + dataLen bytes, the rest ignored, and one shorter is dropped
  with a warning; the connection stays (the spec's "SHOULD be dropped" would take the
  session with it). A short Format Data Response still ends the request it answered.
- **The long-name list's end.** Some clients pad a long-name list with bytes that do not
  start another entry; FreeRDP stops at fewer than 4 remaining (`cliprdr_common.c:
  503-505`), and so does this parser.
- **Duplicate ids.** GNOME Remote Desktop lists `1, 1, 13, 13` for Firefox (measured); the entry walker
  yields them all, the list's count counts them and its first 16 entries keep them as
  listed, and the handler asks for 13 once.
- **The spec's own slips.** 2.2.1 attaches CB_ASCII_NAMES to the Format List Response
  where 2.2.3.1 puts it on the Format List (the list is right); 2.2.2, 2.2.3 and 2.2.5
  open with "Desktop Composition Virtual Channel Extension", a copy-paste; 4.5.1's
  annotation, above.
- **GNOME Remote Desktop serialises.** It handles one client Format List and one client Format Data
  Request at a time, the next waiting on a condition variable (`grd-clipboard-rdp.c:
  1233-1247, 1657-1672`), and gives our answers to its requests 4 s (`:31`, `:625-645`,
  `:700`).
- **GNOME Remote Desktop answers FAIL for empty text.** WinPR's synthesizer produces nothing under one
  character, and GNOME Remote Desktop then sends FAIL (`grd-clipboard-rdp.c:807-910`, source).
- **No picture to read on testhost.** The live checks decode nothing, so a check cannot
  read the screen. The checks below read the clipboard back instead.

## Core

### `protocol/cliprdr`

A module beside `rdpsnd` (`pub mod cliprdr;` in `protocol/mod.rs`), and the one parser
and builder of these PDUs:

- `pdu.rs`: CLIPRDR_HEADER (2.2.1), Capabilities with the General set (2.2.2.1,
  2.2.2.1.1.1), Monitor Ready (2.2.2.2), Format List in both forms (2.2.3.1.1.1,
  2.2.3.1.2.1), Format List Response (2.2.3.2), Format Data Request and Response
  (2.2.5.1, 2.2.5.2). Crate-private; nothing outside core names a PDU. A Format Data
  Response's data is a `ClipboardBytes` (below), never a bare `Vec<u8>`.
  - **A received Format List keeps only what the client uses** (decided for wave 2):
    how many entries it has, whether one of them is CF_UNICODETEXT (13), and its first
    16 entries, which are what the handler's log lines name (`LOGGED_FORMATS`). One
    entry walker, an iterator over a list's entries in whichever form the capabilities
    agreed on, is the only reader of an entry, and the parse is one pass of it.
    `Pdu::FormatList(Vec<Format>)` stays, for building: this client sends the empty
    list and a one-entry offer. The reason is memory. A long-name entry can be 6 bytes
    on the wire, an id and a lone NUL, and a `Format` in a `Vec` is about 32 plus the
    vector's growth, so wave 1's parse into `Vec<Format>` held 13 times the reassembly
    cap at once for a list at the cap, 13.6 MB for a 1,048,588-byte list
    (`cliprdr_allocs.rs`, measured through `recv_event` on 2026-09-29); the list is the
    one PDU whose parsed form outgrows its bytes.
  - **As wave 2 built it**: a parse returns a `ReceivedPdu`,
    which is `Pdu<ReceivedList>`, and a `ReceivedList` is the count, whether 13 is in
    the list and its first 16 entries with their names, whatever the count. `Pdu` is
    `Vec<Format>` by default and only it has `build`, so a parsed list, which past 16
    entries is shorter than its count says, cannot be built back. The same list at the
    cap now costs 1.05 times the cap at once, the reassembly's buffer and the chunks
    passing through (the same test with its peak printed, the same day), and
    `cliprdr_allocs.rs` holds it to what a Format Data Response at the cap is held to,
    2.53 times the cap, the response's measured 2.52 rounded up, since the decoder
    sizes its text before collecting it and the parse reads the data in the
    reassembly's buffer; it was 3.52 while the parse copied the data out, and 5.02
    while the decoder's `String` grew by doubling as well (measured 2026-10-01). A response whose text the mode shortens
    is held to the same, since the clean-up removes characters in the decoded text's
    own buffer; while it collected a copy that grew by doubling it peaked at 6.52, and
    at 7.02 before the decoder sized its text. MS-RDPECLIP 2.2.3.1 sets no limit
    on the number of entries, so this is a rule about what is kept and not a refusal:
    nothing is refused. A list of any length the reassembly cap lets through is walked
    whole, counted, searched for 13 and answered OK, as before, and an entry cut short
    anywhere in it is still the parse error it was.
- `text.rs`: the CF_UNICODETEXT codec and the remote text's clean-up under each of the
  three modes, once.
- `handler.rs`: `CliprdrHandler`, the channel's state machine, crate-private and pure:
  messages and the time in, PDUs and events out, no I/O and no clock of its own, like
  `RdpsndHandler`.
- `mod.rs`: the public types (below, `ClipboardControls` among them) and the constants:
  `MAX_CLIPBOARD_TEXT_BYTES`, the cliprdr reassembly cap, `CLIPBOARD_REQUEST_TIMEOUT`,
  `COPY_INTENT_WINDOW` and `ECHO_WINDOW`.

### The text

- **Outgoing** (`encode_unicode_text`): the text up to its first U+0000, every LF not
  already after a CR made CR-LF, as UTF-16LE, then `00 00`. GNOME Remote Desktop converts back to LF and
  cuts at the first NUL (spike A; `grd-clipboard-rdp.c:1808-1890`).
- **Incoming** (`decode_unicode_text`, into a `ClipboardText`): UTF-16LE up to the first
  `00 00` unit, a lone surrogate as U+FFFD, an odd last byte ignored, every CR-LF made LF
  and a lone CR made LF.
- **The clean-up** (`clean_remote_text`, decision 9): the decoded text without the
  characters the connection's `ClipboardControls` names, applied by the handler to every
  text before it becomes an event. It has its own subsection, next.
- **Normalised text** (`normalise`) is what two texts are compared by: cut at the first
  NUL, CR-LF and a lone CR made LF. The echo rule's digest is taken over it, so a
  platform that hands a written `a\nb` back as `a\r\nb` compares equal.
- **Its size** (`unicode_text_len`) is what the cap is held to: the encoded bytes,
  NUL included. `MAX_CLIPBOARD_TEXT_BYTES` is 1 MiB, about 524,000 characters, our number
  and not the spec's (dataLen is a u32). Spike A's 100 kB text was 202,668 bytes. For a
  text with no U+0000 it is at least `2 × (length in UTF-16 units + 1)`, which is the
  bound the page checks before it hands a text to the wasm ("The page").
- Properties: `decode` never panics, and its output is at most 3/2 of its input's length
  (a UTF-16 unit is at most 3 bytes of UTF-8), asserted on the output's length;
  `decode(encode(s)) == normalise(s)`; `encode(s).len() == unicode_text_len(s)`;
  `normalise` is idempotent. The clean-up's properties are in the next subsection.

### The control-character setting

Decision 9. A remote copy can carry an escape sequence into a local terminal: `ESC [201~`
ends bracketed paste (xterm's control sequences, "Bracketed Paste Mode"), and what
follows it runs as typed. CF_UNICODETEXT carries any character, and MS-RDPECLIP has no
opinion. What this client hands on is the user's choice, per connection.

**The modes.** `ClipboardControls` in `protocol::cliprdr`, public, `#[non_exhaustive]`,
deriving `Clone`, `Copy`, `Debug`, `Default`, `PartialEq` and `Eq`, with `FromStr` and
`Display` spelling exactly `strip`, `strip-bidi` and `keep`, lower case: the one spelling
the wasm's `connect()` key and the page's stored value both use. `Default` is `Strip`.
`FromStr`'s error prints the three spellings, and the wasm's refusal prints that error, so
the wasm does not write the list itself.

| Characters | Code points | `strip` | `strip-bidi` | `keep` |
|---|---|---|---|---|
| C0 controls but TAB and LF (NUL, BS, CR, FF, ESC, ...) | U+0000 to U+0008, U+000B to U+001F | removed | removed | kept |
| TAB and LF | U+0009, U+000A | kept | kept | kept |
| DEL | U+007F | removed | removed | kept |
| C1 controls (CSI U+009B, OSC U+009D, ...) | U+0080 to U+009F | removed | removed | kept |
| Bidi embeddings, overrides and their terminator (LRE, RLE, PDF, LRO, RLO) | U+202A to U+202E | kept | removed | kept |
| Bidi isolates and their terminator (LRI, RLI, FSI, PDI) | U+2066 to U+2069 | kept | removed | kept |
| Everything else, the bidi marks ALM, LRM and RLM (U+061C, U+200E, U+200F) included | | kept | kept | kept |

- The first four rows together are Unicode's general category Cc (`UnicodeData.txt`),
  exactly U+0000 to U+001F and U+007F to U+009F; `strip` removes all of it but TAB and
  LF. ESC (U+001B) introduces every 7-bit escape sequence, and CSI is ESC `[` in a 7-bit
  code and U+009B in an 8-bit one, which a terminal honouring C1 acts on (ECMA-48). The
  bidi rows are UAX #9's
  explicit formatting characters (revision 52, sections 2.1 to 2.5: embeddings,
  overrides, PDF, isolates, PDI). The implicit marks (2.6) stay under every mode: the
  maintainer's `strip-bidi` names embeddings, overrides and isolates, and a mark is one
  invisible strong character, which settles the direction of the neutral characters
  beside it but cannot reverse the order of strong ones as an override can.
- U+0000 and CR never reach the clean-up from the wire: the codec cuts at the first NUL
  and makes CR-LF and a lone CR LF. The function removes them anyway, since it is pure
  and states its own set, and the table test says so.
- `keep` removes nothing, and it does not undo the codec: under every mode the text ends
  at its first NUL, its line ends are LF, and a lone surrogate is U+FFFD, because those
  are CF_UNICODETEXT's rules and not a filter.
- Only the remote's text is cleaned. A local text offered to the remote goes as it is
  under every mode: the hazard is a local terminal fed by the server, and the local
  clipboard is the user's own.

**The one function.** `clean_remote_text(text: ClipboardText, controls:
ClipboardControls) -> (ClipboardText, usize)` in `text.rs`, crate-private and pure: the
text with every character of the mode's set removed, and how many were removed. The rule
behind it is one method, `ClipboardControls::removes(self, c: char) -> bool`,
crate-private too (`strip` is `c.is_control()` but TAB and LF, which is Cc; `strip-bidi`
adds the two ranges). It takes the decoded text by value, a `ClipboardText` as
`decode_unicode_text` returns it, so the text stays in a type that cannot print it
("What carries clipboard content in Rust"), and takes what the mode removes out of that
text's own buffer (`String::retain`), so no text is copied, whatever goes: `keep` hands
it back untouched, and the property `the_clean_up_never_copies_the_text` holds every
mode to the same buffer. A cleaned copy collected beside the decoded text, as the
clean-up made one until 2026-10-01 whenever the mode removed something, took a response
at the cap from 3.52 times the cap to 6.52 (`cliprdr_allocs.rs`).

**Where it runs: in core, before any frontend sees the text.** The handler cleans every
Format Data Response's text with the mode in force when the answer arrives, then decides
between `RemoteText` and `NotCopied::NoText` (a text the mode empties is `NoText`), then
records the delivered digest. `ClipboardEvent::RemoteText` is made from the cleaned text
and from nothing else, so no frontend can see remote text the setting removes, and none
filters it again. A filter in the frontend was the alternative, and "exists once"
decides against it:

- It would be a call site in every frontend, the wasm's `deliver_clipboard` the first,
  each a place to forget, and a test of core's function would prove nothing about the
  frontend that forgot to call it: the drift CLAUDE.md records three times, the tests
  pointing at the copy the live path does not use.
- The echo rule needs the clean-up before it. Core hashes the text it delivered; the
  frontend writes that text and gets it straight back as an offer (Chrome's
  `clipboardchange` 3 to 7 ms later, spike B). If a frontend removed characters after the
  event, the text coming back would not match the digest, core would answer `Sent`, and
  every remote copy holding one control character would be written back over the remote
  clipboard as plain text, losing GNOME Remote Desktop's HTML.
- `NotCopied::NoText` for a text of controls alone, the `debug` count, the fuzz target
  and the handler's properties then all see the rule where it runs.

The cost is one field in `LoginOptions` and one session method, beside the direction's.

**How the mode reaches core.** `LoginOptions::clipboard_controls: ClipboardControls`,
`Strip` in `LoginOptions::new`, read only when `clipboard` is `Some`; `follow()` clones
it, so a redirected login keeps it. A field of its own beside `clipboard` rather than
inside it: `clipboard` decides whether the channel is named at login, while the mode is
a delivery filter with a default of its own, and every existing caller of
`LoginOptions::new` keeps compiling and gets `strip`.

**Mid-session it can change**, as the direction can: it is a filter this client
applies, and no PDU carries it. `RdpSession::set_clipboard_controls` sets it; the new
mode applies to the next text delivered, a request already in flight included, and
nothing already delivered changes. The page offers it in the session options menu.

**Tests**, first, in `text.rs`:

- One table test of every class at its boundary, under each mode, with the code points
  written out as literals, not through `char::is_control`: U+0000 and U+0008 removed,
  U+0009 and U+000A kept, U+000B, U+000D, U+001B and U+001F removed, U+0020 and U+007E
  kept, U+007F, U+0080, U+009B and U+009F removed, U+00A0 kept, all under `strip` and
  `strip-bidi`; U+2029 kept, U+202A and U+202E removed under `strip-bidi` only, U+202F
  and U+2065 kept, U+2066 and U+2069 removed under `strip-bidi` only, U+206A kept;
  U+061C, U+200E and U+200F kept under every mode; every one of them kept under `keep`.
  The count returned is the number removed in each row.
- `FromStr` and `Display`: the three spellings round-trip; `Strip`, `strip `, `STRIP`,
  `strip_bidi`, `""` and `none` are errors; `Default` is `Strip`.
- Properties, for each mode, over arbitrary strings and over strings drawn from the
  boundary code points and their neighbours (a strategy biased there, since uniform
  `char`s would almost never land in a 32-wide range):
  - the output holds no character of a class the mode removes, the classes written in
    the test as ranges, independently of `removes`;
  - the output is the input with exactly those characters taken out, in order, and the
    count is the difference in characters;
  - `keep` is the identity, and returns the same allocation (its pointer);
  - the function is idempotent, and `strip-bidi`'s output is `strip`'s with the two bidi
    ranges taken out.
- In the handler's tests ("Tests in core"): one marker text under each mode, a text of
  controls alone under each, a mode change with a request in flight, and the echo rule
  under `strip-bidi`.

### The handler

State, all of it reset by a new session:

- the server's generalFlags, and whether long names are in use (both ends set `0x02`);
- whether Monitor Ready has come (the channel is **ready**);
- whether the server has **answered** the empty Format List sent at the latest Monitor
  Ready (a Format List Response, OK or FAIL);
- **intent**: the time of the last key or button event, press or release, that the
  session sent after that answer, or, with no clock, whether one was sent;
- the direction (`ClipboardDirection`) and the control-character mode
  (`ClipboardControls`), both given at construction and changeable;
- the lists this client sent that await the server's answer, in order, each marked as
  the empty first list or an offer;
- the **offer**: a `ClipboardBytes` of the text this client last announced, while the
  remote clipboard is still ours;
- **delivered**: the SHA-256 (already a core dependency) of the normalised text last
  delivered from the remote, the time it was delivered, and whether the remote
  clipboard has moved on since, by a server list or by an offer of ours that was
  `Sent`: never the text;
- the **fetch**: idle, or one request in flight with the time it went out or the
  channel last delivered a chunk after it, whether its answer still goes to the
  frontend, and whether a newer list wants a request of its own;
- how many answers the server still **owes** to requests this client abandoned;
- whether the chain open on the channel is **stray**: begun by the chunk that cut the
  chain before it, when that loss left no request awaiting an answer.

Every call into the handler carries the time, `Option<Duration>`, read by the session
from `LoginOptions::clock` ("Public API"); `None` when the frontend gave no clock.

Rules:

- **On Clipboard Capabilities**, keep the General set's flags; a malformed PDU leaves
  them 0 and warns.
- **On Monitor Ready**, send the capabilities, then the empty list, and become ready,
  not answered, with no intent, no offer, nothing delivered, no list awaiting an answer
  but the empty one, and no fetch in flight (one in flight is dropped with a `debug`
  line; its answer, if it comes, is ignored as unexpected). A second Monitor Ready
  does all of it again, so the list that answers the second empty list is not fetched
  either. (GNOME Remote Desktop creates its clipboard once per connection, `grd-session-rdp.c:2088-2097`,
  so GNOME Remote Desktop cannot send a second; another server can.)
- **On a Format List Response**, it answers the oldest list awaiting one. For the empty
  first list, OK or FAIL, the channel is now answered (FAIL warns). For an offer, FAIL
  forgets the offer (3.1.5.2.4) and warns.
- **On a key or button event** the session sent (`send_key_down`, `send_key_up`,
  `send_mouse_button`, pressed or released), once the channel is answered, intent is
  now. Mouse moves, wheels and lock-key syncs are not copies and do not count.
  - **What counts as the user's input**: a key or button event that reaches the
    session, which is one of those three calls putting it on the wire. A press a
    frontend dropped because it was queued during a login (decision 7) never reaches
    the session, so it does not count; neither does a button number
    `send_mouse_button` sends nothing for, nor a sync (`send_sync`), which carries the
    lock keys' state and no copy: the page sends one after a connect, a redirect or a
    change of focus.
  - A release queued during a login is dropped with the presses (decision 7), so no
    key or button event made before the session showed counts, whatever the timing.
- **On a server Format List**, always answer OK first, unless it cannot be parsed: a
  malformed list is answered FAIL (3.1.5.2.2 lets the receiver refuse one it cannot
  read), forgets the offer and supersedes any fetch, as a list does. A
  well-formed list then forgets the offer (the remote
  clipboard has moved on) and mark the last delivery as moved on. Then fetch
  13 if all of these hold:
  - the list has 13 (a list without it, when the rest hold, gives `NotCopied::NoText`);
  - the direction lets text come here;
  - the channel is answered: a list before the server answered our empty first list is
    the remote clipboard as it stood when we connected, which decision 5 does not fetch;
  - there is intent within `COPY_INTENT_WINDOW`, 2 s, of now (with no clock: any intent
    at all). A copy the user makes through the session follows their key or click by
    20 to 100 ms (spike A); a list that follows none is the remote clipboard changing
    on its own, a remote program or a clipboard manager, and writing that over the local
    clipboard is not what the user asked for (decision 8).

  **What keeps GNOME Remote Desktop's pull list out is intent, not the answer** (the review's
  protocol-2). GNOME Remote Desktop answers our empty list first and sends its list for the remote
  clipboard's current owner after, not before (spike A: the OK at +2 ms after `Ready`,
  the list at +13 ms), so against GNOME Remote Desktop the answered condition always holds by the time
  the list comes, and decision 5 rests on intent alone: only a key or button event the
  session sent after the answer counts, and the browser drops what it queued during
  the login (decision 7). The pull list is therefore fetched, as if it were the user's
  copy, when the user sends a key or button in the 11 ms between GNOME Remote Desktop's OK and its
  list; that writes the remote clipboard as it stood at connect over the local one,
  which a hostile server can do after any key anyway (decision 8's cost). The answered
  condition still keeps out a list another server sends before its answer. Until wave
  6 this text, the code's comments and the two tests of the pull list said GNOME Remote Desktop sent
  that list before its OK, and so that it was never fetched; both tests sent the list
  before the OK, and nothing tested GNOME Remote Desktop's order. Closing the gap would take a time
  rule: a key or button within a settle window after the answer, some hundreds of
  milliseconds, not counted as intent. It is not taken in wave 6, because the wasm's
  session tests of a remote copy (`session_loop.rs`'s `remote_copy`, which its no-log
  test uses too) run GNOME Remote Desktop's init, a key and a list at one instant of the page's clock
  and expect a fetch, which is exactly the gap, so the rule and those fixtures have to
  move together, across tracks.

  A list that fails these is answered and not fetched, with one `debug` line naming
  the first condition that failed, checked in the order direction, answer, intent,
  text, so that `NotCopied::NoText` comes only when the rest hold: a list without 13
  that cannot come here, comes before the answer or follows no key or button says
  nothing to the frontend, since a remote program copying an image on its own is not
  the user's copy. A list not fetched, whatever the condition, makes an answer in
  flight stale as a fetched one does, and a list waiting behind it for a request of
  its own gets none: the remote clipboard has moved on from the text either would
  bring, and delivered, it would be written over the local clipboard after the remote
  had moved past it. Wave 6 pinned both, the order and the stale answer, which no test
  held before (the review's protocol-3). With the fetch idle, the request goes at
  once. With one in flight, it goes as soon as that one ends, whose text is then
  dropped as stale; if the one in flight has had nothing arriving for
  `CLIPBOARD_REQUEST_TIMEOUT`, it was abandoned before this list was read, as
  `NotCopied::Failed` (below), and this list's request goes at once. One request at a
  time, as GNOME Remote Desktop itself serialises them.
- **On a Format Data Response**, with a request in flight and no newer list waiting: OK
  with text gives `RemoteText` after the clean-up under the mode in force when the answer
  arrives (never empty: an empty text, or one the mode empties, is `NotCopied::NoText`)
  and records the cleaned text as delivered; OK with data past
  `MAX_CLIPBOARD_TEXT_BYTES`, which the reassembly cap's room for note <1>'s 4 bytes
  lets through, gives `NotCopied::TooLarge` with its dataLen and the cap's warning; FAIL gives
  `NotCopied::Failed`. With a newer list waiting, the answer is dropped and the newer
  list's request goes. With the answer no longer wanted (an offer of ours was `Sent`
  after the request, below, or the direction stopped text coming here), it is dropped
  and nothing is delivered. With none in flight, it is ignored with a warning.
- **Every way an answer can be lost ends the request**, as FAIL would (`NotCopied::Failed`,
  or the newer list's request if one waits), so the fetch never stays in flight for ever
  while the server sends nothing on the channel; one that keeps sending chunks, a slow
  trickle or middle chunks with no data, keeps it waiting, which denies the user only
  the clipboard, as a hostile server can after any key anyway:
  - a Format Data Response shorter than 8 + dataLen;
  - a chain that ended without its message, which `Reassembly` reports as `cut`: one
    cut short by a new FIRST before its LAST, one that ran past the length its FIRST
    announced, and one whose LAST came short of it ("Channel plumbing");
  - a chain announcing more than the channel's reassembly cap, dropped at its FIRST
    (`Dropped { announced }`), which gives `NotCopied::TooLarge` with the announced
    length less the 8-byte CLIPRDR_HEADER: the size of the data, which is what a
    response past the text cap reports too (its dataLen) and what the cap's warning
    names, so `bytes` means one thing on both paths; the handler logs that warning
    itself, the chain's one line ("Channel plumbing");
  - a request with nothing arriving on the channel for `CLIPBOARD_REQUEST_TIMEOUT`,
    5 s. The wait starts at the request and starts again at every chunk that
    completes no message (`on_chunk`: a chain still arriving, or the rest of one being
    skipped), so it measures time without progress, not the time to the whole answer.
    GNOME Remote Desktop starts its answer within about 4 s of the request, with FAIL once its read of
    Mutter's selection runs out, unless its clipboard is off or its cliprdr thread has
    ended ("Traps"), so 5 s with nothing arriving means no answer is coming. How long
    an answer takes once it has started is the link's: spike A's 100 kB copy came as
    13 chunks of 16,256 bytes, and one at the 1 MiB cap would need about 1.7 Mbit/s
    for the clipboard alone to be in within 5 s of its request, on the stream H.264
    shares. A cliprdr thread that ends halfway through an answer sends nothing more,
    and the request is abandoned 5 s after its last chunk.

    It is seen at the next server message on the channel but an answer, offer, key or
    button event, or message the session reads on another channel. What ends a
    request on the channel itself, a Format Data Response well formed or not, a chain
    lost or a chain dropped over the cap, is matched to it however late it is read,
    and only then is the time looked at: that answer came. Nothing is seen before a
    read, since what waits to be read may be that answer. The time is the clock's when
    the session reads, not when the bytes arrived, which nothing below the transport
    says: a session that has fallen behind the stream can still abandon an answer
    that waits behind a frame it reads first.

    Until wave 6 the wait ran from the request to the whole answer, and the time came
    first, in the handler and at the start of every `recv_event` call: an answer spread
    past 5 s was abandoned while it arrived and its end then taken for the next
    request's, a newer copy's, and a whole answer read 5,001 ms after its request was
    abandoned unread (the review's protocol-1). The first abandonment in a session
    warns (`[cliprdr] nothing arrived on the channel for 5 s while a request waited;
    abandoned`) and later ones are `debug`. The line names the silence and not a cause,
    since an answer that stopped halfway is abandoned the same way; until the review of
    wave 6's build it said `the server did not answer a request for 5 s`, false for
    that answer.

    2.2.5.2 carries no request id, so an answer can be told from the next request's
    only by order. Every request is answered (MS-RDPECLIP 3.1.5.4.2), and GNOME Remote Desktop answers
    in order, one at a time ("Traps"), so an abandoned request is still **owed** its
    answer: the handler counts the answers owed, and the next answers on the channel,
    a Format Data Response, a chain lost or a chain dropped over the cap, settle those
    first, each with a `debug` line, before one is taken for the request in flight.
    That holds whether the owed answer had begun when its request was abandoned (the
    link stalled for 5 s halfway through it) or begins after (GNOME Remote Desktop read its selection
    for nearly 4 s and the session read behind the stream, or GNOME Remote Desktop answered after 5 s),
    and whether a second copy's list was waiting at the abandonment or came after.
    Without it, the owed answer was delivered as the newer copy's text, the stale
    write the rules for offers and fetches are there to prevent: the wave 6 build
    closed the stalled case alone, by the chain open when the newer request went, and
    its review found the other two. A server that never answers an abandoned request,
    its cliprdr thread having ended, answers no later one either, so waiting on the
    owed answer loses nothing; one that skipped an answer and went on answering would
    have every later answer taken for an older request's, and every copy fail, which
    is the side to fail on. A second Monitor Ready starts the count over, with the
    rest of the channel.

    A server that breaks its own chains adds one case. The chunk that cuts a chain
    can begin something else, a message whole in that chunk, a chain dropped over the
    cap at its FIRST, or a chain still arriving (`on_cut`'s `began`, from the push's
    outcome and `Reassembly::assembling`), and it came before any request the loss
    sends. When the loss left no request awaiting an answer, the lost chain having
    been the request in flight's and none being owed, what began can answer no
    request sent before it, and is **stray**: its end, a response, a loss or a drop,
    is ignored with a `debug` line and counted against nothing, so it is neither the
    request the loss sent nor, once that one is abandoned, the answer that request
    is owed. When a request still awaits one, an older request's answer having been
    the one lost, what began can be that request's and is read as an answer like any
    other. The wave 6 build marked a request that went while a chain was open, which
    missed a chain begun by the cutting chunk and, as the owed count covers the
    stalled answer, was needed nowhere else; the review found the first.
  With no clock, only the first three apply.
- **On a Format Data Request**: for 13 while an offer is held, the offer's bytes; for
  anything else, with no offer, or for a request that cannot be parsed, FAIL with no
  data.
- **Offering** (`offer(text)`) returns a `ClipboardOffer`:
  - `NotShared` when the direction does not let text go to the remote;
  - `NotReady` before Monitor Ready: the offer is not kept (decision 10);
  - `Empty` for text that is empty up to its first NUL;
  - `TooLarge { bytes }` past the cap;
  - `AlreadyThere` when the normalised text's digest is the last delivered one (as
    delivered, after the clean-up, which is the text the frontend wrote) and either
    the remote clipboard has not moved on since, by a server list or by a `Sent` offer
    of ours, or the delivery was less than `ECHO_WINDOW`, 1 s, ago: the remote
    clipboard still holds it, often with richer formats (HTML) that a plain-text offer
    would replace, or the offer is the frontend's own write coming back (Chrome's
    `clipboardchange` 3 to 7 ms later, spike B) after the remote has moved on, whatever
    went out in between. This is the echo rule, and it is core's alone.
  - `Sent` otherwise: the list goes out and the offer is kept.

  **An offer that is `Sent` moves the remote clipboard on, as a server list does.** GNOME Remote Desktop
  fetches it at once and replaces its selection with it, and sends no Format List for
  its own selection, so nothing else would say that the remote no longer holds what it
  held. Two things follow, and both are rules:
  - the last delivery is marked as moved on, so offering again a text last delivered
    from the remote sends it once another offer has gone in between (copy X in the
    session, copy Y here and paste it, copy X here again: without this the handler
    answered `AlreadyThere`, nothing went, and the next paste in the session pasted Y),
    while `ECHO_WINDOW` still covers the frontend's own write coming back;
  - a fetch in flight is stale: its answer is dropped when it comes, and a list waiting
    for its own request gets none. That answer is the remote clipboard as it stood when
    its list came, older than the offer, and delivered it would be written over the
    user's newer local copy while the remote kept the offer, and its echo then refused
    as `AlreadyThere`, leaving the two clipboards apart.

  (`NoChannel`, for a session whose login named no `cliprdr` or was given no id for it,
  is the session's answer before the handler is asked.)
- **Changing the direction**: away from "to the remote", the offer is forgotten, so a
  later request gets FAIL; away from "to this computer", an answer in flight is dropped
  when it comes. Lists that came while text could not come here are not fetched when it
  can again: fetching them would write the remote's older clipboard over the local one,
  as a fetch at connect would.
- **Changing the control-character mode** sends nothing and forgets nothing: the next
  text delivered, an answer already in flight included, is cleaned under the new mode,
  and the digest of the last delivery stays as it was, since it is what the frontend
  wrote. One `debug` line names the new mode.
- The handler never produces a message over the cap, and every PDU it parses is bounded
  by the reassembled message; a server Format List reaches it as its count, whether it
  offers 13, and its first 16 entries ("`protocol/cliprdr`"), which is all its rules and
  its log lines read. A malformed PDU's warning names its type, flags and
  lengths, never its bytes; the same holds for every `RdpError` the parsers return.

### Channel plumbing

In `client/channel.rs`, which took the one-chunk framer `virtual_channel_pdu` and
`reassemble_channel_pdu` out of `client/mod.rs` (wave 1's core-channel track):

- **One chunker.** `virtual_channel_chunks(payload, chunk_len, show_protocol)` cuts a
  payload into CHANNEL_PDU_HEADER chunks of at most `chunk_len` bytes of data
  (MS-RDPBCGR 3.1.5.2.1): FIRST on the first, LAST on the last, both on a single one,
  SHOW_PROTOCOL on every chunk of a chunked message, and on a single one when asked. The
  client always passes `CHANNEL_CHUNK_LENGTH` (1,600); the chunk length is a parameter so
  that the scripted server replays GNOME Remote Desktop's 16,256-byte chunks with the same writer
  ("Tests in core"). rdpsnd, drdynvc, display control and the frame acks call it with
  `false`, and every payload of theirs up to 1,600 bytes comes out byte for byte as
  `virtual_channel_pdu` framed it, which a test pinned before the old function went.
  cliprdr calls it with `true`. The chunks of one message go out back to back through
  the session's `send_chunks`, one `McsClient::send_data` each: `Transport::send`
  commits in its first poll and never parks (the contract in `protocol/mod.rs`), so a
  dropped `recv_event` future cannot cut a message in half. Each chunk is at most 1,608
  bytes, well under `send_data`'s `0x8000`.
- **One reassembly, a cap per channel.** `Reassembly::new(channel, cap)` replaced each
  channel's pair of fields; `channel` is the name its log lines carry, and its buffer is
  sized by the length a FIRST announces (MS-RDPBCGR 3.1.5.2.2.1), where the old one grew
  as chunks came. `push(chunk)` answers `Pushed { cut, outcome }`:
  - `outcome` is what became of the chunk itself: `Message(bytes)` when it completed a
    message, which is always exactly the length its FIRST announced; `Partial` when it
    went into an open chain, was skipped, or was dropped with the chain it broke; and
    `Dropped { announced }` for a FIRST announcing more than the cap, dropped before a
    byte of it is buffered.
  - `cut` says a chain ended here without its message: the one still open when a FIRST
    came before its LAST (3.1.5.2.1 sends a channel's chunks in order, so that LAST is
    not coming), the one this chunk ran past the length its FIRST announced, or the one
    this LAST ended short of that length (3.1.5.2.2.1 sizes the message by
    totalLength, so the bytes between were lost on the way). A chain already dropped
    with its warning is not reported again.
  - Two answers and not one, because one chunk can give both: a single-chunk message
    that arrives while a chain is open ends that chain and is a message of its own, and
    an answer of `Cut` alone would lose the message.
  - Every lost chain is one warning, on every static channel, naming its lengths and
    never its bytes, and the rest of it is skipped quietly, a `trace` line a chunk, up
    to its LAST or the next FIRST. A warning a chunk would be 640 lines for a 10 MB
    remote copy in GNOME Remote Desktop's 16,256-byte chunks.
  - **Who says it** (decided for wave 2): `Reassembly` warns of every loss but one, a
    chain dropped at its FIRST for announcing more than the cap. That one it answers
    as `Dropped { announced }` and says nothing, and the channel that reads the push
    logs the one line, in its own terms: rdpsnd and drdynvc log theirs where they read
    it, and cliprdr's handler logs its own in `on_dropped`, whether or not a request is
    in flight, naming the data's size against `MAX_CLIPBOARD_TEXT_BYTES` as its warning
    for a response past the text cap does ("Logging"). In wave 1 `Reassembly` warned
    with the message cap (1,048,588 for cliprdr) and the chain's length, header and
    all, which is a number the clipboard's own lines never use, and the handler's cap
    warning beside it would have made two lines for one chain.
  - **A chunk with no FIRST before it**, flagless or a LAST, joins nothing: it is
    dropped with one warning, and the rest of its chain is skipped as a dropped chain's
    is. The specification says two things here. 3.1.5.2.2 has data with no start chunk
    before it "can be dispatched" as it is; 2.2.6.1.1 says a chunk with neither FIRST
    nor LAST "is from the middle of a sequence", and 3.1.5.2.2.1 has the endpoint,
    which `Reassembly` is, make its buffer at the first chunk. The second reading is
    taken, and the comment beside the code says why: FreeRDP's sender puts FIRST on the
    first chunk of every message (`freerdp_channel_send`), and dispatching would hand
    each later chunk of a chain whose FIRST was lost, as `wait_for_fontmap` drops
    channel data that comes before the login's FontMap ("Login"), to the channel as a
    message of its own.
  - rdpsnd and drdynvc keep 65,539 (`MAX_CHANNEL_MESSAGE_LEN`, with its justification)
    and take the message (`Pushed::message`) and warn of a `Dropped` chain, and nothing
    more: they wait for no answer, so a cut chain is nothing to them.
    cliprdr's cap is `MAX_CLIPRDR_MESSAGE_LEN`, `MAX_CLIPBOARD_TEXT_BYTES` plus the
    8-byte header and note <1>'s 4 bytes, and its `Dropped` and `cut` go to the
    handler (`on_dropped`, `on_cut`), and since wave 6 so does every `Partial`
    (`on_chunk`), which starts the wait for an answer in flight again; a cut goes with
    whether the chunk that made it began something (`Reassembly::assembling` after
    the push, or a message or a drop as its outcome), which is how the handler tells
    a stray chain ("The handler").
  - `Reassembly`'s `Debug`, and `Pushed`'s and `Outcome`'s, are written by hand and
    print lengths and the cap, never bytes, for every channel.
- The session's tests that read `rdpsnd_frag`, `rdpsnd_frag_total`, `drdynvc_frag` and
  `drdynvc_frag_total` directly kept their invariants and lost the fields: "a completed
  chain leaves nothing behind", "a dropped chain keeps nothing" and "the buffer stays
  within the cap" are `Reassembly`'s own tests in `channel.rs`, and the session tests
  assert what the session does (the message delivered, the next one read). That was a
  fixture moved, not an assertion weakened.
- Properties: for any payload, chunk length and SHOW_PROTOCOL choice, `push` over
  `virtual_channel_chunks(p, n, _)` gives `p` back; every chunk is at most `n + 8`
  bytes; flags follow 3.1.5.2.1; on any chunks and any cap, `push`'s buffer never grows
  past the cap, asserted on its length and capacity, and every message it hands out is
  exactly the length its FIRST announced.

### The transport's trace dumps

`Tpkt::send` and `Tpkt::recv` and `X224::send` and `X224::recv` log, at `trace`, the
frame's first 64 bytes as hex (`hex_dump`, `protocol/tpkt.rs`). Until wave 1 only
Client Info was redacted (`sec.rs`, `OutFrame`, "Client Info, hex redacted"). A cliprdr
frame has about 30 bytes of headers before its text (TPKT 4, X.224 3, MCS Send Data
about 8, CHANNEL_PDU_HEADER 8, CLIPRDR_HEADER 8), so each first chunk would have printed
about 16 UTF-16 characters of the text and each later one about 20, in both directions:
a short password copied through the session would have been in a `trace` log whole. The
same holds for every static channel.

- **Rule**: those four dumps print an MCS Send Data Request or Send Data Indication's
  user data only when its channel is the I/O channel. For any other channel they print
  the frame's headers up to the user data as hex (TPKT, the X.224 Data header and the
  Send Data header through its PER length), then the channel id and the user data's
  length:
  `[TPKT] recv total=315 hex=03 00 01 3b 02 f0 80 68 00 06 03 ee 70 81 2c channel=1006 user data 300 bytes, redacted`,
  and in X224's dump of the same frame
  `[X224] recv MCS  len=311 hex=02 f0 80 68 00 06 03 ee 70 81 2c channel=1006 user data 300 bytes, redacted`.
  One function decides what a dump may print, `traced_bytes` in `tpkt.rs`, which `X224`
  calls too, so both layers redact by one rule. Client Info's redaction is unchanged on
  the I/O channel. Fast-path frames carry no channel data and are unchanged.
- **How**: two readers in `sec.rs`, each the only one of its header.
  - `send_data_channel(mcs) -> Option<SendData { channel, user_data_at, user_len }>`
    reads a Send Data Request (T.125 11.32, choice 25) or Indication (11.33, choice 26),
    in both PER length forms. The dumps redact by it, `mcs_pdu_carries_client_info`
    finds the security header through it, and `McsClient::recv_data` hands a channel
    its user data through it, so what is routed as a channel's user data is exactly
    what the dumps leave out.
  - `x224_data_payload(tpdu)` reads the X.224 Data header: the MCS PDU is what follows
    `x224Data`, which MS-RDPBCGR 2.2.6.1 and every slow-path layout give as 3 bytes,
    whatever those three bytes say. `X224::recv` strips the header with it,
    `tpdu_send_data` and `tpdu_carries_client_info` read the MCS PDU through it, and
    `X224::send` writes the one constant, `X224_DATA_HEADER`. A server that sends
    another header (EOT clear, say) has the PDU behind it routed as a channel's, and so
    redacted as one; the dumps used to look behind `02 f0 80` alone and printed such a
    channel's data in full. Refusing such a header in `X224::recv` was not taken, since
    `Tpkt::recv` dumps a frame before X.224 sees it.
  - `Tpkt` holds the I/O channel id its dumps and `X224`'s compare with, 1003 until
    `McsClient` hands down the one the Connect Response names (MS-RDPBCGR 2.2.1.4.4's
    MCSChannelId; 1003 in the spec's own dump, 4.1.4, in GNOME Remote Desktop and in core's default,
    `DEFAULT_IO_CHANNEL`): `McsClient::recv_connect_response` calls
    `X224::set_io_channel` where it sets its own `io_channel`. A server that named
    another id gets more redacted than needed until then, never less.
  - **What the dumps cannot tell is which channel a Send Data on the I/O channel's id
    is for.** MS-RDPBCGR 2.2.1.4.4 has the server name every static channel's id, and
    nothing there stops it naming the I/O channel's for `cliprdr`: every clipboard
    message, both ways, would then go on that id and be dumped whole, the offered text
    as UTF-16LE hex in the `[TPKT] send` and `[X224] send` lines. So "never less" is
    not the dumps' alone to keep. Login keeps it for the clipboard by refusing a
    `cliprdr` id that another channel of the session already has, the I/O channel's
    among them ("Login"), so no clipboard message goes on the I/O channel's
    id whatever ids the server names.
  - **`McsClient::io_channel` becomes private** (decided for wave 2), read through
    `io_channel()` and written only through `set_io_channel()`, which calls
    `X224::set_io_channel` as well, and which `recv_connect_response` calls. The
    redaction depends on the two agreeing, and a public field lets a caller set the MCS
    layer's I/O channel without the dumps': they would then show the user data of
    whatever channel has the id they still hold and redact the real I/O channel's,
    which is the other way "never less" could fail. Wave 1 documented the hazard on the
    field ("a value written here by hand does not reach them"); a private field ends
    it. The callers that write the field by hand switch to the setter:
    `remo-core/tests/nla_zeroize_transport.rs` and `client/mod.rs`'s test session;
    `client/login.rs` reads it through `io_channel()`. The field is public API today,
    so the change is on the release list in `todo.md`.
- **What else prints bytes**: the login loops' `head {:02x?}` lines (`client/login.rs`,
  the step 8 loop's `trace` and its warning for another channel) print at most 8 bytes
  of an MCS payload, which on a static channel is its CHANNEL_PDU_HEADER (length and
  flags) and never data; `wait_for_fontmap`'s guard ("Login") logs lengths only.
  Nothing else in core formats channel bytes.
- **Tests** (core-channel, in `tpkt.rs`, `x224.rs`, `sec.rs` and `t125/mcs.rs`): a Send
  Data Request and a Send Data Indication on channel 1006, in both PER length forms,
  give exactly the redacted line in each of the four dumps, behind any three bytes of
  X.224 header; the same frames on 1003, and MS-RDPBCGR 4.1.9's and 4.1.11's frames
  (fixtures in `sec::spec_dumps`, with 4.1.10's Client Info), dump whole; the dumps
  compare with the I/O channel they were handed, and the Connect Response hands its own
  down; the existing `every_step_is_traced_with_a_hex_dump` and
  `send_and_recv_are_traced_with_a_hex_dump` pass unchanged; `send_data_channel` reads
  the spec's three frames, and a property holds that it never panics on arbitrary bytes
  and agrees with `mcs_pdu_carries_client_info` about where the user data starts;
  another, in `mcs.rs`, that `recv_data` routes what `tpdu_send_data` finds.

### Login

- `login` adds `Channel { name: "cliprdr", options: 0xC0A0_0000 }` when
  `options.clipboard` is `Some`, beside the `audio` rule for `rdpsnd`, finds its id with
  `static_channel_id`, and warns when it asked and got none (`the server assigned no
  cliprdr channel, the session has no clipboard`), as it does for rdpsnd.
- **An id another channel already has is no clipboard**. MS-RDPBCGR
  2.2.1.4.4 has the server name every static channel's id, and nothing there stops it
  naming one already in use. Login takes a `cliprdr` id that is the I/O channel's, the
  user channel's, the message channel's, rdpsnd's or drdynvc's as none, as it takes no
  id at all: one warning naming the id and its owner (`the server assigned cliprdr
  channel 1003, which is the I/O channel's, the session has no clipboard`), and the
  session runs without a clipboard, every offer answering `NoChannel` and
  `set_clipboard_direction` and `set_clipboard_controls` answering `false`. Two
  reasons:
  - the trace dumps print the I/O channel's user data whole ("The transport's trace
    dumps"), so a clipboard on its id would put the text in a `trace` log, both ways;
  - `recv_event` reads an id as one channel, testing the message channel's, rdpsnd's,
    the clipboard's, drdynvc's and then the I/O channel's, so on any id in use the
    clipboard would take that channel's PDUs (drdynvc's graphics, the I/O channel's
    share-control PDUs) or miss its own (behind rdpsnd).

  `core_channels_cliprdr.rs` holds both: on the I/O channel's id, a session through an
  offer and GNOME Remote Desktop's request logs no form of the marker at `trace` and the offer is
  `NoChannel`; on each of the other four, the offer is `NoChannel` and the one warning
  names that owner.
- **Asking is not having** (wave 5). A frontend that asked for the clipboard does not
  know from that whether its session has one: the server may assign no id, or one
  login refuses, as above. `RdpSession::has_clipboard()` answers it, true only for a
  session whose login asked and took an id, and settled at login.
  `has_clipboard_says_whether_the_login_got_the_channel` holds it to each case above.
  Until wave 5 nothing public said it, and a refused channel showed only as a
  `NoChannel` offer; the page's marker and session menu, reading what Connect asked
  for, said the clipboard was shared ("What the page shows").
- **0xFFFF is refused as well** (decided on 2026-09-29, after the wave 3 docs
  pass found it failing silently), with the same warning, naming it "the fast-path
  marker". It is not an id in use but the sentinel under which `McsClient::recv_data`
  reports a fast-path update, which has no channel id, and `recv_event` and
  `wait_for_fontmap` test for it before any channel. A clipboard given it leaked
  nothing (the handler never saw Monitor Ready, so it never became ready, sent nothing
  and fetched nothing, and the dumps redact a Send Data on 0xFFFF as on every channel
  but the I/O one), but it never worked and said only `cliprdr_channel=Some(65535)` at
  `debug`; refused, the session says why, and every offer is `NoChannel`.
  `a_clipboard_on_the_fast_path_marker_is_refused` pins it.
- **Nothing is buffered during login.** Spike A saw no cliprdr data before `Ready` in any
  login (30 at the greeter, and each user-session connection), and GNOME Remote Desktop starts its
  clipboard only when the session is ready. One small fix goes with this:
  `wait_for_fontmap` parses every non-message-channel payload as a share control header,
  the thing `recv_event` stopped doing for channels it does not speak. It gets the same
  guard, and a static-channel chunk there is dropped with a warning naming the channel
  and the length, so a server that did send cliprdr early is visible in the log (the
  clipboard then stays unready for the session, and every offer says `NotReady`).

### Public API

All new types in `protocol::cliprdr`, re-exported at the crate root:

- `LoginOptions::clipboard: Option<ClipboardDirection>`, `None` in `LoginOptions::new`:
  the channel is not named. `follow()` clones it, so a redirect keeps it.
- `LoginOptions::clipboard_controls: ClipboardControls`, `Strip` in `LoginOptions::new`,
  read only when `clipboard` is `Some`; `follow()` clones it ("The control-character
  setting").
- `LoginOptions::clock: Option<Clock>`, `None` in `LoginOptions::new`, with
  `pub type Clock = Rc<dyn Fn() -> Duration>` in `client::options`: a monotonic time
  since an origin the frontend chooses. The handler's request timeout, copy intent and
  echo window read this one, and nothing else. `follow()` clones it. The live harness
  gives `std::time::Instant` since the connect; the wasm gives `performance.now()`
  since the page's time origin (HR-Time 3, 7.1), read through `js_sys::Reflect` on the
  global. Both are monotonic, and the clock must not go back, which its doc says: the
  handler reads a time before one it recorded as no time since it (`saturating_sub`),
  so a clock stepped back holds a request past its timeout, and keeps a key pressed
  before the step counting as copy intent and the echo window open, for as long as the
  step. Wave 3's wasm gave `js_sys::Date::now()`, the wall clock, and this text said a
  clock change could only expire a request early or late or narrow a window; a step
  back widens both windows, so the wasm reads `performance.now()` since the followups
  after wave 3.
  - **Why it is lent** (decided on 2026-09-29). This text first said core
    reads no clock because `std::time::Instant` has no wasm32-unknown-unknown backend.
    That was false as a reason: `web_time` is that backend, core already depends on it,
    and it reads `web_time::Instant` for the keyframe throttle and at login (the code's
    docs were corrected to say so). The clock stays the frontend's for two other reasons:
    the frontend picks the time base, and a test moves time by hand to the edge of each
    window without sleeping, as the handler's cases and `core_channels_cliprdr.rs`'s do.
  - **Without one**, no request expires by age, every key or button event since the
    server's answer counts as intent, and a delivery has no echo window after it: an
    offer of the text last delivered is held back only until the remote clipboard moves
    on. So **the wasm and the live harness pass a clock whenever the clipboard is on**,
    each held to it by a test that the `LoginOptions` its sessions log in with carry one
    when it is, a redirected login's included ("Build plan"). Core adds no fallback
    clock for a session given none, and no dependency for one: a caller that forgot
    would get core's time base without having chosen it, and the tests find the
    omission in the caller that made it.
- `ClipboardDirection { Both, ToRemote, ToLocal }`, deriving `Clone`, `Copy`, `Debug`,
  `PartialEq` and `Eq` (it sits in the wasm's `InputEvent`), with `FromStr` and
  `Display` spelling `both`, `to-remote` and `to-local`: the one spelling the wasm's
  `connect()` key and the page's stored value both use.
- `ClipboardControls { Strip, StripBidi, Keep }`, `#[non_exhaustive]`, `Default` being
  `Strip`, with `FromStr` and `Display` spelling `strip`, `strip-bidi` and `keep`, the
  same way and for the same users as the direction.
- `pub async fn share_clipboard_text(&mut self, text: &ClipboardText) ->
  Result<ClipboardOffer, RdpError>` on `RdpSession`. A refusal is a `ClipboardOffer`,
  never an error, so a frontend's `?` on it cannot end a session; `Err` is the
  transport's, from the Format List's send.
- `pub fn set_clipboard_direction(&mut self, d: ClipboardDirection) -> bool` on
  `RdpSession`, `#[must_use]`: `false`, and nothing changed, when the session has no
  clipboard channel. No PDU goes out, so it is not async.
- `pub fn set_clipboard_controls(&mut self, c: ClipboardControls) -> bool` on
  `RdpSession`, `#[must_use]`, the same shape and the same `false`: the mode for every
  text delivered from then on.
- `pub fn has_clipboard(&self) -> bool` on `RdpSession`, `#[must_use]` (wave 5): whether
  the session has the clipboard channel, which is `true` exactly where the two setters
  above answer `true`. What a frontend shows as shared is this, never
  `LoginOptions::clipboard` ("Login", asking is not having).
- `RdpEvent::Clipboard(ClipboardEvent)`, with `#[non_exhaustive] enum ClipboardEvent {
  RemoteText(ClipboardText), NotCopied(NotCopied) }` and `#[non_exhaustive] enum
  NotCopied { NoText, TooLarge { bytes: usize }, Failed }`, where `bytes` is the size of
  the copy's data as CF_UNICODETEXT carries it: a response's dataLen, or, for a chain too
  large to be read at all, the length it announced less the 8-byte CLIPRDR_HEADER.
  `is_session_output` is false for it, so clipboard traffic never clears the redirect
  budget (`event.rs:344-353`).
- `ClipboardText`: a `String` inside, `Clone`, `PartialEq`, `Eq`, `From<String>`, and the
  accessors `as_str()`, `into_string()`, `len()` and `is_empty()`. Its `Debug` prints
  `ClipboardText(<n> bytes)` and nothing else. It has no `Display`, no `Deref`, no
  `AsRef<str>` and no `Serialize`, so only a call spelled `as_str()` reaches the text.
- `ClipboardOffer` (`#[non_exhaustive]`): `Sent`, `AlreadyThere`, `Empty`, `NotReady`,
  `TooLarge { bytes }`, `NotShared`, `NoChannel`.
- `MAX_CLIPBOARD_TEXT_BYTES` and `unicode_text_len(&str)`, so the wasm can hold an offer
  to the cap before queueing it, with core's rule.
- `RdpEvent` becomes `#[non_exhaustive]`, and `plugin::Plugin` and
  `tests/core_channels_plugin.rs` are deleted: nothing wires the trait in, and a channel
  that only answers what it is sent (`on_data -> Option<Vec<u8>>`) cannot carry the
  clipboard, which sends first. The release list in `todo.md` gains both, with
  `LoginOptions::clipboard`, `LoginOptions::clipboard_controls`, `LoginOptions::clock`
  and the new event; the commit that
  deletes `Plugin` names decision 6 as its reason.
- `McsClient::io_channel` is no longer a public field: `io_channel()` reads it and
  `set_io_channel()` writes it, the trace dumps' copy with it ("The transport's trace
  dumps"). Breaking for a caller that drives `McsClient` itself, so it is on the release
  list beside the rest.
- The session calls the handler from `recv_event` beside rdpsnd, and after every
  message it reads on another channel (the timeout; until wave 6 at the start of
  every `recv_event` call, before the read); its PDUs go out through the chunker at once;
  one event is returned and more go on `pending_events`. `send_key_down`, `send_key_up`
  and `send_mouse_button` tell the handler an input event went out.

### What carries clipboard content in Rust, and how each is redacted

- `ClipboardText` (public): the text a frontend offers or receives, and inside core the
  codec's decoded text and the clean-up's input and output. `Debug` prints the length; no
  `Display`, no `Deref`.
- `ClipboardBytes` (crate-private): the encoded text in a Format Data Response PDU and
  the handler's offer. A `Vec<u8>` inside, whose `Debug` prints `ClipboardBytes(<n>
  bytes)`. PDU structs keep their derived `Debug`, and a `{:?}` of one prints the length
  where the data would be.
- `Reassembly`, which buffers every channel's chunks, the cliprdr ones included: a
  hand-written `Debug` of lengths and cap.
- The wasm wraps what it reads at once: its `share_clipboard_text` makes a
  `ClipboardText` of the JS string before anything else touches it.
- Nothing else in core holds the text: the handler keeps a digest of what it delivered,
  not the text.

### Logging

`[cliprdr]`, never contents: `debug` for the init steps (the server's flags, ready with
the direction and the control-character mode, answered), a list sent with its count, a
list received with its count and its first 16 ids (ids alone: the trace of names went with CH-60), a list not fetched and why, a request sent or received, a
response with its byte count and chunks, how many characters the clean-up removed and
under which mode (`[cliprdr] remote text of 212 bytes, 3 characters removed (strip)`,
the count only, never which characters or where), and a change of direction or mode;
an answer on the channel, a Format Data Response, a chain lost or a chain dropped,
ignored as an abandoned request's (`[cliprdr] a Format Data Response is the answer to
an abandoned request, ignored`) or as stray (`[cliprdr] a Format Data Response begun
before any request it could answer, ignored`);
`trace` for chunks; `warn` for a malformed PDU (type, flags and lengths
only), a server FAIL to our list, the cap biting (`remote clipboard text of N bytes is
past the 1048576-byte cap, not copied`, N the data's size, for a response past the text
cap and for a chain the reassembly dropped over its cap alike, where it is the chain's
one line), and the first abandoned request in a session (`[cliprdr] nothing arrived on
the channel for 5 s while a request waited; abandoned`; later ones are `debug`).

The wasm and the live harness name the setting at connect, at `info`, since which
characters reach the local clipboard is something the user chose and may want to see:
the wasm's console and the live harness's connect line both read `clipboard: both ways,
control characters: strip` (the mode left out when the direction is to the remote only,
where it does nothing, and no clipboard words at all when the clipboard is off), both
core's `ClipboardDirection::connect_line` (wave 3 wrote the line in each caller, and the
followups first moved only the direction's words), and the wasm logs a change made
mid-session at `info` too (`clipboard control characters: keep`). The wasm's line comes
once each login is done, the first and each redirected one, where it reads as what the
session has, so since wave 5 it names what that login got (core's `has_clipboard`,
beside the page's channel report, `report_channel` in `session.rs`): a login that asked
and got no channel logs `clipboard: none, the server gave no channel this session could
use`, after core's warning that names why, where wave 4 logged the setting after the
first login alone, as if shared. The live harness's line is its connect line, before the
login, and names the request. Both are tested: the wasm's lines by `session_loop.rs`'s
capturing logger, the live harness's by its unit tests. No line carries the text, or a
character of it.

### Tests in core

Written first, each failing before its code. The pure parts go beside the code; the
session's in `tests/core_channels_cliprdr.rs` against the public API over the scripted
server, and in `client/mod.rs`'s unit tests where they need the capture logger.

**Scaffolding in `testing.rs`** (core-session, wave 2, unless named otherwise):

- `CLIPRDR_CHANNEL` (1007) and `Script::channels`, the ids the Connect Response hands out
  in the order the client names its channels (login pairs them by position,
  `testing.rs:74, 833-835`). It defaults to `CHANNELS`; `Script::with_clipboard(audio)`
  gives `[RDPSND_CHANNEL, DRDYNVC_CHANNEL, CLIPRDR_CHANNEL]`, or
  `[DRDYNVC_CHANNEL, CLIPRDR_CHANNEL]` with audio off, and the joins follow.
- `sent_on_channel(frames, id)`: decodes the client's Send Data Requests on one channel
  into each chunk's CHANNEL_PDU_HEADER (length, flags) and data, for the tests that pin
  chunks and order.
- `server_chunks(channel, payload, chunk_len)`: the server's side of a chunked message,
  written by `virtual_channel_chunks` with no SHOW_PROTOCOL, as GNOME Remote Desktop sends (16,256). The
  chunker puts that flag on every chunk of a message it cuts, so the replay takes it
  off again; as wave 2 built it, it did not, which spike A's measured `0x01` and `0x02`
  and `the_server_replay_chunks_a_message_as_grd_does` now hold it to.
- `marker_forms(marker) -> Vec<String>` (core-cliprdr, wave 1): the marker as text, and
  each of its UTF-8 and UTF-16LE encodings, first 8 bytes, as `hex_dump` prints them
  (`6d 00 61 00`), as `{:02x?}` prints them (`6d, 00, 61, 00`) and as `{:?}` prints them
  (`109, 0, 97, 0`). Every no-log test in core and the wasm searches every record for
  all of them. Wave 6 added `{:x?}` (`6d, 0, 61, 0`), `{:X?}` (`6D, 0, 61, 0`) and
  `{:02X?}` of both encodings, and the UTF-16LE bytes decoded lossily as text, as `{}`
  prints them (a NUL after each ASCII character) and as `{:?}` does (`m\0a\0`): a
  line printing a response's bytes with `{:x?}` passed every no-log test before (the
  review's privacy-2). Each form comes once, since for UTF-8 `{:x?}` is `{:02x?}` and
  `{:X?}` is `{:02X?}`; `each_form_is_found_in_what_its_printer_writes` holds every
  printer's form to the list and to what the printer writes of a buffer around the
  marker, and a marker that starts with eight ASCII characters makes its UTF-16 code
  units printed as numbers the same as its UTF-8 bytes. The proxy's copy
  (`remo-proxy/tests/clipboard_marker/mod.rs`, which holds tungstenite's
  unseparated hex on top) and core each pin the same list for the proxy's marker.
- Section 4's dumps and GNOME Remote Desktop's capabilities (core-cliprdr, wave 1).

**Cases**:

- The channel is named only when asked, lower case, with `0xC0A00000`; a session without
  it has no cliprdr state, and `share_clipboard_text` answers `NoChannel` and
  `set_clipboard_direction` false.
- `has_clipboard` (wave 5): true for a login given `CLIPRDR_CHANNEL`; false for one
  that did not ask, one given no id, and one given each id login refuses (the I/O, user
  and message channels', rdpsnd's, drdynvc's, 0xFFFF).
- Monitor Ready gives the capabilities and then the empty list, each in one `0x13` chunk,
  byte for byte; a server without `0x02` gives flags `0` and a short-name offer.
- The pull list: a server list before the server answered our empty list is answered OK
  and not fetched, with a key press sent in between (another server's order; GNOME Remote Desktop's
  answers first); the same list after the answer and a key press is fetched with
  4.4.1's bytes; a list without 13 then gives `NotCopied::NoText`. After a press, a
  second Monitor Ready and a server list: nothing is fetched. In GNOME Remote Desktop's measured order
  (capabilities, Monitor Ready, OK at +2 ms, the list `1, 1, 13, 13` at +13 ms), in the
  handler's tests and over the scripted server, the list is not fetched with no key
  after the OK, and is fetched with one sent between the OK and the list: the gap the
  rule leaves (wave 6, the review's protocol-2).
- The order of the reasons not to fetch (wave 6, the review's protocol-3), in the
  handler's tests and over the scripted server: a list without 13 before the answer,
  with no key or button since the answer, past the copy-intent window, or with text
  kept from coming here gives no event, and gives `NotCopied::NoText` only after a
  key within the window; with a fetch in flight after a key at 1,000 ms and its list at
  1,050, a newer list with 13 at 3,500, no copy for want of intent, drops the answer
  that comes at 3,600.
- Copy intent, with a fake clock: a list 1 s after a key press is fetched; one 3 s after
  it is not; a key release counts as a press does; a mouse move does not. With no clock,
  any key since the answer counts.
- 4.4.2's response gives `RemoteText("hello world")`; FAIL gives `NotCopied::Failed`; a
  response announcing more than the cap, in 16,256-byte server chunks, gives one warning,
  the handler's in the cap's words, `NotCopied::TooLarge` with the announced length less
  8, and the next message is read; a chain over the cap with no request in flight is one
  warning too; and on rdpsnd and drdynvc a chain over theirs is still one warning each,
  now the channel's own (`client/mod.rs`'s capture logger);
  one whose dataLen is one UTF-16 unit past `MAX_CLIPBOARD_TEXT_BYTES`, within the
  reassembly cap, gives `NotCopied::TooLarge` with that dataLen; and, in the handler's
  own tests since the followups after wave 3, where only `cliprdr_allocs.rs` held it
  before, one of exactly the cap is delivered and one byte more is `TooLarge`.
- Lost answers: a short Format Data Response gives `NotCopied::Failed` and the next list
  is fetched; a response chain cut by a new FIRST, one that runs past its announced
  length and one whose LAST comes short of it each give `NotCopied::Failed`; with a fake
  clock, a request unanswered for 6 s gives one warning and `NotCopied::Failed`, and
  then the next list's request goes at once. That is the order in the code: the
  handler expires a request before it reads a message it was handed that is not an
  answer, so the abandonment is reported before the list that follows it. With no list
  to read, a message read on another channel, a frame of the desktop, gives the same
  `NotCopied::Failed`, and a `recv_event` call that reads nothing gives nothing. The
  answer itself is matched before the time (wave 6, the review's protocol-1): a whole
  response read 5,001 ms after its request, with nothing on the channel between, is
  the copy with no warning, and in the handler a short response, a chain dropped over
  the cap and a chain cut, each read past the wait, end the request as themselves and
  not as abandoned.
  The wait is time without progress (wave 6, the review's protocol-1): a response of
  200,010 bytes in 13 chunks of 16,256, 450 ms apart with the desktop's frames
  between them, is delivered with no `NotCopied` on the way; a second copy's list
  that waits behind an answer ending more than 5 s after its request gets its own
  request only once that answer has ended, and only its own answer is delivered,
  never the older one as its copy; an answer that stops halfway is abandoned 5 s
  after its last chunk, not 5 s after the request; the rest of an answer dropped over
  the cap, skipped as it comes in 16,256-byte chunks over 6.5 s with the desktop's
  frames between them, keeps the request its drop sent waiting, whose answer after
  it is delivered; and a key sent, or an offer made, 5,001 ms after a request with
  nothing read reports it `Failed` there, the offer as its list goes rather than
  leaving the fetch stale to end in silence (the review of wave 6's build: no test
  held these three triggers of the wait). When the link stalls for more than
  5 s halfway through the first answer, so that the second copy's request goes while
  its chain is open, the rest of the first answer is dropped when it comes and the
  second copy's answer is delivered; in the handler, the end of a stalled answer,
  whole or cut, is the abandoned request's, a chain that ends as something else is
  read as that, and an answer in chunks that ends in time is its own request's; and
  `Reassembly::assembling` is true from a FIRST to its chain's end and no longer.
  What a cut began answers no request sent after it (the review of wave 6's build):
  over the scripted server, with a second copy's list waiting, the first answer's
  chain cut by a response whole in one chunk, by a FIRST over the cap and by a FIRST
  whose chain then ends as a response each send the second request, and only the
  second copy's own answer is delivered; with that chain still arriving when the
  second request is abandoned, its end is not the answer the second is owed, which
  is not then taken for a third copy's. In the handler, what began ends as a
  response, a drop, a response in chunks, a loss or a list, and with nothing begun,
  the next answer is the request's; what a cut began when an older request's answer
  was the one lost, the request in flight or an abandoned one still owed, is read
  as an answer.
  An abandoned request is still owed its answer (the review of wave 6's build): over
  the scripted server, the first request abandoned at a frame 5,080 ms after it with
  a second copy's list waiting, and the first answer read after the second request
  went, is not delivered, and the second copy's is; the same with the second copy's
  list read after the abandonment. In the handler, a response, a failed one, a short
  one, a chain lost and a chain dropped each settle the owed answer and the newer
  request reads the one after; an owed answer with nothing in flight is no warning;
  two abandoned in a row are two owed, in order; and a second Monitor Ready forgets
  them. A property drives the handler against a server that answers every request in
  order, in one to three chunks with any pause between them, among copies, keys,
  offers, ticks and the clock's jumps past the wait, and holds every `RemoteText` to
  the answer of the latest request sent.
- An offer before Monitor Ready is `NotReady` with nothing on the wire; after it, the
  list; GNOME Remote Desktop's request is answered with the text; a request for 1 gets FAIL; a 5 kB offer
  goes as 7 chunks flagged `0x11`, `0x10` x5, `0x12` (spike A's shape).
- The echo rule: an offer of the last remote text is `AlreadyThere` and sends nothing;
  the same text read back with CR-LF is `AlreadyThere`; after a newer server list, the
  same offer within 1 s of the delivery is `AlreadyThere` and after it `Sent`; after
  another text was offered and `Sent`, the same offer is `Sent` too, and still
  `AlreadyThere` within 1 s of the delivery.
- An offer `Sent` while a request is in flight: the answer that follows is dropped, no
  event comes, and a list that was waiting behind the request gets no request of its
  own.
- The control-character setting, over the scripted server with one remote text,
  `"a" ESC "[201~b" U+009B "c" U+007F TAB "d" LF "e" U+202E "f" U+2067 "g"`:
  - with `LoginOptions::clipboard_controls` left at its default, `RemoteText` is
    `"a[201~bc" TAB "d" LF "e" U+202E "f" U+2067 "g"` (the ESC, CSI and DEL gone, the
    characters after them left as plain text);
  - with `StripBidi`, the same without U+202E and U+2067;
  - with `Keep`, the text exactly as sent;
  - a text of C0 and C1 controls alone is `NotCopied::NoText` under `strip` and
    `strip-bidi` and delivered under `keep`; a text of bidi controls alone is
    `NoText` under `strip-bidi` only;
  - `set_clipboard_controls(Keep)` while a request is in flight: its answer is
    delivered whole; set back to `Strip`, the next is cleaned; a session without the
    channel answers `false`;
  - the echo rule under `strip-bidi`: the cleaned text offered back is `AlreadyThere`,
    and the uncleaned one is `Sent`, since that is not what the frontend wrote.
- The directions: `ToLocal` makes an offer `NotShared` and a later request FAIL;
  `ToRemote` answers lists OK and fetches none.
- Two server lists with a request in flight give one request after the first answer and
  deliver only the second's text.
- An unknown type is ignored; a message with 4 trailing bytes is read; a short one is
  dropped with a warning that holds no byte of it.
- A `Clipboard` event is not session output and does not clear `RedirectBudget`;
  `follow()` keeps `clipboard`, `clipboard_controls` and `clock`.
- **No log record at any level carries the text** (`client/mod.rs`'s unit tests, which
  reach `crate::test_log`, a capture at `trace`): a session through an offer, GNOME Remote Desktop's
  request, a server list and a fetch, with a marker as the text both ways. The test first
  asserts that the `[cliprdr]` and `[TPKT]` lines it expects were captured, so a capture
  that is not the installed logger fails it instead of passing it, then that no record
  holds any of `marker_forms(marker)`. `ClipboardText`'s, `ClipboardBytes`'s and a Format
  Data Response PDU's `Debug` hold none either.
- Proptests: every parser never panics on arbitrary bytes, and its output is bounded by
  its input, asserted on lengths, a parsed Format List's first entries included (at most
  16, whatever its count); `parse(build(x)) == x` for every PDU but a Format List, whose
  round trip compares through the walker: walking `build(FormatList(v))` gives `v`
  back, in both forms, and parsing it gives `v`'s length, whether `v` holds 13, and
  `v`'s first 16 entries; the codec's
  properties; the chunker's; the clean-up's ("The control-character setting"); the
  handler, fed arbitrary server messages interleaved with offers, inputs, times and
  changes of direction and mode, never panics, never emits a message over the cap, never
  has two requests in flight, and never makes a `RemoteText` holding a character of a
  class the mode in force at that delivery removes. A seed that finds a defect is pinned
  as a `#[test]`.
- One counting-allocator integration test, `tests/cliprdr_allocs.rs` (after
  `tests/rdpgfx_allocs`), drives cliprdr through `recv_event` and asserts that a chain
  announcing 4 GiB allocates nothing near it, and a message at the cap no more than a
  small multiple of the cap, a Format Data Response and a Format List of 6-byte
  long-name entries alike: the unit proptests on crate-private parsers cannot install a
  counting `#[global_allocator]`.
- A `cliprdr` fuzz target drives the handler through `RdpSession::recv_event` over the
  `testing` feature, as `ts_request` drives CredSSP, with no visibility widened; its
  input's first byte picks the control-character mode (modulo 3), so all three are
  fuzzed, and its seeds come from the section 4 dumps in `testing`, once per mode. As
  wave 3 built them, the seeds also hold copies of 4.4.2 with a character of each class
  the modes treat differently written over the start of its text (`marked_4_4_2` in
  `fuzz/src/bin/seed.rs`): section 4 holds no text with one, so the dumps alone gave
  every mode the same text, and a mode that removed too little could not fail on a
  seed.

## Browser

### wasm

- **`connect()`** takes three new keys, all required:
  - `clipboard`: `'off'`, `'both'`, `'to-remote'` or `'to-local'`, read by
    `ConnectOptions::from_js` into `LoginRequest::clipboard` and parsed by core's
    `ClipboardDirection::from_str`; any other value is an error naming the key.
  - `clipboardControls`: `'strip'`, `'strip-bidi'` or `'keep'`, read into
    `LoginRequest::clipboard_controls` and parsed by core's `ClipboardControls::from_str`,
    so the wasm has no spelling of its own; any other value, a missing key and a
    non-string are errors naming it, in the shape `options.rs` gives every key, with
    core's `FromStr` error for the list (``connect: `clipboardControls` must be one of
    strip, strip-bidi or keep``). It is
    required even with `clipboard: 'off'`, where it does
    nothing, so the page's one call always says what it wants and a stored value can
    never be dropped on the way by a key left out. `login.rs` copies it into
    `LoginOptions::clipboard_controls`.
  - `onClipboard(event)`: one JS object per event, `{ kind: 'text', text }`,
    `{ kind: 'not-copied', reason: 'no-text' | 'too-large' | 'failed', bytes }`, or
    `{ kind: 'offer', outcome: 'sent' | 'already-there' | 'empty' | 'not-ready' |
    'too-large' | 'not-shared' | 'no-channel', bytes }`. The last is what the status
    line and the overlay count; `bytes` is a size, never content. Since wave 5 a fourth,
    `{ kind: 'channel', open }`: whether the login just finished got the clipboard
    channel (core's `has_clipboard`), sent after every login whose options asked for
    the clipboard, the first and each redirected one, straight after its `connected`
    and before the run loop reads the queue or the server, so before any other
    clipboard event of that login (`report_channel` in `session.rs`); a login that did
    not ask sends none. The page's helpers read it as nothing but the channel: no count,
    no status line, no write. `NotCopied` and
    `ClipboardOffer` are `#[non_exhaustive]`, so the wasm, as wave 3 built it
    (`clipboard_fields`), spells a variant it does not know `'unknown'`, with `bytes`
    0 for a reason; the page's helpers count it as not copied or refused and give it no
    status line.

  The page's `connect()` call gains the three keys in the same track and the same commit
  (`clipboard: 'off'`, `clipboardControls: 'strip'`, `onClipboard: () => {}` until wave 4
  wires them), with its `wiringGuard` entry, since a required key the page does not pass
  fails every connect and `make check` runs no browser.
- **`RdpController`** gains:
  - `share_clipboard_text(text)`: wraps the text as a `ClipboardText` and queues
    `InputEvent::ClipboardText` on the one input queue, so an offer queued before the
    paste chord's keys reaches the wire before them.
  - `set_clipboard_direction(direction)`: queues `InputEvent::ClipboardDirection`. The
    run loop calls `set_clipboard_direction`, logs a `false` at `warn` (`clipboard
    direction not changed: the session has no clipboard channel`) rather than through the
    input error line, and sets `options.clipboard` only when it is already `Some`, so a
    redirected login keeps the direction the page chose mid-session and a session that
    started without the channel does not name it at its next login.
  - `set_clipboard_controls(controls)`: parses the string with core's `FromStr` (an
    error names the argument, as `connect()`'s do) and queues
    `InputEvent::ClipboardControls`, on the same queue, so a text already asked for is
    cleaned under the mode the page had set before it. The run loop calls
    `set_clipboard_controls`, logs a `false` at `warn` as it does the direction's, logs
    the new mode at `info` ("Logging"), and sets `options.clipboard_controls` by the
    direction's rule, only when `options.clipboard` is `Some`, so a redirected login
    keeps the mode chosen mid-session. That is whether the session asked for the
    clipboard at connect, not whether the server gave it the channel, which is what
    wave 3 built (`SessionLogin::set_clipboard_controls`) where this text said "when the
    session has the channel".
  - Two exports that are core's rule, not a copy: `clipboard_text_bytes(text)`
    (`unicode_text_len`) and `max_clipboard_text_bytes()`.
- **The clock.** The run loop sets `options.clock` from `SessionHost::clock()`: the glue's
  host gives `performance.now()` as a `Duration` since the page's time origin, a
  monotonic clock where wave 3's `Date.now()` was the wall clock ("Public API"), and the
  test host a fake it can move.
  It is set whenever `clipboard` is not `'off'`, since core has no fallback for a
  session given none ("Public API"), and a test holds the run loop to that.
- **Input queued during a login** (decision 7). The controller exists only once the
  first login returned (`connect` resolves then), but `input_rx` (`session.rs:235`) lives
  across a redirect's re-login (`session.rs:425-449`), and what the page queued during
  the handover reaches the new session straight after it. After every login, before its
  first `select!`, the run loop drains `input_rx` with `try_recv` and drops the
  `KeyDown`s, `KeyUp`s and `MouseButton`s, pressed or released, with one `debug` line
  counting them; everything else goes on in order (moves, `FrameDecoded`, `DesktopSize`,
  item 7's `MonitorLayout` (`docs/design/2026-09-29-use-all-screens-follow.md`), the
  clipboard's offers, direction changes and mode changes).
- **The run loop** gets `SessionHost::clipboard`, `Outgoing::Clipboard`, and
  `deliver_clipboard` beside `deliver_audio`; the test host `Page` records the calls.
  After a redirect nothing is replayed. `outgoing` gains the `Clipboard` arm and, since
  `RdpEvent` is `#[non_exhaustive]`, a wildcard arm that logs the unknown event at
  `debug` and ignores it; its doc comment, which says a new variant is a compile error
  there (`events.rs:117-120`), is rewritten to say it is a `debug` line instead.
- `navigator.clipboard` stays in the page's JavaScript, so the wasm adds no web-sys
  features (`tests/web_sys_features.rs` fails on an unused one); the clock is `js_sys`.
- **Tests.**
  - First, the clock: with `clipboard` on, the `LoginOptions` of a session's first login
    and of its redirected login carry a clock (`options.clock.is_some()`), read where
    the run loop logs in with them; if no test can see them there, the setting moves
    into a function one can call, as `login.rs` is for the rest of the options.
  - `session_loop.rs`, natively over the scripted peer: `'off'` names no channel; a
    remote text reaches `onClipboard`; an offer queued before a key goes out before it
    (read with `testing::sent_on_channel`); a direction set mid-session is what the
    redirected login's options carry, and one set on a session without the channel
    names none at the next login; `clipboardControls: 'keep'` delivers the scripted
    server's control characters to `onClipboard` whole and `'strip'` removes them; a
    mode set mid-session applies to the next text and is what the redirected login's
    options carry; nothing is offered after a redirect; a click queued
    during the redirect's login, then caps, Monitor Ready, the answer and a server
    list, sends no Format Data Request. That one cannot fail reliably before the
    drain: the session task's `select!` polls its two branches in a pseudo-random
    order, which decides whether the replayed click comes before GNOME Remote Desktop's answer, where
    it is no copy intent, or after it. So wave 3 runs the handover 16 times
    (`a_click_queued_during_a_redirects_login_is_not_taken_for_a_copy`), beside a
    direct check that the keys and buttons queued during a login are dropped, counted
    in one `debug` line, and the rest go on
    (`keys_and_buttons_queued_during_a_redirects_login_are_dropped_and_the_rest_go_on`).
    The loop's capturing logger holds the connect
    line with its mode at `info` (`clipboard: both ways, control characters: keep`), and
    the mid-session change's (`clipboard control characters: strip-bidi`); and it finds
    no `marker_forms` entry in any record. `captured_log`'s level goes from `Warn` to
    `Trace` for that (`session_loop.rs:604-611`), which leaves the assertions on
    warnings and errors (`:650-661`) as they are.
  - `options_browser.rs`: the three keys required; a bad `clipboard` names `clipboard`;
    `clipboardControls` missing, `'KEEP'`, `'strip_bidi'`, `true` and `null` each name
    `clipboardControls`, and each of the three spellings is read.
  - `wasm_page_events.rs`: `outgoing`'s one-case-per-variant tests gain `Clipboard`.
  - The channel's report (wave 5): `wasm_page_events.rs` pins its fields,
    `deliver_browser.rs` the object the page gets, and `session_loop.rs` that a login
    given `CLIPRDR_CHANNEL` reports `open: true` and a redirected login given the I/O
    channel's id `open: false`, each straight after its `connected` and before an offer
    the page queued during that login; the tests whose sessions asked for the
    clipboard list the report where it comes.
  - `wasm_page_input.rs`: its replay `send` matches `*event` with one arm per
    `InputEvent` (`:66-84`), and gains the three new variants, taking the text by `ref`.
  - `desk.rs`'s native test builds a `LoginRequest` field by field (`:735`) and gains
    `clipboard: None` and `clipboard_controls: ClipboardControls::Strip`.

### The page

The pure parts go in `input.mjs` and `store.mjs`, tested by `make test_js`; the DOM
wiring in `index.html` is held by guards and by the fake-DOM runs in `input.test.mjs`.
"On a Mac" below is the page's one platform test, `isMac`, which is
`macPlatform(navigator.platform)` once item 6 is merged.

#### From this computer to the remote: the paste event

- The paste event is the one route that works in every browser without a prompt: the ED
  fires `paste` "regardless" in a non-editable context and does not gate `clipboardData`
  on a permission, and spike B measured it on the canvas in Chrome and Safari, with no
  `beforepaste` listener, fullscreen and in the companion.
- The chord is Cmd+V on a Mac and Ctrl+V elsewhere, Shift allowed. With sharing on and
  the direction letting text go to the remote, its keydown is **not cancelled**, since a
  cancelled one fires no paste (spike B), and its keys are held back from the server
  (`pasteHold` in `input.mjs`):
  - On the `paste` event, the page reads `clipboardData.getData('text/plain')` inside
    the handler (the ED makes the data unavailable after it) and cancels the event.
    Then the size: a text whose `2 × (length + 1)` is past `max_clipboard_text_bytes()`
    is refused without calling into the wasm, since wasm-bindgen copies a string
    argument into linear memory, which never shrinks, and a huge one could fail the
    allocation and take the session with it; one within that bound is measured with
    `clipboard_text_bytes`. The bound is a lower one on core's size, not a second rule:
    only a text holding U+0000 early can pass core and fail it, and it is refused as too
    large. A text within the cap goes to `share_clipboard_text(text)`, and then the held
    keys go.
  - Past the cap, it sends neither the offer nor V (the user asked for this computer's
    text, and the remote's would be a surprise), and V's keyup sends nothing; the status
    line reads `pasteRefusedText`'s `clipboard: <size> is over the 1.0 MiB limit; not
    pasted`, sizes in `formatBytes`'s units. **Only V is kept back.** Off a Mac that is
    the whole of the chord that is still held, since a physical Control went at its own
    keydown. On a Mac the rest of what the gate handed on for the chord goes: the
    releases of what went out under Command before it (after Cmd+A, Command and A), and
    the ControlLeft the gate pressed, which stands for the Command still held and is let
    go when Command comes up. Kept back too, those would stay held on the server until a
    blur, every key typed meanwhile going as Super and the key, and the gate, which took
    its Control to be on the server, would send a C, X or V pressed next under the same
    Command bare, a letter typed where the user asked for a copy or a paste. A second
    paste chord waiting behind a refused one is refused with it, since it asked for the
    same text; other keys waiting behind it go.
  - **No paste within 250 ms** of the keydown (spike B's worst was 33 ms): the held keys
    go with no offer, and the remote pastes its own clipboard. 250 ms is an injected
    timer, as `debounce`'s is.
  - **The window blurs first**: the held chord is dropped and nothing is sent, before the
    blur's own release runs, so the release finds nothing of it held. Sending Ctrl and V
    after the focus left would paste the remote clipboard into whatever has the remote
    focus, unseen, or leave the keys held on the server after the release had run.
    Nothing includes the releases the gate put first in a Mac chord: the keys they
    release are still in the record, and the blur's own release lets them go. So the
    page runs, at a blur and when item 6 takes the tab's view away, the hold's `drop`,
    then the gate's `drop`, then the record's release, in that order (a test runs the
    three together over Cmd+A, Shift and a held Cmd+V).
  - Key events that come while the chord is held queue behind it; pointer events do
    not, so a click in the few milliseconds before `paste` could overtake it.
  - An auto-repeat of the chord is cancelled and not sent: one paste per press.
- With the direction to this computer only, the chord is cancelled and sent as it always
  was (translated on a Mac), and the page never reads the local clipboard: Cmd+V then
  pastes the remote's own clipboard, which the setting's hint says (below).
- **Not over the person's newer copy on the remote desktop** (since the release review
  of 2026-11-06, R2-08 in `docs/audit/2026-11-06-release-review/`). While that copy
  never came here, the chord goes as plain keys with nothing read or offered: its
  keydown is cancelled, so no paste event reads this computer's clipboard, the keys go
  as above (translated on a Mac), the remote desktop pastes its own copy, and Logs says
  why. `remoteAhead` in `input.mjs` follows it: files core fetched, which no browser
  puts on this computer's clipboard; a copy core did not bring here (`not-copied`: more
  files than a copy may hold, a text or an image over the cap, nothing in a format this
  client reads, or a fetch that failed); a list core reports as following the person's
  key or button (its `remote-copy` event's `intent`), whatever the direction, so a copy
  made with the mouse under Only to the remote desktop, of which core fetches nothing,
  counts (Q1-21); or a list within `REMOTE_WRITE_TIMEOUT_MS` (5 s) of the copy chord,
  its fetch still in flight. Core fetches only after the person's own key or button
  (decision 8), so each of these is the person's copy, and GNOME Remote Desktop's list at connect, which
  nothing follows, is none: the first paste of a session sends this computer's clipboard
  as before. A text or image that came here ends it only once it is written here, and
  only if no newer copy of the person's followed it; one only held for a gesture, which
  the paste chord is not, does not (Q1-22). An offer of ours that went ends it, as do a
  copy in the page's own fields or Logs, a redirect and the session's end, and the page
  losing the focus, after which this computer's clipboard may be newer. In automatic
  mode losing the focus forgets only the copy chord, since Chrome reports a copy made
  elsewhere by `clipboardchange` once the page has the focus again; there a change that
  is not the page's own write (its mark, where the window's `ClipboardItem` takes one)
  counts as a copy on this computer, whether or not anything of it is offered, and where
  the page reads the text alone an offer of it that went ends it as any offer does
  (Q2-01). Offered, this computer's older clipboard, a password copied to sign in
  perhaps, replaced the remote copy and was pasted in its place, and that copy was gone
  from both clipboards.
- **The order on the wire** is the offer, then Ctrl, then V, on the one input queue.
  GNOME Remote Desktop fetches the offer as the list arrives, and in 40 tries in spike A the paste that
  followed at once always pasted the new text (and in 11 more with the keys held for
  GNOME Remote Desktop's answer). The page does not wait for GNOME Remote Desktop's answer.
- **Ctrl+V on a Mac** is not a local paste (AppKit's `pageDown:`), so it still goes to
  the remote as it is and pastes the remote's own clipboard. The setting's hint says so
  while text goes to the remote: Cmd+V pastes this computer's clipboard, Ctrl+V the
  remote's.
- **Terminals** want Ctrl+Shift+V. Whether Cmd+Shift+V fires a paste event on macOS is
  not measured (Chrome's Edit menu puts "Paste and Match Style" on Cmd+Opt+Shift+V, not
  on Cmd+Shift+V); if it does not, the chord goes after the 250 ms deadline with no
  offer, and the fallback is Cmd+V (the offer lands in the remote clipboard) and then the
  terminal's own paste. A desk check.

#### Keys on a Mac: the Command gate

Decision 2 needs the page to know the letter before it sends Command, so Command must be
held back. `metaGate` in `input.mjs` already does that for Use all screens (item 5). With
sharing on, on a Mac, **one monitor and A go through it too**, and it gains a
`ctrlChords` option. The 2026-09-27 settlement that "a bare Command is held back in C
only" held for sessions without sharing until decision 12 was amended on 2026-10-02:
since then they go through the gate as well, without `ctrlChords`.

With `ctrlChords`, tested first, each rule a case:

- A press of Shift, Alt or Control while Command is held back goes through and leaves
  Command held (without `ctrlChords` any press flushes it, as now).
- A press of KeyC, KeyX or KeyV while Command is down goes out as ControlLeft, then the
  letter: Cmd+V is Ctrl+V, Cmd+Shift+V is Shift, Ctrl, V. If Command had already gone
  out (after Cmd+A, say), the gate first releases the keys pressed under it, for which
  macOS sends no keyup, then Command, and only then presses Control.
- macOS sends no keyup for the letter while Command is held. A second press of any of
  the three under the same Command, the same letter or another, lets the one down go
  first and then presses the new one. When Command comes up, the translated letters are
  released, then ControlLeft, and Command sends nothing.
- **On the wire the letter goes whole at its press** (since the release review of
  2026-11-06, R2-02 in `docs/audit/2026-11-06-release-review/`): one `key_tap`, its
  press and release in one Input PDU, whatever Typing says, as every key other than a
  modifier pressed under Command goes (`keyTapGate`, told so by the keydown's
  `metaKey`). The releases the gate makes of it above then send nothing, so Command's
  release lets only ControlLeft go. Held until Command came up, the letter was repeated
  by the remote desktop, which repeats a key it holds after 500 ms and then every 30 ms
  (`docs/design/2026-11-04-typing-modes.md`): one Cmd+V with Command kept down a second
  pasted about 15 times. ControlLeft stays held until Command comes up, as before.
- **A key's own `metaKey` overrules what the gate heard**, passed as `meta` with every
  key (`meta: e.metaKey`; wave 1 built both rules beyond this text's first draft).
  `meta: false` on a key while the gate holds a Command means that Command's release
  was lost: what it sent is let go and the key is taken as it is, since a stale Command
  would turn every later C into Ctrl+C, an interrupt in a terminal. `meta: true` on C,
  X or V with no Command heard makes it a chord still: after a Cmd+Tab back the Command
  press reached a window without the focus and the record dropped it (spike 2), and the
  Cmd+V that follows is a paste.
- Any other key's press while Command is down first releases what a translated chord
  still holds (its letters, then the ControlLeft), then sends Command (as Super, or as
  Alt with Swap Alt/Meta), then the key.
- A bare Command tap is still a Super tap; a press before a pointerdown or a wheel still
  flushes Command first, so GNOME's Super-drag works (the one-window `mousedown` and
  `wheel` handlers call the gate's `flush` as C's `pointerdown` does); a blur still drops
  a held Command and sends nothing.
- **Swap Alt/Meta.** The gate works on the physical `MetaLeft`/`MetaRight`, so the three
  chords come from the Command key whatever it is mapped to, and the modifier they give
  up is the one Command stands for: with the swap off, Super+C/X/V are out of reach and
  Alt+C is Option+C; with it on, Alt+C/X/V are out of reach and Super+C is Option+C.
  Physical Ctrl chords are untouched either way.
- The ControlLeft the gate presses is an ordinary held key: in one window it is in
  `heldKeys`, in C in `inputRecord` under the view that pressed it, so every release rule
  (blur, hidden, fullscreen exit, `pagehide`, and item 6's view taken away) lets it go.
- **The Command-up release rule runs on what the gate hands on**, never on the raw
  keyup. macOS sends no keyup for a key pressed under Command, so the page releases a
  view's keys, less the modifiers, when Command comes up. The gate swallows a Command
  keyup that stood for Control, and sends a Command release of its own inside a chord
  after Cmd+A; the rule has to run on that release and not on the physical one.
  `inputRecord.key` does it so in C already; the one-window keyup handler, which runs
  `releaseHeld` on the raw `MetaLeft`/`MetaRight` keyup today, moves behind the gate
  the same way, or it would release a chord's letter the gate releases again.
- `pasteHold` sits after the gate: it holds what the gate hands on for a translated
  Cmd+V, the releases of what went out under Command, the ControlLeft and the V, and a
  refusal keeps back V alone ("From this computer to the remote").
- **Where the page uses it** (wave 4): `metaGate({ ctrlChords: isMac && sharing })`,
  `sharing` being that the session's Connect asked for the channel, for one monitor and
  A, which have no gate today, and for C, whose `commandGate` is `metaGate()` now; every
  key handed to it with `meta: e.metaKey`. This text said "that the session has the
  channel", which is what Connect asked for until the login's report says otherwise
  (wave 5, "What the page shows"). The gate is built at Connect, before any login, and
  the page's keys and writes (the paste chord's hold, the copy chord's promise, the
  one-window gate) keep following what Connect asked for, `sessionClipboard.asked`:
  rebuilt at a report, a gate holding a Command across a redirect would lose it. So in
  a session whose login got no channel, Cmd+V still offers the local text, and its
  offer's `no-channel` outcome says so in the status line, and Cmd+C still starts a
  promise that no remote text resolves, which writes nothing.

#### From the remote to this computer: writes

`remoteWrites` in `input.mjs`, a pure state machine with an injected clock, decides; the
page makes the calls in the window of the view concerned (`view.win.navigator.clipboard`,
`new view.win.ClipboardItem`, `new view.win.Blob`), since activation belongs to one
window and does not cross between opener and popup (HTML, user activation). Every text
these rules write is the one core delivered, already cleaned under the connection's
control-character mode; the page has no filter of its own and never sees the text
before core's.

- **The copy chord** (Cmd+C or Cmd+X on a Mac, Ctrl+C, Ctrl+X or Ctrl+Shift+C elsewhere),
  with the direction letting text come here: in its keydown, before anything else, the
  page calls `write([new ClipboardItem({ 'text/plain': promise })])`. WebKit and Chromium
  check activation when `write()` is called, not when the promise settles (WebKit's
  `Clipboard::write`; Chromium's sanitized-write path needs the frame's activation at the
  call, `permission_utils.cc`), and spike B measured a promise resolved 0.1 to 6 s later
  written in both browsers.
  - The next `RemoteText` resolves the promise with a `text/plain` Blob.
  - `NotCopied`, or 5 s with nothing (inside the measured 6 s), rejects it, and the
    local clipboard must stay as it was: Ctrl+C in a remote terminal is an interrupt, not
    a copy. That a rejected promise writes nothing is a desk check.
  - A newer copy chord supersedes the older promise.
- **A remote text with no promise waiting** (a copy made with the mouse, from a menu, or
  with a key that is not the copy chord, such as a terminal's Ctrl+Shift+C on a Mac).
  Core fetched it only because the user sent a key or button event within the last 2 s
  (copy intent), so the window it came from normally still has that event's activation:
  - written at once with `writeText` if the focused view's window has transient
    activation (`navigator.userActivation.isActive`; Chrome, Firefox 120, Safari 16.4).
    A click activates for 5 s in all three engines (Chromium's `kActivationLifespan`,
    WebKit's `LocalDOMWindow.cpp:201`, Firefox's pref), and GNOME Remote Desktop's list and data come
    within ~20 to 100 ms of the copy (spike A), so a menu copy is written at once;
  - otherwise held, and written by the next key or click in a view, but not by the paste
    chord, whose keydown reads the local clipboard, nor by the copy chord, which starts
    its own write and drops the held text, since the chord asks for a newer copy that
    the held one, written later, could overwrite, nor by a key that activates no window,
    Esc (HTML 6.4.2) or a modifier on its own (Chromium's `KeyboardEventManager`): spent
    on activation left from a click, the Command keydown that starts a Cmd+V would write
    the held text just before the paste read the local clipboard (wave 4). Which keys
    those are is one pure helper, `keyActivates` in `input.mjs` since wave 5, where wave
    4 kept the list in `index.html`;
  - dropped when a newer remote event comes, when the direction stops text coming here,
    when the session ends, and when the page loses the focus before a gesture came (the
    user is in another application, which may have copied since: writing then could
    replace what they copied);
  - dropped too when an offer of ours is sent, the `onClipboard` offer whose outcome is
    `sent` (`remoteWrites`' `offered()`, wave 5). Core treats a sent offer as the remote
    clipboard moving on (the echo rule, "The handler"), so the held text is older than
    what the remote holds. Wave 4 kept it, and after a Cmd+V the next key wrote it,
    putting an older remote copy over the local text the user had just pasted from. A
    copy chord's promise waiting is left: a remote text that resolves it after the
    offer is newer than the offer. An offer with any other outcome (`already-there`,
    `empty`, `not-ready`, `too-large`, `not-shared`, `no-channel`, `unknown`) leaves the
    remote clipboard where it was, so the held text is still its latest copy and stays
    held: dropping it would lose that copy;
  - dropped at once if it arrives while no session window has focus.
- **Never without activation outside automatic mode.** Besides the spec (the ED denies
  `clipboard-write` without a gesture "always"), in Chrome a write without activation is
  a permission request (spike B's 6 s write blurred the page), and in Use all screens a
  prompt ends fullscreen in both windows. So the fallback write checks
  `userActivation.isActive` at the call, and the guards below hold it to that.
- A write that fails says so: `clipboard: the browser did not take the copied text (copy
  it again with a key or a click in the session)`. Only a call the page made can fail
  (the 2026-09-30 review, page-3; wave 4 said it for calls never made): a browser
  without `ClipboardItem` (Firefox 120 to 126) starts no promise at the copy chord,
  which says nothing and leaves the remote text to the activation route, where
  `writeText` writes it under the key's activation; and one without
  `navigator.userActivation` (Firefox before 120, Safari before 16.4), which cannot say
  whether a window is active, holds a remote text as above and makes the write at the
  next key or click, whose activation it is, and the browser answers. A write the page
  could not make at all, with no `navigator.clipboard` or its window gone, is a text
  dropped, not a failure (`remoteWrites`' `unmade`).

#### Chrome's automatic mode

- **Offered** where all of these hold, checked without prompting (`clipboardAutoUnavailable`
  in `store.mjs`, pure, like `allScreensUnavailable`): `'onclipboardchange' in
  navigator.clipboard` (Chrome 144 and later on desktop), `navigator.permissions.query({
  name: 'clipboard-read' })` does not throw (it throws in Safari, measured, and in
  Firefox), `window.top === window`, and the permission is not `denied`. Otherwise the
  option is off and says why in its own text: `(not in this browser)`, `(not inside a
  frame)`, `(blocked in this site's settings)` with `RESET_ADVICE`. The option's text,
  its hint and whether it is off are `clipboardAutoOption(unavailable)`'s, in `store.mjs`
  and tested there with its words, since wave 5; wave 4 composed them in `index.html`,
  where only a fake-DOM run read them.
- **Connect** decides by `clipboardConnect({ clipboard, option, unavailable, state, asked,
  fullscreen, mac, direction, needsGesture, touch })`, pure (`touch`, since 2026-12-07:
  on a touch screen the keys send nothing made here, and each key-driven outcome that
  shares toward the remote desktop says so in its status, the option off included;
  `docs/design/2026-10-19-reconnect.md`, What the phone's own numbers said),
  in `input.mjs`, and it runs first in `doConnect`, before anything else Connect does, in
  every mode (one window, A and C):
  - the option off or unavailable: key-driven, the reason in the status line when it is
    unavailable;
  - `granted`: the session runs in automatic mode;
  - `denied`: key-driven, and the status says so;
  - `prompt`, not yet asked for this connection on this page load, and no window
    fullscreen: **ask**. Connect calls `navigator.clipboard.readText()` in its own click,
    which is what makes Chrome ask, from one named function (`askClipboardPermission`, the
    one clipboard read outside a paste event and automatic mode's own, held there by the
    guards below), and records that it asked. What it does then is the decision's `wait`:
    - an ordinary window (`needsGesture` false) opens nothing that needs a user gesture,
      so Connect **waits** for the prompt to settle and continues the same Connect:
      `askClipboardPermission` awaits `readText` and re-reads the permission through
      `refreshClipboardPermission` (a one-shot `permissions.query`, since the change event
      the persistent query listens for is not ordered against `readText`'s settle), and
      `doConnect` decides again on the fresh state -- automatic mode if it was allowed, the
      keys if it was dismissed or blocked. No second Connect; the status while it waits
      reads `clipboard: allow clipboard access in the browser's prompt to continue`.
    - Use all screens (`needsGesture` true, since it `window.open`s the second window)
      **stops** instead and connects nothing: the Allow is an interaction with the
      browser's own UI, not the page, so it hands the page no gesture for `window.open`,
      and a prompt once any window is fullscreen ends fullscreen in every window of the
      opener chain (`permission_request_manager.cc`; CLAUDE.md's never-call list). The
      status reads `clipboard: allow clipboard access in the browser's prompt, then press
      Connect to open your screens`, and the next Connect opens the session. Chrome keeps
      the grant for the origin;
  - `prompt` after one attempt on this page load that did not end `granted` (dismissed,
    ignored, or still open): key-driven, and the status says `clipboard: automatic mode
    was not allowed, so Cmd+V and Cmd+C share it this session` (Ctrl off a Mac). A
    reload asks again; the page never asks twice in one load, so a dismissed prompt
    cannot stop every Connect;
  - `prompt` with a window already fullscreen (the one-window tab made fullscreen before
    a reconnect): key-driven, and the status says to leave full screen to be asked.
- **Two permissions at one Connect.** With Use all screens chosen and both the clipboard
  and window management still at `prompt`, the clipboard's is asked first, on a Connect
  of its own, and window management's on the next, as item 5's first Connect asks it and
  stops; the one after that connects. Never both in one click: in item 6's window mode
  `window.open` runs on Connect's own click and consumes its activation (CLAUDE.md, "Use
  all screens"), and a clipboard prompt still open when the companion goes fullscreen
  would end its fullscreen.
- **During the session**, while a session window has focus:
  - Local to remote: on `clipboardchange` in either window (the event fires only in the
    focused document), the page reads `readText()` from that window, checks the
    JavaScript bound above, and offers the text. It fires for another application's copy
    when the page is focused again, and for the page's own writes (spike B), which core
    answers `AlreadyThere`. Only in a login that got the channel (`sessionClipboard.channel`,
    "What the page shows"), unlike the keys, which follow what Connect asked for: this
    read is the page's own and not the user's paste, and in a login that got none it
    read the user's clipboard for nothing, each offer refused as `no-channel` and said
    again (wave 5; wave 4 read on what Connect asked for).
  - Remote to local: a `RemoteText` with no copy-chord promise waiting is written at once
    with `writeText`, with no gesture (measured to work while focused).
  - The key-driven route still runs underneath: Cmd+V offers the pasted text (again, if
    the change was offered already), and the copy chord still starts its promise.
- **A grant reset mid-session ends it** (wave 5). The mode is decided at Connect, and the
  user can reset the grant to Ask, or block it, in the site's settings mid-session, the
  PermissionStatus's `change` event saying so; a write with no gesture is then, in
  Chrome, a request for the read-write permission (`permission_utils.cc`), and in Use all
  screens a prompt ends fullscreen. From the first `change` that does not read `granted`
  the session runs the keys: `remoteWrites`' mode is changeable (`automatic(false)`), so
  a remote text is held for a key or a click that activates a window, as the key-driven
  route holds one, the reads stop, the marker and the overlay's mode read the keys, and
  the status line says so once (`clipboardAutoEndedText`: `clipboard: automatic mode is
  no longer allowed, so Cmd+V and Cmd+C share it this session`), but only in a login
  that got the channel: in one that got none the keys share nothing either, so the line
  would claim a clipboard the session does not have, and the marker already reads `no
  clipboard` ("What the page shows"). A reset in such a login, or during a redirect's
  handover, before the login under way has said, is said instead by the first login
  after it that reports the channel, where the keys start sharing, and only there
  (`autoEndUnsaid`); the review follow-up that added the condition said it nowhere in
  that case. The session stays on the keys whatever the grant does next; a reconnect
  decides again. Wave 4 fixed the mode at `remoteWrites`' build, and its one write
  helper, which reads the grant at the call, then refused every remote text as a write
  the browser did not take.
- **What it claims.** Gesture-free reads and writes are Chrome's behaviour, not the
  spec's: the ED's read check needs a Paste element the browser or the OS supplies, and
  its own "Remote Clipboard Synchronization" use case is not granted by its normative
  text. The option reads "Automatic (Chrome)", its hint "while this page has focus, as
  Chrome allows" (`CLIPBOARD_AUTO_HINT`, `store.mjs`), and nothing in the page says the
  clipboard is synced beyond that.
  Remote copies come only with copy intent, as everywhere: a remote program's own change
  is not written here.
- A local copy made while the page is away is offered when the page is focused again,
  which is when Chrome fires `clipboardchange`; a remote text arriving while it is away is
  dropped, not written on return.

#### Use all screens (C), in both of `allScreensTab`'s modes

- **The session stays in the tab**; text crosses through the tab's controller from either
  view, as input does.
- Paste listeners go on both documents; `viewKey` leaves the paste chord's keydown to the
  browser, beside its Cmd+W exception, and every other key it takes stays cancelled.
- Both views' keys go through the one `commandGate` and the one `inputRecord`, the
  translated ControlLeft included, tagged with its view.
- Writes and reads go through the window of the view concerned: a copy chord in the
  companion writes through `popup.navigator.clipboard` with the companion's activation;
  automatic mode reads from whichever window's `clipboardchange` fired. Chrome rejects a
  call from a window whose document lacks focus (`clipboard_promise.cc`, measured).
- **The never-call list grows:** a clipboard `read` or `readText` unless the permission
  already reads `granted` (it would prompt), and a `write` or `writeText` without the
  window's transient activation outside automatic mode (Chrome would ask for the
  read-write permission). The permission itself is asked only at Connect, on a Connect
  of its own, before the windows phase. The static guard reads the page for these, and
  `installGuards` wraps both windows' `navigator.clipboard` methods to log at `error` and
  reject rather than call through when the conditions do not hold.
- **Item 5's mode (both windows fullscreen)**: as above; spike B measured paste in a
  fullscreen box and in the companion.
- **Item 6's window mode (the tab an ordinary window, the companion fullscreen)**: Cmd+C,
  Cmd+X and Cmd+V are Edit-menu key equivalents, not commands Chrome reserves from a
  page in an ordinary window (`IsReservedCommandOrKey` reserves closing, new tabs and
  windows, restoring, selecting and cycling tabs, and quitting; item 6, "Keys"), and in
  spike B's ordinary-window runs Cmd+V's keydown reached the page and its paste fired. A
  prompt from the tab ends the companion's fullscreen as one from the companion would
  (item 6: `ForSecurityDropFullscreen` takes out every window with the caller in its
  opener chain), so the never-call list binds both windows in both modes. The tab's
  view taken away or hidden (item 6) releases its held keys, the translated Control
  among them, and drops a `pasteHold` it had, as a blur does.
- Not measured, desk checks: a promise write from the companion; a promise write pending
  while Cmd+V pastes; automatic mode's `clipboardchange` and `readText` in the companion
  after the permission is granted.

#### Safari, Firefox, Edge, and platforms other than macOS

- **Safari:** key-driven only. Paste, promise writes and activation writes measured.
  The page never calls `readText` in Safari, so its Paste callout never shows.
- **Firefox:** key-driven only, and nothing is measured: Firefox is not installed at the
  desk and testhost has no desktop. By its record it fires `paste` in a non-editable
  document (bug 846674), and has `ClipboardItem` from 127 and `userActivation` from 120.
- **Edge:** Chromium, and it passes the same feature checks; nothing about it is
  measured, and being Chromium does not make it Chrome.
- **Windows and Linux browsers:** Ctrl+V is both the local paste and the remote chord,
  so nothing is translated and the Command gate stays off; the paste route and the copy
  chord work as above. Ctrl+Shift+V's paste event is a desk check (headless on testhost).

#### What the page shows

- **The setting** (card Options and the dialog): "Share clipboard" (a switch), "Direction"
  (both ways, to the remote only, to this computer only), "Automatic (Chrome)" (a switch,
  off with its reason where unavailable). The Direction select's options are
  `CLIPBOARD_DIRECTION_OPTIONS` (`store.mjs`), one list for the card, the dialog and the
  session options menu, "Both ways", "To the remote only" and "To this computer only",
  made from the words the overlay's direction row uses, so the two cannot differ. The
  hint under the switch is `clipboardSwitchHint(isMac, direction)`, `direction` the
  Direction beside it, and follows it as it changes (`showCardClipboard`,
  `showDraftClipboard`, the bar's Direction moving the card's). While text goes to the
  remote it is, on a Mac, "offered text goes to the remote as soon as it is shared;
  Cmd+V pastes this computer's clipboard, Ctrl+V the remote's", and elsewhere the first
  clause alone, since off a Mac Ctrl+V is both the local paste and the remote chord, with
  nothing to tell apart. With text coming to this computer only nothing is offered and
  Cmd+V is sent as Ctrl+V, pasting the remote's clipboard, so it names the chords that
  do something then: "Cmd+C and Cmd+X bring the remote's copied text here; Cmd+V pastes
  the remote's clipboard", with Ctrl off a Mac. This text had one fixed hint, which
  said the opposite of what Cmd+V does under that direction (the 2026-09-30 review,
  page-4).
- **Control characters** (decision 9), a select right under Direction: on the card
  (`clipboardControls`), in the saved-connections dialog (`connClipboardControls`) and
  in the session options menu (`barClipboardControls`). Its label is "Control
  characters" with the plain note "in text from the remote", as Display's label carries
  "saved with the connection".
  - **The options carry their meaning in their own text**, because an open select is a
    native menu on macOS, which shows no title and no hint (the reason
    `twoMonitorsOption` gives): "Remove control characters" (`strip`, first and the
    default), "Remove them and direction overrides" (`strip-bidi`), "Keep exactly (a
    terminal may act on them)" (`keep`).
  - **The hint under it says what the choice costs**, from `clipboardControlsHint(value)`,
    pure, in `store.mjs`:
    - `strip`: "escape sequences cannot reach a terminal here; tabs, line breaks and
      right-to-left text stay";
    - `strip-bidi`: "also removes the overrides that can make text display in another
      order than it runs; some right-to-left text changes";
    - `keep`: "text arrives as the remote had it: pasted into a terminal here, an escape
      sequence can run commands. Only for a server you trust as much as this computer".
  - **Shown only while it can act**: the switch on and the direction `both` or
    `to-local`, by `clipboardControlsShown({ clipboard, clipboardDirection })`, pure, in
    `store.mjs`. Otherwise it is `hidden` (no space, no tab stop), not disabled: off, or
    to the remote only, there is nothing for it to act on. Hidden keeps its value, so
    turning the switch off and on, or the direction away and back, shows the mode the
    user chose. On the card and in the dialog the rule reads the form's own switch and
    direction as they are changed, both as a stored entry reads them: the switch shown
    only for an explicit `true`, the direction repaired to `both`.
  - **In the session options menu** the same rule reads the session: shown when the
    session has the channel and its direction, as it now is, lets text come here; a
    direction changed to "to the remote only" mid-session hides it. It changes the mode
    mid-session (`set_clipboard_controls`) and, as the direction does, moves the card's
    control and is not saved into the entry until the user saves it. In a session
    without the channel it is hidden: the Direction row already says `(needs a
    reconnect)`, and the mode has no direction to sit beside.
- **The session bar:** a marker beside the audio one, `clipboard ⇄`, `clipboard →`,
  `clipboard ←`, `clipboard auto`, or `no clipboard`, titled "the clipboard channel is
  named at login, so it is turned on before connecting" (`clipboardMarkerText`). With
  `keep` in force and text coming here the marker adds `, controls kept`, so the one
  mode that hands escape sequences on is visible for the whole session, not only on a
  card nobody opens mid-session. The session options menu gets the Direction,
  changeable mid-session, from `clipboardDirectionControl(channel)`: in a session
  without the channel it is off, each option reading `(needs a reconnect)` in its own
  text, for the reason `twoMonitorsOption` gives, with the marker's title as its title;
  and Control characters as above.
- **What the session has, never what it asked for** (wave 5; CLAUDE.md, "Never claim
  more than the spec grants"). Wave 4 fed the marker, the Direction and the overlay
  what Connect asked for, so a session whose login got no channel ("Login", asking is
  not having) read `clipboard ⇄` and offered a Direction that changed nothing, and the
  refusal showed only as a `no-channel` offer. The page now keeps, per login, what the
  wasm's `{ kind: 'channel', open }` says (`clipboardChannelReport`, `input.mjs`) as
  `sessionClipboard.channel`, beside `asked`, what Connect asked for: none from Connect
  until the first login's report, which comes before `connect()` resolves and so
  before the bar shows, and each redirected login's report replacing the one before,
  before any clipboard event of that login. A redirect forgets the last login's at its
  `onStatus('redirecting')`, since the login under way has not said and GNOME Remote Desktop's
  system-to-user handover lasts seconds; the first build of wave 5 kept it, so the bar
  read `clipboard ⇄` through the handover even for a login that then got none. The
  helpers take that state:
  - the marker, `clipboardMarkerText`, reads `channel`, so `no clipboard` for a login
    that got none or has not said, and its title is `clipboardMarkerTitle({ asked,
    channel })`: for a login that asked and got none `CLIPBOARD_REFUSED_TITLE`, "the
    server gave this session no clipboard channel it could use", since a reconnect is
    not what it needs; for one that asked and has not said `CLIPBOARD_PENDING_TITLE`,
    "the login under way has not said yet whether it got a clipboard channel"; and the
    one above otherwise;
  - the Direction, `clipboardDirectionControl({ asked, channel })` (`store.mjs`, which
    took the bare `channel` until wave 5): on with the channel; off with each option
    reading `(no channel from the server)` and the same title for a login that asked
    and got none, `(waiting for the login)` and the pending title for one that asked
    and has not said, and `(needs a reconnect)` with the marker's title otherwise;
  - Control characters shown only with the channel, as `clipboardControlsShown` reads
    `channel`;
  - the overlay's group, below, for every session that asked, its first row the
    channel's.
  - **Amended 2026-11-07** (T2-03, docs/audit/2026-11-06-release-review/): the marker's
    words and titles and the Direction's texts quoted here and in the session bar's
    paragraph above are those of waves 4 and 5. The wording review of 2026-10-19
    (`docs/design/2026-10-19-wording.md`), plainer clipboard words on 2026-10-22 and
    the bar's markers under one grammar the same day
    (`docs/design/2026-10-22-one-grammar-markers.md`) changed them, and the
    page says today: the marker's words, its `aria-label` (`clipboardMarkerText`), are
    `Clipboard ⇄`, `Clipboard →`, `Clipboard ←` or `No clipboard`: automatic mode is not
    named, and kept control characters are said by its icon and its explanation. That is
    `clipboardMarkerTitle`'s, on the bar's tooltip card and, without the channel, in its
    box in place of the choices: with the channel, the state and what a click does; for
    a login that did not ask `CLIPBOARD_MARKER_TITLE`, "No clipboard on this connection.
    Turn on Share clipboard in its settings and reconnect."; for one that asked and got
    none `CLIPBOARD_REFUSED_TITLE`, "The server offers no clipboard for this session.";
    for one that asked and has not said `CLIPBOARD_PENDING_TITLE`, "Waiting for sign-in
    to finish." The Direction's choices, without the channel, end in `(reconnect to
    share)`, `(not offered by the server)` or `(waiting for sign-in)`, with the same
    three titles (`clipboardDirectionControl`).
- **The status line** names outcomes, never contents, and its sizes are `formatBytes`'s,
  the page's one spelling of a byte count, so the cap reads `1.0 MiB`:
  `clipboardEventText(event, max)` (`input.mjs`) gives the line for each `onClipboard`
  outcome, `clipboard: the clipboard is not ready yet`, `clipboard: <size> is over the
  1.0 MiB limit; not shared`, `clipboard: the remote desktop offers no clipboard for this
  session`, `clipboard: the remote copied 3.2 MiB, over the 1.0 MiB limit; not copied
  here`, `clipboard: the remote copied no text; not copied here` and `clipboard: the
  remote copy could not be read; not copied here`, and nothing for what went as it should
  or what it does not know; `pasteRefusedText` gives the refused paste's; then the write
  failure above and the automatic mode's Connect lines.
  - **Amended 2026-11-06** (R4-09, docs/audit/2026-11-06-release-review/): the bar's
    status line and the session's activity show each of these lines through `barWords`
    (`input.mjs`), as the wording rules (`docs/design/2026-10-19-wording.md`) have the
    bar speak: without the `clipboard: ` prefix, with a capital, and each clause a
    semicolon chained a sentence of its own, so `The clipboard is not ready yet`, `The
    remote desktop offers no clipboard for this session` and `The remote copied no text.
    Not copied here.` The texts above stay the lines' own, which the card's box words in
    its way (`cardBox`) and the tests hold. Until that day the not-ready and no-channel
    lines were `clipboard: not ready yet` and `clipboard: this session has no clipboard
    channel`, and the bar showed every line as written.
  - **Amended 2026-11-16** (SC-10, docs/audit/2026-11-16-server-compatibility.md): the
    not-ready line is `clipboard: the remote desktop has not started its clipboard yet`,
    on the bar `The remote desktop has not started its clipboard yet`. xrdp starts its
    clipboard only once a person has signed in at its own window, so a paste there meets
    this line, and `the clipboard is not ready yet` named nobody's clipboard. The same day
    the bar came to show it before a paste meets it
    (`docs/design/2026-11-16-what-a-server-has-started.md`, 3): from a login's channel
    report until the wasm's `{ kind: 'started' }`, the server's first Monitor Ready, the
    button is named `Clipboard not started`, not marked as flowing, its state line `Not
    started by the remote desktop yet` and Statistics' Channel `open, not started by the
    remote desktop`.
  - **Each line reports one outcome, and nothing clears it**, so in Use all screens it
    gives way to the bar's standing lines (item 6, "Hidden windows"): the page writes
    every clipboard line through one helper (`sayClipboard`) that records it, as the
    standing line is recorded, so that `showStanding` puts a standing line back over
    it, at the latest `CLIPBOARD_LINE_MS` (5 s) after the last clipboard line. Wave 4
    wrote them straight into the bar, where one written before the companion was
    hidden kept the way back off it for the rest of the session, and the scaled
    monitor's line with it (the 2026-09-30 review, page-1). A line is said while a
    hidden companion's way back holds the bar too, since the user acted and the bar is
    where what came of it shows, and the way back comes back after it: wave 6 first
    wrote none there, and in the window mode, where the companion can stay hidden for
    as long as the user works in the tab (item 6's check 1), a Cmd+V over the cap
    then did nothing and said nothing (the review of wave 4's page track). The timer is the tab's,
    since the bar is, and the way back shows only while the tab is not hidden. A line
    the standing line takes the place of is not said again: the overlay still counts
    the outcome, and the bar's marker still says which mode the session runs.
  - **A resize with nothing to say leaves it.** `settleResize`'s `''` clears the line a
    size request left (`resizing to …`), never a clipboard line, which is about
    something else. In a session with a layout, two monitors in the window or Use all
    screens, every resize served as asked has nothing to say, the login's own first
    among them, and it comes within a frame of the bar showing: wave 4 let it empty
    automatic mode's Connect note there, so the reason the session runs the keys was
    gone before it could be read (the 2026-09-30 review, page-2). A settle that has
    something to say (`the server gave 1 of 2 monitors`) still says it over a
    clipboard line.
- **The overlay** (`?debug=1`) gets a `clipboard` group: the channel (`open`, `none from
  the server` for a login that asked and got none, or `—` before the login's report;
  wave 5, where the group was shown only with the channel asked for and said nothing of
  it), mode, direction and
  control-character mode, offers sent, already there and refused, texts in and not
  copied, bytes each way, writes made, held, dropped and failed. Counts and sizes only.
  The counts are `clipboardTally`'s, kept from `onClipboard`'s events, and a delivered
  text, whose event carries no size, is sized by the wasm's `clipboard_text_bytes`,
  handed to it as `clipboardTally({ measure })`: the page has no size rule of its own,
  and one written in the page would run two bytes low for each line break core sends as
  CR-LF. A text the measure cannot size is counted with no bytes, since a count must
  never stop the text's write.

#### Tests and guards

Test-first, in `make test_js`:

- `metaGate`'s chord rules above, each a case, and every existing `metaGate` test
  unchanged without `ctrlChords`.
- `pasteHold`: a paste lets the held keys go after the offer; the 250 ms deadline lets
  them go with no offer; a blur drops the chord and sends nothing, and the keyups that
  follow send nothing; keys during the hold queue behind; a text past the JavaScript
  bound never reaches the wasm (a fake `clipboard_text_bytes` that throws when called);
  and, run behind `metaGate({ ctrlChords: true })` into the record as the page wires
  them, a refused Cmd+V keeps back V alone and leaves nothing held, and a blur's drop,
  the gate's and the record's release in that order leave nothing held either. The
  fakes measure with a model of `unicode_text_len` (lone LFs as CR-LF), not with the
  bound, so a test tells the two apart.
- `clipboardTally` counts a delivered text by the `measure` it is given, and with one
  that throws or answers no size counts it with no bytes; `clipboardEventText` gives
  each outcome's line and never a character of a marker; `clipboardDirectionControl`
  and `clipboardSwitchHint`, each case of theirs. Since wave 5,
  `clipboardDirectionControl`'s refused case, `clipboardMarkerTitle`,
  `clipboardChannelReport` with the other helpers reading a channel report as nothing,
  the overlay's channel row, and a run of a login given no channel (the marker, the
  Direction and the overlay say none, a redirect's report moves them both ways, and
  from each `redirecting` to its login's report they wait for it),
  and one of the keys in it following what Connect asked for: Cmd+V's keydown left to
  the browser, the paste offered ahead of Ctrl and V and its `no-channel` said, and
  Cmd+C's promise started in its keydown and rejected at its deadline, nothing written
  and no failure said; and automatic mode's `clipboardchange` reading nothing in such a
  login and reading again after a redirect whose login got the channel.
- `remoteWrites`: every rule above, with a fake clock.
- `clipboardConnect`: every row above, and asked-once per page load and per connection.
- `clipboardAutoUnavailable`, `clipboardMarkerText` (with `, controls kept` for `keep`
  and text coming here, and without it for `keep` with `to-remote`), and the overlay's
  group, which shows the control-character mode it is given and, given a state carrying
  a marker text, never shows it.
- `clipboardControlsShown` for the switch off and on against each of the three
  directions (shown for `both` and `to-local` with the switch on, and nowhere else);
  `clipboardControlsHint` for each value, and for an unknown one `strip`'s hint, as the
  stored value's repair reads it.
- The run in a fake DOM (`input.test.mjs`'s "Run" harness): one window on a Mac, Cmd+V
  leaves its keydown uncancelled, the paste event with a text gives
  `share_clipboard_text(text)`, `key_down(Ctrl)`, `key_tap(V)` in that order, and
  Command's keyup `key_up(Ctrl)` alone, V having gone whole (R2-02, "Keys on a Mac"),
  also with Command kept down 900 ms; Cmd+C calls `clipboard.write` inside its
  keydown, and a `RemoteText` resolves it; a remote text held for a gesture, then
  Cmd+V's offer `sent`, then a key and a click write nothing, and after an offer with
  any other outcome the next key writes it (wave 5). Use all screens
  with automatic mode and both
  permissions at `prompt`: the first Connect calls `readText` and opens nothing, the
  second asks for window management and opens nothing, the third opens the companion.
  The harness's fake `navigator.permissions.query` (`input.test.mjs:4274-4276`) answers
  `clipboard-read` for these runs as it answers `window-management` now. The
  control-character setting: an entry holding `clipboardControls: 'keep'` connects with
  `clipboardControls: 'keep'`, and one without the field with `'strip'`; the card's
  select is hidden with the switch off and with `to-remote`, and shown again with the
  value it had; in a session, choosing `strip-bidi` in the bar calls
  `set_clipboard_controls('strip-bidi')` and moves the card's select, and nothing is
  written to storage until Save.
- **Guards** reading the page, each checked to pass the page as it is before its wiring
  lands and to fail on a page seeded with the call it forbids:
  - `wiringGuard` grows: `connect()` is given `clipboard`, `clipboardControls` and
    `onClipboard` (the wasm track's entry), and in wave 4 `clipboardControls` read from
    the card's select, never a literal; the bar's select calls
    `set_clipboard_controls`; the three selects are shown through
    `clipboardControlsShown`; paste listeners on both documents; `viewKey`'s paste
    exception; `clipboardConnect` called first in `doConnect`.
  - A new `clipboardGuard`, which matches the clipboard's receivers, not a bare call
    (the window-management watcher's `const read = () => …` and `read()`,
    `index.html:2435-2444`, are no clipboard's): `clipboard.read(`,
    `clipboard.readText(`, `clipboard.write(` and `clipboard.writeText(` on
    `navigator.clipboard` and on every name the page binds a window to, as
    `allScreensGuard` does for window names. Reads appear only in
    `askClipboardPermission`, which is called only from `doConnect` before any call
    that opens or fullscreens a window, and in the automatic-mode functions, after a
    `granted` check; writes only in the copy-chord handler and the one write helper
    that checks `userActivation.isActive` or automatic mode; no `console.` call in any
    clipboard function; no clipboard function calls a storage writer
    (`localStorage.setItem`, `storePrefs`, `saveConnections`). It reads `input.mjs` and
    `store.mjs` as well, since the text passes through their helpers (`pasteHold`'s
    `paste`, `remoteWrites`' remote event, `clipboardTally`) and the page's runs import
    them as they are, so a line one of them logged reached the test runtime's own
    console, which no run reads (the 2026-09-30 review, privacy-3; it read only
    `index.html` until wave 6): the name `console` nowhere in either, since a call
    is reached as well through `globalThis.console`, a name bound to it or
    `console['debug']`, and no storage write in either but `store.mjs`'s `savePrefs`
    and `saveConnections`, which write what `serialisePrefs` and
    `serialiseConnections` build from their known keys. Every part of the guard
    reads a string's and a template's text as no call, and a template's `${…}` as
    the code it is.
  - `allScreensGuard` grows by the clipboard entries of the never-call list, and by
    `installGuards` wrapping both windows' clipboard methods.

## Settings and storage

- **Per connection**, beside `audio` and `density` in `remo.connections`, because
  whether to trust a server with the clipboard is a property of the server
  (`docs/design/2026-09-22-web-client-ui.md`'s rule, which wave 0 extends with this
  sentence). Four new fields, each repaired by `normaliseConnection` to a usable value:
  - `clipboard: r.clipboard === true`: absent is off, the safe reading of an entry saved
    before the field existed, and so is anything but an explicit `true`. The switch is
    the one control between a server and this computer's clipboard, so it reads as the
    other opt-in fields do (`clipboardAuto` an explicit `true`, `clipboardControls`
    the exact `'keep'`, `density` an explicit `false` to turn off): `Boolean()` would
    read a hand-edited `'false'`, `'no'`, `1` or `{}` as sharing on;
  - `clipboardDirection`: `'both'`, `'to-remote'` or `'to-local'`; absent or anything else
    is `'both'`, so turning the switch off and on keeps a direction the user chose;
  - `clipboardAuto: r.clipboardAuto === true`: only an explicit `true` turns it on;
  - `clipboardControls` (decision 9), a closed set, `'strip'`, `'strip-bidi'` or `'keep'`,
    matched exactly (no trimming, no case folding): absent or anything else is
    `'strip'`. Only an explicit `'keep'` hands control characters on, as only an explicit
    `true` turns `clipboardAuto` on and only an explicit `false` turns `density` off. A
    value a later build adds reads as `'strip'` here, which is at worst less strict than
    that build meant and never laxer than the default. The field is kept whatever the
    switch and the direction say, so it survives the switch going off and on.
- **Migration:** none, as for `density`: `CONNECTIONS_VERSION` stays 1, and an entry
  without the fields reads as off, with `strip` for the day it is turned on. An older
  build that saves the list drops the four fields, as it drops `density`; a `'keep'` it
  drops comes back as `'strip'`, the safe way to lose it.
- `connectionLabel` adds `clipboard`, `clipboard to remote`, `clipboard to here`, with
  `, auto`, and, where the mode can act (`clipboardControlsShown`) and is not the
  default, `, bidi removed` or `, controls kept`.
- Mid-session, the direction and the control-character mode change the card's controls
  as the density switch does, and are not saved into the entry until the user saves it.
- The automatic mode's "asked once" is page state, per connection by its `targetKey` (the
  user, the port, the host in any case: the same before and after going live saves a
  typed target), never stored; an automatic reconnect never asks (R1-42,
  docs/audit/2026-11-06-release-review/).
- **Tests** in `store.test.mjs`:
  - `CONNECTION_KEYS` grows by the four names, and the fixtures that build a full
    entry beside it (the two with `density: true`) gain them;
  - the defaults and repairs of each field;
  - for `clipboardControls`: an entry that predates the field reads `'strip'`; each of
    the three values survives `parseConnections(serialiseConnections(...))`; `true`,
    `1`, `null`, `{}`, `[]`, `''`, `'KEEP'`, `'Keep'`, `' keep'`, `'keep '`,
    `'strip_bidi'` and `'none'` each read `'strip'`; `'keep'` is kept with the switch
    off and with `to-remote`; the property that over any JSON value in the field the
    repaired one is one of the three and is `'keep'` only when the input was exactly
    `'keep'`;
  - the label, for each mode with each direction;
  - the no-password property still holds with the new fields, and **no stored object
    ever carries clipboard content**: whatever a caller passes (a `text`, a
    `clipboardText`, a marker in any field, `clipboardControls` included), the
    serialised entry has exactly `CONNECTION_KEYS`, and no value in it is the marker.

## Security

### What a server with the channel can do

Said plainly, since the setting's whole protection is that the user chooses the server:

- **Read what was offered**, any time until the next change (2.2.5.1 needs only an id
  from the list), and GNOME Remote Desktop does at once: Mutter's clipboard manager then keeps a copy in
  the remote session (inferred from source). Offering is sending. The browser's
  key-driven route offers only what the user pastes, and automatic mode every local text
  change it reads when the page is focused, so with it a password copied from a local
  manager reaches the remote session as soon as the user comes back to the page, and
  never while the page is in the background. "To this computer only" is the way to keep
  the local clipboard local.
- **Replace the local clipboard.** Core fetches a remote list that follows one of the
  user's key or button events in the session by at most 2 s (copy intent). While the
  user types into the session there is always such an event, so a remote program, or
  the server, that changes the remote clipboard while the user types has its text
  fetched, and then:
  - in the browser's key-driven route, written locally under the activation that same
    typing gives the window, within milliseconds;
  - in automatic mode, written at once with no gesture at all.

  Copy intent keeps a remote clipboard that changes on its own while the user is idle
  (a clipboard manager, a script) off the local one. It cannot tell a copy the user made
  from one a remote program made while the user was typing, and does not claim to.
- **What it writes** is what the connection's control-character setting lets through
  (decision 9). What a control character in pasted text does to a local terminal:
  - in a terminal using bracketed paste, `ESC [201~` ends the paste early for the
    program reading it (bash's and zsh's line editors, vim), and the rest is read as
    typed: a newline after it runs a command, and in vim an ESC leaves insert mode and
    what follows is commands (xterm's control sequences, "Bracketed Paste Mode");
  - in a terminal without it, a C0 control acts as the key it stands for: U+0003 is
    Ctrl+C, U+0015 erases the line, and the line discipline and the shell act on them;
  - a text saved to a file and later printed by a terminal can hide itself or move the
    cursor with escape sequences, so what the screen shows is not what the file holds.

  Some terminals filter control characters out of a paste themselves; this client does
  not count on one. Under each mode:
  - `strip`, the default: no C0 control but TAB and LF, no DEL and no C1 control, so no
    escape sequence (ESC is gone, and with it every 7-bit sequence's introducer, and CSI
    U+009B with the other C1 controls) and no control key but TAB and LF (below) reaches a
    local terminal from it. Bidirectional formatting characters stay, so a pasted text can display in an
    order other than the one it runs in (the "Trojan Source" class, CVE-2021-42574);
  - `strip-bidi`: that, and no embedding, override or isolate, so a text displays in the
    order the bidi algorithm gives its characters. The cost is right-to-left text that
    relied on them, mixed-direction text that a program wrapped in isolates, say: every
    character is still there, and it may display in another order than it did remotely.
    The marks (U+061C, U+200E, U+200F) stay;
  - `keep`: all of it, below.

  Under every mode TAB and LF stay: in a terminal without bracketed paste a pasted LF
  runs the line before it and a TAB completes as a typed one would, and nothing here can
  stop that.
- **Remote copies leave this machine too.** A text written to the local clipboard is the
  operating system's from then on: on macOS, Universal Clipboard can hand it to the
  user's other Apple devices, and a clipboard-history application or a password
  manager's clipboard watcher records it. Automatic mode writes every fetched remote copy
  at once; the key-driven route at the gesture.

Hence: off by default, chosen per server, "to the remote only" or "to this computer
only" where only one way is wanted, and control characters removed unless the user
chooses otherwise for that server.

### What `keep` costs

Said as plainly: `keep` hands every character above to this computer's clipboard, and
with "Replace the local clipboard", above, that means:

- **The server can run commands on this computer.** Whoever controls the remote
  clipboard while the user types in the session, the server or any program in the
  remote session, can have a text holding `ESC [201~` and a command fetched and written
  here: at once in automatic mode, under the typing's own activation in the key-driven
  route. The user's next paste of it into a local terminal ends bracketed paste and runs
  the command, as the local user, with everything that user can reach. Copy intent
  narrows when this can happen, to the 2 s after a key or a click in the session; it does
  not prevent it, since typing opens that window again and again.
- **Text can show something other than what it holds**: through escape sequences once
  printed by a terminal, and through the bidi overrides `strip` already lets through.
- **What it is for**: copying a terminal's colour codes, a form feed in a log, or any
  text whose controls matter, from a server trusted as much as this computer. Nothing
  else in the page needs it.
- **What stands between a user and it**: it is never the default; only the exact
  spelling selects it (a stored `'keep'`, the `connect()` key): an absent or unreadable
  stored value is `strip`, and a bad key is an error;
  the option's own text and its hint name the cost; the session bar's marker
  reads `controls kept` for the whole session; the connect line names it at `info`.
  Nothing warns at each paste, because no client sees the local paste into another
  application.

### Never, in the browser page

- **Never write the local clipboard without transient activation** outside automatic
  mode, and never read it outside a paste event, except automatic mode's reads with the
  permission granted and the one Connect-time `readText()` that asks for it.
- **Never ask for a permission once a window is fullscreen**; the clipboard's is asked
  at Connect, on a Connect of its own, before any window is fullscreen.
- **Never store clipboard content**: not in `localStorage`, `remo.connections` or
  `remo.prefs` (tested).
- **Never show it**: not in the overlay, not in the status line; counts, sizes and
  outcomes only.
- **Never log it** from the page's own code: no `console.*` in a clipboard function,
  nor anywhere in `input.mjs` and `store.mjs`, whose helpers the text passes through
  (`clipboardGuard`).

### Never, anywhere in the tree

- **Never log clipboard contents**, at any level: core (the channel and the transport's
  dumps below it), the wasm's console under any `?log=`, the live checks, the proxy
  and the libraries the native binaries log through (`remo-log`'s cap). Counts,
  sizes, format ids and outcomes only. Tested in core and the wasm with a marker
  through a session at `trace`, searched in every form a dump or a `{:?}` prints bytes
  in, in the proxy's relay and its real binary the same way, and by the live check.
- **Never let a `{:?}` print it**: the types above.
- **Never hand a frontend remote text the connection's mode removes**: the clean-up runs
  in core before the event is made, and no frontend filters remote text, or undoes a
  filter, itself.
- The text is not wiped from memory: the OS clipboard and the browser hold it anyway,
  and `zeroize` on our copies would claim more than it achieves ("Not in this step").

### Pasted text lands where the remote focus is

Spike A's near miss is the case: a polkit dialog took the focus between the decision to
paste and the keystroke, and the text went into an administrator's password field. RDP tells
the client nothing about the remote focus, so no client can check it, and the same is
true of every keystroke. What this design does about it, and what it cannot:

- It never pastes on its own: the only paste chord that goes to the remote is the user's
  own, and a key or button pressed while a session logged in, before the user could see
  it, is not sent (decision 7).
- **In the browser's key-driven route**, the offer is made at the user's paste and
  followed by the chord within milliseconds, so there is no window of seconds between
  them in which a dialog could come up; and nothing sits in the remote clipboard that
  the user did not paste.
- **In automatic mode**, the text is offered when the page gains the focus and then sits
  in the remote clipboard until whatever paste comes next, into whatever has the focus
  then: exactly the near miss's window. The mode trades that for not needing the paste
  chord.
- It cannot stop a paste into a field that took the focus, nor a remote application
  reading the clipboard it was given. Off by default and per server is the protection.
- For the harness, spike A's lesson is a setup step: the test account's GNOME Software
  update check is turned off, and nothing is ever submitted after a paste.

### The proxy and deployment

- The proxy terminates the server's TLS and so sees clipboard bytes in clear, as it sees
  the password and every keystroke ("Proxy TLS handoff"). It must not parse, log or
  buffer them beyond any other frame. Its own lines give byte counts only (`relay`), and
  a test with a capturing logger at `trace` holds it to that (`clipboard_log` in
  `remo-proxy/src/tests.rs`, wave 1), searching for a marker payload in the same
  forms as core's `marker_forms`, written out once in
  `remo-proxy/tests/clipboard_marker/mod.rs` since wave 2, as the proxy does not
  depend on core.
  Superseded on 2026-10-10 (`docs/design/2026-10-09-browser-tls.md`): the
  browser does the server's TLS, so clipboard bytes cross the proxy inside the browser's
  TLS records and the proxy sees none in clear, core refusing a server that selects no TLS
  (SEC-01). The rest stands: the proxy parses, logs and buffers nothing beyond any other
  frame, and `clipboard_log` still holds it to that.
- **The WebSocket library under the relay does not** (PRX-TRACE-1,
  `docs/audit/2026-09-29-proxy-trace-logs-payloads.md`, found by that test's review):
  tungstenite logs every frame at `trace`, both ways, a frame from the browser before
  its mask comes off, which the log itself lets a reader undo. Under `RUST_LOG=trace`,
  or any directive that turned `tungstenite` up to `trace`, the proxy's log held the
  Client Info PDU's password, every fast-path keystroke and every clipboard text, until
  wave 2's proxy-logging track fixed it ("Build plan"; the audit's status line).
  `remo_log::init()`, which the proxy's `main` calls first thing, installs
  `env_logger`'s logger behind `LibraryCap`, which drops every record above `debug`
  whose target is outside this workspace's `remo_` crates, whatever `RUST_LOG`
  says. `tests/proxy_logging.rs` runs the binary under `RUST_LOG=trace` and under the
  directive `info,tungstenite::protocol::frame=trace` and finds no form of the marker
  and no library's `trace` record in its log, and `clipboard_log`'s two library tests
  run behind the same cap.
- It sends no Permissions-Policy (`serve_index`), so Chrome's default of `self` applies.
  A gateway that sends `clipboard-read=()` or `clipboard-write=()`, or frames the page,
  turns automatic mode off (the page says why), and `clipboard-write=()` also makes
  Chrome refuse the key-driven writes, which the page reports as a failed write. The
  paste route is not affected, since Chromium checks the policy only inside
  `ClipboardPromise`. The secure origin the page already requires is what
  `navigator.clipboard` needs (`[SecureContext]`). All of this goes in
  `remo-proxy/readme.md`.

## Not in this step

- Formats other than text: "HTML Format" (GNOME Remote Desktop's `0xD010`, CF_HTML), images (`0xD011`
  `image/png` by name, CF_DIB; since built for the browser client by
  `docs/design/2026-10-17-clipboard-images.md`), files (`FileGroupDescriptorW`, File Contents, Lock and
  Unlock, the capability bits `0x04` to `0x20`, GNOME Remote Desktop's FUSE mount). Browsers cannot put
  files on the local clipboard.
- Reading CF_TEXT (1), in any case.
- The X11 primary selection, and the Temporary Directory PDU.
- A "copy from remote" control in the session bar.
- Other Mac shortcuts (Cmd+A, Cmd+Z, Cmd+S) as Ctrl ones: decision 2 names three.
- Wiping clipboard buffers from memory.
- Control characters beyond the three modes: a choice per class (ESC but not C1, say),
  and other invisible characters no mode removes (the bidi marks, zero-width characters,
  the tag characters U+E0000 to U+E007F). Cleaning local text offered to the remote,
  which is the user's own.
- A client Format List held back until GNOME Remote Desktop answered the previous one: GNOME Remote Desktop queues a
  second on its own (`grd-clipboard-rdp.c:1233-1247`), and the page offers at most one
  per paste.
- Desk passes in Firefox, Edge, on Windows and on Linux desktops; GNOME Remote Desktop's screen-share mode,
  whose clipboard path is unread; a Windows server (SHOW_PROTOCOL is set anyway).
- A Permissions-Policy header from the proxy.

## Build plan

Each track owns a disjoint list of files and reports a boundary rather than crossing it;
a fixture another track's hardening broke is fixed, never the assertion. Every change is
test-first, and `make check` passes on testhost at every step (the proxy's tests failed
on a Mac then, as recorded); the clipboard ships only after the checks below.

**Item 6 first.** Item 6 of the browser multi-monitor design was being built at the time
of writing, and its files overlap this plan's:
`static/input.mjs`, `store.mjs` and both test files (its track a, with `macPlatform` and
`allScreensTab`), `remo-wasm/src/desk.rs`, `lib.rs` and `options.rs` (track b),
`remo-proxy/readme.md` and `tools/browser_repro.py` (track d), and `static/index.html`
and `docs/test-server.md` (its wave 2). So this plan's waves start only once item 6 has
landed; nothing in this plan is urgent enough to go around it. Wave 0 touches none of
those files and may land before.

1. **Wave 0**, before the rest, one change each:
   - Spike A's harness kept aside, so wave 3's live test is built from it.
   - CLAUDE.md, part A of the rule text, merged into the sections it
     names, its old texts checked against the tree as it then is.
   - The comment on `ClientData::default()` (`remo-core/src/protocol/t125/gcc.rs:
     292-298`) rewritten to the same rule.
   - `docs/design/2026-09-22-web-client-ui.md`: the clipboard in "What is stored, and
     where" as a property of the server, beside `audio` and `display`, its direction and
     its control-character mode with it.
   - This file, and `todo.md`: the clipboard entry points here, and the release list
     gains 0.2.0's items.
   - Then, once item 6 has landed, wave 1 starts.
2. **Wave 1**, five tracks, built on 2026-09-29:
   - **core-cliprdr**: new `remo-core/src/protocol/cliprdr/{mod.rs,pdu.rs,text.rs,handler.rs}`;
     `remo-core/src/protocol/mod.rs` (the module line and its docs);
     `remo-core/src/testing.rs` (the section 4 dumps, GNOME Remote Desktop's measured capabilities,
     `marker_forms`). The public types come first (`ClipboardText`, `ClipboardBytes`,
     `ClipboardDirection`, `ClipboardControls`, `ClipboardOffer`, `ClipboardEvent`,
     `NotCopied`, the constants, `unicode_text_len`), reachable as
     `remo_core::protocol::cliprdr::*` until wave 2 re-exports them at the root
     (`lib.rs` is the api track's here). Then each builder against its dump, each
     parser, the codec; then the clean-up's boundary table and properties, failing,
     before `ClipboardControls::removes` and `clean_remote_text`; then the handler with a
     fake clock, every mode in its cases, and the proptests. The crate-private `pdu`, `text` and
     `handler` have no caller until wave 2, and clippy runs with `-D warnings`, so their
     three `mod` lines carry one `#[cfg_attr(not(test), allow(dead_code))]` each, with
     the comment `// wired into RdpSession by core-session, wave 2 of
     docs/design/2026-09-28-clipboard.md, which removes this` (CLAUDE.md allows an
     allow that says why; core has no dead-code guard).
   - **core-channel**: new `remo-core/src/client/channel.rs`;
     `remo-core/src/client/mod.rs` (rdpsnd, drdynvc and the frame acks through the
     chunker and `Reassembly`, and the field tests moved to `channel.rs` as above);
     `remo-core/src/client/login.rs` (`wait_for_fontmap`'s guard, the fields);
     `remo-core/src/protocol/{tpkt.rs,x224.rs,sec.rs}` and
     `remo-core/src/protocol/t125/mcs.rs` (the trace dumps' redaction and the I/O
     channel handed down). First the pin that nothing up to 1,600 bytes changes on the
     wire, then the redacted dump lines, then the one-warning test, then the rest.
   - **api**: first a `compile_fail` doctest on `RdpEvent` that matches every variant
     with no wildcard (a doctest compiles as an external crate, so it fails to fail
     until the attribute lands), then `#[non_exhaustive]` in
     `remo-core/src/client/event.rs`; delete `remo-core/src/plugin/mod.rs` and
     `remo-core/tests/core_channels_plugin.rs`, with decision 6 named in the commit
     message; `remo-core/src/lib.rs` (the `plugin` line); a wildcard arm that logs at
     `debug` in `remo-wasm/src/events.rs` (and `outgoing`'s doc comment, `:117-120`).
     Before its first commit the track greps the whole workspace, `fuzz/` and examples
     included, for a match on `RdpEvent` with no wildcard
     (`fuzz/fuzz_targets/rdpgfx_dispatch.rs` and core's own integration tests have
     wildcards).
   - **page-helpers**: `static/input.mjs`, `static/store.mjs`, `static/input.test.mjs`
     (the helpers' tests, above the guards), `static/store.test.mjs`: the gate's chords,
     `pasteHold`, `remoteWrites`, `clipboardConnect`, the schema (the four fields,
     `clipboardControls` among them), the label, `clipboardAutoUnavailable`,
     `clipboardMarkerText`, `clipboardControlsShown`, `clipboardControlsHint`, the
     overlay's group.
   - **proxy**: `remo-proxy/src/tests.rs` (the relay logs no form of a marker payload
     at `trace`: the forms `marker_forms` lists, written out in the test, since the proxy
     does not depend on core), `remo-proxy/readme.md`. Gated on testhost.
3. **Wave 2**, after wave 1, built on 2026-09-29:
   - **core-session**: `remo-core/src/protocol/cliprdr/mod.rs` (the three allows
     removed, in the last commit, which `make check` proves nothing is dead);
     `remo-core/src/client/{mod.rs,login.rs,options.rs,event.rs}` (the handler wired,
     `clipboard`, `clipboard_controls` and `clock`, the event, `share_clipboard_text`,
     `set_clipboard_direction` and `set_clipboard_controls`, and the input hooks);
     `remo-core/src/lib.rs`
     (re-exports); `remo-core/src/testing.rs` (`CLIPRDR_CHANNEL`, `Script::channels`
     and `with_clipboard`, `sent_on_channel`, `server_chunks`); new
     `remo-core/tests/core_channels_cliprdr.rs` and `remo-core/tests/cliprdr_allocs.rs`.
     It also carries what was decided after wave 1, each piece with the test that
     fails first:
     - **The Format List walker** ("`protocol/cliprdr`", `pdu.rs`):
       `remo-core/src/protocol/cliprdr/pdu.rs` (the walker, the parsed list, the
       properties) and `remo-core/src/protocol/cliprdr/handler.rs` (its server-list
       rule and log lines read the parsed list). First, once the handler is wired:
       `cliprdr_allocs.rs`'s Format List at the reassembly cap, every entry 6 bytes,
       driven through `recv_event` and held to the small multiple of the cap a Format
       Data Response is held to, 6. As built, the `Vec<Format>` parse failed it at 13
       times the cap (13.6 MB live at once for a 1,048,588-byte list), and the walker
       passes it at 1.05.
     - **One warning per lost chain, the channel's** ("Channel plumbing", "Who says
       it"): `remo-core/src/client/channel.rs` (`Reassembly` silent on `Dropped`),
       with `client/mod.rs` (rdpsnd's and drdynvc's line) and `handler.rs` (cliprdr's,
       in `on_dropped`). First: a test in `channel.rs` that a FIRST over the cap is
       answered `Dropped` with no record logged, which fails on the warning
       `Reassembly` writes today. Then `client_channel_reassembly_rejects_an_oversized_announcement`
       in `client/mod.rs` fails, missing its two lines, until rdpsnd and drdynvc write
       them, in the same words, where they read the push; and
       `core_channels_cliprdr.rs`'s over-the-cap case holds cliprdr to its one line,
       the handler's.
     - **`McsClient::io_channel` private** ("The transport's trace dumps"):
       `remo-core/src/protocol/t125/mcs.rs` (the field, `io_channel()` and
       `set_io_channel()`), `remo-core/tests/nla_zeroize_transport.rs` (its
       `mcs.io_channel = IO_CHANNEL` becomes the setter), with `client/login.rs` and
       `client/mod.rs`'s test session, which the track holds already. First: a test in
       `mcs.rs`, beside `the_connect_response_hands_its_io_channel_to_the_dumps`, that
       after `set_io_channel(1010)` a Send Data on 1010 dumps whole and one on 1003 is
       redacted; it fails to compile until the setter exists, as wave 1's first dump
       tests did before `set_io_channel` was written, and the field goes private in the
       commit that makes it pass. The `todo.md` release list names the change already.
   - **proxy-logging**, from PRX-TRACE-1 (`docs/audit/2026-09-29-proxy-trace-logs-payloads.md`,
     "The proxy and deployment" above): `remo-log/src/lib.rs` and its tests
     (`remo-log/tests/`), `remo-proxy/src/main.rs` (its logger's install), a new
     `remo-proxy/tests/proxy_logging.rs`, `remo-proxy/src/tests.rs`
     (`clipboard_log`'s `install()` and the two `#[ignore]`s), `remo-proxy/readme.md`
     ("Logging"), and the audit file's status line. Gated on testhost, as the proxy's tests
     are.
     - **What**: a `log::Log` wrapper in `remo-log`, generic over the logger it
       fronts, that drops every record above `debug` whose target is a third-party
       crate's (outside this workspace's `remo_` crates), the WebSocket library's
       among them, whatever `RUST_LOG` says, and hands every other record to that
       logger, whose own filter is `RUST_LOG`'s as before. `init()` installs
       `env_logger`'s logger behind it, so whatever calls it has the cap, and the
       proxy's `main` installs it by calling `init()` first thing, as it does now. A
       wrapper and not a filter directive: `env_filter` 2.0 takes the longest matching
       directive, so a `tungstenite=debug` the binary added would lose to a user's
       `RUST_LOG=tungstenite::protocol::frame=trace` (the audit). Every third-party
       crate and not tungstenite alone, since a library writes its `trace` lines for
       its own debugging, with no idea what passes through it, and the proxy relays the
       password and the clipboard in clear (as it did until 2026-10-09; since the browser
       does the server's TLS it relays them in TLS records); tungstenite is the one found printing
       payloads, and the cap does not wait for the next.
     - **First, failing**: `proxy_logging.rs` runs the real binary
       (`CARGO_BIN_EXE_remo-proxy`, as `proxy_cli.rs` does) with a local target
       allowed, once under `RUST_LOG=trace` and once under the directive
       `RUST_LOG=info,tungstenite::protocol::frame=trace`, whose `info` keeps the
       startup line that names the port the kernel picked and whose longer directive
       is still the one that matches the library's frames. Each drives a WebSocket
       session through the binary that carries a marker frame both ways, and searches
       its stderr for the marker in every form `clipboard_log` searches the relay's
       records for: core's `marker_forms` and tungstenite's own, written out once in
       `remo-proxy/tests/clipboard_marker/mod.rs`, which both tests take,
       since the proxy does not depend on core. Before it searches, each
       run shows that the log is the session's: under `trace`, the relay's own `trace`
       line for the browser's frame and its close line; under the directive, the
       relay's close line at `info`, counting one frame and its bytes each way. Each
       then finds the proxy's own records among the lines it parses before it looks
       there for a library's `trace` record, and finds none, so a parser
       that took no line cannot pass it. What the directive's run shows is that the
       longer directive gets nothing past the cap. Both runs failed before the cap, on
       tungstenite's frame lines.
     - Then `remo-log`'s own tests (`remo-log/tests/log_cap.rs`): under
       `RUST_LOG=trace` and under a longer `tungstenite::…=trace` directive a
       third-party `trace` record is dropped and a third-party `debug` one passes, a
       `remo_…` `trace` record passes, over arbitrary filter strings no third-party
       record above `debug` ever passes, and every library the binaries run is
       capped by name, since a random target never spells a real crate's.
     - The two ignored tests in `clipboard_log` install their capture with
       `log::set_logger`, past `remo-log`, so taking off their `#[ignore]` alone
       would still fail them: `install()` puts the capture behind the same wrapper, as
       `init()` puts `env_logger`'s, which is what the wrapper's being generic is for.
       They lose their `#[ignore]` once they pass.
     - The README's "Logging" says the proxy caps its libraries at `debug`, in place of
       "the proxy does not yet cap the library's level itself", keeps why, and names
       the second run's filter as a directive; the audit's status line names the fix
       and what followed the track's review.
4. **Wave 3**, after wave 2. Before any of its tracks starts, waves 1 and 2 of item 7
   are in place (settled 2026-09-29): item 7 of the browser
   multi-monitor design, the tab's monitor following its window
   (`docs/design/2026-09-29-use-all-screens-follow.md`, "Build order"), whose first two
   waves are inert by that design's rule. Nine of
   the wasm track's files are item 7's wasm track's too (`options.rs`, `login.rs`,
   `session.rs`, `input.rs`, `lib.rs`, `desk.rs`, `session_loop.rs`,
   `options_browser.rs`, `wasm_page_input.rs`), and the two are never built at once. So
   this wasm track builds on item 7's `InputEvent::MonitorLayout`, its controller method
   `request_monitor_layout` and the run loop's arm for it, and adds the clipboard's beside
   them, never in their place: its three `InputEvent` variants beside `MonitorLayout`,
   its arms beside that one's in the run loop and in `wasm_page_input.rs`'s replay, and
   the drain after a login passing `MonitorLayout` on with the rest ("Input queued during
   a login", whose list item 7 extends).
   - **wasm**: `remo-wasm/src/{options.rs,login.rs,session.rs,input.rs,lib.rs,events.rs,deliver.rs,desk.rs}`
     (`desk.rs` for its test's `LoginRequest` only),
     `remo-wasm/tests/{session_loop.rs,options_browser.rs,deliver_browser.rs,wasm_page_events.rs,wasm_page_input.rs}`,
     and `desk_browser.rs` and `transport_browser.rs`, which this list left out and
     wave 3 needed: their `connect()` fixtures had to pass the three required keys,
     and `transport_browser.rs` holds the browser host's clock,
     and, in the commit that makes the keys required, `static/index.html`'s `connect()`
     call (`clipboard: 'off'`, `clipboardControls: 'strip'`, `onClipboard: () => {}`)
     with its `wiringGuard` entry in `static/input.test.mjs`; then `wasm-pack test
     --headless --firefox remo-wasm`. Among its tests, failing before the clock is
     set: with `clipboard` on, the `LoginOptions` of the first login and of a
     redirected one carry a clock ("wasm", "Tests"), since core adds no fallback
     ("Public API").
   - **The live check**: `remo-live/tests/live_clipboard.rs` (ignored, like
     `live_login.rs`, built from spike A's two harnesses against the real API,
     with core's `testing` feature among its dev-dependencies, for `marker_forms`), and,
     failing before the clock is set, `remo-live/tests/connect.rs`'s test that with the
     clipboard on the `LoginOptions` of the first login and of one after a redirect carry
     a clock, since core adds no fallback ("Public API"). Those are the files' names
     today; in this wave they lived in the crate of a client since removed.
   - **fuzz**: `fuzz/fuzz_targets/cliprdr.rs` (its first byte the mode),
     `fuzz/Cargo.toml`, `fuzz/src/bin/seed.rs` (each dump once per mode, and 4.4.2
     marked with control characters, as "Tests in core" says),
     `fuzz/seeds/cliprdr/`, and `FUZZ_TARGETS` in the `Makefile`, which is this track's
     alone in this wave.
5. **Wave 4**, after wave 3 (the wasm track already made the page pass the three
   required keys, so the page connects in between, with the clipboard off):
   - **page**: `static/index.html` (the wiring, the settings with the three Control
     characters selects, the bar and its marker, the overlay),
     `static/input.test.mjs` (the guards and the runs, below "Guard: the page connects
     through connectAttempts"), `tools/browser_repro.py` (`--clipboard`, the checks
     below), `docs/test-server.md` (a clipboard section, GNOME Remote Desktop's debug output for the
     journal check). The page calls wave 1's helpers and writes none of their rules or
     words itself, since `input.mjs` and `store.mjs` are not this track's:
     - the keys: `metaGate({ ctrlChords: isMac && sharing })` in one monitor and A
       (new there) and in C (`commandGate`, `metaGate()` today), each key with
       `meta: e.metaKey`; the Command-up release rule run on the Command release the
       gate hands on, its own inside a chord included, and not on the raw keyup, as
       `inputRecord.key` runs it in C (the one-window keyup handler moves behind the
       gate for this); `pasteHold` after the gate, its `refused` reporting
       `pasteRefusedText`, and at a blur, and at item 6's view taken away, the hold's
       `drop`, the gate's `drop` and the record's release, in that order ("Keys on a
       Mac");
     - the settings: `CLIPBOARD_DIRECTION_OPTIONS` for the three Direction selects,
       `clipboardSwitchHint(isMac)` under the switch on the card and in the dialog,
       `clipboardDirectionControl(channel)` for the session options menu's Direction,
       `CLIPBOARD_CONTROLS_OPTIONS` and `clipboardControlsHint` for Control characters,
       `clipboardControlsShown` for its hiding, `clipboardMarkerText` and
       `CLIPBOARD_MARKER_TITLE` for the bar;
     - `onClipboard`: `clipboardEventText(event, max_clipboard_text_bytes())` for the
       status line, `remoteWrites` for the writes, and `clipboardTally({ measure:
       clipboard_text_bytes })` for the overlay's counts ("What the page shows").
   - **docs**: `docs/architecture.md` (a cliprdr branch in the read loop's diagram), and
     the `Makefile`'s `live_clipboard` target beside `live_login`.
6. **Wave 5**, after wave 4: the loose ends wave 4's page review left, one track,
   one change each in this order, each test-first and each written into
   this text beside what it corrects: (a) a remote text held for a gesture is dropped
   when an offer of ours is sent (`remoteWrites`' `offered()`); (b) the keys that give
   no activation are `keyActivates` in `input.mjs`; (c) the Automatic (Chrome) option's
   words are `clipboardAutoOption` in `store.mjs`; (d) automatic mode whose grant is
   reset mid-session runs the keys (`remoteWrites`' `automatic()`,
   `clipboardAutoEndedText`); (e) the page shows the channel the login got, not the one
   Connect asked for: core's `RdpSession::has_clipboard`, the wasm's `{ kind: 'channel',
   open }` after every login that asked, and the page's marker, Direction and overlay
   from it. Files: `static/` (none of item 7's window-mode functions),
   `remo-core/src/client/mod.rs` and `tests/core_channels_cliprdr.rs`,
   `remo-wasm/src/{session.rs,events.rs}` and
   `tests/{session_loop.rs,wasm_page_events.rs,deliver_browser.rs}`, and this file.
   Its review's follow-ups, one change each: pins that only a sent
   offer drops a held text, that a session given no channel keeps its keys, and that
   the first login's report comes before a queued offer; automatic mode reading the
   local clipboard only with the channel; a grant reset saying the keys share it only
   with the channel, and saying it at the first login that reports one; a redirect
   forgetting the last login's channel until its own report; and the wasm's console
   line naming what each login got.
7. **Then**: the checks below; CLAUDE.md part B; `docs/design/2026-09-22-web-client-ui.md`'s
   schema line; `todo.md`; this file's status; the release.

**Decision 9, piece by piece.** Each piece has one owner, and each starts with its failing
test:

| Piece | Track, wave | The test that comes first |
|---|---|---|
| The rule in CLAUDE.md (A2, A3, A6, A8, A9) | wave 0 | none: the rule is written before the work measured against it |
| `ClipboardControls`, `FromStr`, `Display`, `Default` | core-cliprdr, 1 | the spellings and their refusals |
| `ClipboardControls::removes`, `clean_remote_text` | core-cliprdr, 1 | the boundary table, then the properties |
| The handler cleaning each delivery, its change of mode, the echo digest after it, the `debug` count | core-cliprdr, 1 | the handler's cases per mode, with the fake clock |
| `LoginOptions::clipboard_controls`, `follow()`, `set_clipboard_controls`, the re-export | core-session, 2 | `core_channels_cliprdr.rs`'s cases per mode, and `follow()` keeping it |
| The fuzz target's mode byte and seeds | fuzz, 3 | none of its own: the target is the test |
| `clipboardControls` in `connect()`, `set_clipboard_controls`, `InputEvent::ClipboardControls`, the `info` lines | wasm, 3 | `options_browser.rs`'s refusals, `session_loop.rs`'s mode and log cases |
| The page passing `clipboardControls: 'strip'` | wasm, 3 | the `wiringGuard` entry |
| The stored field, `connectionLabel`, `clipboardControlsShown`, `clipboardControlsHint`, `clipboardMarkerText`'s `controls kept`, the overlay group's mode | page-helpers, 1 | `store.test.mjs`'s and `input.test.mjs`'s cases |
| The three selects, their hiding, the bar's change, the connect key from the card | page, 4 | the fake-DOM run and the `wiringGuard` entries |
| The live check per mode, `browser_repro.py`'s step | the live check, 3 (the harness), and page, 4 (the script) | none of their own: they are the checks below |

## Desk checks

Every check reads its result back through the clipboard, never off the screen (no
picture to read, above), with marker texts made for the run (numbered lines, `åäö`, an
emoji, CR-LF): nothing a person copied is ever used or printed. The logged-in checks use
the test account on testhost (`RDP_TEST_USER` / `RDP_TEST_PASSWORD` in testhost's `.env`,
`testuser` today), whose password is typed from the variable and never printed; they log
in only while it has no session running (`loginctl list-users`), log out through the
session at the end (`gnome-session-quit --logout --no-prompt --force` typed in a terminal,
`--force` since Text Editor holds the checks' unsaved documents), and
check that no session is left. At the greeter nothing is ever submitted: no Enter or Tab
after a field has text.

### Automated, headless on testhost

- **`make check`** passes.
- **`make live_clipboard`** (the live harness's connection code against GNOME Remote Desktop, with the
  system credential and the pin, as `make live_login`). It passes when:
  1. at the greeter, an offer after `Ready` is `Sent`; after a click in "Not listed?",
     Ctrl+V, Ctrl+A, Ctrl+C, a `RemoteText` equal to the marker arrives within 2 s;
  2. after logging in as the test account, the user session's connection is ready again
     (a second init) and nothing was offered on it before the harness offered;
  3. in Text Editor, a 5 kB and a 100 kB marker each go out, are pasted, and come back
     equal after Ctrl+A, Ctrl+C;
  4. an offer one character past the cap is `TooLarge`; a 400,000-character marker
     (800 kB on the wire) pasted twice and copied back as one text (1.6 MB) is
     `NotCopied::TooLarge` with one warning, and the next copy arrives;
  5. offering the text just received is `AlreadyThere`;
  6. with `ToRemote`, a remote copy after a press brings no `RemoteText` in 2 s; with
     `ToLocal`, an offer is `NotShared`;
  7. after disconnecting and logging in again into the same session, no `RemoteText`
     arrives before the first press although Text Editor owns the clipboard, and Ctrl+V
     then pastes the session's own last copy: the empty first list overwrote nothing
     (the harness drives `RdpSession` itself, so the browser's dropping of queued
     presses is checked by the wasm's `session_loop.rs` and at the desk, not here).
     Core has no public disconnect, so the harness as wave 3 built it closes the TCP
     connection, by dropping the session, and waits 1 s for GNOME Remote Desktop to see the close,
     where spike A sent a Disconnect Provider Ultimatum;
  8. a remote copy made by a command typed in Ptyxis with a 5 s delay (`sleep 5;
     wl-copy …`), with no key pressed in the last 2 s, brings no `RemoteText` (copy
     intent). `wl-copy` is Fedora's `wl-clipboard`, which testhost may not have; installing
     it is a `dnf install` the maintainer approves, and without it the check is skipped
     and says so;
  9. GNOME Remote Desktop's journal for the run, at priority `warning` (`journalctl -p warning`), has no
     `[RDP.CLIPRDR]` line: no `Protocol violation`, `Possible protocol violation` (our
     answers and our OK in time), `Wrong message sequence: Received an unexpected format
     list response` or `Converting clipboard content failed`, and no `CheckEventHandle
     failed`. GNOME Remote Desktop's two overlap complaints (`:1235`, `:1659`) are `g_debug`: counting
     them needs GNOME Remote Desktop's debug output (`G_MESSAGES_DEBUG=all` in its unit's environment, a
     drop-in on testhost that `docs/test-server.md` describes and the harness does not
     make), and a run with it is a desk option, not the gate;
  10. no line of the run's log at `trace` contains any `marker_forms` entry of any
      marker (the live harness takes core's `testing` feature among its
      dev-dependencies for `marker_forms`, as the wasm does);
  11. control characters, one case per mode, in one session logged in with
      `clipboard_controls: Keep`: the harness offers a marker of numbered printable
      parts with ESC `[201~`, U+0003, U+009B, U+007F, a TAB, U+202E and U+2067 between
      them (an offer is never cleaned, so it goes whole) and pastes it into Text Editor;
      then Ctrl+A, Ctrl+C gives a `RemoteText` equal to the marker (`keep`, set at
      login); `set_clipboard_controls(StripBidi)`, the same copy again, equal to the
      marker without the controls and the two bidi characters; `set_clipboard_controls(
      Strip)`, again, equal to it with the bidi characters kept. The expected texts are
      built from ranges written out in the harness, not by core's function. Whether
      Text Editor keeps each of these characters on a paste is not measured: if it drops
      one, the check names it, compares what is left, and that character's case moves
      to the desk in a terminal-free source (a file opened in Text Editor, written by
      `printf` in Ptyxis).
- **`tools/browser_repro.py --clipboard both`**, headless Chrome through a proxy built
  from the work under test. It passes when:
  1. `connect()` was given `clipboard: 'both'` (read back through the page's debug
     state);
  2. with the permission granted over CDP (`Browser.grantPermissions`: `clipboardReadWrite`,
     `clipboardSanitizedWrite`), a marker written into the page's clipboard with the page
     focused is offered and pastes into Text Editor, and a remote copy is read back from
     the page's clipboard equal;
  3. a Ctrl+V dispatched with CDP's `paste` editing command either fires the paste event
     and the text arrives, or the check records that headless Chrome fires none and
     leaves the key-driven route to a Mac (not known until tried);
  4. with the platform overridden to `MacIntel` (`Emulation.setUserAgentOverride`), Meta+V
     and Meta+C reach the remote as Ctrl+V and Ctrl+C, seen by the paste landing and the
     copy coming back;
  5. `connect()` was given `clipboardControls: 'strip'` for an entry saved without the
     field, and with live_clipboard's control marker pasted into Text Editor through
     item 2's route, the remote copy read back from the page's clipboard has no ESC,
     U+0003, C1 or DEL and keeps the TAB, U+202E and U+2067 (one mode is enough here;
     the three are live_clipboard's case 11 and the desk check's);
  6. step 2's and step 3's existing lists still pass.
- **`make fuzz TARGET=cliprdr TIME=600`** finds nothing, or what it finds is in
  `docs/audit/` and fixed with its artifact as the test.

### On a Mac

OS-level keys and clicks, `pbcopy` and `pbpaste` standing for another
application, no DevTools attached, the page over HTTPS from a proxy on testhost built from
the work under test, logged in as the test account.

- **Chrome, one window, key-driven.** It passes when:
  - after `pbcopy`, Cmd+V pastes the marker into Text Editor (read back by Cmd+A, Cmd+C,
    `pbpaste`);
  - Cmd+C of a remote selection gives `pbpaste` the text within 1 s; a copy from GNOME's
    context menu does too (the click's activation);
  - Cmd+C in a terminal with nothing selected leaves `pbpaste` as it was (a rejected
    promise writes nothing);
  - Ctrl+V pastes the remote's own clipboard, not a Mac's;
  - Cmd+V then a Cmd+Tab away before the paste event: nothing reaches the remote (the
    blur drops the held chord);
  - Cmd+Shift+V in Ptyxis: the result is recorded, and decides the terminal note;
  - with Swap Alt/Meta on, Cmd+C is still Ctrl+C and Option+C reaches GNOME as Super+C;
    a bare Command tap still opens Activities; Super-drag still moves a window;
  - control characters, one case per mode: live_clipboard's control marker put on the
    Mac's clipboard with `printf … | pbcopy` and pasted into Text Editor with Cmd+V
    (an offer goes whole under every mode); then, with the mode chosen in the session
    options menu, Cmd+A, Cmd+C and `pbpaste | xxd`: under "Remove control characters"
    no byte of ESC, U+0003, C1 or DEL and the TAB and both bidi characters kept; under
    "Remove them and direction overrides" the bidi characters gone too; under "Keep
    exactly" the marker byte for byte, and the bar's marker reading `controls kept`,
    which it does under no other mode;
  - the saved entry set to "Keep exactly" and a reconnect: the first copy arrives
    whole, so the stored field reached `connect()`; the Control characters select is
    hidden with the direction at "to the remote only", on the card and in the bar, and
    shows "Keep exactly" again when the direction comes back.
- **Safari**, the same list.
- **Chrome, automatic mode.** It passes when the first Connect prompts and stops with the
  status above, the second connects; with the prompt dismissed instead, the second
  connects key-driven and says so; `pbcopy` while away, then Cmd+Tab back and Ctrl+V in
  Text Editor pastes it with no key in the page before; a remote copy reaches `pbpaste`
  with no local key; a remote copy made while the page is away is not written on return.
- **Chrome, Use all screens**, in both of `allScreensTab`'s modes: the key-driven and the
  automatic lists in both views; with automatic mode and both permissions new, three
  Connects (clipboard, window management, the session); the companion stays fullscreen
  throughout (the window list), and the tab too in item 5's mode; no prompt ever
  shows once a window is fullscreen; a promise write from the companion lands; a promise
  write pending while Cmd+V pastes leaves the paste intact.

Any failure goes in `todo.md` with what was measured, and blocks the release when it is a
defect of this design rather than a platform's.

## Open questions

None. The six questions in `2026-09-28-clipboard-questions.md` were answered by the maintainer on 2026-09-28
and are decisions 7 to 12 above.

Settled by this text, no longer open: a server list is answered OK whether fetched or
not (GNOME Remote Desktop serves requests only for lists we answered OK, step 4); a local change with no
text is not announced; the stored schema is four fields; a remote text waiting for a
gesture is dropped when the page loses the focus. For decision 9: the clean-up runs in
core, not in the frontend; the mode reaches core as `LoginOptions::clipboard_controls`
and changes mid-session; an absent or unknown stored value is `strip`; the setting is
hidden, not disabled, where it cannot act; the bidi marks stay under every mode; the
clean-up takes and returns a `ClipboardText`, and `FromStr`'s error is the one list of
spellings the wasm prints.
