# What a server has started

Decided 2026-11-16, from the maintainer's first session with real input
against xrdp (SC-10, SC-12 and SC-13 of
`docs/audit/2026-11-16-server-compatibility.md`). At xrdp's sign-in window
they pasted a password and Logs said the clipboard was not ready; then the
window looked very small, so they chose another Desktop size, and nothing
happened. Their ask: can the page tell what a server has set up, and not
offer what it has not; and what is the best way to handle it. The answer
they agreed to has three parts, built in this order.

## The rule

**A control waits, in the page's own look for waiting, only where the server
says the state.** The protocol says when a server's clipboard starts
(Monitor Ready, MS-RDPECLIP 2.2.2.2) and when sound is agreed (MS-RDPEA
2.2.2.2, shown since RD-14). It says nothing of whether a server will take a
resize: MS-RDPEDISP has no acknowledgement, and xrdp at its sign-in window
has the channel open, has sent its capabilities, reads the request and drops
it. So Desktop size is not greyed on a guess. It stays live, and the page
answers the press where the person pressed.

## 1. The desktop's physical size goes with its scale

### What was measured

xrdp 0.10.1 draws its sign-in window for a DPI it works out from millimetres
(`xrdp_login_wnd_get_monitor_dpi`): the primary monitor's `physicalHeight`
from Client Monitor Extended Data, else Client Core Data's
`desktopPhysicalHeight`, and with neither its `default_dpi`, 96. It does not
read `desktopScaleFactor` there. remo sent 0 in both places
(`docs/design/2026-10-30-client-core-data-tail.md`), which the
specification allows: the fields are optional and "MUST be ignored" under
10 mm (MS-RDPBCGR 2.2.1.3.2, 2.2.1.3.10.1). mstsc sends its monitor's size.

The spike (2026-11-16, headless Chrome at a device pixel ratio of 2, a
1280 × 800 CSS window, through the lab's proxy; the hack reverted after):

| | Sent | xrdp's log | Sign-in window, device px |
|---|---|---|---|
| One desktop, 2560 × 1600 at 200 % | 0 × 0 mm | `Using the default_dpi of 96` | 350 × 360 |
| | 338 × 211 mm | `1600 pixels over 211 mm (192 DPI)` | 614 × 630 |
| Two monitors, 2640 × 1666 in all | 0 × 0 mm a monitor | `Using the default_dpi of 96` | 350 × 360 |
| | each monitor's size | `1666 pixels over 220 mm (192 DPI)` | 612 × 630 |

- The other servers draw the same with it. One desktop: both
  gnome-remote-desktops, Windows 11, Windows 10, Server 2025 and Server
  2019 each gave the 2560 × 1600 asked for, and a first screen differed
  from the one without it in 0.28 % of its pixels at most (a clock, a
  taskbar's notices). Two monitors: Fedora's gnome-remote-desktop, Windows
  11 and Server 2019 the same, 0.05 % at most.
- Ubuntu's gnome-remote-desktop put its greeter on the second monitor in
  one of four runs with the sizes sent, and on the first in all five
  without. Its source (46.3) keeps the two fields in its monitor
  configuration and nothing in its layout manager, session or stream reads
  them, so this is taken for the greeter's own variation; it is said here
  because it was seen.
- xrdp's desktop after sign-in does not follow it: the X screen was 2560 ×
  1600 at 96 DPI with and without (`xdpyinfo`, `Xft.dpi`). So on a
  high-resolution screen an xrdp desktop stays small with Use full
  resolution on, and off is what makes it readable. Nothing here changes
  that.

### The rule

A desktop or a monitor asked for with a scale is asked for with its physical
size too: `DisplayScale::physical_size`, `pixels × 25.4 × 100 / (96 × the
desktop scale factor)` millimetres a side, rounded down, so the DPI a
server divides out of it is never under the scale's own (xrdp's division
of 1600 pixels by 211 mm is 192, and by 212 would be 191). 100 % is 96 pixels to the
inch, the reference both ends share: CSS's inch is 96 CSS pixels (CSS Values
and Units 4, 6.2), and the desktop scale factor is the browser's device
pixel ratio in percent. So the size sent is the size the window has by CSS's
inch, which is what the person looks at; it is not the monitor's, which a
page cannot know, and nothing calls it that.

- Client Core Data's `desktopPhysicalWidth` and `desktopPhysicalHeight`
  carry it for the desktop that block asks for, at that block's scale.
- Client Monitor Extended Data's `physicalWidth` and `physicalHeight` carry
  it for each monitor that has a scale.
- A pair goes whole or not at all: when either side would fall outside the
  10 to 10,000 mm a server reads, both are 0.
- With no scale, both are 0 as before, and such a login's bytes are what
  they were. At 100 % the size would say 96 DPI, which is xrdp's default
  and every other server's assumption already.
- MS-RDPEDISP's `PhysicalWidth` and `PhysicalHeight` (2.2.2.2.1) stay 0: a
  mid-session resize was not part of the spike, xrdp refuses one at the
  only window that reads a physical size, and its desktop reads none.

## 2. Desktop size answers the press in its pane

Until now a pick put the control back at the size running (the control
names what runs, never what was asked) and said `Resizing to …` in the
bar's undrawn status line; five seconds with no resize rang the bar's
notice and wrote a line in Logs. A person looking at the list saw nothing.

- While a size is asked for and no resize has come, the asked choice's row
  says under its title `Asking the remote desktop for this size`.
- When the wait ends with no resize, that row says `The remote desktop kept
  its size`, in the warning words' colour, until the next request, the next
  resize, a redirect or the session's end.
- The control still names the size running. The bar's notice and the line
  in Logs stay.
- One rule, `sizeNotes` in `store.mjs`, says which row says what; the rows
  are `choiceList`'s, whose options already carry a line (`data-sub`).
- Nothing says why. The page does not know that it is xrdp's sign-in
  window, and a claim that a later request will be taken is a guess.

Use full resolution asks through the same request, so its change shows the
same two lines under the running choice.

**Revised 2026-12-14, the maintainer's ask:** the line under a row's title
made the row a line taller as it came and went, and every row under it moved
with each pick. So the note stands at the row's end, on the title's line, and
never takes a line of its own (`choiceList`'s `data-note`):

- While a size is asked for, `Asking` beside a turning ring, in the muted
  colour, shown only once 300 ms have gone with no resize. A server that
  answers within that shows nothing at all (Windows says its new desktop in
  30 to 60 ms, SC-40); where the answer takes longer, as gnome-remote-desktop's
  0.4 to 0.8 s in the density spike of 2026-12-08, `Asking` shows for the
  rest of the wait, and xrdp's sign-in window, which drops the request, says
  it until the wait ends.
- When the wait ends with no resize, `Kept its size`, in the warning words'
  colour.
- Each note's whole sentence, `Asking the remote desktop for this size` and
  `The remote desktop kept its size`, is its tooltip and, unseen, part of the
  row's words for a screen reader; the shown words are hidden from one.
- Under reduced motion the ring stands still and the 300 ms still pass before
  `Asking` shows.
- Measured in Chrome at 1280 x 900 and as a phone at 360 x 740: every choice's
  row keeps its height of 42 px with a note in it, and `Fit to browser window`
  with `Kept its size` fits on one line on the phone.

## 3. The clipboard waits until the server starts it

Core already holds every offer back until Monitor Ready
(`ClipboardOffer::NotReady`), and the page had no word of it until a paste
failed.

- Core says a login's first Monitor Ready as `ClipboardEvent::Started`,
  before whatever else that message makes. A later one is a restart, said
  as before by what it drops (`OfferDropped`), and is no second start. The
  wasm hands it on as `{ kind: 'started' }`.
- The page keeps `started` with the session's clipboard: false from a
  login's channel report and from a redirect, true from `started`.
- With the channel and not started, the clipboard button is the audio
  marker's waiting: its arrows in the muted colour, not marked as flowing,
  named `Clipboard not started`; its explanation and the Clipboard topic's
  state line say `The remote desktop has not started its clipboard yet`.
  Where the button shows only when it has something to say, this is not
  one of those things: the session window's Clipboard says it.
- The clipboard's settings stay as they are. They are the connection's and
  apply once the clipboard starts; a paste before that says so, as since
  SC-10.

## What is not done

- Whether a server will take a resize cannot be known before it is asked,
  so nothing is greyed for it.
- An xrdp desktop on a high-resolution screen is drawn at 96 DPI whatever
  is sent (above). Use full resolution off is the remedy the page has.
- Keys' Type text at xrdp's sign-in window is still unmeasured (SC-10).
