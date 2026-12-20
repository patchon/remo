# The page's layout lines in the proxy's journal

Status: decided 2026-10-28, the maintainer's ask: debug data from the session that lets a problem be reproduced. The bar would not stand at a side
on the test phone held sideways, and what decides that is the phone's
own window: its height with the address bar showing, and what a column of
the bar needs there. The page writes both to Debug (`windowLine`,
`dropLine`), but from a phone they have to be copied out of Debug and pasted
elsewhere, and the emulated phone (headless Chrome at 844 × 311) did not
reproduce what the phone does. The end report
(`docs/design/2026-10-21-end-reports.md`) solved the same problem for how a
connection ended; this does it for the page's layout.

## What changes

- **The page**: Debug gets a tool, **Send to the server's log**
  (`#detailsSend`, a button with `aria-pressed`, between Wrap lines and Pop
  out), shown while a session runs, since only a session has a socket to send
  on. It is off at every page load and never stored: a switch that sends
  lines off this computer is turned on for the repro it is wanted for. While
  it is on, each of the page's **layout lines** is sent as it is written to
  Debug, and turning it on sends the window's line at once:
  - `windowLine`: both viewports, the pixel ratio and the bar's place, at
    go-live, when the bar is moved and when the desktop's resolution changes;
  - `dropLine`: the edge a drop asked for and the one it landed on, and what
    a column and a row need against the window;
  - `barShowsLine` (new, written beside each `dropLine`): which of the bar's
    controls show, in order, and whether the page took this for a touch
    screen, since the controls shown are what a column's need is made of.

  Nothing else of Debug is sent. The wasm's lines are not: a session's opening
  line names the user. Nor are the page's other lines, one of which names the
  address. A layout line is numbers, edges and the names of the bar's
  controls.

  Since 2026-10-30 Statistics' own Send sends the pane as lines through the
  same channel, at a press, one line a section, counts and sizes only, and
  its Stream a line of the moving numbers every 5 s, the page counting its
  lines against `MAX_DEBUG_LINES` so the stream stops itself and says why
  (`docs/design/2026-10-30-test-automation.md`, M1 and 1b).
- **The way there** is a WebSocket Text message `DEBUG: <text>` on the
  session's current socket, sent by `RdpController.debug_line(text)`, which
  cuts the text to `NOTE_MAX_BYTES` (300) at a character boundary, as a note's
  is, through the one sender of notes (`send_note`, which now takes the
  message's kind). Not RDP, not counted as relay traffic; with no open socket
  it sends nothing.
- **The proxy** logs them only when started with `--log-browser-debug` (off
  by default): then a Text message that starts `DEBUG: `, once the target's
  first byte has passed RDP's shape check, is written at `info` as
  `browser debug line from <client> -> "<target>": "<text>"`, its text cut to
  300 bytes at a character boundary and quoted as `{:?}` writes a string, at
  most `MAX_DEBUG_LINES` (200) a session. Without the flag, past the cap,
  before the relay, and for any other Text message it stays the `trace` line
  it is today. A debug line is not activity: it does not reset
  `--idle-timeout`. The startup line says when the flag is on.
- **A deployment used for testing turns it on**, as it
  does `--show-dial-steps`.

## Why a flag, where the note has none

PRX-13 keeps a client's text out of the proxy's log. The note is its one
exception, four lines a session, sent by every page. Debug lines are up to
200 a session, so a deployment takes them only where its operator chose to:
off by default, as PRX-02's dial steps are. Bounded as the note is: only in a
session that reached a real RDP server, 300 bytes each, quoted so that a line
cannot pass for the proxy's own words, and its control characters escaped as
on every line (PX-51). A session writes at most 200 × 300 bytes, 60 KB.

**The buttons follow the flag** (decided 2026-11-02, the maintainer's ask):
a proxy without it drops the lines, so on its page Logs' Send and
Statistics' Send and Stream were buttons that seemed to do nothing. The
proxy now answers `/proxy.json` with `{"debugLines": true}` under the flag
and `false` without, served whatever its flags and with `--static` too, and
the page reads it once at its load (`parseProxyInfo`) and shows the three
buttons only on yes. Anything it cannot read is no. They were built so a
device's page could be read from testhost's journal (by the maintainer
on that host) without a screenshot; that stays theirs where the
operator turns the flag on.

## Not chosen

- **Sending every line of Debug.** The wasm's lines name the user, and the
  page's name the address; the rule for what reaches the proxy's log is the
  note's, known parts only.
- **A request to a route of its own**, or a query string on a request the
  gateway logs: a new route on a security-sensitive proxy, or a channel that
  depends on one deployment's gateway. The session's socket already has the
  Origin check and the limits (the end report's reasoning).
- **Storing the switch.** A page that sends lines off the computer on every
  load because of a choice made weeks ago is not what anyone asked for.
