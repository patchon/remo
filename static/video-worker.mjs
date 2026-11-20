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
import { surfaceDecoders, clipToRects, framePixels } from './input.mjs';

let canvas = null;
let ctx = null;
let video = null;
let generation = 0;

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
    schedule: typeof requestAnimationFrame === 'function' ? (fn) => requestAnimationFrame(fn) : (fn) => setTimeout(fn, 0),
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
      canvas = m.canvas;
      ctx = canvas.getContext('2d');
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
      const put = () => { if (ctx) ctx.putImageData(new ImageData(new Uint8ClampedArray(m.data), m.width, m.height), m.x, m.y); };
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
