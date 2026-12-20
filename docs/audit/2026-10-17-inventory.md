# Inventory 2026-10-17: summary

Date: 2026-10-18. Task 07 of the implementation plan
fixed from six inventories written on 2026-10-17. Every row of every table has
a status other than `open`; each `deferred` names its reason and an
unchecked item in `todo.md`.

The work ran as seven parallel tracks (core-lower, core-gfx, core-session,
browser, proxy, sdl2, docs), each in its own worktree from one base, merged
one at a time; `make check` passed after each merge.
The rows that needed `remo-proxy/readme.md` (PX-17, PX-40, PX-41 and the
proxy half of DC-2) waited for an uncommitted section in progress in that
file, which was committed as found and then fixed.

## The six files

| File | Rows | Fixed | Deferred | Not a defect |
|---|---|---|---|---|
| `2026-10-17-inventory-core-lower.md` | 63 | 58 | 5 | 0 |
| `2026-10-17-inventory-core-channels.md` | 68 | 63 | 5 | 0 |
| `2026-10-17-inventory-browser.md` | 50 | 47 | 3 | 0 |
| `2026-10-17-inventory-proxy-tls.md` | 53 | 51 | 2 | 0 |
| `2026-10-17-inventory-sdl2.md` (not kept: the desktop client it covered was removed) | 44 | 41 | 3 | 0 |
| `2026-10-17-inventory-docs.md` | 45 | 43 | 2 | 0 |
| **Total** | **323** | **303** | **20** | **0** |

## By severity

| Severity | Fixed | Deferred |
|---|---|---|
| High | 10 | 0 |
| Medium | 40 | 2 |
| Low | 192 | 15 |
| Nit | 47 | 1 |
| Info | 14 | 2 |

The two Medium rows deferred whole are CL-9 (continuous bandwidth
measurement, which needs a spike against GNOME Remote Desktop first) and DC-10 (CI, which needs
a public home to run on). Several rows counted as fixed left a part deferred,
said in their status cells: CL-6's channel-id comparison, DC-8's choice of
`GPL-3.0-only` or `-or-later`, CH-13's AVC444 v1 combine, CH-37's compression
type check, CH-54's 32-bit test run, among others.

## The five most important fixes

1. **A server could kill the browser client with one PDU** (CL-1, CH-1,
   CH-2). Wire `u32` lengths
   added to a `usize` offset unchecked wrap on wasm32's 32-bit `usize`, so a
   Server Security Data block, an RDPGFX multipart segment or a fast-path
   surface command panicked the wasm. Each is now a checked add refused as an
   error, pinned by a test that fails on 64-bit too.
2. **A bitmap header could make the wasm allocate what it liked** (BR-1,
   with CH-33 and CH-40). `deliver_bitmap` allocated
   `width × height × 4` from the header's fields whatever the data length;
   no bitmap buffer is now sized by the header alone.
3. **Unbounded memory in RDPGFX** (CH-3 to CH-6). Decoders made for surfaces
   that do not exist, any number of 256 MiB surfaces, SurfaceToSurface,
   CacheToSurface and SolidFill output of `count × rect`, and a region FIFO
   that never drained: each now has a bound.
4. **A pointer cache a server could grow without end, scanned quadratically**
   (CH-7, CH-8): the cache is held to the size the client
   advertises.
5. **The CredSSP version floor** (CL-2): a server answering CredSSP below
   version 5 would get the public key sealed with no client nonce, the
   CVE-2018-0886 shape; core now refuses it (a behaviour break listed in
   `todo.md`'s release entry).

## What needs the maintainer

- Release: the break list in `todo.md`'s release entry grew with every track
  (core-lower, core-session, sdl2); the licence choice (DC-8) and the MSRV and
  public `repository` (DC-24) are open there.
- A live login against GNOME Remote Desktop (`make live_login`) for CL-58 (General Capability
  Set extraFlags `0x040D` to `0x0405`) and before CL-28/CL-29 (NTLM
  AUTHENTICATE) are taken up.
- Spec texts to read for the rows deferred as *unsure*: CH-21, CH-22, CH-39,
  CH-48, CL-21, CL-23, CL-61, and CH-43's reading of MS-RDPEGFX 3.3.1.4.
- Code that only a Mac or aarch64 build compiles: SD-24 and SD-31.
