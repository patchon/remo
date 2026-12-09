#!/usr/bin/env python3
"""The tools' one logger: the `harness:` lines a run prints, through `logging`.

A tool that drives a browser or relays a connection writes what it does at
INFO and what explains it (each DevTools call, each wait, each socket) at
DEBUG, which its `--verbose` shows. The lines keep the shape the headless loop
and `docs/testing/test-server.md` read, `<seconds since the start> harness: <text>`,
with the stamp added by a filter and the format a plain format string (the
review's 3I: standard levels, no formatter of our own). A run's console log,
where the page's own lines go, gets the same lines at DEBUG and above beside
them (`add_console`), so one file holds the whole run.

    >>> import io, logging
    >>> out = io.StringIO()
    >>> logger = setup(verbose=False, stream=out)
    >>> logging.info("connect pressed")
    >>> logging.debug("cdp Runtime.evaluate")
    >>> out.getvalue().endswith(" harness: connect pressed\\n")
    True
    >>> "cdp" in out.getvalue()
    False
    >>> setup(verbose=True, stream=out) is logger
    True
    >>> logging.debug("cdp Runtime.evaluate")
    >>> out.getvalue().endswith(" harness: cdp Runtime.evaluate\\n")
    True
"""

import logging
import sys
import time

FORMAT = "%(stamp)s harness: %(message)s"

_start = None


def start():
    """The run's start, set once: the clock every stamp counts from."""
    global _start  # the one clock of the run
    if _start is None:
        _start = time.monotonic()
    return _start


def stamp():
    """The seconds since `start()`, eight wide with three decimals, as the harness
    has always stamped its lines and the page's.

    >>> import re
    >>> bool(re.fullmatch(r" *\\d+\\.\\d{3}", stamp()))
    True
    """
    return "%8.3f" % (time.monotonic() - start())


class Stamp(logging.Filter):
    """Gives each record its `stamp`, so the format string can name it.

    >>> record = logging.LogRecord("x", logging.INFO, "", 0, "hello", None, None)
    >>> Stamp().filter(record)
    True
    >>> record.stamp == stamp()[:4] + record.stamp[4:]
    True
    """

    def filter(self, record):
        record.stamp = stamp()
        return True


def _handler(stream, level):
    handler = logging.StreamHandler(stream)
    handler.setLevel(level)
    handler.setFormatter(logging.Formatter(FORMAT))
    handler.addFilter(Stamp())
    return handler


def setup(verbose=False, stream=None):
    """Configure the root logger once for a run: INFO to `stream` (stdout by
    default), DEBUG too with `verbose`. Called again, it adjusts the level and
    keeps the handler; nothing else configures logging in the tools.
    """
    start()
    root = logging.getLogger()
    root.setLevel(logging.DEBUG)
    level = logging.DEBUG if verbose else logging.INFO
    target = sys.stdout if stream is None else stream
    for handler in root.handlers:
        if getattr(handler, "_harness_stream", None) is target:
            handler.setLevel(level)
            return root
    handler = _handler(target, level)
    handler._harness_stream = target  # our own mark on our own handler
    root.addHandler(handler)
    return root


def add_console(console):
    """Write every line, DEBUG and above, into `console` as well: a run's
    console log, beside the page's own lines, which the page writes with
    `stamp()` so the two read in one time.

    >>> import io, logging
    >>> console = io.StringIO()
    >>> setup(stream=io.StringIO())
    <RootLogger root (DEBUG)>
    >>> add_console(console)
    >>> logging.debug("event Page.loadEventFired")
    >>> console.getvalue().endswith(" harness: event Page.loadEventFired\\n")
    True
    """
    logging.getLogger().addHandler(_handler(console, logging.DEBUG))
