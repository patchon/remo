# TODO

This file lists the work the maintainer wants done, in no particular order.

- An item is filed under the part whose code has to change; where it needs
  more than one, it is filed where the defect shows.
- A finished item is taken out, and git history keeps it.
- Ideas that may be worth doing one day, which nobody has decided to do, are
  in the [ideas list](ideas.md).

## Browser client

### Image clipboard, not in its first step

Built 2026-10-25 (DEC-046, [clipboard images: more formats, and transparency
both ways](docs/design/2026-10-25-clipboard-image-formats.md)): automatic
mode reads local images (a mark on the page's writes, where ClipboardItem
takes web custom formats); CF_DIBV5 with alpha offered; JPEG and GIF both
ways, a pasted one as itself. Still out, each for a reason the design gives:
TIFF, GIF animation, HTML with pictures, 1 to 16 bpp and run-length DIBs,
CF_DIBV5 alpha into a remote that is grd (it ignores the entry). Before:
Automatic mode reading local images (A2: Chrome transcodes the PNG it writes,
so the echo digest cannot see the page's own write); offering `CF_DIBV5` with
alpha; HTML (`0xD010`) and other image formats (JPEG, GIF, TIFF, low-depth
and compressed DIBs); each waits for a need ([images on the clipboard, for
the browser client](docs/design/2026-10-17-clipboard-images.md), "Not in this
step").

### The loading view's Windows words are unchecked against a Windows server

[What the page says while it
connects](docs/design/2026-10-30-connect-progress.md): the Status Info PDU
and the Save Session Info PDU are read blind but to the spec (fixtures from
its layout and a property each), gnome-remote-desktop sends neither, and the
logon-error words name the type until a Windows server shows which it sends
(the design's open item 1). Read off the suite's recordings on 2026-11-21
(`session_replay` at `debug` over w10, w11, ws2016, ws2019 and ws2025): an
ordinary Windows sign-in sends Save Session Info alone, `logged-on` and, but
for Windows 11, LOGON_MSG_SESSION_CONTINUE with the session's id, both read
as the specification has them; none sent a Status Info PDU or a logon error
of another type, so those two stay unchecked until a sign-in that makes one
(a session taken over, a refused logon at a server without NLA).

### A server without NLA shows its own sign-in, and the card's password went nowhere unsaid

Raised by the maintainer on 2026-11-16, at xrdp: any user and password on the
card reach xrdp's sign-in window. xrdp offers TLS alone (`selected [SSL]`),
so nothing is checked at the login, and core keeps the password out of Client
Info unless CredSSP ran (SEC-01), with only a warning in Logs (`the password
stays out of Client Info, log in on the remote logon screen`). Two parts, the
second a decision: (1) say it where the person is, a line at such a server's
sign-in screen that it asks for the password itself and the card's was not
sent, and perhaps no need to type one on the card for a connection known to
be such a server; (2) whether to send the password in Client Info to a server
whose certificate was verified by pin or CA, never under
`--insecure-server-tls`, as mstsc and FreeRDP do, which signs in at xrdp
directly and weakens SEC-01's rule, so it needs its own design.

## Core

### AVC444 v1 chroma frames are refused, not combined

**gnome-remote-desktop never sends AVC444 to this client, so the test needs
another server** (a Windows server that picks v1): measured 2026-11-02
against grd 51.0 on testhost, a spike logging each WireToSurface1's codec id
over a signed-in session with a flooded terminal saw 799 pictures, every one
AVC420 (`0x000B`), none AVC444 (`0x000E`) or AVC444v2 (`0x000F`), though
grd's journal says it accepts our capability set 10.7 with AVC444 allowed
(`CapsAdvertise ... H264 (AVC444): true`). The spike was reverted. LC=2 of
AVC444 (0x000E) needs the MS-RDPEGFX 3.3.8.3.2 auxiliary layout, which
differs from v2's 3.3.8.3.3; until it is implemented and checked against a
capture from a server that picks v1, v1 stays at 4:2:0, the auxiliary view of
both AVC444 codecs dropped with a `trace` line on the raw path (audit
2026-10-22) (inventory 2026-10-17, CH-13)

### RDPGFX codecs still not decoded

Alpha (0x000C), RemoteFX in the graphics channel (0x0003) and Planar's YCoCg
forms (a colour loss level or chroma subsampling) are not decoded, each said
once a channel and its area left stale; no server of the 2026-11-16 round
sends any of them ([server
compatibility](docs/audit/2026-11-16-server-compatibility.md)), so each waits
for a recording of one that does (`make live_capture`). ClearCodec, Planar's
RGB forms and Progressive are decoded since 2026-11-16 ([a picture from every
server](docs/design/2026-11-16-a-picture-from-every-server.md)) (inventory
2026-10-17, CH-14)

### The loading view has no words for a codec core skips

See SC-5 of [server
compatibility](docs/audit/2026-11-16-server-compatibility.md). When a server
paints in a codec core does not decode and nothing has been drawn, the page
waits at `Waiting for the first picture` with the reason only in Logs. Core
should say which codec through the session's status, once a channel as its
warning is, and the loading view say it in `noPicture`'s place ([a picture
from every server](docs/design/2026-11-16-a-picture-from-every-server.md),
section 5). No server of the round reaches it since Progressive is decoded (a
gnome-remote-desktop without a hardware encoder was the case this item first
named, 2026-11-08); it is for the next codec

### A 4K first frame in Progressive holds the browser's main thread for 0.6 s

Measured on 2026-11-16 ([a picture from every
server](docs/design/2026-11-16-a-picture-from-every-server.md), section 6):
two tasks of about 360 ms and 250 ms at 3880 x 2192 from a
gnome-remote-desktop without a hardware encoder; 65 ms at 1280 x 800; a tile
costs about 60 microseconds natively, `cargo bench -p remo-core --bench
gfx_codecs`). First the cost of a `Bitmap` and a draw call a tile in the
page's path (one bitmap a region, or drawing from the surface), then decoding
in the video worker, each against those numbers. Not measured on a phone

## Project

### A checker for the Containerfiles

CLAUDE.md's style rule says a change to a script is not done until its
checker passes, and the Containerfiles have none. hadolint checks best
practices and runs ShellCheck on each `RUN`, but none of the house rules:

- 80 columns, one command a line, and `&&\` with each instruction's
  backslashes in one column.
- Every `RUN` starting with `set -euo pipefail`.
- Every version and checksum in an `ARG` above the first `FROM`, and each
  base image pinned by its digest.
- Packages one a line and sorted, and an `ENV`'s variables sorted.
- A comment over each step, starting with a capital letter, with a blank
  line above it.
- Every command with its verbose flag, but those named as exceptions.

The plan is a small checker of our own, `tools/containerfile_check.py`, run
by `make test_tools`, with hadolint beside it for its best practices if it
can run where `make ci` does (inside podman, which has no podman of its
own).

### Continuous integration

`.github/workflows/check.yml` (2026-10-18): a `fedora:45` container job and a
`macos-latest` job, each `make preflight` then `make check_timed`, no
secrets. Since 2026-10-20 it runs only when started by hand, the account's
Actions minutes being spent, and `make ci` runs its Fedora job here in podman
(CLAUDE.md, Quality gates); the macOS job is a Mac's `make check`. Tick this
once both have passed on GitHub, when there are minutes again. The plan was
the "CI" section of [documentation and project
hygiene](docs/audit/2026-10-17-inventory-docs.md) (DC-10).

## Release

### The first release, 0.1.0

See CLAUDE.md, Releases, and the release-readiness review of 2026-11-08.
Done: the repository named in the manifests, About linking the build's
commit, the licence texts and wording, the [changelog](changelog.md), `make
image` and `make image_push` tagging `:<version>` on a release commit, the
[security policy](security.md), the release check of 2026-11-21 ([a check
before the first release](docs/audit/2026-11-21-release-check.md)), a signed
`v0.1.0` tag, made 2026-11-22 (RC-9 of that check), and a Mac's `make check`,
which passed on `e2b418f` on 2026-11-22. Left: the changelog's heading given
the release's day (`0.1.0 (unreleased)` until then; its section brought up to
master on 2026-12-09); the tag moved to the last commit before the release,
since a commit after it leaves it behind; the image pushed from that commit
(a token with `write:packages`), which replaces the registry's `:0.1.0` and
`:latest` of 2026-11-09 (RC-9); the repository and the image's package made
public, together. The maintainer's desk checks are done, by their word of
2026-11-22: the deployed page is what they work in every day. No check in
Safari or Firefox is owed (CLAUDE.md, Browser page). Nothing goes to
crates.io: the crates stay `publish = false`.