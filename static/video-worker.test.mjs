// Unit tests for video-worker.mjs, the worker the one-window session's
// pictures are decoded and drawn in (docs/design/2026-10-29-video-worker.md).
// Any ES module runtime will do:
//   node static/video-worker.test.mjs
//   deno run --allow-read=static static/video-worker.test.mjs
// `make test_js` runs every static/*.test.mjs. The worker is a module that
// imports input.mjs, so it is imported here under a fake of the worker's
// global scope installed on globalThis first: VideoDecoder, VideoFrame,
// EncodedVideoChunk, OffscreenCanvas, ImageData, requestAnimationFrame,
// setInterval, postMessage and queueMicrotask are the fake's, so what is
// tested is the file the proxy serves, its messages in and out.

const failures = [];
const tests = [];
function test(name, fn) { tests.push([name, fn]); }
function eq(actual, expected, what) {
  const a = JSON.stringify(actual), b = JSON.stringify(expected);
  if (a !== b) throw new Error((what ? what + ': ' : '') + 'got ' + a + ', expected ' + b);
}

// ── The fake global ──────────────────────────────────────────────────────
const G = { posted: [], transfers: [], frames: [], decoders: [], clock: 0, raf: [], copies: [], noRgba: false, readCanvases: [] };
class FakeFrame {
  constructor(width, height, timestamp) {
    Object.assign(this, { timestamp, visibleRect: { width, height }, displayWidth: width, displayHeight: height, codedWidth: width, codedHeight: height, closed: false });
    G.frames.push(this);
  }
  close() { this.closed = true; }
  // VideoFrame.copyTo as the worker asks it: the destination filled, and
  // one RGBA plane's layout, or the frame's own three where the test says
  // this browser's copyTo knows no `format`.
  copyTo(dest, options) {
    G.copies.push(options);
    if (G.noRgba) return Promise.resolve([{ offset: 0, stride: 1 }, { offset: 1, stride: 1 }, { offset: 2, stride: 1 }]);
    dest.fill(5);
    return Promise.resolve([{ offset: 0, stride: options.rect.width * 4 }]);
  }
}
class FakeVideoDecoder {
  constructor(init) { this.init = init; this.state = 'unconfigured'; this.queue = []; G.decoders.push(this); }
  configure(config) { this.config = config; this.state = 'configured'; }
  decode(chunk) { this.queue.push(chunk); }
  close() { this.state = 'closed'; }
  // The test hands back a picture for the oldest chunk.
  answer(width = 64, height = 64) {
    const chunk = this.queue.shift();
    this.init.output(new FakeFrame(width, height, chunk.timestamp));
  }
}
class FakeContext {
  constructor(canvas) { this.canvas = canvas; this.ops = []; }
  save() { this.ops.push('save'); }
  restore() { this.ops.push('restore'); }
  beginPath() {}
  clearRect(x, y, w, h) { this.ops.push(['clearRect', x, y, w, h]); }
  rect(x, y, w, h) { this.ops.push(['rect', x, y, w, h]); }
  clip() {}
  drawImage(image, ...args) { this.ops.push(['drawImage', image instanceof FakeFrame ? 'frame' : 'canvas', ...args]); }
  putImageData(image, x, y) { this.ops.push(['putImageData', image.width, image.height, x, y, Array.from(image.data).slice(0, 4)]); }
  getImageData(x, y, w, h) { return { width: w, height: h, data: new Uint8ClampedArray(w * h * 4).fill(9) }; }
}
// WebGL 2 where a test says the global has it (G.webgl): every method a
// recorder, every constant its own name, and the answers a working context
// gives; G.glLost says the context was taken away.
function fakeGL(canvas) {
  const calls = [];
  const answers = {
    getShaderParameter: () => true, getProgramParameter: () => true, getParameter: () => 16384,
    checkFramebufferStatus: () => 'FRAMEBUFFER_COMPLETE', isContextLost: () => G.glLost === true,
    getUniformLocation: (_, name) => name,
  };
  return new Proxy({}, {
    get(_, name) {
      if (name === 'calls') return calls;
      if (name === 'canvas') return canvas;
      if (typeof name !== 'string' || name === 'then') return undefined;
      if (/^[A-Z0-9_]+$/.test(name)) return name;
      return (...args) => { calls.push([name, ...args]); return answers[name] ? answers[name](...args) : {}; };
    },
  });
}
class FakeOffscreenCanvas {
  constructor(width, height) { this.width = width; this.height = height; this.ctx = new FakeContext(this); G.readCanvases.push(this); }
  getContext(type) {
    if (type === 'webgl2') {
      if (!G.webgl) return null;
      if (!this.gl) { this.gl = fakeGL(this); G.gl = this.gl; }
      return this.gl;
    }
    return this.ctx;
  }
  convertToBlob(options) { return Promise.resolve({ type: options.type, size: this.width * this.height }); }
}
class FakeImageData {
  constructor(data, width, height) { Object.assign(this, { data, width, height }); }
}
Object.assign(globalThis, {
  self: globalThis,
  VideoDecoder: FakeVideoDecoder,
  EncodedVideoChunk: class { constructor(init) { Object.assign(this, init); } },
  VideoFrame: class { constructor(frame, init) { return Object.assign(Object.create(FakeFrame.prototype), frame, { displayWidth: init.displayWidth, displayHeight: init.displayHeight }); } },
  OffscreenCanvas: FakeOffscreenCanvas,
  ImageData: FakeImageData,
  requestAnimationFrame: (fn) => { G.raf.push(fn); return G.raf.length; },
  postMessage: (message, transfer) => { G.posted.push(message); G.transfers.push(transfer || []); },
  performance: { now: () => G.clock },
});
// The worker's sweep timer is not run by these tests; keep the runtime's
// setInterval from holding the process open.
const realSetInterval = globalThis.setInterval;
globalThis.setInterval = (fn, ms) => { G.sweep = fn; return 0; };
await import('./video-worker.mjs');
globalThis.setInterval = realSetInterval;

const flush = async () => { for (let i = 0; i < 20; i++) await null; };
const send = (data) => globalThis.onmessage({ data });
const refresh = () => { const run = G.raf.splice(0); for (const fn of run) fn(); };
/// The messages posted since the last call, batches unpacked.
async function answers() {
  await flush();
  const out = [];
  for (const m of G.posted.splice(0)) {
    if (m.type === 'batch') out.push(...m.messages); else out.push(m);
  }
  G.transfers.splice(0);
  return out;
}
const KEYFRAME = new Uint8Array([
  0, 0, 0, 8, 0x67, 0x64, 0x00, 0x0A, 0x00, 0x00, 0x00, 0x00,
  0, 0, 0, 4, 0x68, 0xCE, 0x3C, 0x80,
  0, 0, 0, 5, 0x65, 0x88, 0x84, 0x21, 0x00,
]);
const DELTA = new Uint8Array([0, 0, 0, 5, 0x41, 0x9A, 0x00, 0x00, 0x01]);
const chunk = (frameId, data, extra = {}) => ({
  x: 0, y: 0, isKey: data === KEYFRAME, data, frameId, surfaceId: 1, visibleWidth: 64, visibleHeight: 64,
  part: 0, clip: { x: 0, y: 0, width: 64, height: 64 }, ...extra,
});
/// A new canvas and a new video, after what the video before said as it
/// went (its decoders' last reports, and each one gone) has been taken, so
/// a test reads its own answers alone.
async function fresh() {
  G.posted.length = 0; G.transfers.length = 0; G.frames.length = 0; G.decoders.length = 0; G.raf.length = 0;
  G.copies.length = 0; G.noRgba = false; G.webgl = false; G.gl = null; G.glLost = false;
  const canvas = new FakeOffscreenCanvas(64, 64);
  send({ type: 'canvas', canvas });
  send({ type: 'start', generation: 7, config: { decoder: { optimizeForLatency: true, hardwareAcceleration: 'prefer-software' }, limit: 64, maxAgeMs: 1000 } });
  await answers();
  return canvas;
}

test('hello is answered with what the global has', async () => {
  send({ type: 'hello' });
  eq(await answers(), [{ type: 'ready', videoDecoder: true, animationFrames: true }]);
});

test('a chunk is decoded with the configure() keys the page gave, drawn at the next frame to its clip, and reported once with its decode time', async () => {
  const canvas = await fresh();
  send({ type: 'chunk', generation: 7, chunk: chunk(11, KEYFRAME, { x: 3, y: 4, clip: { x: 3, y: 4, width: 60, height: 50 } }) });
  eq(G.decoders.length, 1);
  eq([G.decoders[0].config.optimizeForLatency, G.decoders[0].config.hardwareAcceleration, G.decoders[0].config.codec],
     [true, 'prefer-software', 'avc1.64000A']);
  eq(await answers(), [{ type: 'configured', surfaceId: 1, codec: 'avc1.64000A', generation: 7 }]);
  G.clock = 5;
  G.decoders[0].answer(64, 64);
  eq(await answers(), [{ type: 'decoded', frameId: 11, generation: 7 }, { type: 'decodeTime', surfaceId: 1, ms: 5, generation: 7 }],
     'report and decode time in one batch, the report first');
  eq(canvas.ctx.ops, [], 'drawn at the refresh, not on output');
  refresh();
  eq(canvas.ctx.ops, ['save', ['rect', 3, 4, 60, 50], ['drawImage', 'frame', 3, 4, 64, 64], 'restore']);
  eq(G.frames.every((f) => f.closed), true, 'every frame closed once drawn');
});

test('a chunk of another generation is reported under its own and not decoded', async () => {
  await fresh();
  send({ type: 'chunk', generation: 6, chunk: chunk(2, KEYFRAME) });
  eq(await answers(), [{ type: 'decoded', frameId: 2, generation: 6 }]);
  eq(G.decoders.length, 0);
});

test("a picture kept for core is reported once decoded, drawn at its show, read as RGBA with its buffer transferred, and closed at its release", async () => {
  // docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md: core
  // composes the surface; the picture is drawn where core's order puts it,
  // and its pixels cross back only when core reads them.
  const canvas = await fresh();
  const rect = { x: 3, y: 4, width: 10, height: 12 };
  send({ type: 'chunk', generation: 7, chunk: chunk(11, KEYFRAME, { rects: [rect], kept: 3 }) });
  await answers();
  G.decoders[0].answer(64, 64);
  const said = await answers();
  eq(said.map((m) => m.type).sort(), ['decodeTime', 'decoded'], 'reported as any picture');
  refresh();
  eq(canvas.ctx.ops, [], 'not drawn as it decodes');
  send({ type: 'show', ticket: 3, generation: 7 });
  eq(canvas.ctx.ops, ['save', ['rect', 0, 0, 64, 64], ['rect', 3, 4, 10, 12], ['drawImage', 'frame', 0, 0, 64, 64], 'restore'],
     'drawn at its show, to its clip and its rectangles');
  send({ type: 'read', read: { kind: 'read', ticket: 3, x: 16, y: 18, width: 4, height: 2 }, generation: 7 });
  await flush();
  eq(G.copies, [{ rect: { x: 16, y: 18, width: 4, height: 2 }, format: 'RGBA' }]);
  const transferred = G.transfers.flat();
  const read = (await answers()).find((m) => m.type === 'pixels');
  eq([read.ticket, read.generation, read.bytes.byteLength, new Uint8Array(read.bytes)[0]], [3, 7, 4 * 2 * 4, 5]);
  if (transferred.length !== 1 || transferred[0] !== read.bytes) throw new Error("the pixels' buffer is not what is transferred");
  eq(G.frames.some((f) => !f.closed), true, 'kept until its release');
  send({ type: 'release', ticket: 3, generation: 7 });
  eq(G.frames.every((f) => f.closed), true, 'closed at its release');

  // Where copyTo gives the frame's own planes, the rectangle is drawn to a
  // canvas of the worker's and read back from it.
  G.noRgba = true;
  send({ type: 'chunk', generation: 7, chunk: chunk(12, DELTA, { rects: [rect], kept: 4 }) });
  G.decoders[0].answer(64, 64);
  send({ type: 'read', read: { kind: 'read', ticket: 4, x: 16, y: 18, width: 4, height: 2 }, generation: 7 });
  const again = (await answers()).find((m) => m.type === 'pixels');
  eq([again.ticket, again.bytes.byteLength, new Uint8Array(again.bytes)[0]], [4, 4 * 2 * 4, 9], "the canvas's pixels");
  eq(G.readCanvases.at(-1).ctx.ops, [['clearRect', 0, 0, 4, 2], ['drawImage', 'frame', 16, 18, 4, 2, 0, 0, 4, 2]],
     'cleared, then the rectangle asked drawn at its corner, on a canvas of its own');
});

test("a show waits for its picture's decode, and the bitmaps after it with it", async () => {
  const canvas = await fresh();
  send({ type: 'chunk', generation: 7, chunk: chunk(1, KEYFRAME, { rects: [{ x: 0, y: 0, width: 8, height: 8 }], kept: 5 }) });
  send({ type: 'show', ticket: 5, generation: 7 });
  send({ type: 'bitmap', x: 2, y: 2, width: 1, height: 1, data: new Uint8ClampedArray([1, 2, 3, 255]).buffer });
  eq(canvas.ctx.ops, [], 'the bitmap waits behind the show');
  G.decoders[0].answer(64, 64);
  eq(canvas.ctx.ops.filter((op) => Array.isArray(op)).map((op) => op[0]), ['rect', 'rect', 'drawImage', 'putImageData'],
     'the picture, then the bitmap');
});

test('a read of a kept picture no decoder takes, or of another generation, is answered with no pixels', async () => {
  await fresh();
  send({ type: 'chunk', generation: 7, chunk: chunk(1, DELTA, { rects: [], kept: 8 }) });
  eq(await answers(), [{ type: 'decoded', frameId: 1, generation: 7 }], 'a delta before any keyframe, reported');
  send({ type: 'read', read: { kind: 'read', ticket: 8, x: 0, y: 0, width: 2, height: 2 }, generation: 7 });
  eq(await answers(), [{ type: 'pixels', ticket: 8, generation: 7 }], 'and its read answered with none');
  send({ type: 'read', read: { kind: 'read', ticket: 9, x: 0, y: 0, width: 2, height: 2 }, generation: 6 });
  eq(await answers(), [{ type: 'pixels', ticket: 9, generation: 6 }], "another generation's, under its own");
  send({ type: 'show', ticket: 9, generation: 6 });
  send({ type: 'release', ticket: 9, generation: 6 });
  eq(await answers(), [], "another generation's steps change nothing");
});

test('dropAll reports what the decoders held; close reports and takes the decoders down; a chunk after close is still reported', async () => {
  await fresh();
  send({ type: 'chunk', generation: 7, chunk: chunk(1, KEYFRAME) });
  send({ type: 'chunk', generation: 7, chunk: chunk(2, DELTA) });
  await answers();
  send({ type: 'dropAll', generation: 7 });
  eq(await answers(), [{ type: 'decoded', frameId: 1, generation: 7 }, { type: 'decoded', frameId: 2, generation: 7 },
    { type: 'gone', surfaceId: 1, generation: 7 }], 'and says the decoder gone, after what it held (R1-41)');
  eq(G.decoders[0].state, 'closed');
  send({ type: 'chunk', generation: 7, chunk: chunk(3, KEYFRAME) });
  eq(G.decoders.length, 2, 'the surface opens a fresh decoder');
  eq((await answers()).map((m) => m.type), ['configured']);
  send({ type: 'close', generation: 7 });
  eq((await answers()).map((m) => [m.type, m.frameId, m.surfaceId]), [['decoded', 3, undefined], ['gone', undefined, 1]]);
  send({ type: 'chunk', generation: 7, chunk: chunk(4, KEYFRAME) });
  eq(await answers(), [{ type: 'decoded', frameId: 4, generation: 7 }], 'nothing decodes after close');
  eq(G.decoders.length, 2);
});

test("a decoder's own error says it gone before its failure, so the page's watch is ended first", async () => {
  await fresh();
  send({ type: 'chunk', generation: 7, chunk: chunk(1, KEYFRAME) });
  await answers();
  G.decoders[0].init.error(Object.assign(new Error('decode failed'), { name: 'OperationError' }));
  eq((await answers()).map((m) => [m.type, m.frameId, m.surfaceId]), [['decoded', 1, undefined], ['gone', undefined, 1], ['failed', undefined, 1]]);
});

test('the store is resized with the picture carried when asked, and a legacy bitmap is painted', async () => {
  const canvas = await fresh();
  send({ type: 'size', width: 128, height: 96, carry: true });
  eq([canvas.width, canvas.height], [128, 96]);
  eq(canvas.ctx.ops, [['drawImage', 'canvas', 0, 0, 128, 96]], 'the old picture stretched over the new store');
  canvas.ctx.ops.length = 0;
  send({ type: 'size', width: 32, height: 32, carry: false });
  eq(canvas.ctx.ops, [], 'no carry asked, nothing drawn');
  const data = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]).buffer;
  send({ type: 'bitmap', x: 5, y: 6, width: 2, height: 1, data });
  eq(canvas.ctx.ops, [['putImageData', 2, 1, 5, 6, [1, 2, 3, 4]]]);
});

test('counts, pixels and a screenshot are answered to their asker', async () => {
  const canvas = await fresh();
  send({ type: 'counts', generation: 7 });
  eq(await answers(), [{ type: 'counts', generation: 7, counts: { frames: 0, dropped: 0, surfaces: [] }, codecs: [] }]);
  send({ type: 'pixels', id: 3, x: 1, y: 2, w: 2, h: 2 });
  await flush();
  const pixels = G.posted.find((m) => m.type === 'pixels');
  eq([pixels.id, pixels.width, pixels.height, new Uint8ClampedArray(pixels.data).length, new Uint8ClampedArray(pixels.data)[0]], [3, 2, 2, 16, 9]);
  eq(G.transfers[G.posted.indexOf(pixels)].length, 1, 'the pixels are transferred, not copied');
  G.posted.length = 0;
  send({ type: 'screenshot', id: 4 });
  await flush();
  eq(G.posted, [{ type: 'screenshot', id: 4, blob: { type: 'image/png', size: 64 * 64 } }]);
  void canvas;
});

// ── Sharper shrinking (docs/design/2026-12-14-more-space-on-a-computer.md, 8) ──
const glDraws = () => (G.gl ? G.gl.calls.filter((c) => c[0] === 'drawArrays').length : 0);
const shrunkOnto = (canvas) => canvas.ctx.ops.filter((op) => Array.isArray(op) && op[0] === 'drawImage' && op.length === 4);

test("the page's shrink draws into a store of the desktop's own pixels and shrinks it into the canvas by two passes of Lanczos", async () => {
  const canvas = await fresh();
  G.webgl = true;
  send({ type: 'size', width: 128, height: 96, carry: false });
  send({ type: 'shrink', width: 100, height: 75 });
  eq(await answers(), [{ type: 'shrink', state: 'lanczos', from: { width: 128, height: 96 }, to: { width: 100, height: 75 } }]);
  eq([canvas.width, canvas.height], [100, 75], "the canvas on the page has the box's pixels");
  eq(glDraws(), 2, 'shrunk at once, across and then down');
  eq(shrunkOnto(canvas).length, 1, 'and drawn onto the canvas at its corner');
  // Each pass's weights are lanczosWeights', a row a sample.
  const uploads = G.gl.calls.filter((c) => c[0] === 'texImage2D' && c[3] === 'R32F');
  const { lanczosWeights, lanczosRows } = await import('./input.mjs');
  eq(uploads.map((c) => [c[4], c[5]]), [[lanczosWeights(128, 100).taps + 1, 100], [lanczosWeights(96, 75).taps + 1, 75]]);
  eq(Array.from(uploads[0][9]), Array.from(lanczosRows(lanczosWeights(128, 100))));
  const store = G.readCanvases.find((c) => c !== canvas && c.width === 128 && c.height === 96);
  if (!store) throw new Error('no store of the desktop\'s own size');

  // A bitmap goes to the store, and is shrunk at the next frame.
  canvas.ctx.ops.length = 0;
  send({ type: 'bitmap', x: 5, y: 6, width: 1, height: 1, data: new Uint8ClampedArray([1, 2, 3, 4]).buffer });
  eq(store.ctx.ops.at(-1), ['putImageData', 1, 1, 5, 6, [1, 2, 3, 4]]);
  eq(canvas.ctx.ops, [], 'nothing on the canvas until the frame');
  refresh();
  eq([glDraws(), shrunkOnto(canvas).length], [4, 1]);

  // A picture drawn in a presenter's frame is shrunk in that frame.
  canvas.ctx.ops.length = 0;
  send({ type: 'chunk', generation: 7, chunk: chunk(11, KEYFRAME) });
  G.decoders[0].answer(64, 64);
  await answers();
  refresh();
  eq(store.ctx.ops.filter((op) => Array.isArray(op) && op[0] === 'drawImage' && op[1] === 'frame').length, 1, 'drawn into the store');
  await flush();
  eq([glDraws(), shrunkOnto(canvas).length, G.raf.length], [6, 1, 0], 'shrunk before the frame ends, no frame later');

  // What reads the picture reads the desktop's own pixels.
  send({ type: 'screenshot', id: 4 });
  await flush();
  eq(G.posted.find((m) => m.type === 'screenshot').blob.size, 128 * 96);
});

test("a shrink of 0 x 0 gives the browser its scaling back, the canvas the store's size and pixels", async () => {
  const canvas = await fresh();
  G.webgl = true;
  send({ type: 'size', width: 128, height: 96, carry: false });
  send({ type: 'shrink', width: 100, height: 75 });
  await answers();
  canvas.ctx.ops.length = 0;
  send({ type: 'shrink', width: 0, height: 0 });
  eq(await answers(), [{ type: 'shrink', state: 'browser', from: { width: 128, height: 96 }, to: null }]);
  eq([canvas.width, canvas.height], [128, 96]);
  eq(canvas.ctx.ops, [['drawImage', 'canvas', 0, 0]], "the store's pixels");
  send({ type: 'bitmap', x: 1, y: 1, width: 1, height: 1, data: new Uint8ClampedArray([9, 9, 9, 9]).buffer });
  eq(canvas.ctx.ops.at(-1), ['putImageData', 1, 1, 1, 1, [9, 9, 9, 9]], 'drawn on the canvas again');
  refresh();
  eq(glDraws(), 2, 'and shrunk no more');
});

test('a worker with no WebGL 2 says so once, keeps the browser\'s scaling, and tries again only when asked', async () => {
  const canvas = await fresh();
  send({ type: 'size', width: 128, height: 96, carry: false });
  send({ type: 'shrink', width: 100, height: 75 });
  eq(await answers(), [{ type: 'shrink', state: 'failed', reason: 'this browser gives the video worker no WebGL 2' }]);
  eq([canvas.width, canvas.height], [128, 96]);
  send({ type: 'shrink', width: 100, height: 75 });
  eq(await answers(), [], 'not said again, nor tried');
  G.webgl = true;
  send({ type: 'shrink', width: 100, height: 75 });
  eq(await answers(), [], 'nor tried for the page laying the box out again');
  send({ type: 'shrink', width: 100, height: 75, retry: true });
  eq((await answers()).map((m) => m.state), ['lanczos'], 'the switch turned on again tries again');
  eq([canvas.width, canvas.height], [100, 75]);
});

test('a graphics context the browser takes away ends the shrink, said once, the store back on the canvas', async () => {
  const canvas = await fresh();
  G.webgl = true;
  send({ type: 'size', width: 128, height: 96, carry: false });
  send({ type: 'shrink', width: 100, height: 75 });
  await answers();
  G.glLost = true;
  send({ type: 'bitmap', x: 1, y: 1, width: 1, height: 1, data: new Uint8ClampedArray([9, 9, 9, 9]).buffer });
  refresh();
  eq(await answers(), [{ type: 'shrink', state: 'failed', reason: 'the browser took the graphics context away' }]);
  eq([canvas.width, canvas.height], [128, 96]);
});

for (const [name, fn] of tests) {
  try {
    await fn();
    console.log('ok   ' + name);
  } catch (e) {
    failures.push(name);
    console.log('FAIL ' + name + '\n     ' + (e && e.stack ? e.stack : e));
  }
}
if (failures.length) {
  console.log(failures.length + ' failed');
  if (typeof process !== 'undefined') process.exit(1);
  if (typeof Deno !== 'undefined') Deno.exit(1);
}
console.log(tests.length - failures.length + ' passed');
