# Design: changing the desktop size during a session

Date: 2026-09-22
Status: built on 2026-09-22 (`rdpedisp.rs`, `RdpSession::request_desktop_size`);
"Today" below is the tree before it.
Scope: a new `remo-core/src/protocol/rdpedisp.rs`, its registration in
`protocol/drdynvc.rs`, one method on `RdpSession`, one on `RdpController`, and
the session bar in `static/index.html`.
Spec: [MS-RDPEDISP], Display Update Virtual Channel Extension. Every structure
below is cited to its section and was read from the spec, not recalled.

## Why

`docs/design/2026-09-22-web-client-ui.md` put this out of scope and said it
would get its own design. This is it.

Today the Display choice applies once, at login, and the session bar shows a
marker rather than a control. "Fit to browser window" measures the window at
`doConnect` and never again, so resizing the browser leaves a desktop at the
old size with the page scrolling or letterboxing around it. The only way to
change the size is to disconnect and reconnect, which on the test server means
a full login, a redirect and a second login.

The server-driven half of this already works: a server that changes the desktop
size sends RDPGFX ResetGraphics, which reaches the page as `onResize`, resizes
the canvas and rebuilds the decoder (WASM-08). What is missing is the client
being able to ask.

## What the spike found

Both facts below are from a live session against the GNOME Remote Desktop test
server on 2026-09-22, not from documentation:

- The server offers the channel: `[drdynvc] CREATE_REQ ch=3
  name=Microsoft::Windows::RDS::DisplayControl`.
- It is already open. `drdynvc.rs` answers an unrecognised channel with
  CREATE_RESPONSE status 0 and records it as `DvcChannel::Unknown`, so the
  channel exists and its data is dropped.
- The server sends us 20 bytes on it, which is exactly the size of
  DISPLAYCONTROL_CAPS_PDU (2.2.2.1): an 8-byte header and three 32-bit fields.
  Its display-control support is live, not merely advertised.

What the spike did **not** establish is whether the server acts on a layout
request. Nothing here should be built on the assumption that it does; step 2
below is the first point at which that is known, and it is deliberately the
smallest step that can find out.

## The wire format

All fields are little-endian. A PDU on this channel is a DVC message like any
other, so `drdynvc` fragmentation applies underneath.

**DISPLAYCONTROL_HEADER** (2.2.1.1), 8 bytes, on the front of every PDU:

| field | size | notes |
|---|---|---|
| `Type` | 4 | `DISPLAYCONTROL_PDU_TYPE_MONITOR_LAYOUT` = `0x00000002`, `DISPLAYCONTROL_PDU_TYPE_CAPS` = `0x00000005` |
| `Length` | 4 | the whole PDU, *including* these 8 bytes |

**DISPLAYCONTROL_CAPS_PDU** (2.2.2.1), server to client, 20 bytes: the header,
then `MaxNumMonitors`, `MaxMonitorAreaFactorA`, `MaxMonitorAreaFactorB`. The
spec defines the limit as a product:

> The maximum supported monitor area (in square pixels) is given by
> **MaxNumMonitors** \* **MaxMonitorAreaFactorA** \* **MaxMonitorAreaFactorB**.

**DISPLAYCONTROL_MONITOR_LAYOUT_PDU** (2.2.2.2), client to server: the header,
`MonitorLayoutSize` (4, **MUST be 40**), `NumMonitors` (4), then that many
40-byte entries. "the entire monitor layout MUST be included in the **Monitors**
field even if the configuration of only a single monitor is updated."

**DISPLAYCONTROL_MONITOR_LAYOUT** (2.2.2.2.1), 40 bytes:

| field | size | value we send | why |
|---|---|---|---|
| `Flags` | 4 | `0x00000001` `DISPLAYCONTROL_MONITOR_PRIMARY` | one monitor, so it is the primary |
| `Left` | 4 (i32) | 0 | the primary monitor's corner is always (0, 0) |
| `Top` | 4 (i32) | 0 | as above |
| `Width` | 4 | the requested width | **>= 200, <= 8192, MUST NOT be odd** |
| `Height` | 4 | the requested height | **>= 200, <= 8192**; the spec sets no parity rule here |
| `PhysicalWidth` | 4 | 0 | "MUST be ignored if it is less than 10 mm" — 0 is how you decline to state it |
| `PhysicalHeight` | 4 | 0 | as above |
| `Orientation` | 4 | 0 `ORIENTATION_LANDSCAPE` | the page has no rotation to report |
| `DesktopScaleFactor` | 4 | 0 | ignored unless 100–500 *and* `DeviceScaleFactor` is 100/140/180 |
| `DeviceScaleFactor` | 4 | 0 | as above; sending 0 for both is how you decline the pair |

Note the asymmetry the spec really states: **only `Width` carries the
"MUST NOT be odd" rule.** `store.mjs`'s `displaySize` already rounds *both*
down to even, for a different reason — H.264 4:2:0 has no representation for an
odd dimension, and a server that pads to even leaves the picture on a different
grid from the mouse. Those are two rules with two justifications that happen to
agree on width. Both stay; neither is deleted as redundant, because losing the
codec one would make odd heights legal again.

`displaySize` also clamps to a 640x480 floor where the spec's is 200x200. Ours
is stricter on purpose: 200x200 is a legal desktop and an unusable one. The
spec's limits are what the builder validates against; the page's are what it
offers.

## What the client sends, and when

One monitor, always. Multi-monitor is out of scope (see below).

- **Nothing before the caps arrive.** `MaxNumMonitors` and the area product are
  the server's constraints on what we may send, so a layout PDU built before
  reading them is a guess. The channel is open from early in the session and
  the caps follow it, so this costs nothing in practice.
- **Validate against the caps, then against the spec.** `NumMonitors` (1) must
  not exceed `MaxNumMonitors`, and `Width * Height` must not exceed the product.
  A request that fails either is refused locally with an error the frontend can
  show, rather than sent and silently dropped.
- **Debounce in the frontend, not the core.** A window resize drag fires dozens
  of events; each one is not a PDU. The page waits for the drag to settle
  (300 ms of quiet) and only sends when the settled size differs from the size
  the session is actually running at.
- **Ask once, then wait.** There is no acknowledgement in this protocol. The
  answer, when there is one, arrives as RDPGFX ResetGraphics on the graphics
  channel and comes out at `RdpEvent::Resize`.

## Showing the result, not the request

This is the rule from `CLAUDE.md` ("never claim more than the spec grants"),
and here it points the other way from the `prefer-software` case. There the
result was unobservable, so the page had to name the request. Here the result
*is* observable — ResetGraphics says what the server actually did — so the page
must name the result.

So: the session bar's size control shows the size the session is running at,
updated from `onResize`. Choosing a new size sends a request and changes
nothing on screen. If the server refuses, or clamps to something else, the
control goes on showing the truth and the user can see their choice did not
take. It must never optimistically display the number that was asked for.

## The page

The marker in the session bar becomes the same `<select>` the
connect card has, built from `DISPLAY_CHOICES`, which is what the agreed mockup
shows. Changing it requests that size. With "Fit to browser window" selected, a
debounced `window.onresize` requests the new viewport, so the desktop follows
the window; with a fixed size selected, resizing the window does nothing, which
is the point of choosing a fixed size.

## Testing

`rdpedisp.rs` is a parser and a builder over bytes, so it gets what every other
one here gets: unit tests from spec-derived examples, a `proptest` property
that arbitrary bytes never panic the caps parser and never allocate
unboundedly, and a round-trip property over generated sizes. Specifically:

- the caps parser rejects a short PDU, a wrong `Type`, and a `Length` that
  disagrees with the buffer;
- the layout builder emits `MonitorLayoutSize` = 40 and a 40-byte entry, and a
  built PDU's `Length` equals its real length;
- a request is refused for an odd width, for either dimension outside
  200..=8192, for an area over the caps product, and before any caps arrived;
- the guard that matters most: **a session with no display-control channel
  refuses the request rather than dropping it**, because a silent no-op here
  would look exactly like a server that ignored us.

The page's debounce is a pure function of (events, clock) and is tested in
`static/*.test.mjs` without a window.

## Order of work

1. **`rdpedisp.rs`**: the header, the caps parser, the layout builder, the
   validation. No wiring. Ends green with tests only.
2. **Wire it up and find out.** Recognise the channel by name in `drdynvc`,
   keep the caps, add `RdpSession::request_desktop_size`, and send one layout
   PDU by hand against the test server. This is the step that establishes
   whether GNOME Remote Desktop honours a request, and it is deliberately the
   smallest step that can. **If it does not, stop here and record it** —
   everything below is UI for a feature that would not work.
3. **`RdpController::request_desktop_size`** through the input channel, the way
   every other input event crosses.
4. **The session bar**: the marker becomes a select, driven by `onResize`.
5. **Fit to browser window**, with the debounce.

Steps 1 and 2 are the design's real risk. 3 to 5 are ordinary.

## Out of scope

- **Multiple monitors.** The PDU carries an array and the page has one canvas.
- **Scale factors.** `DesktopScaleFactor`/`DeviceScaleFactor` would let a
  HiDPI browser ask for a HiDPI desktop. It is a real improvement and a
  separate one; both are sent as 0 here, which the spec reads as "ignore".
- **Orientation.** Sent as landscape.
- **Reacting to the caps in the UI.** If the server's maximum area rules out a
  size the page offers, this design refuses the request when it is made rather
  than removing the option from the list beforehand.
