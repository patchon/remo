// The video worker: the one-window session's pictures decoded and drawn off
// the main thread (docs/design/2026-10-29-video-worker.md). The page hands
// it `#rdp-canvas`'s drawing surface once (transferControlToOffscreen, HTML
// 4.12.5.3) and then each H.264 chunk as the wasm made it; it runs the
// page's own surfaceDecoders over the browser's VideoDecoder, VideoFrame
// and requestAnimationFrame of this global, draws by drawPicture's rule, and
// answers with each chunk's decode report, which the page hands the session
// as it always has. Nothing here is a second renderer: what differs from
// the page's own path is the thread.
//
// Every message from the page carries the `generation` the page gave the
// session's video, and every answer about a chunk carries it back, so a
// report the dropped decoders of a session that ended still send cannot
// reach the session after it (the page drops another generation's). Tested
// under node against a fake of this global in video-worker.test.mjs; the
// browser runs the real one.
import { surfaceDecoders, clipToRects, framePixels, lanczosWeights, lanczosRows } from './input.mjs';

let canvas = null;
let ctx = null;
let video = null;
let generation = 0;

// ── Sharper shrinking (docs/design/2026-12-14-more-space-on-a-computer.md, 8) ──
// The person's to try, off by default. While the page asks for it
// (`shrink`, the box's size in the display's pixels, sharpShrink in
// input.mjs), every draw goes to `store`, an OffscreenCanvas of the
// desktop's own pixels, and the canvas on the page (`surface`) has the box's
// size and is drawn from the store by a Lanczos-3 shrink in WebGL 2, in the
// frame of the draw. Otherwise the surface is the store, as it always was,
// and the browser scales it into its box. What reads the picture
// (remoPixels, remoScreenshot, a kept picture's read) reads `canvas`, the
// desktop's own pixels either way.
let surface = null;
let surfaceCtx = null;
let store = null;
let shrinker = null;
// Why this worker cannot shrink, until the page asks again with `retry`
// (the switch turned on again): said once, never tried at every frame.
let shrinkFailed = null;
let shrinkSaid = 'browser';
let shrinkDirty = false;
let shrinkQueued = false;
// Inside one of the presenters' animation frames: a shrink then runs at its
// end, in the same frame, never a frame late.
let inFrame = false;

// One triangle over the whole target, made of the vertex's number alone.
// (Lines joined, not a template literal over several: build.rs's comment
// stripper reads no such literal.)
const SHRINK_VERTEX = [
  '#version 300 es',
  'void main() {',
  '  vec2 p = vec2(float((gl_VertexID & 1) << 2) - 1.0, float((gl_VertexID & 2) << 1) - 1.0);',
  '  gl_Position = vec4(p, 0.0, 1.0);',
  '}',
].join('\n');
// One pass of Pillow's resampling: each output sample the weighted sum of
// the samples its row of `weights` names (lanczosRows: where it starts,
// then its taps), across a row (`across`) into the pass between, or down a
// column into the canvas, whose first row is its bottom one. A read past
// the line's end is held to its last sample, with a weight of 0.
const SHRINK_FRAGMENT = [
  '#version 300 es',
  'precision highp float;',
  'precision highp int;',
  'uniform highp sampler2D picture;',
  'uniform highp sampler2D weights;',
  'uniform int taps;',
  'uniform bool across;',
  'uniform int last;',
  'uniform int rows;',
  'out vec4 colour;',
  'void main() {',
  '  ivec2 at = ivec2(gl_FragCoord.xy);',
  '  if (!across) at.y = rows - 1 - at.y;',
  '  int i = across ? at.x : at.y;',
  '  int start = int(texelFetch(weights, ivec2(0, i), 0).r);',
  '  vec3 sum = vec3(0.0);',
  '  for (int k = 0; k < taps; k++) {',
  '    float w = texelFetch(weights, ivec2(k + 1, i), 0).r;',
  '    int s = min(start + k, last);',
  '    sum += w * texelFetch(picture, across ? ivec2(s, at.y) : ivec2(at.x, s), 0).rgb;',
  '  }',
  '  colour = vec4(sum, 1.0);',
  '}',
].join('\n');

/// The Lanczos shrink: a WebGL 2 context of its own on an OffscreenCanvas
/// the size of the box, two passes, Pillow's order (across, then down), the
/// pass between kept to 8 bits as Pillow keeps it, its result drawn onto the
/// surface. `{ failed }` with why where this global cannot.
function makeShrinker() {
  if (typeof OffscreenCanvas !== 'function') return { failed: 'this browser has no OffscreenCanvas in a worker' };
  const out = new OffscreenCanvas(1, 1);
  let gl = null;
  try {
    gl = out.getContext('webgl2', { alpha: false, antialias: false, depth: false, stencil: false, premultipliedAlpha: false, preserveDrawingBuffer: false });
  } catch (_) {
    gl = null;
  }
  if (!gl || typeof gl.createShader !== 'function') return { failed: 'this browser gives the video worker no WebGL 2' };
  let lost = false;
  if (typeof out.addEventListener === 'function') {
    out.addEventListener('webglcontextlost', (e) => { e.preventDefault(); lost = true; });
  }
  const shader = (type, source) => {
    const s = gl.createShader(type);
    gl.shaderSource(s, source);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error('a shader did not compile: ' + gl.getShaderInfoLog(s));
    return s;
  };
  const program = gl.createProgram();
  try {
    gl.attachShader(program, shader(gl.VERTEX_SHADER, SHRINK_VERTEX));
    gl.attachShader(program, shader(gl.FRAGMENT_SHADER, SHRINK_FRAGMENT));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error('the shaders did not link: ' + gl.getProgramInfoLog(program));
  } catch (e) {
    return { failed: e.message };
  }
  const at = (name) => gl.getUniformLocation(program, name);
  const u = { picture: at('picture'), weights: at('weights'), taps: at('taps'), across: at('across'), last: at('last'), rows: at('rows') };
  const texture = () => {
    const t = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, t);
    // texelFetch alone reads them, but a texture whose filter wants
    // mipmaps it lacks is incomplete and reads as nothing.
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return t;
  };
  const picture = texture();
  const between = texture();
  const acrossWeights = texture();
  const downWeights = texture();
  const frame = gl.createFramebuffer();
  gl.bindVertexArray(gl.createVertexArray());
  gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
  gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
  gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
  const most = gl.getParameter(gl.MAX_TEXTURE_SIZE);
  // The sizes each texture was made for, so a frame of the same sizes only
  // uploads the store's pixels.
  const made = { inW: 0, inH: 0, outW: 0, outH: 0 };
  let acrossTaps = 0;
  let downTaps = 0;
  const weightsFor = (t, inSize, outSize) => {
    const w = lanczosWeights(inSize, outSize);
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R32F, w.taps + 1, outSize, 0, gl.RED, gl.FLOAT, lanczosRows(w));
    return w.taps;
  };
  const pass = (source, weights, taps, across, last, rows) => {
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, source);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, weights);
    gl.uniform1i(u.picture, 0);
    gl.uniform1i(u.weights, 1);
    gl.uniform1i(u.taps, taps);
    gl.uniform1i(u.across, across ? 1 : 0);
    gl.uniform1i(u.last, last);
    gl.uniform1i(u.rows, rows);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };
  return {
    lost: () => lost || gl.isContextLost(),
    /// `from`, the store, shrunk into `outW` x `outH` and drawn at the
    /// corner of `into`, a 2d context of that size. Throws for sizes the
    /// graphics card does not take.
    shrink(from, into, outW, outH) {
      const inW = from.width, inH = from.height;
      if (Math.max(inW, inH, outW, outH) > most) throw new Error(`a texture of ${Math.max(inW, inH, outW, outH)} pixels is past this graphics card's ${most}`);
      gl.useProgram(program);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, picture);
      if (inW !== made.inW || inH !== made.inH) gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, from);
      else gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, from);
      if (inW !== made.inW || outW !== made.outW) acrossTaps = weightsFor(acrossWeights, inW, outW);
      if (inH !== made.inH || outH !== made.outH) downTaps = weightsFor(downWeights, inH, outH);
      if (inH !== made.inH || outW !== made.outW) {
        gl.bindTexture(gl.TEXTURE_2D, between);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, outW, inH, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
        gl.bindFramebuffer(gl.FRAMEBUFFER, frame);
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, between, 0);
        if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) throw new Error('the pass between could not be drawn into');
      }
      Object.assign(made, { inW, inH, outW, outH });
      if (out.width !== outW) out.width = outW;
      if (out.height !== outH) out.height = outH;
      gl.bindFramebuffer(gl.FRAMEBUFFER, frame);
      gl.viewport(0, 0, outW, inH);
      pass(picture, acrossWeights, acrossTaps, true, inW - 1, inH);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.viewport(0, 0, outW, outH);
      pass(between, downWeights, downTaps, false, inH - 1, outH);
      into.drawImage(out, 0, 0);
    },
  };
}

/// The page's word on the shrink (`shrink`): the box's size in the
/// display's pixels, or 0 x 0 for the browser's own scaling; `retry` once
/// the switch is turned on again after the worker could not.
function setShrink(width, height, retry) {
  if (!surface) return;
  if (retry) shrinkFailed = null;
  if (!(width > 0 && height > 0) || shrinkFailed) {
    toSurface();
    if (!shrinkFailed) sayShrink('browser');
    return;
  }
  if (!shrinker) {
    const made = makeShrinker();
    if (made.failed) { failShrink(made.failed); return; }
    shrinker = made;
  }
  if (!store) {
    store = new OffscreenCanvas(Math.max(1, surface.width), Math.max(1, surface.height));
    const storeCtx = store.getContext('2d');
    if (surface.width > 0 && surface.height > 0) storeCtx.drawImage(surface, 0, 0);
    canvas = store;
    ctx = storeCtx;
  }
  if (surface.width !== width) surface.width = width;
  if (surface.height !== height) surface.height = height;
  // At once: the page has laid the box out for the canvas's new size.
  shrinkDirty = true;
  present();
  if (store) sayShrink('lanczos');
}

/// Back to the browser's scaling: the surface takes the store's size and
/// pixels and is the store again.
function toSurface() {
  if (!store) return;
  surface.width = store.width;
  surface.height = store.height;
  if (store.width > 0 && store.height > 0) surfaceCtx.drawImage(store, 0, 0);
  canvas = surface;
  ctx = surfaceCtx;
  store = null;
}

function failShrink(reason) {
  shrinkFailed = String(reason);
  shrinker = null;
  toSurface();
  shrinkSaid = 'failed';
  post({ type: 'shrink', state: 'failed', reason: shrinkFailed });
}

/// Said to the page once a change, for its Logs line and its own rule.
function sayShrink(state) {
  if (state === shrinkSaid) return;
  shrinkSaid = state;
  post({
    type: 'shrink', state,
    from: { width: canvas.width, height: canvas.height },
    to: state === 'lanczos' ? { width: surface.width, height: surface.height } : null,
  });
}

/// A draw went to the store: shrunk once, in this frame where the draw was
/// a presenter's, else at the next animation frame.
function drawn() {
  if (!store) return;
  shrinkDirty = true;
  if (shrinkQueued) return;
  shrinkQueued = true;
  if (inFrame) queueMicrotask(present);
  else if (typeof requestAnimationFrame === 'function') requestAnimationFrame(() => present());
  else setTimeout(present, 0);
}

function present() {
  shrinkQueued = false;
  if (!store || !shrinkDirty) return;
  shrinkDirty = false;
  try {
    shrinker.shrink(store, surfaceCtx, surface.width, surface.height);
  } catch (e) {
    failShrink(e && e.message ? e.message : String(e));
    return;
  }
  if (shrinker.lost()) failShrink('the browser took the graphics context away');
}

// Answers leave in one message a task: a decoded chunk's report and its
// decode time are two hooks of surfaceDecoders', and a picture's draw may
// close others, so a frame's worth of answers is one postMessage.
const outgoing = [];
// The buffers that go with the batch transferred, not copied: a picture's
// pixels on their way back to core.
const transfers = [];
let flushQueued = false;
function post(message, transfer) {
  outgoing.push(message);
  if (transfer) transfers.push(...transfer);
  if (flushQueued) return;
  flushQueued = true;
  queueMicrotask(() => {
    flushQueued = false;
    const batch = outgoing.splice(0);
    if (batch.length) self.postMessage({ type: 'batch', messages: batch }, transfers.splice(0));
  });
}

/// The drawing of a rectangle of a decoded picture read back off a canvas:
/// framePixels' way where copyTo gives no RGBA. One canvas, kept, grown to
/// the largest rectangle asked.
let readCanvas = null;
let readCtx = null;
function readDrawn(frame, x, y, width, height) {
  if (typeof OffscreenCanvas !== 'function') return null;
  if (!readCanvas) {
    readCanvas = new OffscreenCanvas(width, height);
    readCtx = readCanvas.getContext('2d', { willReadFrequently: true });
  }
  if (readCanvas.width < width) readCanvas.width = width;
  if (readCanvas.height < height) readCanvas.height = height;
  // Cleared first: where a picture does not reach, nothing of the one read
  // before it is taken for its own.
  readCtx.clearRect(0, 0, width, height);
  readCtx.drawImage(frame, x, y, width, height, 0, 0, width, height);
  const data = readCtx.getImageData(0, 0, width, height).data;
  return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
}

/// An error as it crosses to the page: its name and message, since an
/// Error does not always clone and the page only logs it.
function errorInfo(e) {
  if (e === undefined || e === null) return undefined;
  if (typeof e === 'object') return { name: String(e.name || 'Error'), message: String(e.message || e) };
  return { name: 'Error', message: String(e) };
}

/// The page's drawPicture, on the worker's context: a picture is painted to
/// the clip the wasm made (core's picture_clip), and one with none is not
/// drawn (R10 and R11 of docs/design/2026-10-02-page-geometry-onto-core.md).
function drawPicture(p) {
  const clip = p.clip;
  if (!clip || !ctx) return false;
  ctx.save();
  ctx.beginPath();
  ctx.rect(clip.x, clip.y, clip.width, clip.height);
  ctx.clip();
  // Within its clip, only the rectangles its stream named (SC-19).
  if (!clipToRects(ctx, p.rects, 0, 0)) { ctx.restore(); return false; }
  ctx.drawImage(p.frame, p.x, p.y, p.width, p.height);
  ctx.restore();
  drawn();
  return true;
}

/// The decoders for one session's video, as the page makes them for its
/// own path: every browser object of this global, the page's configure()
/// keys as `config.decoder`, and the hooks as messages.
function start(config) {
  const g = generation;
  const hasDecoder = typeof VideoDecoder === 'function' && typeof EncodedVideoChunk === 'function';
  video = surfaceDecoders({
    createDecoder: (init) => (hasDecoder ? new VideoDecoder(init) : null),
    encodedChunk: (init) => new EncodedVideoChunk(init),
    config: config.decoder || {},
    report: (frameId) => post({ type: 'decoded', frameId, generation: g }),
    // A kept picture read, answered with its pixels or with none.
    pixels: (ticket, bytes) => {
      if (!bytes) { post({ type: 'pixels', ticket, generation: g }); return; }
      // The whole of a buffer crosses; a view of part of one is copied.
      const whole = bytes.byteOffset === 0 && bytes.byteLength === bytes.buffer.byteLength ? bytes : bytes.slice();
      post({ type: 'pixels', ticket, bytes: whole.buffer, generation: g }, [whole.buffer]);
    },
    copyPixels: (frame, rect) => framePixels(frame, rect, readDrawn),
    draw: drawPicture,
    closeFrame: (frame) => { try { frame.close(); } catch (_) { /* already closed */ } },
    squareFrame: (frame, displayWidth, displayHeight) => new VideoFrame(frame, { displayWidth, displayHeight }),
    // One draw a refresh per surface, as the page's presenter is paced; a
    // global without animation frames presents at the next task.
    schedule: typeof requestAnimationFrame === 'function'
      ? (fn) => requestAnimationFrame((t) => {
        inFrame = true;
        try { fn(t); } finally { inFrame = false; }
      })
      : (fn) => setTimeout(fn, 0),
    now: () => performance.now(),
    limit: config.limit,
    maxAgeMs: config.maxAgeMs,
    on: {
      configured: (surfaceId, codec) => post({ type: 'configured', surfaceId, codec, generation: g }),
      decoded: (surfaceId, ms) => post({ type: 'decodeTime', surfaceId, ms, generation: g }),
      gone: (surfaceId) => post({ type: 'gone', surfaceId, generation: g }),
      failed: (surfaceId, e, how) => post({
        type: 'failed', surfaceId, error: errorInfo(e), unsupported: Boolean(how && how.unsupported),
        codec: how ? how.codec : undefined, generation: g,
      }),
      warn: (message, e) => post({ type: 'warn', message, error: errorInfo(e), generation: g }),
    },
  });
}

/// The canvas's store, `width` x `height`, with what it showed stretched
/// over the new store when `carry` says so: the page's carryPicture for one
/// desktop, whose rectangle is the whole store.
function resize(width, height, carry) {
  if (!canvas) return;
  let previous = null;
  if (carry && canvas.width > 0 && canvas.height > 0 && width > 0 && height > 0) {
    previous = new OffscreenCanvas(canvas.width, canvas.height);
    previous.getContext('2d').drawImage(canvas, 0, 0);
  }
  canvas.width = width;
  canvas.height = height;
  if (previous) ctx.drawImage(previous, 0, 0, width, height);
  drawn();
}

self.onmessage = (e) => {
  const m = e.data;
  switch (m.type) {
    case 'hello':
      post({
        type: 'ready',
        videoDecoder: typeof VideoDecoder === 'function' && typeof EncodedVideoChunk === 'function',
        animationFrames: typeof requestAnimationFrame === 'function',
      });
      break;
    case 'canvas':
      // Once for the page's life; anything of a shrink belongs to the
      // surface before it.
      surface = m.canvas;
      surfaceCtx = surface.getContext('2d');
      canvas = surface;
      ctx = surfaceCtx;
      store = null;
      shrinker = null;
      shrinkFailed = null;
      shrinkSaid = 'browser';
      shrinkDirty = false;
      break;
    case 'shrink':
      setShrink(m.width, m.height, m.retry === true);
      break;
    case 'start':
      if (video) video.close();
      generation = m.generation;
      start(m.config || {});
      break;
    case 'chunk':
      // A chunk of another generation belongs to decoders already dropped;
      // reported under its own generation, which the page lets go.
      if (video && m.generation === generation) video.accept(m.chunk);
      else post({ type: 'decoded', frameId: m.chunk.frameId, generation: m.generation });
      break;
    // A kept picture's steps, in their place among the bitmaps
    // (docs/design/2026-11-20-a-picture-kept-where-it-was-decoded.md).
    // Another generation's picture is gone with its decoders.
    case 'show':
      if (video && m.generation === generation) video.show(m.ticket);
      break;
    case 'release':
      if (video && m.generation === generation) video.release(m.ticket);
      break;
    case 'read':
      if (video && m.generation === generation) video.read(m.read);
      else post({ type: 'pixels', ticket: m.read.ticket, generation: m.generation });
      break;
    case 'dropAll':
      if (video) video.dropAll();
      break;
    case 'close':
      if (video) video.close();
      video = null;
      break;
    case 'size':
      resize(m.width, m.height, m.carry);
      break;
    case 'bitmap': {
      // In its place among the kept pictures' steps, and no picture sent
      // before it paints over it (surfaceDecoders' bitmap).
      const put = () => { if (ctx) { ctx.putImageData(new ImageData(new Uint8ClampedArray(m.data), m.width, m.height), m.x, m.y); drawn(); } };
      if (video) video.bitmap({ x: m.x, y: m.y, width: m.width, height: m.height }, put);
      else put();
      break;
    }
    case 'counts':
      post({
        type: 'counts', generation: m.generation,
        counts: video ? video.counts() : { frames: 0, dropped: 0, surfaces: [] },
        codecs: video ? video.codecs() : [],
      });
      break;
    case 'pixels': {
      // For tools/browser_repro.py and the page's own checks: the pixels of
      // a rectangle of the store, as getImageData gives them.
      const image = ctx ? ctx.getImageData(m.x, m.y, m.w, m.h) : null;
      const data = image ? image.data.slice() : new Uint8ClampedArray(0);
      self.postMessage({ type: 'pixels', id: m.id, width: image ? image.width : 0, height: image ? image.height : 0, data: data.buffer }, [data.buffer]);
      break;
    }
    case 'screenshot':
      if (!canvas) { self.postMessage({ type: 'screenshot', id: m.id, blob: null }); break; }
      canvas.convertToBlob({ type: 'image/png' }).then(
        (blob) => self.postMessage({ type: 'screenshot', id: m.id, blob }),
        (err) => self.postMessage({ type: 'screenshot', id: m.id, blob: null, error: errorInfo(err) }));
      break;
    default:
      break;
  }
};

// The ledgers' sweep, on this global's clock: a surface whose frames went
// unacknowledged sends no more chunks to run it from (surfaceDecoders).
setInterval(() => { if (video) video.sweep(performance.now()); }, 500);
