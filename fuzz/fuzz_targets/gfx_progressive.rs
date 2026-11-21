//! libFuzzer's entry to [`remo_fuzz::gfx_ops::progressive`], which is the target:
//! a library module, so the gate's stable toolchain checks it and
//! replays its tracked crashes (D-16, docs/audit/2026-10-30-full-review/).
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    remo_fuzz::gfx_ops::progressive(data);
});
