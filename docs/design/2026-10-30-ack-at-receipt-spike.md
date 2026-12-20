# Spike: acknowledge a frame on receipt on a high-RTT path?

Date: 2026-10-30
Status: spike, run the same day; the answer is no, and nothing changed.
Scope: `remo-wasm`'s `ack_frames_when_decoded` (one line in `login.rs`),
nothing else; the hack was built in a worktree of its own and the worktree
deleted, so no commit carries it.

## The question

`docs/design/2026-09-23-frame-acks.md` acknowledges an RDPGFX frame when the
page's `VideoDecoder` has output it, not when core has read it, because GNOME Remote Desktop
paces itself by the acknowledgements and a slow decoder acknowledged on
arrival let the backlog grow without bound (39 s behind after 20 s). That
was measured on loopback, where the acknowledgement's own trip is nothing.

On the test phone over the mobile network the picture ran at 30–57
pictures a second where the LAN gave 60, with the pictures arriving in
clumps (measured 2026-10-30). The round trip there is 50–200 ms. The
acknowledgement GNOME Remote Desktop waits for leaves the browser one decode later than it
could: the decode (5–8 ms on the phone, 2–10 ms here) plus the wait until
core's next `recv_event` sends what is due. Is that what holds the rate
down, or is it the path?

**Does acknowledging on receipt, which lets GNOME Remote Desktop send the next frame a decode
earlier, raise the picture rate on a path with a 100 or 200 ms round trip,
and what does it do to the latency and the queue?**

## What was measured

Two builds of the page, differing in one line of `remo-wasm/src/login.rs`:

- **decoded** (master of 2026-10-30): `options.ack_frames_when_decoded = true`;
- **receipt** (the hack): `false`, so core acknowledges at END_FRAME as the
  live harness is acknowledged.

Each against testhost's GNOME Remote Desktop through `tools/netem_relay.py` on 127.0.0.1:3390
with a one-way delay of 50 ms and then 100 ms (round trips of 100 and
200 ms, as the phone's), each with `tools/perf_session.py` at 1280 × 800,
`--wait-scale 2`, the proxy on 127.0.0.1:9000 serving the build. The runs
went one at a time with nothing else measured meanwhile, and the decoded
build's two earlier runs (`run_rtt100`, `run_rtt200`, 18.8 s scroll
windows) are kept as its spread.

From each run's `results.json`: the scroll window's frames `decoded` over
its seconds and `fps_painted` (the presenter paints the latest frame an
animation frame has, so frames that arrive together count once),
`queue_max` (the inbound queue's depth: how far the page fell behind the
socket); the typing window's `key_to_decoded_picture_ms` p50 and p90; and
the hover's reaction times (two spots, one slow to react and one fast).

## The decision rule, written before the runs

- **Yes**, worth a design: receipt gives at least 15 % more decoded frames
  in the scroll window at either round trip, with the typing p90 no worse
  by more than 10 ms and `queue_max` no higher than 4. Then a mode is
  designed, not this hack: acknowledging on receipt while the decoder keeps
  up and falling back to acknowledging when decoded as the queue grows, with
  the frame-acks design's 50 ms decoder as its test.
- **No**: the rate is the path's, not the acknowledgement's. The numbers go
  into this note, the hack is reverted, and the frame-acks design stands as
  it is.

## Numbers

Scroll windows of 20.6 s (the earlier two of 18.8 s), 4.1–4.8 MB
received in each.

| build | round trip | decoded / s | painted / s | queue max | key → picture p50 / p90 ms | hover ms |
|---|---|---|---|---|---|---|
| decoded, earlier | 100 ms | 39.5 | 23.3 | 2 | 64 / 90 | 718, 197, 712, 159, 741, 173, 700 |
| decoded | 100 ms | 36.8 | 26.4 | 2 | 56 / 84 | 686, 149, 736, 155, 669, 197, 691 |
| decoded, again | 100 ms | 37.2 | 26.3 | 2 | 59 / 84 | 707, 130, 674, 186, 696, 172, 654 |
| **receipt** | 100 ms | 36.6 | 25.7 | 2 | 56 / 82 | 689, 193, 729, 173, 677, 153, 732 |
| decoded, earlier | 200 ms | 34.8 | 16.8 | 5 | 73 / 156 | 838, 388, 887, 381, 908, 400, 912 |
| decoded | 200 ms | 31.6 | 15.3 | 5 | 73 / 155 | 815, 394, 901, 392, 897, 402, 904 |
| **receipt** | 200 ms | 28.1 | 14.3 | 5 | 74 / 152 | 903, 405, 908, 395, 902, 396, 898 |

The first receipt run at 100 ms is not in the table: the harness's scroll
command went into GNOME's Activities search instead of the terminal (its
screenshot shows the command in the search field), so its window received
0.7 MB of a spinner and its hover saw nothing. The pair was run again.

## The answer: no

Acknowledging on receipt gave 1 % fewer decoded frames at 100 ms and 11 %
fewer at 200 ms, where the decoded build's own runs at 200 ms differ by
10 %; the painted rate, the queue's depth and the key-to-picture times are
the same to the millisecond. The decode is 2–10 ms against a round trip of
100–200 ms, and GNOME Remote Desktop keeps enough frames in flight that the acknowledgement's
few milliseconds do not show. The frame-acks design stands as it is, and
the hack went with its worktree.

What the runs say besides: at a 100 ms round trip the browser decodes 37
frames a second and paints 26, since frames arrive in clumps that supersede
one another within one animation frame; at 200 ms the server sends 28–35 a
second and 15 are painted, with a queue of 5. Both are the path's. The
phone's rate over the mobile network is a matter for that path, which no
acknowledgement timing changes.
