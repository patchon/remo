#!/usr/bin/env python3
"""A TCP relay that impairs the path, in user space: one-way delay, jitter,
a bandwidth cap and, with --control, stalls on command, for measuring the
client over a slow link without root. Listens on --listen, connects each
client to --to.

    python3 netem_relay.py --listen 127.0.0.1:3390 --to 127.0.0.1:3389 --delay-ms 50 --jitter-ms 5 --kbit 20000

--up-kbit caps what the client sends alone, as a home connection's uplink is
the slower way: in front of the proxy it is how a pasted text is made to take
longer than gnome-remote-desktop waits for one
(docs/design/2026-11-24-a-text-that-arrives-late.md). --down-kbit caps what
the client is sent alone: in front of the proxy it is a downlink that a burst
of pictures fills ahead of the sound
(docs/design/2026-12-11-a-paste-that-cuts-the-sound.md).

With --control it reads commands from standard input, a line each: `stall MS`
holds every byte both ways from now for MS milliseconds, as a path that stops
and comes back does (what arrives meanwhile goes on when it ends, in order),
and the relay says `stalled MS` on standard output as it begins. `stall-down
MS` holds what the client is sent on the connections open now, and on no
connection opened after, as a TCP connection that lived through a sleep is
held by its server's retransmission backoff while a new one is not
(docs/design/2026-12-20-a-wake-check.md); the relay says `stalled-down MS`.
"""

import argparse
import asyncio
import contextlib
import logging
import os
import random
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harness_log  # beside this file, found through the path above

log = logging.getLogger(__name__)

# How many chunks may wait in one direction before the relay stops reading:
# with a cap far below what the sender offers, the sender is held back rather
# than everything it sends kept here.
QUEUED_CHUNKS = 256

# Until when every byte is held, both ways (`stall MS`, monotonic seconds).
held = {"until": 0.0}

# Each open connection's own hold of what its client is sent (`stall-down
# MS`): a connection opened after the command has a hold of its own, not held.
down_holds = set()


class Hold:
    """Until when one connection's direction is held (monotonic seconds)."""

    def __init__(self):
        self.until = 0.0


async def pipe(reader, writer, delay, jitter, bps, stats, name, own=None):
    # A delay line: each chunk is stamped as it arrives and leaves when its
    # time has come, in the order it came, and no faster than the cap lets
    # bytes through (a token bucket that borrows). Reading goes on while a
    # chunk waits: until 2026-11-17 the next was read only once the one
    # before had been sent, so a steady stream was held for up to twice the
    # delay asked (a replay timed through it read 298 ms at the median for
    # 150 asked, where the page alone took 12).
    waiting = asyncio.Queue(maxsize=QUEUED_CHUNKS)

    async def take():
        send_at = time.monotonic()
        last = 0.0
        try:
            while True:
                data = await reader.read(65536)
                if not data:
                    break
                now = time.monotonic()
                due = (
                    now
                    + delay / 1000
                    + (random.uniform(-jitter, jitter) / 1000 if jitter else 0)
                )
                if bps:
                    send_at = max(send_at, now) + len(data) * 8 / bps
                    due = max(due, send_at)
                # Jitter moves a chunk's time, never its place in the stream.
                last = due = max(due, last)
                await waiting.put((due, data))
        except (ConnectionResetError, BrokenPipeError):
            pass
        finally:
            await waiting.put(None)

    async def give():
        while True:
            item = await waiting.get()
            if item is None:
                break
            due, data = item
            # Again after each wait: a stall can begin, or grow, while a chunk
            # waits, the relay's or this connection's own.
            while (
                wait := max(due, held["until"], own.until if own else 0.0)
                - time.monotonic()
            ) > 0:
                await asyncio.sleep(wait)
            writer.write(data)
            await writer.drain()
            stats[name] += len(data)

    taking = asyncio.ensure_future(take())
    try:
        await give()
    except (ConnectionResetError, BrokenPipeError, asyncio.CancelledError):
        pass
    finally:
        taking.cancel()
        with contextlib.suppress(OSError):
            writer.close()


async def handle(args, reader, writer):
    host, port = args.to.rsplit(":", 1)
    try:
        up_r, up_w = await asyncio.open_connection(host, int(port))
    except OSError as e:
        log.warning("connect to %s failed: %s", args.to, e)
        writer.close()
        return
    stats = {"up": 0, "down": 0}
    t0 = time.monotonic()
    log.debug("session from %s", writer.get_extra_info("peername"))
    down = Hold()
    down_holds.add(down)
    try:
        await asyncio.gather(
            pipe(
                reader,
                up_w,
                args.delay_ms,
                args.jitter_ms,
                cap_bps(args.kbit, args.up_kbit),
                stats,
                "up",
            ),
            pipe(
                up_r,
                writer,
                args.delay_ms,
                args.jitter_ms,
                cap_bps(args.kbit, args.down_kbit),
                stats,
                "down",
                down,
            ),
        )
    finally:
        down_holds.discard(down)
    log.info(
        "session %.1fs up %d down %d bytes",
        time.monotonic() - t0,
        stats["up"],
        stats["down"],
    )


def cap_bps(kbit, own_kbit):
    """One direction's cap in bits a second, 0 for none: its own where it has one, else both ways'.

    >>> cap_bps(0, 0), cap_bps(20000, 0), cap_bps(20000, 10000), cap_bps(0, 2000)
    (0, 20000000, 10000000, 2000000)
    """
    return int((own_kbit or kbit or 0) * 1000)


async def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--listen", default="127.0.0.1:3390")
    ap.add_argument("--to", default="127.0.0.1:3389")
    ap.add_argument(
        "--delay-ms",
        type=float,
        default=0,
        help="one-way delay, so RTT is twice this",
    )
    ap.add_argument("--jitter-ms", type=float, default=0)
    ap.add_argument(
        "--kbit", type=float, default=0, help="cap each direction at this rate"
    )
    ap.add_argument(
        "--up-kbit",
        type=float,
        default=0,
        help="cap what the client sends at this rate, whatever --kbit says of the other way",
    )
    ap.add_argument(
        "--down-kbit",
        type=float,
        default=0,
        help="cap what the client is sent at this rate, whatever --kbit says of the other way",
    )
    ap.add_argument(
        "--control",
        action="store_true",
        help="read commands from standard input, a line each: `stall MS` holds both ways for MS "
        "ms, `stall-down MS` what the client is sent on the connections open now",
    )
    ap.add_argument(
        "-v",
        "--verbose",
        action="store_true",
        help="say each connection at DEBUG",
    )
    args = ap.parse_args()
    harness_log.setup(args.verbose)
    host, port = args.listen.rsplit(":", 1)
    server = await asyncio.start_server(
        lambda r, w: handle(args, r, w), host, int(port)
    )
    log.info(
        "relay %s -> %s delay %g ms jitter %g ms, up %g kbit/s, down %g kbit/s (0 for no cap)",
        args.listen,
        args.to,
        args.delay_ms,
        args.jitter_ms,
        args.up_kbit or args.kbit,
        args.down_kbit or args.kbit,
    )
    if args.control:
        asyncio.ensure_future(control())
    async with server:
        await server.serve_forever()


def command_of(line):
    """The stall a command line asks the relay for, as (its word, its milliseconds), or None.

    >>> command_of('stall 1500\\n'), command_of('stall-down 0.5'), command_of('stall')
    (('stall', 1500.0), ('stall-down', 0.5), None)
    >>> command_of('go 3'), command_of('stall -1'), command_of('stall-up 2')
    (None, None, None)
    """
    word, _, rest = line.strip().partition(" ")
    try:
        ms = float(rest)
    except ValueError:
        return None
    if word not in ("stall", "stall-down") or ms < 0:
        return None
    return word, ms


async def control():
    """Take `stall MS` and `stall-down MS` from standard input until it ends."""
    reader = asyncio.StreamReader()
    await asyncio.get_running_loop().connect_read_pipe(
        lambda: asyncio.StreamReaderProtocol(reader), sys.stdin
    )
    while line := (await reader.readline()).decode():
        command = command_of(line)
        if command is None:
            log.warning("not a command: %r", line.strip()[:40])
            continue
        word, ms = command
        until = time.monotonic() + ms / 1000
        if word == "stall":
            held["until"] = max(held["until"], until)
            print(f"stalled {ms:g}", flush=True)
        else:
            for hold in down_holds:
                hold.until = max(hold.until, until)
            print(f"stalled-down {ms:g}", flush=True)


if __name__ == "__main__":
    asyncio.run(main())
