# Design: multiple monitors

Date: 2026-09-23
Status: built, and checked on two real displays on 2026-09-24
and 25 with a client since removed ("What two real displays showed")
Scope: `remo-core`: RDPGFX's surfaces and layout requests. The local displays were placed
as monitors by the client since removed, whose placement moved into core's
`display::monitors` on 2026-09-26. The browser's monitors are
`docs/design/2026-09-25-browser-multi-monitor.md`, built on this.

## What the server does, measured

Spiked 2026-09-23 against GNOME Remote Desktop, from a client since removed on an arm64
Mac, with a two-monitor layout sent over MS-RDPEDISP (2.2.2.2) after login: the client's
window at 2600x1600 as the primary at (0, 0) and a 1920x1080 monitor at (2600, 0).

- GNOME Remote Desktop honours it in about 190 ms.
- The RDPGFX ResetGraphics (MS-RDPEGFX 2.2.2.14) that answers it gives the bounding
  box, 4520x1600, and echoes the monitor list: monitor 0 at 0,0-2599,1599 with
  `MONITOR_PRIMARY`, monitor 1 at 2600,0-4519,1079.
- **One surface per monitor**: CreateSurface 1 (2600x1600) mapped at (0, 0), then
  CreateSurface 2 (1920x1080) mapped at (2600, 0), each with **its own H.264 stream**.

So the two streams are decoded apart: fed to one decoder, they break each other's
reference frames (in the spike, 15 frames in all, one of them from the second surface).
Multi-monitor therefore starts in core: every H.264 event names its surface
(`H264NalEvent::surface_id`), and a frontend gives each surface a decoder of its own.

Three more spikes, later the same day, with each stream decoded on its own:

- **The layout can go out at login.** Client Monitor Data (MS-RDPBCGR 2.2.1.3.6) in the
  Connect Initial, a 1600x1000 primary and a 1280x720 monitor to its right, and the
  user session's first ResetGraphics already listed both, after GNOME Remote Desktop's system-to-user
  redirect. That is better than asking over MS-RDPEDISP after every login: the first
  frame is right and the handover needs nothing. GNOME Remote Desktop's RDP_NEG_RSP advertises
  `EXTENDED_CLIENT_DATA_SUPPORTED` (flags 0x0b), without which the block MUST NOT be
  sent.
- **A monitor whose height is not a multiple of 64 is drawn through a second
  surface.** GNOME Remote Desktop encodes into an unmapped surface padded to 64 rows (1600x1024 for
  1000, 1280x768 for 720) and SurfaceToSurface's the picture into the mapped one. Placed
  at the unmapped surface's own origin, (0, 0), its frames put the second monitor's
  picture over the first. Fixed: such a frame goes where the copy shows its
  surface (`Surface::shown_at`).
- **Per-monitor scale is not settled.** A 200% primary and a 100% second monitor, sent
  in Client Monitor Extended Data (2.2.1.3.10): the primary came back at 200%, but the
  second monitor shows an empty greeter before login, so there was nothing on it to
  measure. Settled on 2026-09-24 with a real second display: GNOME Remote Desktop honours it (below).

## Decision (made 2026-09-23)

**Each monitor at its own display's density**: device pixels and a matching
`DesktopScaleFactor` per monitor (MS-RDPEDISP 2.2.2.2.1 carries one per monitor), the
Retina at 200% beside an external display at 100%. **Open question**, spiked before it
is built: does GNOME Remote Desktop honour different scales on different monitors? If not, every monitor
gets the primary's scale and this is recorded here.

## Order of work

1. **Core, asking for a layout.** `RdpSession::request_monitor_layout(&[Monitor])`
   beside `request_desktop_size`, through `build_monitor_layout`, and the ResetGraphics
   monitor list reported with `RdpEvent::Resize`, so a frontend draws the layout the
   server chose and not the one it asked for. Then, after the spikes above,
   `LoginOptions::monitors` (a checked `MonitorLayout`) to ask at login, and the
   unmapped-surface placement fix.
2. Docs: README, CLAUDE.md and todo.md.

## What two real displays showed (2026-09-24 and 25)

A Mac laptop's built-in Retina display at 2x and an external display
at 1x beside it, macOS with "Displays have separate Spaces", against GNOME Remote Desktop
in a logged-in GNOME session. The client, the one since removed, showed each monitor in a
full-screen native macOS window on its display.

- **Per-monitor scale is honoured.** Text is sharp on both monitors, the Retina one at
  200% and the external display at 100%. A window dragged from one monitor to the other is blurry
  while it straddles the edge and sharp the moment it is dropped: GNOME draws a window
  at one monitor's scale at a time, so that is the remote desktop, not the client.
- **The notch.** On a laptop with a notch the full-screen window is 1800x1130 points from y = 39,
  not the display's 1800x1169: macOS keeps it below the notch. Asked for at the
  display's size, the monitor was squeezed into the window. So the monitors are the
  windows, once they have settled, and which displays touch is still read from the
  displays' own edges: fixed then in the removed client, and today
  `display_control_monitors` and `LocalDisplay`'s `window` in core's `display::monitors`.
  GNOME Remote Desktop honoured the result: the external display's monitor at (3600, -78), its top
  39 points above the laptop window's.
- **A drag stopped at the border.** While a button is held, the system sends a drag's
  pointer events to the window the press began in, past its edge, so a remote window
  could not be dragged onto the other monitor. Each pointer event goes to the window it
  is over, in that window's pixels: fixed then in the removed client, and
  today `retarget_pointer` in core's `display::monitors`.
- **The pointer came out tiny on the external display.** GNOME Remote Desktop draws each pointer image at the scale
  of the monitor it thinks the pointer is on, 64x64 at 200% and 32x32 at 100%, and
  applications can hand it one drawn for the other monitor (a terminal did, after its
  window moved). So each image is sized when it is shown, for the monitor where the
  pointer last was, and one that fits the session's usual size only at another
  monitor's ratio is taken as drawn for that monitor: fixed then in the removed client,
  and today `ratio_for` and `PointerCache` in core's `display::pointer`.

**Not the client: a terminal flashes one frame at the old scale.** Dragging its window
between the monitors made its text jump bigger for a moment. Recorded from the H.264
GNOME Remote Desktop sent (2026-09-25), the frame after the drop onto the 100% external display has the terminal's text at
twice its size inside an unchanged window frame, and the next one, 14 ms later, is
right and carries the terminal's "79 x 26" resize overlay, which stays up for 750 ms
(`resize-overlay-duration`). Onto the 200% laptop it is the mirror image, one frame of
half-size text. So the terminal draws one frame with the old scale's font after GNOME moves it
to the new scale; the client draws what it is sent, and other applications did not do
it. `resize-overlay = never` in the terminal's config drops the overlay.
