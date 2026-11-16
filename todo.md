# TODO

The work the maintainer wants done (CLAUDE.md, Working rules). Not committed
to any order. An item is filed under the crate whose code has to change;
where it needs both, it is filed where the defect shows. A finished item is
taken out; git history keeps it.

## Browser client

- [ ] **Image clipboard, not in its first step.** Built 2026-10-25 (DEC-046, `docs/design/2026-10-25-clipboard-image-formats.md`): automatic mode reads local images (a mark on the page's writes, where ClipboardItem takes web custom formats); CF_DIBV5 with alpha offered; JPEG and GIF both ways, a pasted one as itself. Still out, each for a reason the design gives: TIFF, GIF animation, HTML with pictures, 1 to 16 bpp and run-length DIBs, CF_DIBV5 alpha into a remote that is grd (it ignores the entry). Before: Automatic mode reading local images (A2: Chrome transcodes the PNG it writes, so the echo digest cannot see the page's own write); offering `CF_DIBV5` with alpha; HTML (`0xD010`) and other image formats (JPEG, GIF, TIFF, low-depth and compressed DIBs); each waits for a need (`docs/design/2026-10-17-clipboard-images.md`, "Not in this step").

- [ ] **The loading view's Windows words are unchecked against a Windows server.** `docs/design/2026-10-30-connect-progress.md`: the Status Info PDU and the Save Session Info PDU are read blind but to the spec (fixtures from its layout and a property each), gnome-remote-desktop sends neither, and the logon-error words name the type until a Windows server shows which it sends (the design's open item 1).

## Core

- [ ] **AVC444 v1 chroma frames are refused, not combined.** **gnome-remote-desktop never sends AVC444 to this client, so the test needs another server** (a Windows server that picks v1): measured 2026-11-02 against grd 51.0 on testhost, a spike logging each WireToSurface1's codec id over a signed-in session with a flooded terminal saw 799 pictures, every one AVC420 (`0x000B`), none AVC444 (`0x000E`) or AVC444v2 (`0x000F`), though grd's journal says it accepts our capability set 10.7 with AVC444 allowed (`CapsAdvertise ... H264 (AVC444): true`). The spike was reverted. LC=2 of AVC444 (0x000E) needs the MS-RDPEGFX 3.3.8.3.2 auxiliary layout, which differs from v2's 3.3.8.3.3; until it is implemented and checked against a capture from a server that picks v1, v1 stays at 4:2:0, the auxiliary view of both AVC444 codecs dropped with a `trace` line on the raw path (audit 2026-10-22) (inventory 2026-10-17, CH-13)

- [ ] **RDPGFX codecs still not decoded.** Alpha (0x000C), RemoteFX in the graphics channel (0x0003) and Planar's YCoCg forms (a colour loss level or chroma subsampling) are not decoded, each said once a channel and its area left stale; no server of the 2026-11-16 round sends any of them (`docs/audit/2026-11-16-server-compatibility.md`), so each waits for a recording of one that does (`make live_capture`). ClearCodec, Planar's RGB forms and Progressive are decoded since 2026-11-16 (`docs/design/2026-11-16-a-picture-from-every-server.md`) (inventory 2026-10-17, CH-14)

- [ ] **The loading view has no words for a codec core skips** (SC-5 of `docs/audit/2026-11-16-server-compatibility.md`). When a server paints in a codec core does not decode and nothing has been drawn, the page waits at `Waiting for the first picture` with the reason only in Logs. Core should say which codec through the session's status, once a channel as its warning is, and the loading view say it in `noPicture`'s place (`docs/design/2026-11-16-a-picture-from-every-server.md`, section 5). No server of the round reaches it since Progressive is decoded (a gnome-remote-desktop without a hardware encoder was the case this item first named, 2026-11-08); it is for the next codec

- [ ] **A 4K first frame in Progressive holds the browser's main thread for 0.6 s** (measured 2026-11-16, `docs/design/2026-11-16-a-picture-from-every-server.md`, section 6: two tasks of about 360 ms and 250 ms at 3880 x 2192 from a gnome-remote-desktop without a hardware encoder; 65 ms at 1280 x 800; a tile costs about 60 microseconds natively, `cargo bench -p remo-core --bench gfx_codecs`). First the cost of a `Bitmap` and a draw call a tile in the page's path (one bitmap a region, or drawing from the surface), then decoding in the video worker, each against those numbers. Not measured on a phone

- [ ] **The bitmap codecs have no fuzz seeds, and Statistics does not count their pictures.** Seeds of ClearCodec, Planar and Progressive WireToSurface commands for the `rdpgfx_dispatch` fuzz target (`make fuzz_seed`); and Statistics' Video says `0 shown` for a session drawn in them, since it counts H.264 pictures alone (seen 2026-11-16 on every server of the round but Windows with the AVC 444 policy)

## Project

- [ ] **Continuous integration.** `.github/workflows/check.yml` (2026-10-18): a `fedora:45` container job and a `macos-latest` job, each `make preflight` then `make check_timed`, no secrets. Since 2026-10-20 it runs only when started by hand, the account's Actions minutes being spent, and `make ci` runs its Fedora job here in podman (CLAUDE.md, Quality gates); the macOS job is a Mac's `make check`. Tick this once both have passed on GitHub, when there are minutes again. The plan was the "CI" section of `docs/audit/2026-10-17-inventory-docs.md` (DC-10).

## Release

- [ ] **The first release, 0.1.0** (CLAUDE.md, Releases; the release-readiness review of 2026-11-08). Done: the repository named in the manifests, About linking the build's commit, the licence texts and wording, `changelog.md`, `make image` and `make image_push` tagging `:<version>` on a release commit, `security.md`. Left: the `v0.1.0` tag on the release commit; the image pushed with it (a token with `write:packages`); the repository and the image's package made public, together; the maintainer's desk checks (the deployed page with real input, a Safari session), and whether grd sends H.264 without an NVIDIA GPU. Nothing goes to crates.io: the crates stay `publish = false`.