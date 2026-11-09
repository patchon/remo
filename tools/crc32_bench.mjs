// How fast the page's CRC-32 runs: 1 GiB of a fixed pattern through
// `crc32` a mebibyte at a time, as a streamed zip feeds it, in MiB/s.
// The one benchmark behind any change to crc32 (CLAUDE.md, Working rules:
// no performance change without a before/after benchmark).
//
//   node tools/crc32_bench.mjs [path/to/input.mjs]
//
// The path lets a working copy be measured against a committed one. The
// result's CRC is printed so two runs can be seen to agree.
const path = process.argv[2] || new URL('../static/input.mjs', import.meta.url).href;
const { crc32 } = await import(path.startsWith('file:') || path.startsWith('/') ? (path.startsWith('/') ? 'file://' + path : path) : new URL(path, 'file://' + process.cwd() + '/').href);
const MiB = 1 << 20;
const buffer = new Uint8Array(MiB).map((_, i) => (i * 31 + 7) & 255);
const rounds = 1024;
// One warm run first, so the measured one is the optimised code.
let crc = 0;
for (let i = 0; i < 64; i++) crc = crc32(buffer, crc);
crc = 0;
const started = performance.now();
for (let i = 0; i < rounds; i++) crc = crc32(buffer, crc);
const ms = performance.now() - started;
console.log(`crc32: ${rounds} MiB in ${ms.toFixed(0)} ms, ${(rounds / (ms / 1000)).toFixed(0)} MiB/s, crc ${crc.toString(16)}`);
