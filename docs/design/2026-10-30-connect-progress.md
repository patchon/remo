# What the page says while it connects

Status: decided 2026-10-30, the maintainer's ask: A simple loading screen, a spinner with the server's progress in words under it, telling the person every step it can; what one server sends may not be what Windows sends about setting up the session. And: Where no information comes, mimic Windows with random whimsical words during the login, like the ones Claude Code shows while it thinks. Built the same day.

## What is known

A connection to testhost takes 4.5 s from Connect to the first picture, of
which the client's own share is half a second (measured on 2026-10-30,
with the server's journal): 0.28 s to log in to the
system daemon, 3.5 s of silence while GDM starts a greeter session, its
GNOME Shell and a handover daemon for this one connection, 0.2 s for the
redirected login, 0.45 s to the greeter's first frame. The page shows the
card's Connecting spinner for the first 0.3 s and then a black canvas with
an amber dot for four seconds.

**GNOME Remote Desktop says nothing** in that time: between the first
session's Font Map and the Server Redirection PDU no PDU crosses. **A
Windows server can say what it is doing**: the Server Status Info PDU
(MS-RDPBCGR 2.2.5.2, `PDUTYPE2_STATUS_INFO_PDU` 54, a 4-byte `statusCode`)
carries TS_STATUS_FINDING_DESTINATION 0x401, LOADING_DESTINATION 0x402,
BRINGING_SESSION_ONLINE 0x403, REDIRECTING_TO_DESTINATION 0x404, VM_LOADING
0x501, VM_WAKING 0x502, VM_STARTING 0x503, VM_STARTING_MONITORING 0x504 and
VM_RETRYING_MONITORING 0x505, and is sent only to a client that set
`RNS_UD_CS_SUPPORT_STATUSINFO_PDU` (0x0004) in Client Core Data's
earlyCapabilityFlags (2.2.1.3.2), which this client did not. The Save
Session Info PDU (2.2.10.1.1) tells when the logon happened and, in its
Logon Info Extended (2.2.10.1.1.4) with LOGON_EX_LOGONERRORS, why a logon
failed, in the server's own terms (2.2.10.1.1.4.1.1); a client asks for the
latter with INFO_LOGONNOTIFY in the Info Packet (2.2.1.11.1.1).

## What the page shows

- **Stages, one stream.** Core reports what it is doing through a sink in
  `LoginOptions` (`stage_sink`, carried by `follow` and `rejoin`), a `Stage`
  it names: `negotiating` (the X.224 request sent), `securing` (TLS),
  `authenticating` (CredSSP or RDSTLS), `connecting` (MCS, channels, Client
  Info), `licensing`, `activating` (Demand Active to Font Map), `ready`; and
  from the server's own PDUs `status:<code>` for a Status Info PDU and
  `logged-on` or `logon-error:<type>:<data>` for a Save Session Info PDU,
  during the login and the session alike. The wasm hands each on as
  `onStatus('stage', name)`; `connected`, `redirecting` and `closed` stay as
  they are. Core logs nothing new for its own stages, which are what its
  lines already say; the two Windows PDUs, new protocol steps, get a
  `debug` line each and a logon error a `warn`. A test holds the page's
  words to every name core can send (`remo-wasm/tests/wasm_stage_words.rs`).
- **Words, one rule** (`stageWords` in `store.mjs`, the wording design's
  rules): Connecting to the server; Securing the connection; Signing in;
  Setting up the session (connecting, licensing, activating); Signed in,
  waiting for the server's desktop (ready, until the first resize); The
  server is handing the connection over (redirecting); Waiting for the first
  picture (the first resize); and the Windows stages in the spec's own
  meaning: Finding the destination computer, Preparing the destination
  computer, Preparing it to accept the connection, Redirecting to the
  destination computer, Loading the virtual machine, Waking the virtual
  machine, Starting the virtual machine, Starting to monitor the virtual
  machine, Monitoring the virtual machine again; Signed in to the server
  (logged-on); and a logon error by its type. An unknown code is "The
  server reports status N". Nothing says what the server is doing when it
  has not said: during GNOME Remote Desktop's silence the line stays "Signed in, waiting for
  the server's desktop".
- **Built 2026-10-30** as written below; the view's start moved to the
  press of Connect the same day (the amendment below).
- **The loading view** (`#loading`, over the stage inside `#canvasWrapper`,
  `pointer-events: none`): the page's spinner at a larger size, the stage
  line under it (`--t-l`), and under that a lighter line (`--t-xs`, the
  muted colour). The stage is black whatever Light or dark says and the
  view has no ground of its own, so all three are in the dark scheme's
  colours (`--d-text`, `--d-muted`, `--d-accent`), as the Disconnect
  question's panel is (R1-23 of `docs/audit/2026-11-06-release-review/`: a
  light scheme drew dark text on black, 1.11 to 1.38:1). Shown at go-live
  until the first picture is drawn (the first
  `decoded` report or legacy bitmap of the session), and while a reconnect
  waits, with the bar's reconnect words as its line. A redirect before any
  picture (the initial connect's, while GDM starts a greeter) shows it too; a
  redirect *after* a picture — GNOME Remote Desktop's greeter handing over to the desktop —
  keeps the last frame rather than flashing the spinner over it, which read
  like a reconnect (the maintainer, 2026-11-01; the signal is `shownPicture`,
  a picture drawn since the card last showed, not an inference that it is a
  greeter, below). Before go-live the card's
  status line carries the stage words after "Connecting…". The fallback to
  the software decoder writes its line here too while it shows.
- **When no picture can come, the line says why** (R3-08 of
  `docs/audit/2026-11-06-release-review/`: only a picture hides the view,
  so with no decoder that takes the stream it spun "Waiting for the first
  picture", the whimsy changing under it, for the whole session): "This
  browser cannot decode the picture" for a browser with no decoder, from
  go-live and through every resize; "This browser refused to decode the
  picture" for a configuration it refused, which the page does not ask for
  again until a resize brings another stream; "The software decoder showed
  no picture" for the one decoder there is to try showing nothing, which
  the bar says too. While it does, the spinner stops, keeping its room so
  the line does not move, and the whimsy goes; both come back with any
  other words, a resize's "Waiting for the first picture" or a reconnect's.
  A picture after all hides the view as ever.
- **The lighter line is the whimsy** the maintainer asked for: after 1.5 s
  on one stage, a word from `WHIMSY` (`store.mjs`: Pondering, Rummaging,
  Percolating, Herding packets, Warming up the pixels, ...) every 2.5 s,
  never the same twice in a row, chosen by the page's own randomness. It
  is decoration, in the muted colour and the smallest size, under a line
  that stays factual: the rule that the page never claims more than it
  knows holds, since the whimsy claims nothing. It is not shown to a screen
  reader (`aria-hidden`); the stage line is a polite live region.
- **Windows** gets the flag and the parsers now, blind but to the spec:
  `RNS_UD_CS_SUPPORT_STATUSINFO_PDU` and `INFO_LOGONNOTIFY` set, the Status
  Info PDU read during activation and in the session (a Data PDU of type 54
  with a 4-byte code; shorter is a warning), the Save Session Info PDU read
  for its infoType and, for Logon Info Extended, the Logon Errors Info when
  present (never the user name a Logon Info carries: nothing of it is
  needed, and the Logging conventions keep names out). Each has fixtures
  from the spec's layout and a property that feeds it arbitrary bytes.
  FreeRDP ignores both flags (GNOME Remote Desktop's behaviour measured unchanged in the
  headless loop). Its first real check is the day a Windows server is in
  reach.

## How the words move (decided 2026-10-30)

The maintainer asked to try a few effects (scrolling upwards among them) and chose
from the prototype beside this file
(`2026-10-30-connect-progress-prototype.html`, which replays the real
timeline with each effect): **the stage line slides up**, the new line
rising in from below as the old one leaves upward, since the line changes
seldom and upward movement reads as progress; **the whimsy crossfades**,
since it changes often and should not pull the eye; **no shimmer**. The
stage line is a box of two lines' height that clips, the words a span
inside it, wrapped to two lines at most and standing in its middle (one
line cut a phone's reconnect countdown and a refusal's reason with an
ellipsis, R1-29 of `docs/audit/2026-11-06-release-review/`; a box that grew
with its words would move the spinner at every change between a reconnect's
two lines and a stage's one); the whimsy keeps to one line. A change adds
the new span under the old and lets the page's
`--ease` carry both over `--slide`; the old span goes at its transition's
end, or after 600 ms where no transition runs. Words that come faster than
they slide keep sliding out under the new ones, two at most: an older one
goes at once. The stages one server message says in one go, a Status Info
PDU each and thousands in a message if a server sends them so, swap the
line once that message is handled, to the last of them, which is all a
browser would have drawn (R3-02 of
`docs/audit/2026-11-06-release-review/`: each swap had armed every span
still leaving again, and such a message froze the page). Under `prefers-reduced-motion:
reduce` nothing moves: the new words replace the old at once. A screen
reader hears the stage line as before, since the live region's added node
is the new span.

## Amended the same day, from the maintainer's first look

- **The whimsy keeps its own time.** It went with each new stage and
  started its wait again, so under the redirected login's quick run of
  stages it vanished while the real words kept coming. Now it starts 1.5 s
  after the view appears and changes every 2.5 s until the view goes,
  whatever the stage line does.
- **The view from the press of Connect, tried and taken back.** For an
  hour the one-window path hid the card at Connect and showed the stage
  with the view at once, "Connecting through the proxy" its first line and
  a Cancel of its own until the bar came. The maintainer preferred the
  Connect button's own spinner first and the switch at go-live, so it went
  back: the view comes at go-live, as first built. What stayed from that
  hour: `showLoading` does nothing in Use all screens, whose views have
  their own words for a window without a picture.

## Not chosen

- **Parsing the log lines for stages.** Text coupling; core knows the
  stages and says them once.
- **Inferring GNOME Remote Desktop's greeter.** The page could guess that a session with no
  picture and a redirect on the way is GDM starting a greeter; it does not
  know, and the words stay with what it knows.
- **A toast or an overlay with history.** The quiet-bar design stands: one
  line now, the whole story in Logs.

## Open

1. The words for logon errors, once a Windows server has shown which it
   sends; today they name the type.
