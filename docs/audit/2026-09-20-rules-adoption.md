# Audit: adopting the new working rules

Date: 2026-09-20
Scope: the whole workspace, checked against the rules added to `CLAUDE.md` on this date
(untrusted input, `SAFETY` comments, spec references, RustCrypto only).

Each finding is fixed in its own commit; tick it here when it lands.

Superseded the same day by the full baseline audit, [inventory.md](inventory.md), where
these two carry the ids RA-01 (SAFETY comments) and RA-02 (RC4) and are scheduled in phase 3.

## Findings

### 1. `unsafe` blocks without `// SAFETY:` comments

- [x] `remo-sdl2/src/h264.rs`: 7 blocks (FFmpeg log callback, hardware pixel-format
  callback, `av_log_set_callback`, decoder setup, frame receive, hw-frame transfer).
- [x] `remo-sdl2/src/ui.rs`: 9 blocks (SDL YUV conversion mode, NV12 texture
  create/update, error string reads, texture destroy).

Two of these are `unsafe extern "C" fn` definitions rather than blocks; none of the 16 states its invariant. Fix: add a `// SAFETY:` comment to each and,
in the same commit, add `undocumented_unsafe_blocks = "warn"` under
`[workspace.lints.clippy]` in the root `Cargo.toml` so `make check` enforces it
(`-D warnings` turns it into an error). The lint and the comments must land together or
the gate is red in between.

Fixed (RA-01), with `undocumented_unsafe_blocks = "warn"` in the root
`Cargo.toml`; checked 2026-09-23: clippy finds no undocumented unsafe block in the
workspace.

### 2. Hand-rolled RC4 in NTLM

- [x] `remo-core/src/protocol/nla/ntlm.rs`: `Rc4Cipher` (stateful, used for GSS
  sealing) and `rc4_crypt` (one-shot, used for the exported session key) are written by
  hand. RustCrypto publishes the `rc4` crate (`StreamCipher` from `cipher`, which core
  already depends on). Fix: replace both with `rc4::Rc4`, keeping the stateful instance
  for sealing (MS-NLMP 3.4, Session Security: the RC4 state persists across messages). Add a test that
  the sealed bytes for a known key/message stay identical before and after the swap.

Fixed (RA-02), behind MS-NLMP 4.2.4 known-answer tests added first;
checked 2026-09-23: `Rc4Cipher` wraps `rc4::Rc4<U16>` and `rc4_crypt` is a one-shot
`Rc4Cipher`, with no RC4 of our own left.

## Checked and clean

- Untrusted input: 49 `unwrap`/`expect` in `remo-core/src`, 47 under `#[cfg(test)]`.
  The two in production code are infallible (`HmacMd5::new_from_slice`, which accepts any
  key length, and a map remove after a presence check). Not audited: slice indexing on
  parsed buffers; a follow-up audit should grep `buf[` / `[..` in `protocol/` for
  unchecked ranges.
- Spec references: 26 citations of MS-RDPBCGR / MS-RDPEGFX / MS-NLMP already in core.
- RustCrypto: every other primitive comes from RustCrypto crates (see `remo-core/Cargo.toml`).
