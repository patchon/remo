# A frame shown whole

Decided 2026-11-18, found by the test suite (`docs/design/2026-11-17-the-test-suite.md`,
24), SC-25 of `docs/audit/2026-11-16-server-compatibility.md`. The rule is in
`CLAUDE.md`, Events.

## What was wrong

Core handed on what it painted as each graphics message was read, whether or
not a frame was open, and the page drew each bitmap as it came. A server that
spreads one frame over several messages had the page show the frame in part,
until the rest came: on a scrolled page, part of the page at the new place and
part at the old.

The suite's motion check (the suite's design, 24) replays a recording at its
own pace and reads the page's whole canvas at every animation frame. On
master `0045e99`, the scrolled page under a video (the check's own run for
xrdp and Server 2016, the spike before it for the two GNOMEs):

| Recording | Pictures the page showed | Two frames in one |
|---|---|---|
| xrdp | 538 | 0 |
| gnome-remote-desktop, Ubuntu | 649 | 0 |
| gnome-remote-desktop, Fedora | 674 | 0 |
| Windows Server 2016 | 802 | 273 |

Each of Server 2016's that the spike kept was, pixel for pixel, the frame
before it or the frame after it, and nothing else: one frame drawn in part.
They stayed up a median 17 ms and at most 42 ms, so half of them for longer
than a display refresh: a person sees them. FreeRDP showed none of them,
since it copies its surfaces to the screen at END_FRAME. With the fix, 0 of
528.

## What the specification says

MS-RDPEGFX 3.3.5.12: "Once the RDPGFX_END_FRAME_PDU message has been
successfully decoded, the client MUST copy the contents of every updated
off-screen surface that is present in the Surface to Output Mapping (section
3.3.1.8) ADM element to the Graphics Output Buffer (section 3.3.1.7) ADM
element." And 3.3.1.7: "The Graphics Output Buffer ADM element is the end-user
visible output bitmap." What a frame paints reaches the screen when the frame
ends, not before.

## What core does now

- What a command paints onto a mapped surface while a frame is open is kept by
  the graphics handler (`frame_bitmaps`) rather than handed on, in the order
  painted, and goes out with the message whose END_FRAME ends the frame. The
  pixels of a picture read back (H.264 on a surface core composes) are kept
  the same way, since they are part of its frame; since 2026-11-20 such a
  picture is kept by the page instead, and the step that shows it is held
  with the frame's bitmaps, in its place among them
  (`docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md`).
- What a message paints outside any frame goes out with the message, as
  before: the specification names no frame there, and core counts such a
  message as one picture already.
- A frame whose END_FRAME never comes goes out at the next START_FRAME, as its
  held H.264 events do; frames "SHOULD NOT be nested" (3.2.5.11), and what a
  client does with one left open is this client's choice.
- A ResetGraphics in an open frame drops what the frame held: the surfaces it
  was painted on are gone, and the desktop with them.
- At most `MAX_FRAME_HELD_BYTES` (128 MiB, two 4K monitors repainted with room
  to spare) is held; past it, what is held goes out at once, said once a
  channel. That shows a frame in part, as before, rather than holding memory
  without bound for a server that never ends its frames.
- H.264 the frontend draws itself (a surface of H.264 alone) is handed on as it
  comes, as before: its picture is shown a decode and an animation frame
  later in any case, and holding it would only add to that.

## What it costs

A frame's first bitmaps wait for its last message, so they reach the screen
later by the frame's own spread, which is the time the server took to send
the frame; the frame as a whole is shown when it was before, at its last
part. `make suite_lag` times each count of the stage's clock from the moment
the replay sends the message that brings it, which core now takes as the
frame's end, so the page's own share stays what it measures. Memory: one
frame's bitmaps, which before went out a message at a time.

## Not handled specially

A surface painted and deleted within one frame: its bitmaps are held and go
out at END_FRAME as painted, where by 3.3.5.12 a surface gone is copied
nowhere. No server in the lab does it.
