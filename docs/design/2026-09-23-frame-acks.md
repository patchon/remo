# Design: acknowledge an RDPGFX frame when it has been decoded

Date: 2026-09-23
Status: built
Scope: `remo-core` (RDPGFX, `RdpSession`, `LoginOptions`), `remo-wasm`, the page.
The live harness, which decodes nothing, is unchanged: see "Who needs it" below.

## The rule

MS-RDPEGFX 2.2.2.13: RDPGFX_FRAME_ACKNOWLEDGE_PDU "is sent by the client to indicate to
the server that a logical frame of graphics commands has been successfully decoded". Core
sent it when END_FRAME arrived, before any decoder had seen the frame.

## What the server does with it, measured

Spiked 2026-09-23 against GNOME Remote Desktop, in a logged-in session showing a
60 fps GStreamer test pattern full screen, from a client on the raw-H.264 path. The
spike stood in a decoder of a fixed cost per frame and either acknowledged at END_FRAME,
as core did, or when that decoder finished the frame. 20 s each:

| decoder | ack | frames/s sent | latency mean / max | behind at the end |
|---|---|---|---|---|
| none | at END_FRAME | 58.6 | 0 / 0 | 0 frames |
| 50 ms | at END_FRAME | 58.8 | 19,553 ms / 39,103 ms | 782 frames |
| 50 ms | when decoded | 19.8 | 85 ms / 92 ms | 2 frames |
| 10 ms | when decoded | 58.6 | 10 ms / 16 ms | 1 frame |

GNOME Remote Desktop paces itself by the acknowledgements. Acknowledging on arrival tells it a slow
decoder is keeping up, so the backlog grows without bound: after 20 s the picture on
screen was 39 s old. Acknowledging when decoded brings it down to the decoder's rate
with the latency held under 100 ms, and costs nothing when the decoder is fast. (Its
`queueDepth` field it ignores; that was measured on 2026-09-22 and is why this does not
touch it.)

## Who needs it

- **The browser does.** Core hands it raw H.264 and the page's `VideoDecoder` works
  asynchronously, so the acknowledgement went out before the frame was decoded, which is
  the 782-frame row above for any browser slower than the server.
- **The live harness does not.** It decodes nothing, so a frame acknowledged at
  END_FRAME, once core has handed its pictures on, is the first row above, and GNOME Remote Desktop keeps
  sending. It keeps acknowledging at END_FRAME.

## The design

1. `LoginOptions::ack_frames_when_decoded`, off by default. With it on, RDPGFX does not
   acknowledge a frame that produced raw H.264 at END_FRAME; it waits until the
   frontend has reported each of that frame's H.264 events through
   `RdpSession::frame_decoded(frame_id)`. A frame that produced none is acknowledged at
   END_FRAME, as before: there is nothing else to wait for.
2. `H264NalEvent::frame_id` says which frame an event belongs to.
3. The acknowledgements that become due are sent at the start of the next
   `recv_event`, as the fast-path frame acknowledgements already are, so
   `frame_decoded` is a plain call and cannot be cancelled half-way.
4. The frontend must report **every** event, whatever became of it: decoded, dropped
   before the first keyframe, rejected by the decoder, or lost to a decoder reset. An
   event never reported leaves its frame unacknowledged, and GNOME Remote Desktop stops sending: a
   frozen screen. Core also bounds the frames it waits for, and acknowledges the oldest
   past the bound with a warning, so a frontend bug costs back-pressure rather than
   memory; GNOME Remote Desktop stops sending long before the bound is reached.
5. A report can reach core before its frame's END_FRAME. Nothing in MS-RDPEGFX keeps a
   frame's PDUs in one message, and `recv_event` hands an H.264 event out as soon as
   the message carrying it has been read, so when END_FRAME comes in a later message a
   page that drops the event on the spot reports it first. Core counts such reports
   against the frame still open and waits at END_FRAME only for the rest. GNOME Remote Desktop sends a
   frame in one message, so this was found by review rather than against the server.

## Checked again on a high-RTT path (2026-10-30)

`docs/design/2026-10-30-ack-at-receipt-spike.md`: acknowledging on receipt
instead, on a path with a 100 or 200 ms round trip, gave the same decoded and
painted rates, queue depth and key-to-picture times as acknowledging when
decoded. The rule above stands for the slow decoder it was made for, and
costs nothing on a slow path.
