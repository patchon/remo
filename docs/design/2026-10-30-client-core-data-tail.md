# Client Core Data's optional tail always goes

Status: decided 2026-10-30, from the maintainer's ask to look into a warning
FreeRDP writes in GNOME Remote Desktop's journal at every connection.

## The warning

```
[WARN][com.freerdp.core] - [Stream_CheckAndLogRequiredLengthWLogExVa]:
  [gcc_read_client_core_data(./libfreerdp/core/gcc.c:1308)]
  invalid length, got 0, require at least 4 [element size=1]
```

followed by 14 `winpr_log_backtrace_ex` lines. On testhost
(`freerdp-libs-3.32.2-1.fc45`, `gnome-remote-desktop-51.0-1.fc45`) it was
written 291 times between 2026-10-29 and 2026-10-30, once a
connection, redirected logins included: by far the most frequent FreeRDP
warning in that journal, and with its backtrace about 4,400 lines a day.

## What FreeRDP does there

`gcc_read_client_core_data` (FreeRDP 3.32.2, `libfreerdp/core/gcc.c`) reads
the block's fields in a `do { ... } while (0)`, each behind
`Stream_CheckAndLogRequiredLengthWLog`, which logs the warning when the
bytes are short and makes the function `break` out of the block. Line 1308
is the check before `desktopPhysicalWidth`, the first of the five optional
fields of MS-RDPBCGR 2.2.1.3.2. After the `break` the function goes on to
the colour depth and the early capabilities and returns TRUE: **the warning
has no effect on the connection**. It is written because FreeRDP never sees
a block without the tail from the clients it is tested against: its own
`gcc_write_client_core_data` writes all five fields unconditionally
(`gcc.c:1508–1512`), and so does mstsc.

Our block ended at `serverSelectedProtocol` unless a display scale was asked
for, when all five went (`docs/design/2026-09-22-display-control.md`): the
spec's chain of "if this field is present, then ... MUST also be present"
runs backwards from `desktopScaleFactor`, so a scale needs the whole tail,
and leaving it off for an ordinary display was chosen then so that the block
every server gets stayed byte-identical.

## What a server reads from the tail when there is no scale

The values of a client that has nothing to say are the spec's own:
`desktopPhysicalWidth` and `desktopPhysicalHeight` 0 ("MUST be ignored if
it is less than 10 mm"), `desktopOrientation` 0 (`ORIENTATION_LANDSCAPE`),
`desktopScaleFactor` 100 and `deviceScaleFactor` 100.

- FreeRDP's own defaults for these settings are 1000 mm, landscape, 100 and
  100 (`libfreerdp/core/settings.c:883–892`), so a server built on FreeRDP
  that took the absent fields as its defaults read 100 % already.
- GNOME Remote Desktop reads Client Core Data's scale only when it has no
  Client Monitor Data to go by (`grd-rdp-monitor-config.c`,
  `grd_rdp_monitor_config_new_from_client_data`: a monitor count of 0, or
  more monitors than the mode takes), and then through
  `write_sanitized_monitor_data`, where `sanitize_value (scale, 100, 500)`
  maps anything outside 100..=500 to 0, "ignore", and keeps 100 as 100; the
  header says "Monitor scale in percent. Ignore, if 0", and a monitor at
  100 % is a monitor with no scale. This client sends Client Monitor Data to
  every server that takes extended client data, GNOME Remote Desktop included, so for GNOME Remote Desktop the
  field is not read at all; the physical sizes are sanitised the same way
  (10..=10000 mm, else 0), and the orientation's 0 is landscape.
- `deviceScaleFactor` is read by neither: GNOME Remote Desktop ignores it as "deprecated
  (Win 8.1 only)", and the spec takes the pair as one.

So a tail of 0, 0, landscape, 100, 100 says what no tail said.

## Decision

The five fields always go. `build_core_data` writes the two physical sizes
at 0, landscape, and the scale pair, 100 and 100 when `ClientData::scale`
is `None`. The block grows by 18 bytes, from 212 to 230, for every login
without a scale; a login with one is byte-identical to what it was.

Nothing else changes: `ClientData::scale` stays an `Option`, the wasm's
record of the scale last asked for stays what the page asked (an absent
scale, not 100), `PixelRatio::scale_to_ask` and the mid-session rule stand,
and Client Monitor Extended Data still goes only when a monitor has a scale
(FreeRDP reads that block only when it is there; nothing warns about its
absence).

## Checked

- `core_data_matches_ts_ud_cs_core_for_the_default_client` holds the whole
  block, tail included, and `a_client_with_no_scale_sends_the_tail_at_100_percent`
  the tail's five values and that a scale changes the pair alone.
- Against testhost's GNOME Remote Desktop on 2026-10-30 (headless Chrome through a proxy
  built from this change, the test account signed in at 1280 × 800 at
  100 %): Statistics said 1280 × 800, the greeter's picture came as before,
  and the login's two connections (the system daemon's and the handover
  daemon's) wrote no `gcc_read_client_core_data`
  line, where the build before it wrote one for each of its two connections
  half an hour earlier.

## Amended 2026-11-16: a scale brings its physical size

SC-12 of `docs/audit/2026-11-16-server-compatibility.md`: xrdp works its
sign-in window's DPI out from the two physical sizes alone and reads no
scale there, so a 200 % desktop got a window drawn for 96 DPI. A login with
a scale now sends the size its pixels have at that scale
(`DisplayScale::physical_size`; `docs/design/2026-11-16-what-a-server-has-started.md`,
1, with the spike against nine servers), in this block and for each scaled
monitor of Client Monitor Extended Data. A login without a scale still
sends 0 and 0, and its bytes are what they were;
`a_client_with_no_scale_sends_the_tail_at_100_percent` now holds that a
scale changes the tail's values and nothing before it.
