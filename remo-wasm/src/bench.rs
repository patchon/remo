//! A microbenchmark entry for the browser's hot decompression path, behind the
//! `bench` feature so it never enters the shipped bundle (`make wasm` does not
//! ask for it). `tools/wasm_zgfx_bench.mjs` loads this under node and times it.
//!
//! Why this and not the session harness: a whole session's wasm main-thread
//! time per message swings about 20% between runs of one identical build (the
//! server's frame clock, the GPU, the scheduler; docs/audit/2026-10-29-performance-worklog.md), so a
//! codegen change of a few percent (a build profile, `+simd128`) is lost in
//! the spread. Running one function on a fixed buffer under V8, with no server
//! in the loop, resolves it, the way `tools/crc32_bench.mjs` does for the
//! page's CRC-32. The build to compare is made twice, once as shipped and once
//! with the change, and the runner is pointed at each.

use remo_core::protocol::zgfx::ZgfxContext;
use wasm_bindgen::prelude::*;

/// Decompress `payload` `iterations` times, each with a fresh [`ZgfxContext`]
/// as a frame's arrival does, and return the total bytes produced. JS times
/// the call; the return value is the sink that stops the loop being optimized
/// away. A payload that does not decompress contributes nothing, so the runner
/// is given one that does.
#[wasm_bindgen]
pub fn bench_zgfx(payload: &[u8], iterations: u32) -> f64 {
    let mut total: u64 = 0;
    for _ in 0..iterations {
        let mut ctx = ZgfxContext::new();
        if let Ok(out) = ctx.decompress(payload) {
            total = total.wrapping_add(out.len() as u64);
        }
    }
    // The count crosses to JS as the one number wasm-bindgen passes cheaply;
    // it is a sink, not a measurement, so the widening is of no consequence.
    total as f64
}
