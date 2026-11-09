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

- [ ] **RDPGFX codecs beyond H.264 and uncompressed.** ClearCodec (0x0008), Planar (0x000A), Alpha (0x000C), Progressive (0x0009, WTS2) and RemoteFX (0x0003) are not decoded; none needs a capability flag, so a server may send them and their area stays stale (each said once a channel). Windows servers are said to mix ClearCodec and Planar with AVC420; decide which to implement once a capture from such a server exists (inventory 2026-10-17, CH-14)

- [ ] **No picture from a grd without a hardware H.264 encoder.** Found 2026-11-08 by reading grd 51's source (the release-readiness review): without NVENC or a VA-API driver that encodes H.264, grd sends RemoteFX Progressive (`RDPGFX_CODECID_CAPROGRESSIVE`, WireToSurface2), only TILE_SIMPLE tiles in RLGR1 from its software encoder (`grd-rdp-sw-encoder-ca.c`), and remo decodes no Progressive, so the loading view stays up and the page says nothing about why. Two steps: (1) say it, the loading view naming the codec it cannot show, as `noPicture` does for a missing VideoDecoder; (2) decode what grd sends, a single-pass RemoteFX tile decoder inside Progressive framing (MS-RDPEGFX 2.2.4.2, MS-RDPRFX). First measure it: a Fedora 45 VM with grd 51 and no hardware encoder, and the journal's `[HWAccel` lines.

## Project

- [ ] **Continuous integration.** `.github/workflows/check.yml` (2026-10-18): a `fedora:45` container job and a `macos-latest` job, each `make preflight` then `make check_timed`, no secrets. Since 2026-10-20 it runs only when started by hand, the account's Actions minutes being spent, and `make ci` runs its Fedora job here in podman (CLAUDE.md, Quality gates); the macOS job is a Mac's `make check`. Tick this once both have passed on GitHub, when there are minutes again. The plan was the "CI" section of `docs/audit/2026-10-17-inventory-docs.md` (DC-10).

## Release

- [ ] **The first release, 0.1.0** (CLAUDE.md, Releases; the release-readiness review of 2026-11-08). Done: the repository named in the manifests, About linking the build's commit, the licence texts and wording, `changelog.md`, `make image` and `make image_push` tagging `:<version>` on a release commit, `security.md`. Left: the `v0.1.0` tag on the release commit; the image pushed with it (a token with `write:packages`); the repository and the image's package made public, together; the maintainer's desk checks (the deployed page with real input, a Safari session), and whether grd sends H.264 without an NVIDIA GPU. Nothing goes to crates.io: the crates stay `publish = false`.