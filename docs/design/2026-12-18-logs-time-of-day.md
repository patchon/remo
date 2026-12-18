# Logs by the time of day

Decided 2026-12-18, the maintainer's ask: "i cant see the timestamp of the log, just the time
since the logs started, lets make a button that can switch between the elapsed time and the
time when the log message actually arrived". Logs is `docs/design/2026-10-29-one-log.md`'s and
`docs/design/2026-11-13-logs-on-a-phone.md`'s; this adds to them.

## 1. Why

A Logs line says its time since Connect, or since the page's load for the lines before one
(`+12.345 s`). That says how an attempt ran, but not when something happened. To read a line
beside something else, the proxy's journal, a clock on the wall, "it happened at 16:07", you
need the time of day. The same evening the maintainer read the `let go of ShiftLeft and
MetaLeft` lines (`docs/design/2026-12-18-a-modifier-the-browser-never-let-go.md`) and could
not tell when they had come.

## 2. The rule

- **Each line keeps the wall clock's time as it is written** (`connectLog`'s `at`), beside its
  time since the log began (`ms`). The time of day is read off `Date.now()` for each line.
  It is never the log's start plus the elapsed time: `performance.now()` is a monotonic clock,
  and the wall clock can move apart from it, for example after the computer slept or its clock
  was set again.
- **Logs has a button that switches the time column** between the two (`#detailsClock`, a
  clock, `aria-pressed` while it shows the time of day, named `Time of day`). It sits in the
  tools' row after Copy and before Newest first, so the three buttons that change how the log
  reads stand together. Like Newest first and Wrap lines it is this browser's setting
  (`debugClock` in `remo.prefs`). It is off by default, which shows the elapsed time as before,
  and is stored only when on.
- **The time of day is written `16:08:06.123`**: this computer's local time, 24 hours, to the
  millisecond (`formatClockTime`, from the offset of the line's own moment, so a line from
  before a change to or from summer time keeps its own). Monitor's clock follows the
  browser's locale, but a log line is read beside the proxy's journal and needs its
  milliseconds, so Logs uses one fixed form. A line with no time of day shows none.
- **Hovering a time shows the other half**: each time cell's title is the line's date and time
  of day and its elapsed time (`logTimeTitle`: `2026-12-18 16:08:06.123 (+12.345 s)`). The
  column shows no date, so a log that runs past midnight is still read whole.
- **What is shown is what is read and copied**: the filter matches the time as the column shows
  it, and is applied again when the button switches. Copy writes each line with the time it
  shows (`asText(timeWords)`). The column is as wide as its widest time: the elapsed times as
  before (`--time-ch`), or the time of day's 12 characters.
- The button hides with the other tools while the log has no lines. A finger's press and hold
  names it as it names every tool (`TOOL_BUTTONS`). It moves with the log into Pop out, as the
  others do.

## 3. Checks

- `input.test.mjs`: `formatClockTime` and `logTimeTitle` against fixed moments and offsets, an
  odd millisecond and a time before 10:00 included; `connectLog` keeping `at` and writing
  `asText` with the words it is given; and a page run in which a line is written at a known
  moment, the button switches the column to that time of day and back, the width, the title,
  the filter and Copy follow, and the setting is stored only while on.
- The browser loop (`docs/test-server.md`): Logs in Chrome against the lab, the button pressed
  and the column read off the page.
