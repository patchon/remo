// How fast the browser's ZGFX decompressor runs, under V8 (node), on real
// captured payloads: the committed fuzz seeds, each decompressed many times
// with a fresh context as a frame's arrival does, in MiB/s of output.
//
//   node tools/wasm_zgfx_bench.mjs <dir with the --target nodejs --features bench build>
//
// Build the module with:
//   wasm-pack build remo-wasm --target nodejs --features bench --out-dir <dir> --out-name rdp_wasm
// Point this at <dir> for one build, then at a second built with the change
// (a profile, RUSTFLAGS=-C target-feature=+simd128), and compare the MiB/s.
// Why not the session harness: its run-to-run spread (~20%) hides a codegen
// change of a few percent; this has no server, GPU or scheduler in the loop
// (bench.rs, docs/audit/2026-10-30-full-review/).
import { createRequire } from 'module';
import { readFileSync, readdirSync } from 'fs';

const dir = process.argv[2];
if (!dir) {
  console.error('usage: node tools/wasm_zgfx_bench.mjs <build dir with rdp_wasm.js>');
  process.exit(2);
}
const require = createRequire(import.meta.url);
const wasm = require(`${dir}/rdp_wasm.js`);
if (typeof wasm.bench_zgfx !== 'function') {
  console.error(`${dir}/rdp_wasm.js has no bench_zgfx: build it with --features bench`);
  process.exit(2);
}

const seedsDir = new URL('../fuzz/seeds/zgfx/', import.meta.url);
const seeds = readdirSync(seedsDir).filter((n) => n.endsWith('.bin')).sort();
const iters = 2000;   // per timed call
const calls = 25;     // timed calls; the median is reported

const median = (xs) => xs.slice().sort((a, b) => a - b)[Math.floor(xs.length / 2)];

let any = false;
for (const name of seeds) {
  const payload = new Uint8Array(readFileSync(new URL(name, seedsDir)));
  // One warm call; a seed that decompresses to nothing is not a ZGFX payload
  // for this path and is skipped (its byte count is zero).
  const out = wasm.bench_zgfx(payload, 1);
  if (out <= 0) continue;
  any = true;
  const perCall = out / 1;  // bytes produced by one decompress
  const times = [];
  for (let c = 0; c < calls; c++) {
    const t = performance.now();
    wasm.bench_zgfx(payload, iters);
    times.push(performance.now() - t);
  }
  const ms = median(times);
  const mib = (perCall * iters) / (1 << 20) / (ms / 1000);
  console.log(
    `${name.padEnd(22)} in ${payload.length.toString().padStart(5)} B -> ${perCall} B  `
    + `median ${ms.toFixed(2)} ms / ${iters}  ${mib.toFixed(0)} MiB/s out`,
  );
}
if (!any) {
  console.error('no seed decompressed; wrong build or empty seeds');
  process.exit(1);
}
