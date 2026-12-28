// Unit tests for devices.mjs, the page's engines for a camera, a microphone
// and USB devices of this computer's in the session
// (docs/design/2026-12-03-camera-microphone-and-usb.md, sections 3 to 5) and
// for a folder (docs/design/2026-12-28-a-folder-of-this-computers.md).
// Any ES module runtime will do:
//   node static/devices.test.mjs
//   deno run --allow-read=static static/devices.test.mjs
// `make test_js` runs every static/*.test.mjs. Every browser object the
// engines use is injected, so each is faked here and recorded, as
// input.test.mjs fakes VideoDecoder for surfaceDecoders. The worklet,
// mic-worklet.mjs, is imported last under a fake of the audio worklet's
// global scope, so what is tested is the file the proxy serves.
import {
  CAMERA_SIZES_WIDE, CAMERA_SIZES_STANDARD, CAMERA_MAX_FPS, cameraMediaTypes,
  H264_LEVELS, h264Codec, cameraBitrate, cameraEncoderConfig,
  CAMERA_NEW_FRAME_MS, CAMERA_FIRST_FRAME_MS, CAMERA_ENCODE_MS, CAMERA_KEYFRAME_MS, cameraSampleLimit, cameraSharer,
  MIC_WORKLET_NAME, MIC_TICK_MS, MIC_CATCH_UP_MS, MIC_CAPTURE_QUIET_MS, MIC_DEFAULT_PACKET_MS,
  pcm16, mixPlanes, resampler, packetizer, micSharer,
  usbSetup, usbHighSpeed, usbDescriptors, usbRunner,
  FOLDER_NAMES_KEPT_MS, FOLDER_NAMES_KEPT, FOLDER_FILES_AT_ONCE, folderServer,
} from './devices.mjs';

const failures = [];
const tests = [];
function test(name, fn) { tests.push([name, fn]); }
function eq(actual, expected, what) {
  const a = JSON.stringify(actual), b = JSON.stringify(expected);
  if (a !== b) throw new Error((what ? what + ': ' : '') + 'got ' + a + ', expected ' + b);
}
function ok(value, what) {
  if (!value) throw new Error(what || 'expected a true value');
}
async function rejects(promise, what) {
  let threw = false;
  try { await promise; } catch (_) { threw = true; }
  if (!threw) throw new Error((what ? what + ': ' : '') + 'expected a rejection');
}
// Every promise chain the engines started, settled: a real macrotask runs
// after every microtask queued before it.
const realSetTimeout = globalThis.setTimeout;
function settle() { return new Promise((resolve) => realSetTimeout(resolve, 0)); }

/// A clock the test moves: `now`, `setTimeout`, `clearTimeout`,
/// `setInterval` and `clearInterval` over it. `advance(ms)` runs each timer
/// due on the way at its own time, letting the engines' promises settle
/// before and after each.
function fakeClock() {
  const c = { t: 0, timers: [], seq: 0 };
  c.now = () => c.t;
  c.setTimeout = (fn, ms) => { c.seq += 1; c.timers.push({ id: c.seq, at: c.t + Math.max(0, ms || 0), fn }); return c.seq; };
  c.clearTimeout = (id) => { c.timers = c.timers.filter((x) => x.id !== id); };
  c.setInterval = (fn, ms) => { c.seq += 1; c.timers.push({ id: c.seq, at: c.t + ms, fn, every: ms }); return c.seq; };
  c.clearInterval = c.clearTimeout;
  c.advance = async (ms) => {
    const end = c.t + ms;
    for (;;) {
      await settle();
      const due = c.timers.filter((x) => x.at <= end).sort((a, b) => a.at - b.at || a.id - b.id)[0];
      if (!due) break;
      c.t = due.at;
      if (due.every) due.at += due.every;
      else c.timers = c.timers.filter((x) => x !== due);
      due.fn();
    }
    c.t = end;
    await settle();
  };
  return c;
}

// ── The camera's media types ─────────────────────────────────────────────

const h264 = (width, height, fps = 30) => ({ format: 'h264', width, height, fpsNumerator: fps, fpsDenominator: 1 });

test('the standard sizes are the ones the design names, largest first', () => {
  eq(CAMERA_SIZES_WIDE, [[1280, 720], [960, 540], [640, 360]]);
  eq(CAMERA_SIZES_STANDARD, [[640, 480], [320, 240]]);
  eq(CAMERA_MAX_FPS, 30);
});

test('a 16:9 camera is offered the 16:9 sizes it reaches, at its rate', () => {
  eq(cameraMediaTypes({ width: 1280, height: 720, frameRate: 30 }, {}),
    [h264(1280, 720), h264(960, 540), h264(640, 360)]);
  eq(cameraMediaTypes({ width: 1920, height: 1080, frameRate: 30 }, {}),
    [h264(1280, 720), h264(960, 540), h264(640, 360)], 'never more than the largest standard size');
  eq(cameraMediaTypes({ width: 1024, height: 576, frameRate: 30 }, {}),
    [h264(960, 540), h264(640, 360)], 'never larger than the camera');
});

test('a 4:3 camera is offered the 4:3 sizes it reaches', () => {
  eq(cameraMediaTypes({ width: 640, height: 480, frameRate: 30 }, {}), [h264(640, 480), h264(320, 240)]);
  eq(cameraMediaTypes({ width: 1280, height: 960, frameRate: 30 }, {}), [h264(640, 480), h264(320, 240)]);
  eq(cameraMediaTypes({ width: 400, height: 300, frameRate: 30 }, {}), [h264(320, 240)]);
});

test('a camera in portrait is offered the sizes turned', () => {
  eq(cameraMediaTypes({ width: 720, height: 1280, frameRate: 30 }, {}),
    [h264(720, 1280), h264(540, 960), h264(360, 640)]);
});

test('a camera smaller than every standard size is offered its own size, even', () => {
  eq(cameraMediaTypes({ width: 161, height: 121, frameRate: 30 }, {}), [h264(160, 120)]);
});

test('the frame rate is the camera\'s, at most 30, and 30 where it says none', () => {
  eq(cameraMediaTypes({ width: 640, height: 480, frameRate: 15 }, {})[0], h264(640, 480, 15));
  eq(cameraMediaTypes({ width: 640, height: 480, frameRate: 60 }, {})[0], h264(640, 480, 30));
  eq(cameraMediaTypes({ width: 640, height: 480, frameRate: 29.97 }, {})[0], h264(640, 480, 30));
  eq(cameraMediaTypes({ width: 640, height: 480 }, {})[0], h264(640, 480, 30));
  eq(cameraMediaTypes({ width: 640, height: 480 }, { frameRate: { min: 1, max: 24 } })[0], h264(640, 480, 24));
});

test('settings that lack the size are read from the capabilities, else 640 x 480', () => {
  eq(cameraMediaTypes({}, { width: { min: 1, max: 1280 }, height: { min: 1, max: 720 } }),
    [h264(1280, 720), h264(960, 540), h264(640, 360)]);
  eq(cameraMediaTypes(undefined, undefined), [h264(640, 480), h264(320, 240)]);
  eq(cameraMediaTypes({ width: 'x', height: -1 }, { width: {} }), [h264(640, 480), h264(320, 240)]);
});

// ── H.264 levels ─────────────────────────────────────────────────────────

// ITU-T H.264 (08/2021) Table A-1, typed again here from the standard rather
// than read from the module, so that a slip in either copy shows: the
// level, MaxMBPS (macroblocks a second), MaxFS (macroblocks a frame) and
// MaxBR (1000 bits a second for Baseline). Level 1b is not offered.
const TABLE_A1 = [
  ['1', 1485, 99, 64], ['1.1', 3000, 396, 192], ['1.2', 6000, 396, 384], ['1.3', 11880, 396, 768],
  ['2', 11880, 396, 2000], ['2.1', 19800, 792, 4000], ['2.2', 20250, 1620, 4000],
  ['3', 40500, 1620, 10000], ['3.1', 108000, 3600, 14000], ['3.2', 216000, 5120, 20000],
  ['4', 245760, 8192, 20000], ['4.1', 245760, 8192, 50000], ['4.2', 522240, 8704, 50000],
  ['5', 589824, 22080, 135000], ['5.1', 983040, 36864, 240000], ['5.2', 2073600, 36864, 240000],
  ['6', 4177920, 139264, 240000], ['6.1', 8355840, 139264, 480000], ['6.2', 16711680, 139264, 800000],
];
const levelIdc = (name) => Math.round(Number(name) * 10);
const codecOf = (name) => 'avc1.42E0' + levelIdc(name).toString(16).toUpperCase().padStart(2, '0');
/// The lowest level of Table A-1 that takes a picture, by A.3.1: the
/// frame's macroblocks within MaxFS, each side within Sqrt(MaxFS * 8), the
/// macroblocks a second within MaxMBPS and the bit rate within MaxBR.
function expectedLevel(width, height, fps, bitrate) {
  const w = Math.ceil(width / 16), h = Math.ceil(height / 16);
  for (const [name, mbps, fs, br] of TABLE_A1) {
    if (w * h <= fs && w <= Math.sqrt(fs * 8) && h <= Math.sqrt(fs * 8) && w * h * fps <= mbps && bitrate <= br * 1000) return name;
  }
  return null;
}

test('the module\'s level table is Table A-1', () => {
  eq(H264_LEVELS.map(([idc, mbps, fs, br]) => [idc, mbps, fs, br]),
    TABLE_A1.map(([name, mbps, fs, br]) => [levelIdc(name), mbps, fs, br]));
});

test('the codec is Constrained Baseline at the level the size and rate need', () => {
  eq(h264Codec(1280, 720, 30), 'avc1.42E01F', '720p30 is level 3.1');
  eq(h264Codec(960, 540, 30), 'avc1.42E01F', '2040 macroblocks are past level 3\'s 1620');
  eq(h264Codec(640, 480, 30), 'avc1.42E01E', 'VGA at 30 is level 3');
  eq(h264Codec(640, 360, 30), 'avc1.42E01E');
  eq(h264Codec(320, 240, 30), 'avc1.42E00D', '9000 macroblocks a second is level 1.3');
  eq(h264Codec(1920, 1080, 30), 'avc1.42E028', '1080p30 is level 4');
  eq(h264Codec(176, 144, 15), 'avc1.42E00A', 'QCIF at 15 is level 1');
});

test('each level\'s limits are its own: one macroblock or one a second past is the next level', () => {
  eq(h264Codec(176, 144, 15), 'avc1.42E00A', '99 macroblocks at 1485 a second');
  eq(h264Codec(176, 144, 16), 'avc1.42E00B', '1584 a second is past level 1');
  eq(h264Codec(192, 144, 1), 'avc1.42E00B', '108 macroblocks are past level 1\'s 99');
  eq(h264Codec(352, 288, 30), 'avc1.42E00D', '396 macroblocks at 11880 a second');
  eq(h264Codec(352, 304, 1), 'avc1.42E015', '418 macroblocks are past 396');
  eq(h264Codec(1280, 720, 60), 'avc1.42E020', '216000 a second is level 3.2');
});

test('a side past Sqrt(MaxFS * 8) needs a higher level whatever the frame\'s size (A.3.1)', () => {
  // 120 x 13 macroblocks: 1560 fit level 2.2's 1620, but 120 is past
  // Sqrt(1620 * 8), about 113.8, at levels 2.2 and 3.
  eq(h264Codec(1920, 200, 10), 'avc1.42E01F');
  eq(expectedLevel(1920, 200, 10, 0), '3.1');
});

test('the bit rate asked for is held to MaxBR', () => {
  eq(h264Codec(176, 144, 15, 64000), 'avc1.42E00A');
  eq(h264Codec(176, 144, 15, 300000), 'avc1.42E00C', 'past level 1.1\'s 192 kbit/s');
});

test('a picture no level takes has no codec', () => {
  eq(h264Codec(16384, 16384, 30), null);
  eq(h264Codec(1920, 1080, 1000), 'avc1.42E03D', '8.16 million macroblocks a second is level 6.1');
  eq(h264Codec(1920, 1080, 3000), null, 'and 24.5 million past level 6.2');
});

test('the level is the lowest Table A-1 allows, over many sizes and rates', () => {
  let seed = 7;
  const random = (n) => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed % n; };
  for (let i = 0; i < 3000; i++) {
    const width = 16 + random(4096), height = 16 + random(2304), fps = 1 + random(60);
    const bitrate = random(4) === 0 ? random(30000000) : 0;
    const name = expectedLevel(width, height, fps, bitrate);
    eq(h264Codec(width, height, fps, bitrate), name === null ? null : codecOf(name), width + 'x' + height + '@' + fps + ' ' + bitrate);
  }
});

test('the bit rate is about 0.1 bit a pixel a frame, at least 300 kbit/s', () => {
  eq(cameraBitrate(1280, 720, 30), 2764800);
  eq(cameraBitrate(640, 480, 30), 921600);
  eq(cameraBitrate(320, 240, 30), 300000);
});

test('the encoder\'s configuration is the design\'s', () => {
  eq(cameraEncoderConfig(h264(1280, 720)), {
    codec: 'avc1.42E01F', width: 1280, height: 720, framerate: 30, bitrate: 2764800,
    latencyMode: 'realtime', avc: { format: 'annexb' }, hardwareAcceleration: 'no-preference',
  });
  eq(cameraEncoderConfig({ format: 'h264', width: 640, height: 480, fpsNumerator: 30000, fpsDenominator: 1001 }).framerate, 30000 / 1001);
  let threw = false;
  try { cameraEncoderConfig({ format: 'mjpg', width: 640, height: 480, fpsNumerator: 30, fpsDenominator: 1 }); } catch (e) { threw = e instanceof TypeError; }
  ok(threw, 'only H.264 is encoded');
});

// ── The camera sharer ────────────────────────────────────────────────────

/// A camera, an encoder and a clock, every call recorded. The encoder
/// answers each encode on its own unless `auto` is false, when the test
/// answers with `answer()`.
function camera(opts = {}) {
  const clock = fakeClock();
  const h = {
    clock, constraints: [], encoders: [], frames: [], processors: [], videos: [], logged: [],
    settings: opts.settings || { width: 1280, height: 720, frameRate: 30 },
    capabilities: opts.capabilities || { width: { min: 1, max: 1920 }, height: { min: 1, max: 1080 } },
    supported: opts.supported !== false, auto: opts.auto !== false,
  };
  class FakeVideoFrame {
    constructor(source, init) {
      this.source = source.source || source.name || 'frame';
      this.timestamp = init && init.timestamp !== undefined ? init.timestamp : source.timestamp;
      this.closed = false;
      h.frames.push(this);
    }
    close() { this.closed = true; }
  }
  // A picture from the camera, as MediaStreamTrackProcessor hands it on.
  h.picture = (name) => {
    const f = Object.assign(Object.create(FakeVideoFrame.prototype), { source: name, timestamp: 0, closed: false });
    h.frames.push(f);
    return f;
  };
  class FakeEncoder {
    static isConfigSupported(config) { return Promise.resolve({ supported: h.supported, config }); }
    constructor({ output, error }) {
      Object.assign(this, { output, error, state: 'unconfigured', encoded: [], config: null });
      h.encoders.push(this);
    }
    configure(config) { this.config = config; this.state = 'configured'; }
    encode(frame, options) {
      if (this.state !== 'configured') throw new Error('InvalidStateError');
      this.encoded.push({ timestamp: frame.timestamp, key: !!(options && options.keyFrame), source: frame.source });
      if (h.auto) queueMicrotask(() => this.answer());
    }
    close() { this.state = 'closed'; }
    answer(bytes) {
      const e = this.encoded.shift();
      const data = bytes || [0, 0, 0, 1, e.key ? 0x65 : 0x41, e.source.length];
      this.output({ timestamp: e.timestamp, type: e.key ? 'key' : 'delta', byteLength: data.length, copyTo: (dest) => dest.set(data) });
    }
  }
  class FakeProcessor {
    constructor({ track }) {
      Object.assign(this, { track, queue: [], waiting: null, cancelled: false });
      h.processors.push(this);
      const self = this;
      this.readable = {
        getReader: () => ({
          read: () => (self.queue.length ? Promise.resolve({ value: self.queue.shift(), done: false })
            : new Promise((resolve) => { self.waiting = resolve; })),
          cancel: () => {
            self.cancelled = true;
            if (self.waiting) { const w = self.waiting; self.waiting = null; w({ value: undefined, done: true }); }
            return Promise.resolve();
          },
        }),
      };
    }
    push(frame) {
      if (this.waiting) { const w = this.waiting; this.waiting = null; w({ value: frame, done: false }); } else this.queue.push(frame);
    }
  }
  h.track = { kind: 'video', stopped: false, stop() { this.stopped = true; }, getSettings: () => h.settings, getCapabilities: () => h.capabilities };
  h.stream = { getVideoTracks: () => [h.track], getTracks: () => [h.track] };
  h.sharer = cameraSharer({
    getUserMedia: (constraints) => { h.constraints.push(constraints); return Promise.resolve(h.stream); },
    MediaStreamTrackProcessor: opts.noProcessor ? undefined : FakeProcessor,
    VideoFrame: FakeVideoFrame,
    VideoEncoder: FakeEncoder,
    createVideo: () => {
      const v = { readyState: 0, played: false, callbacks: [], source: 'video',
        play() { this.played = true; return Promise.resolve(); } };
      if (!opts.noFrameCallback) v.requestVideoFrameCallback = (fn) => { v.callbacks.push(fn); return v.callbacks.length; };
      h.videos.push(v);
      return v;
    },
    now: clock.now, setTimeout: clock.setTimeout, clearTimeout: clock.clearTimeout,
    log: (level, ...parts) => h.logged.push([level, parts.map(String).join(' ')]),
  });
  h.push = async (name) => { h.processors[h.processors.length - 1].push(h.picture(name)); await settle(); };
  return h;
}
const nal = (bytes) => Array.from(bytes).slice(4, 5)[0];

test('open asks for the camera named at up to 1280 x 720 and 30 frames, and says what it offers', async () => {
  const h = camera();
  const opened = await h.sharer.open('cam-1');
  eq(h.constraints, [{ audio: false, video: { width: { ideal: 1280 }, height: { ideal: 720 }, frameRate: { ideal: 30 }, deviceId: { exact: 'cam-1' } } }]);
  ok(opened.mediaStream === h.stream, 'the stream is the page\'s, for its preview');
  ok(h.sharer.mediaStream === h.stream);
  eq(opened.settings, h.settings);
  eq(opened.mediaTypes, cameraMediaTypes(h.settings, h.capabilities));
  eq(h.processors.length, 1, 'frames are read with MediaStreamTrackProcessor where it exists');
  const any = camera();
  await any.sharer.open();
  eq(any.constraints[0].video.deviceId, undefined, 'no device named, the browser\'s choice');
});

test('start configures one encoder from the media type; a configuration the browser refuses is a rejection', async () => {
  const h = camera();
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  eq(h.encoders.length, 1);
  eq(h.encoders[0].config, cameraEncoderConfig(h264(640, 480)));
  const refused = camera({ supported: false });
  await refused.sharer.open('cam');
  await rejects(refused.sharer.start(0, h264(640, 480)));
  eq(refused.encoders.length, 0);
});

test('a sample is the newest picture, the others closed unsent; the first a keyframe', async () => {
  const h = camera();
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(1280, 720));
  await h.push('a');
  await h.push('b');
  const first = h.frames.find((f) => f.source === 'a');
  ok(first.closed, 'the older picture is let go at once');
  const bytes = await h.sharer.sample(0);
  ok(bytes instanceof Uint8Array);
  eq(nal(bytes), 0x65, 'the first sample after start is a keyframe');
  eq(h.sharer.stats().dropped, 1);
  eq(h.sharer.stats().keyframes, 1);
  await h.push('c');
  const next = await h.sharer.sample(0);
  eq(nal(next), 0x41, 'then a picture that is not one');
  eq(h.sharer.stats().samples, 2);
  eq(h.sharer.stats().bytes, bytes.length + next.length);
});

test('a keyframe every 2 s by the clock', async () => {
  const h = camera();
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  const keys = [];
  for (let i = 0; i < 8; i++) {
    await h.push('p' + i);
    keys.push(nal(await h.sharer.sample(0)) === 0x65);
    await h.clock.advance(CAMERA_KEYFRAME_MS / 4);
  }
  eq(CAMERA_KEYFRAME_MS, 2000);
  eq(keys, [true, false, false, false, true, false, false, false]);
});

test('a close while the camera opens lets it go when it comes, and the later of two opens wins', async () => {
  const h = camera();
  const opened = h.sharer.open('cam');
  h.sharer.close();
  await rejects(opened);
  ok(h.track.stopped, 'the camera that came after the close is let go');
  eq(h.sharer.mediaStream, null);
  const twice = camera();
  const firstOpen = twice.sharer.open('a');
  const secondOpen = twice.sharer.open('b');
  await rejects(firstOpen);
  ok((await secondOpen).mediaStream === twice.stream);
  eq(twice.processors.length, 1, 'one camera read');
});

test('a sample with no new picture waits for one, at most about 100 ms, then sends the last again', async () => {
  const h = camera();
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  await h.push('a');
  await h.sharer.sample(0);
  let got = null;
  h.sharer.sample(0).then((b) => { got = b; });
  await h.clock.advance(50);
  eq(got, null, 'still waiting for a new picture');
  await h.push('b');
  ok(got !== null, 'a new picture is sent as soon as it comes');
  eq(h.encoders[0].encoded.length, 0);
  got = null;
  h.sharer.sample(0).then((b) => { got = b; });
  await h.clock.advance(CAMERA_NEW_FRAME_MS - 1);
  eq(got, null);
  await h.clock.advance(1);
  ok(got !== null, 'the last picture again once the wait is over');
  eq(CAMERA_NEW_FRAME_MS, 100);
  eq(h.sharer.stats().repeated, 1);
  const sources = h.frames.filter((f) => f.source === 'b' && f.timestamp > 0);
  eq(sources.length, 2, 'picture b was encoded twice');
  ok(sources[0].timestamp < sources[1].timestamp, 'each encode has its own, rising timestamp');
});

test('a sample with another behind it sends the last picture at once, and the one behind waits', async () => {
  const h = camera();
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  await h.push('a');
  const answered = [];
  const asks = [0, 1, 2].map((i) => h.sharer.sample(0).then(() => answered.push(i)));
  await settle();
  eq(answered, [0, 1], 'the backlog is answered with no wait');
  await h.clock.advance(CAMERA_NEW_FRAME_MS);
  eq(answered, [0, 1, 2]);
  await Promise.all(asks);
  // A wait under way ends when the server asks again.
  answered.length = 0;
  h.sharer.sample(0).then(() => answered.push('x'));
  await h.clock.advance(30);
  eq(answered, []);
  h.sharer.sample(0).then(() => answered.push('y'));
  await settle();
  eq(answered, ['x']);
});

test('the camera opened at started: a sample asked before waits for its first picture, up to 1.5 s', async () => {
  const h = camera();
  await h.sharer.open('cam');
  h.sharer.close();  // the page reads the capabilities, then lets the camera go
  await h.sharer.start(0, h264(640, 480));
  let result = null;
  h.sharer.sample(0).then(() => { result = 'sent'; }, () => { result = 'failed'; });
  await h.clock.advance(300);
  eq(result, null, 'no camera yet, and no failure either');
  await h.sharer.open('cam');
  await h.clock.advance(600);
  eq(result, null);
  await h.push('first');
  eq(result, 'sent');
  eq(CAMERA_FIRST_FRAME_MS, 1500);
});

test('a sample before the camera\'s first picture waits for it, and fails without one', async () => {
  const h = camera();
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  let result = null;
  h.sharer.sample(0).then(() => { result = 'sent'; }, () => { result = 'failed'; });
  await h.clock.advance(500);
  eq(result, null);
  await h.push('first');
  eq(result, 'sent');
  const late = camera();
  await late.sharer.open('cam');
  await late.sharer.start(0, h264(640, 480));
  result = null;
  late.sharer.sample(0).then(() => { result = 'sent'; }, () => { result = 'failed'; });
  await late.clock.advance(CAMERA_FIRST_FRAME_MS);
  eq(result, 'failed');
  eq(late.sharer.stats().failed, 1);
});

test('an encoder that gives no picture in time fails the sample, and the next is a keyframe', async () => {
  const h = camera({ auto: false });
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  await h.push('a');
  let result = null;
  h.sharer.sample(0).then(() => { result = 'sent'; }, () => { result = 'failed'; });
  await settle();
  h.encoders[0].encoded.shift();
  await h.clock.advance(CAMERA_ENCODE_MS);
  eq(result, 'failed');
  await h.push('b');
  h.sharer.sample(0);
  await settle();
  eq(h.encoders[0].encoded.map((e) => e.key), [true]);
});

test('a picture the encoder hands back after its sample failed makes the next a keyframe', async () => {
  const h = camera({ auto: false });
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  await h.push('a');
  const first = h.sharer.sample(0);
  await settle();
  h.encoders[0].answer();
  eq(nal(await first), 0x65);
  await h.push('b');
  const second = h.sharer.sample(0).catch(() => 'failed');
  await h.clock.advance(CAMERA_ENCODE_MS);
  eq(await second, 'failed');
  h.encoders[0].answer();
  await h.push('c');
  h.sharer.sample(0);
  await settle();
  eq(h.encoders[0].encoded.map((e) => e.key), [true], 'the late picture left the server a gap');
});

test('a picture past what gnome-remote-desktop takes fails its sample; such a keyframe halves the bit rate', async () => {
  eq(cameraSampleLimit(640, 480), 742144);
  eq(cameraSampleLimit(1280, 720), 1702144);
  const h = camera({ auto: false });
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(320, 240));
  const limit = cameraSampleLimit(320, 240);
  await h.push('a');
  const first = h.sharer.sample(0).catch(() => 'failed');
  await settle();
  h.encoders[0].answer(new Array(limit + 1).fill(0));
  eq(await first, 'failed', 'a keyframe too large');
  eq(h.encoders[0].state, 'closed');
  await h.push('b');
  const second = h.sharer.sample(0);
  await settle();
  eq(h.encoders.length, 2, 'a new encoder');
  eq(h.encoders[1].config.bitrate, 150000, 'at half the bit rate');
  eq(h.encoders[1].encoded.map((e) => e.key), [true]);
  h.encoders[1].answer([0, 0, 0, 1, 0x65]);
  eq(nal(await second), 0x65);
  await h.push('c');
  const third = h.sharer.sample(0).catch(() => 'failed');
  await settle();
  h.encoders[1].answer(new Array(limit + 1).fill(0));
  eq(await third, 'failed', 'a picture between keyframes too large');
  eq(h.encoders.length, 2, 'the same encoder, the bit rate kept');
  await h.push('d');
  h.sharer.sample(0);
  await settle();
  eq(h.encoders[1].encoded.map((e) => e.key), [true], 'and a keyframe next');
});

test('an encoder error fails what waits, and the next sample has a new encoder and a keyframe', async () => {
  const h = camera({ auto: false });
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  await h.push('a');
  const first = h.sharer.sample(0).catch(() => 'failed');
  await settle();
  h.encoders[0].error(new Error('EncodingError'));
  eq(await first, 'failed');
  await h.push('b');
  h.sharer.sample(0);
  await settle();
  eq(h.encoders.length, 2);
  eq(h.encoders[1].config, cameraEncoderConfig(h264(640, 480)));
  eq(h.encoders[1].encoded.map((e) => e.key), [true]);
});

test('a sample asked before start has resolved waits for it', async () => {
  const h = camera();
  await h.sharer.open('cam');
  await h.push('a');
  const starting = h.sharer.start(0, h264(640, 480));
  const bytes = h.sharer.sample(0);
  await starting;
  ok((await bytes) instanceof Uint8Array);
  await rejects(h.sharer.sample(5), 'a stream never started');
});

test('stop stops encoding and keeps the camera; close lets the camera go', async () => {
  const h = camera();
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  await h.push('a');
  await h.sharer.sample(0);
  h.sharer.stop();
  eq(h.encoders[0].state, 'closed');
  ok(!h.track.stopped, 'the camera stays open');
  await rejects(h.sharer.sample(0), 'a stopped stream takes no sample');
  await h.sharer.start(0, h264(640, 480));
  eq(h.encoders.length, 2, 'started again with a new encoder');
  h.sharer.close();
  ok(h.track.stopped, 'the camera\'s light goes off');
  ok(h.processors[0].cancelled, 'nothing more is read');
  ok(h.frames.filter((f) => f.source === 'a').every((f) => f.closed), 'no picture is held');
  eq(h.encoders[1].state, 'closed');
  eq(h.sharer.mediaStream, null);
});

test('a sample cut off by Stop Streams is no failure, and makes no new encoder', async () => {
  const h = camera();
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  await h.push('a');
  await h.sharer.sample(0);
  const waiting = h.sharer.sample(0).catch(() => 'stopped');
  await h.clock.advance(20);
  const { stop, close } = h.sharer;
  stop();
  eq(await waiting, 'stopped');
  eq(h.sharer.stats().failed, 0);
  eq(h.encoders.length, 1);
  close();
  ok(h.track.stopped, 'close works unbound, as a callback');
});

test('without MediaStreamTrackProcessor the pictures come from a video element', async () => {
  const h = camera({ noProcessor: true });
  await h.sharer.open('cam');
  const video = h.videos[0];
  ok(video.played && video.muted && video.srcObject === h.stream, 'the hidden video plays the camera');
  await h.sharer.start(0, h264(640, 480));
  let result = null;
  h.sharer.sample(0).then(() => { result = 'sent'; }, () => { result = 'failed'; });
  await h.clock.advance(100);
  eq(result, null, 'no picture before the video has one');
  video.readyState = 2;
  video.callbacks.shift()();
  await settle();
  eq(result, 'sent');
  eq(h.frames.filter((f) => f.source === 'video').length, 1, 'a frame made of the video');
  ok(h.frames.every((f) => f.closed), 'and closed once encoded');
  // The next waits for the video's next picture.
  result = null;
  h.sharer.sample(0).then(() => { result = 'sent'; });
  await h.clock.advance(50);
  eq(result, null);
  video.callbacks.shift()();
  await settle();
  eq(result, 'sent');
  // A frame callback that never comes, as for a video the browser does not
  // composite, is given up after a second of pictures.
  const silent = camera({ noProcessor: true });
  await silent.sharer.open('cam');
  await silent.sharer.start(0, h264(640, 480));
  silent.videos[0].readyState = 4;
  const times = [];
  for (let i = 0; i < 13; i++) {
    const asked = silent.clock.t;
    const one = silent.sharer.sample(0);
    while (!(await Promise.race([one.then(() => true), settle().then(() => false)]))) await silent.clock.advance(10);
    times.push(silent.clock.t - asked);
  }
  eq(times.slice(-3), [0, 0, 0], 'once given up, every sample takes the picture shown at once');
  ok(times[1] >= CAMERA_NEW_FRAME_MS, 'before, a sample waited for a new picture: ' + times);
  const plain = camera({ noProcessor: true, noFrameCallback: true });
  await plain.sharer.open('cam');
  await plain.sharer.start(0, h264(640, 480));
  plain.videos[0].readyState = 4;
  ok((await plain.sharer.sample(0)) instanceof Uint8Array, 'with no frame callback every sample takes the picture shown');
  plain.sharer.close();
  eq(plain.videos[0].srcObject, null);
});

test('the counters say what was sent and how long the encoder took', async () => {
  const h = camera({ auto: false });
  await h.sharer.open('cam');
  await h.sharer.start(0, h264(640, 480));
  await h.push('a');
  const one = h.sharer.sample(0);
  await settle();
  await h.clock.advance(12);
  h.encoders[0].answer([0, 0, 0, 1, 0x65, 1, 2, 3]);
  await one;
  await h.push('b');
  const two = h.sharer.sample(0);
  await settle();
  await h.clock.advance(4);
  h.encoders[0].answer([0, 0, 0, 1, 0x41]);
  await two;
  const s = h.sharer.stats();
  eq([s.samples, s.bytes, s.keyframes, s.encodeMs, s.encodeMsAverage, s.dropped, s.failed], [2, 13, 1, 4, 8, 0, 0]);
  ok(h.logged.every(([, text]) => !/\b(65|41)\b/.test(text)), 'no line carries a sample\'s bytes');
});

// ── Sound: 16-bit PCM, resampling and packets ────────────────────────────

const int16s = (bytes) => { const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength); const out = []; for (let i = 0; i < bytes.length; i += 2) out.push(v.getInt16(i, true)); return out; };

test('PCM is 16-bit little-endian, clamped at full scale and rounded', () => {
  const plane = Float32Array.from([0, 1, -1, 0.5, -0.5, 1.5, -1.5, NaN, 0.25]);
  eq(int16s(pcm16([plane], plane.length, 1)), [0, 32767, -32768, 16384, -16384, 32767, -32768, 0, 8192]);
  const bytes = pcm16([Float32Array.from([-1])], 1, 1);
  eq(Array.from(bytes), [0x00, 0x80], 'little-endian');
});

test('two channels are interleaved, mono is the mean, and a mono capture is heard on both sides', () => {
  const left = Float32Array.from([0.5, -0.25]), right = Float32Array.from([0.25, 0.25]);
  eq(int16s(pcm16([left, right], 2, 2)), [16384, 8192, -8192, 8192]);
  eq(int16s(pcm16([left, right], 2, 1)), [12288, 0]);
  eq(int16s(pcm16([left], 2, 2)), [16384, 16384, -8192, -8192]);
  eq(int16s(pcm16([], 2, 1)), [0, 0], 'no plane is silence');
});

test('planes are mixed to the channels asked', () => {
  const a = Float32Array.from([1, 0]), b = Float32Array.from([0, 1]), c = Float32Array.from([1, 1]);
  eq(mixPlanes([a, b], 1).map((p) => Array.from(p)), [[0.5, 0.5]]);
  eq(mixPlanes([a, b, c], 1).map((p) => Array.from(p).map((x) => Math.round(x * 1000) / 1000)), [[0.667, 0.667]]);
  eq(mixPlanes([a], 2).map((p) => Array.from(p)), [[1, 0], [1, 0]]);
  eq(mixPlanes([a, b, c], 2).map((p) => Array.from(p)), [[1, 0], [0, 1]], 'the first two of more');
});

/// `planes` fed through `r` in blocks of the sizes `cuts` gives, cycled,
/// and what came out, one Float32Array a channel.
function feed(r, planes, cuts) {
  const total = planes[0].length;
  const out = planes.map(() => []);
  let at = 0, i = 0;
  while (at < total) {
    const n = Math.min(cuts[i % cuts.length], total - at);
    i += 1;
    const got = r.process(planes.map((p) => p.subarray(at, at + n)));
    got.forEach((p, ch) => { for (const x of p) out[ch].push(x); });
    at += n;
  }
  return out.map((p) => Float32Array.from(p));
}
const sine = (n, freq, rate, phase = 0) => Float32Array.from({ length: n }, (_, i) => Math.sin(2 * Math.PI * freq * i / rate + phase));

test('a sine resampled stays the sine, whatever the blocks it comes in', () => {
  for (const [from, to] of [[48000, 16000], [48000, 44100], [44100, 48000], [48000, 8000], [32000, 48000]]) {
    const n = from;  // a second
    const input = sine(n, 440, from);
    const out = feed(resampler(from, to), [input], [128, 7, 333, 1, 1000])[0];
    const skip = Math.ceil(to / 50);  // the first 20 ms, where the stream starts from silence
    let worst = 0;
    for (let j = skip; j < out.length; j++) {
      const t = j * from / to;  // where output j stands in the input
      worst = Math.max(worst, Math.abs(out[j] - Math.sin(2 * Math.PI * 440 * t / from)));
    }
    ok(worst < 2e-3, from + ' to ' + to + ': ' + worst);
    ok(out.length > to * 0.95, from + ' to ' + to + ': ' + out.length + ' frames out');
  }
});

test('the joins are seamless: any cut of the input gives the same output, sample for sample', () => {
  const input = sine(20000, 997, 48000, 0.3).map((x, i) => x * 0.5 + 0.3 * Math.sin(i / 7));
  const whole = feed(resampler(48000, 44100), [input], [input.length])[0];
  for (const cuts of [[128], [1], [3, 500, 2], [1023]]) {
    const cut = feed(resampler(48000, 44100), [input], cuts)[0];
    eq(cut.length, whole.length, 'as many frames for ' + cuts);
    ok(cut.every((x, i) => x === whole[i]), 'the same frames for ' + cuts);
  }
});

test('over a long run the frames out keep the rates\' ratio, with no drift', () => {
  for (const [from, to] of [[48000, 44100], [44100, 48000], [48000, 16000], [48000, 8000]]) {
    const r = resampler(from, to);
    let inTotal = 0, outTotal = 0, worst = 0;
    const block = new Float32Array(128);
    for (let i = 0; i < from * 60 / 128; i++) {  // a minute, a render quantum at a time
      outTotal += r.process([block])[0].length;
      inTotal += 128;
      worst = Math.max(worst, Math.abs(outTotal - inTotal * to / from));
    }
    ok(worst < 0.01 * to, from + ' to ' + to + ': ' + worst + ' frames off');
    const late = Math.abs(outTotal - inTotal * to / from);
    ok(late < 0.003 * to, from + ' to ' + to + ': ' + late + ' frames behind after a minute');
  }
});

test('a constant stays the constant, and the same rate passes through', () => {
  const out = feed(resampler(48000, 44100), [new Float32Array(9600).fill(0.25)], [128])[0];
  ok(out.slice(200).every((x) => Math.abs(x - 0.25) < 1e-6), 'DC kept');
  const same = resampler(48000, 48000).process([Float32Array.from([0.1, 0.2])]);
  eq(same.map((p) => Array.from(p).map((x) => Math.round(x * 10) / 10)), [[0.1, 0.2]]);
  const stereo = resampler(48000, 16000).process([new Float32Array(480), new Float32Array(480)]);
  eq(stereo.length, 2, 'each channel resampled');
  eq(stereo[0].length, stereo[1].length);
});

test('packets are whole: the bytes are cut where a packet ends and the rest kept', () => {
  const p = packetizer(4, 4);
  eq(p.push(new Uint8Array(10)).length, 0);
  const packets = p.push(Uint8Array.from({ length: 30 }, (_, i) => i + 1));
  eq(packets.map((x) => x.length), [16, 16]);
  eq(Array.from(packets[0]).slice(9, 12), [0, 1, 2], 'the first 10 bytes then the next push\'s');
  eq(p.pending, 8);
  eq(p.push(new Uint8Array(8)).length, 1);
  eq(p.pending, 0);
});

// ── The microphone sharer ────────────────────────────────────────────────

/// A microphone, an AudioContext at `rate` and a clock, every call recorded.
/// `block(planes)` hands the page what the worklet would post.
function microphone(opts = {}) {
  const clock = fakeClock();
  const h = { clock, constraints: [], modules: [], contexts: [], nodes: [], sent: [], logged: [] };
  h.track = { kind: 'audio', stopped: false, stop() { this.stopped = true; } };
  h.stream = { getAudioTracks: () => [h.track], getTracks: () => [h.track] };
  class FakeContext {
    constructor() {
      Object.assign(this, { sampleRate: opts.rate || 48000, state: 'running', closed: false, destination: { name: 'destination' } });
      this.audioWorklet = { addModule: (url) => { h.modules.push(url); return Promise.resolve(); } };
      h.contexts.push(this);
    }
    createMediaStreamSource(stream) {
      const s = { stream, connected: [], connect(n) { this.connected.push(n); }, disconnect() { this.connected = []; } };
      this.source = s;
      return s;
    }
    resume() { this.state = 'running'; return Promise.resolve(); }
    close() { this.closed = true; this.state = 'closed'; return Promise.resolve(); }
  }
  class FakeNode {
    constructor(context, name, options) {
      Object.assign(this, { context, name, options, connected: [], port: { onmessage: null } });
      h.nodes.push(this);
    }
    connect(n) { this.connected.push(n); }
    disconnect() { this.connected = []; }
  }
  h.mic = micSharer({
    getUserMedia: (constraints) => { h.constraints.push(constraints); return Promise.resolve(h.stream); },
    AudioContext: FakeContext, AudioWorkletNode: FakeNode, workletUrl: './mic-worklet.mjs',
    now: clock.now, setInterval: clock.setInterval, clearInterval: clock.clearInterval,
    log: (level, ...parts) => h.logged.push([level, parts.map(String).join(' ')]),
  });
  h.sendTimes = [];
  h.send = (bytes) => { h.sent.push(bytes); h.sendTimes.push(clock.t); };
  // The most packets sent at one moment.
  h.burst = () => Math.max(0, ...Object.values(h.sendTimes.reduce((n, t) => { n[t] = (n[t] || 0) + 1; return n; }, {})));
  h.block = (planes) => h.nodes[h.nodes.length - 1].port.onmessage({ data: planes });
  return h;
}
// gnome-remote-desktop 51.0's: PCM, two channels, 44100 Hz, 16 bits, and
// 441 frames a packet (grd-rdp-dvc-audio-input.c).
const GRD_FORMAT = { tag: 1, channels: 2, sampleRate: 44100, bitsPerSample: 16, blockAlign: 4 };

test('before the microphone is open the packets are silence, at the format\'s pace', async () => {
  const h = microphone();
  h.mic.start(GRD_FORMAT, 441, h.send);
  await h.clock.advance(1000);
  eq(h.sent.length, 100, 'a packet each 10 ms');
  ok(h.sent.every((p) => p.length === 441 * 4 && p.every((b) => b === 0)), 'whole packets of zeros');
  eq(h.mic.stats(), { packets: 100, bytes: 176400, silence: 100 });
  eq(h.constraints.length, 0, 'nothing asks for the microphone');
  eq(h.burst(), 1, 'one packet at a time, in real time: the server drops what it queues past 200 ms');
  eq(MIC_TICK_MS, 20);
});

test('a server that names no packet size gets 10 ms packets', async () => {
  const h = microphone();
  h.mic.start(GRD_FORMAT, 0, h.send);
  await h.clock.advance(100);
  eq(MIC_DEFAULT_PACKET_MS, 10);
  eq(h.sent.length, 10);
  ok(h.sent.every((p) => p.length === 441 * 4));
  let threw = 0;
  for (const bad of [-1, 1.5, 70000, '441']) {
    try { h.mic.start(GRD_FORMAT, bad, h.send); } catch (e) { if (e instanceof TypeError) threw += 1; }
  }
  eq(threw, 4, 'a packet size that is no size is a TypeError');
});

test('a timer woken late sends a few packets, not a burst, and starts over from there', async () => {
  const h = microphone();
  h.mic.start(GRD_FORMAT, 441, h.send);
  h.clock.timers.forEach((t) => { t.at = 5000; });  // a hidden tab's timer: its first run five seconds late
  await h.clock.advance(5000);
  eq(MIC_CATCH_UP_MS, 40);
  eq(h.sent.length, 4);
  h.sent.length = 0;
  h.sendTimes.length = 0;
  await h.clock.advance(1000);
  eq(h.sent.length, 100, 'and the pace goes on from now');
  eq(h.burst(), 1);
});

test('open asks for the microphone with its echo cancellation, noise suppression and gain control, through the worklet', async () => {
  const h = microphone();
  await h.mic.open('mic-1');
  eq(h.constraints, [{ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true, deviceId: { exact: 'mic-1' } }, video: false }]);
  eq(h.modules, ['./mic-worklet.mjs']);
  eq(h.nodes[0].name, MIC_WORKLET_NAME);
  ok(h.contexts[0].source.connected[0] === h.nodes[0], 'the microphone feeds the worklet');
  eq(h.nodes[0].options.numberOfInputs, 1);
});

test('a close while the microphone opens lets it go when it comes', async () => {
  const h = microphone();
  const opened = h.mic.open('mic');
  h.mic.close();
  await rejects(opened);
  ok(h.track.stopped, 'the browser\'s indicator goes off');
  eq(h.contexts.length, 0, 'no AudioContext made for it');
});

test('while not shared an open microphone sends silence at the capture\'s pace; shared, its sound', async () => {
  const h = microphone({ rate: 48000 });
  await h.mic.open('mic');
  h.mic.start(GRD_FORMAT, 441, h.send);
  const loud = () => [sine(128, 1000, 48000).map((x) => x * 0.5), sine(128, 1000, 48000).map((x) => x * 0.5)];
  for (let i = 0; i < 375; i++) { h.block(loud()); await h.clock.advance(128000 / 48000); }  // a second
  ok(Math.abs(h.sent.length - 100) <= 1, 'about 100 packets in a second: ' + h.sent.length);
  ok(h.sent.every((p) => p.every((b) => b === 0)), 'all silence while not shared');
  ok(h.mic.level() > 0.49 && h.mic.level() <= 0.5, 'the meter hears the microphone all the same: ' + h.mic.level());
  h.sent.length = 0;
  h.mic.share(true);
  for (let i = 0; i < 375; i++) { h.block(loud()); await h.clock.advance(128000 / 48000); }
  ok(Math.abs(h.sent.length - 100) <= 1);
  const last = int16s(h.sent[h.sent.length - 1]);
  ok(Math.max(...last) > 15000, 'the sound, resampled to 44100 Hz');
  eq(h.mic.stats().silence, h.mic.stats().packets - h.sent.length);
});

test('a capture that stops hands the pace back to the timer; close lets the microphone go', async () => {
  const h = microphone();
  await h.mic.open('mic');
  h.mic.share(true);
  h.mic.start({ tag: 1, channels: 1, sampleRate: 16000, bitsPerSample: 16, blockAlign: 2 }, 160, h.send);
  for (let i = 0; i < 37; i++) { h.block([new Float32Array(128).fill(0.1)]); await h.clock.advance(128000 / 48000); }
  const fromCapture = h.sent.length;
  ok(fromCapture >= 9 && fromCapture <= 10, 'about 100 ms of 10 ms packets: ' + fromCapture);
  h.mic.close();
  ok(h.track.stopped, 'the microphone\'s indicator goes off');
  ok(h.contexts[0].closed);
  eq(h.mic.level(), 0);
  h.sent.length = 0;
  await h.clock.advance(1000 + MIC_CAPTURE_QUIET_MS);
  ok(Math.abs(h.sent.length - (1000 + MIC_CAPTURE_QUIET_MS) / 10) <= 2, 'silence from the timer: ' + h.sent.length);
  ok(h.sent.every((p) => p.length === 320 && p.every((b) => b === 0)));
});

test('start again changes the format; stop sends nothing more', async () => {
  const h = microphone();
  h.mic.start(GRD_FORMAT, 441, h.send);
  await h.clock.advance(100);
  h.mic.start({ tag: 1, channels: 1, sampleRate: 8000, bitsPerSample: 16, blockAlign: 2 }, 80, h.send);
  h.sent.length = 0;
  await h.clock.advance(100);
  ok(h.sent.length >= 9 && h.sent.length <= 10 && h.sent.every((p) => p.length === 160), 'packets of the new format');
  h.mic.stop();
  h.sent.length = 0;
  await h.clock.advance(1000);
  eq(h.sent.length, 0);
  let threw = 0;
  for (const bad of [{ channels: 3, sampleRate: 44100, bitsPerSample: 16 }, { channels: 2, sampleRate: 44100, bitsPerSample: 8 }, { channels: 2, sampleRate: 0, bitsPerSample: 16 }]) {
    try { h.mic.start(bad, 441, h.send); } catch (e) { if (e instanceof TypeError) threw += 1; }
  }
  eq(threw, 3, 'a format this cannot make is a TypeError');
});

// ── USB ──────────────────────────────────────────────────────────────────

test('a setup packet reads as WebUSB\'s parameters (USB 2.0 9.3)', () => {
  eq(usbSetup(Uint8Array.from([0x80, 6, 0x00, 0x01, 0, 0, 18, 0])),
    { direction: 'in', requestType: 'standard', recipient: 'device', request: 6, value: 0x0100, index: 0, length: 18 });
  eq(usbSetup(Uint8Array.from([0x21, 0x09, 0x00, 0x02, 0x01, 0x00, 0x08, 0x00])),
    { direction: 'out', requestType: 'class', recipient: 'interface', request: 9, value: 0x0200, index: 1, length: 8 });
  eq(usbSetup(Uint8Array.from([0xc2, 1, 2, 3, 0x81, 0, 0, 1])),
    { direction: 'in', requestType: 'vendor', recipient: 'endpoint', request: 1, value: 0x0302, index: 0x81, length: 256 });
  eq(usbSetup(Uint8Array.from([0x63, 0, 0, 0, 0, 0, 0, 0])).requestType, null, 'type 3 is reserved');
  eq(usbSetup(Uint8Array.from([0x03, 0, 0, 0, 0, 0, 0, 0])).recipient, 'other');
  eq(usbSetup(Uint8Array.from([0x05, 0, 0, 0, 0, 0, 0, 0])).recipient, null, 'recipients past 3 are reserved');
});

// A vendor board's descriptors: high speed, one configuration of one
// interface with a bulk endpoint each way, and three strings in US English.
const DEVICE_DESCRIPTOR = [0x12, 0x01, 0x00, 0x02, 0xff, 0x00, 0x00, 0x40, 0x34, 0x12, 0x78, 0x56, 0x00, 0x01, 0x01, 0x02, 0x03, 0x01];
const configuration = (bulkSize) => [
  0x09, 0x02, 0x20, 0x00, 0x01, 0x01, 0x00, 0x80, 0x32,
  0x09, 0x04, 0x00, 0x00, 0x02, 0xff, 0x00, 0x00, 0x00,
  0x07, 0x05, 0x81, 0x02, bulkSize & 0xff, bulkSize >> 8, 0x00,
  0x07, 0x05, 0x02, 0x02, bulkSize & 0xff, bulkSize >> 8, 0x00,
];
const stringDescriptor = (text) => [2 + text.length * 2, 0x03, ...Array.from(text).flatMap((c) => [c.charCodeAt(0), 0])];

/// A WebUSB device: its descriptors answer GET_DESCRIPTOR, `results` the
/// other calls by name (a value, a function of the call, or an Error to
/// throw), and every call is recorded in `calls`.
function fakeUsb({ descriptors, results = {}, unconfigured = false, interfaces } = {}) {
  const d = {
    calls: [], opened: true, productName: 'Echo board (browser)', manufacturerName: null, serialNumber: null,
    descriptors: descriptors || {
      0x0100: DEVICE_DESCRIPTOR, 0x0200: configuration(512),
      0x0300: [0x04, 0x03, 0x09, 0x04], 0x0301: stringDescriptor('remo'),
      0x0302: stringDescriptor('Echo board'), 0x0303: stringDescriptor('0001'),
    },
  };
  const ifaces = interfaces || [{ interfaceNumber: 0, claimed: false, alternate: { alternateSetting: 0,
    endpoints: [{ endpointNumber: 1, direction: 'in', type: 'bulk' }, { endpointNumber: 2, direction: 'out', type: 'bulk' }] } }];
  d.configurations = [{ configurationValue: 1, interfaces: ifaces }];
  d.configuration = unconfigured ? null : d.configurations[0];
  const answer = (name, args, otherwise) => {
    d.calls.push([name, ...args]);
    const r = results[name];
    if (r instanceof Error) return Promise.reject(r);
    if (typeof r === 'function') return Promise.resolve(r(...args));
    return Promise.resolve(r !== undefined ? r : otherwise);
  };
  d.controlTransferIn = (setup, length) => {
    if (setup.request === 6 && setup.requestType === 'standard' && !results.controlTransferIn) {
      d.calls.push(['controlTransferIn', setup, length]);
      const bytes = d.descriptors[setup.value];
      if (!bytes) return Promise.resolve({ status: 'stall', data: null });
      return Promise.resolve({ status: 'ok', data: new DataView(Uint8Array.from(bytes.slice(0, length)).buffer) });
    }
    return answer('controlTransferIn', [setup, length], { status: 'ok', data: new DataView(new Uint8Array([1, 2]).buffer) });
  };
  d.controlTransferOut = (setup, data) => answer('controlTransferOut', [setup, data ? data.length : 0], { status: 'ok', bytesWritten: data ? data.length : 0 });
  d.selectConfiguration = (value) => answer('selectConfiguration', [value], undefined).then((r) => {
    d.configuration = d.configurations.find((c) => c.configurationValue === value) || null;
    if (d.configuration) d.configuration.interfaces.forEach((i) => { i.claimed = false; });
    return r;
  });
  d.claimInterface = (n) => answer('claimInterface', [n], undefined).then((r) => {
    const i = d.configuration.interfaces.find((x) => x.interfaceNumber === n);
    if (i) i.claimed = true;
    return r;
  });
  d.releaseInterface = (n) => answer('releaseInterface', [n], undefined).then((r) => {
    const i = d.configuration.interfaces.find((x) => x.interfaceNumber === n);
    if (i) i.claimed = false;
    return r;
  });
  d.selectAlternateInterface = (n, alt) => answer('selectAlternateInterface', [n, alt], undefined);
  d.transferIn = (ep, length) => answer('transferIn', [ep, length], { status: 'ok', data: new DataView(new Uint8Array([9, 8, 7]).buffer) });
  d.transferOut = (ep, data) => answer('transferOut', [ep, data.length], { status: 'ok', bytesWritten: data.length });
  d.isochronousTransferIn = (ep, packets) => answer('isochronousTransferIn', [ep, packets], undefined);
  d.isochronousTransferOut = (ep, data, packets) => answer('isochronousTransferOut', [ep, data.length, packets], undefined);
  d.clearHalt = (direction, ep) => answer('clearHalt', [direction, ep], undefined);
  d.reset = () => answer('reset', [], undefined);
  return d;
}
const getDescriptor = (value, index, length) => ['controlTransferIn', { requestType: 'standard', recipient: 'device', request: 6, value, index }, length];

test('the descriptors are read with GET_DESCRIPTOR: the device, each configuration whole, and the strings', async () => {
  const d = fakeUsb();
  const info = await usbDescriptors(d);
  eq(Array.from(info.deviceDescriptor), DEVICE_DESCRIPTOR);
  eq(info.configurations.map((c) => Array.from(c)), [configuration(512)]);
  eq([info.manufacturer, info.product, info.serial, info.highSpeed], ['remo', 'Echo board', '0001', true]);
  eq(d.calls, [
    getDescriptor(0x0100, 0, 18),
    getDescriptor(0x0200, 0, 9), getDescriptor(0x0200, 0, 32),
    getDescriptor(0x0300, 0, 255),
    getDescriptor(0x0301, 0x0409, 255), getDescriptor(0x0302, 0x0409, 255), getDescriptor(0x0303, 0x0409, 255),
  ]);
});

test('a string the device will not give is the browser\'s, or left out', async () => {
  const d = fakeUsb();
  delete d.descriptors[0x0302];
  delete d.descriptors[0x0303];
  const info = await usbDescriptors(d);
  eq([info.manufacturer, info.product, 'serial' in info], ['remo', 'Echo board (browser)', false]);
  const none = fakeUsb({ descriptors: { 0x0100: [...DEVICE_DESCRIPTOR.slice(0, 14), 0, 0, 0, 1], 0x0200: configuration(512) } });
  const plain = await usbDescriptors(none);
  eq(none.calls.length, 3, 'no string asked of a device that names none');
  eq(plain.product, 'Echo board (browser)');
});

test('a device read wrong is refused, and an unconfigured one is configured first', async () => {
  const short = fakeUsb();
  short.descriptors[0x0100] = DEVICE_DESCRIPTOR.slice(0, 10);
  await rejects(usbDescriptors(short), 'a short device descriptor');
  const cut = fakeUsb();
  cut.descriptors[0x0200] = configuration(512).slice(0, 20);
  await rejects(usbDescriptors(cut), 'a configuration shorter than its wTotalLength');
  const bare = fakeUsb({ unconfigured: true });
  await usbDescriptors(bare);
  eq(bare.calls[0], ['selectConfiguration', 1], 'WebUSB refuses a control transfer to an unconfigured device');
});

test('high speed by bcdUSB, and by what the configuration says of the speed it runs at', () => {
  const dev = (bcd, ep0 = 0x40) => Uint8Array.from([0x12, 1, bcd & 0xff, bcd >> 8, 0, 0, 0, ep0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
  const noBulk = Uint8Array.from([0x09, 0x02, 0x19, 0x00, 0x01, 0x01, 0x00, 0x80, 0x32, 0x09, 0x04, 0, 0, 1, 0xff, 0, 0, 0, 0x07, 0x05, 0x81, 0x03, 0x08, 0x00, 0x01]);
  eq(usbHighSpeed(dev(0x0110), [Uint8Array.from(configuration(64))]), false, 'USB 1.1');
  eq(usbHighSpeed(dev(0x0200), [Uint8Array.from(configuration(512))]), true, 'bulk of 512 runs at high speed');
  eq(usbHighSpeed(dev(0x0200), [Uint8Array.from(configuration(64))]), false, 'bulk of 64 is full speed (USB 2.0 5.8.3)');
  eq(usbHighSpeed(dev(0x0200), [noBulk]), true, 'no bulk endpoint: EP0 of 64');
  eq(usbHighSpeed(dev(0x0200, 8), [noBulk]), false, 'EP0 of 8 is not high speed (USB 2.0 5.5.3)');
  eq(usbHighSpeed(dev(0x0200), [Uint8Array.from([0x09, 0x02, 0x40, 0x00])]), true, 'a configuration cut short says nothing');
});

test('each operation is its WebUSB call, and its completion', async () => {
  const d = fakeUsb({ results: {
    isochronousTransferIn: () => ({ data: new DataView(new Uint8Array(8).buffer), packets: [
      { status: 'ok', data: new DataView(Uint8Array.from([1, 2, 3]).buffer) }, { status: 'babble', data: new DataView(Uint8Array.from([4]).buffer) }] }),
    isochronousTransferOut: () => ({ packets: [{ status: 'ok', bytesWritten: 4 }, { status: 'stall', bytesWritten: 1 }] }),
  } });
  const run = usbRunner(d);
  const done = async (op) => { const c = await run.run(op); return { ...c, data: c.data ? Array.from(c.data) : undefined }; };
  eq(await done({ kind: 'transfer-in', endpoint: 0x81, length: 64 }), { status: 'ok', data: [9, 8, 7] });
  eq(await done({ kind: 'transfer-out', endpoint: 0x02, data: Uint8Array.from([1, 2, 3, 4]) }), { status: 'ok', written: 4 });
  eq(await done({ kind: 'isoch-in', endpoint: 0x83, packets: [4, 4] }), { status: 'ok', data: [1, 2, 3, 4], packets: [{ status: 'ok', length: 3 }, { status: 'babble', length: 1 }] });
  eq(await done({ kind: 'isoch-out', endpoint: 0x03, data: new Uint8Array(8), packets: [4, 4] }), { status: 'ok', written: 5, packets: [{ status: 'ok', length: 4 }, { status: 'stall', length: 1 }] });
  eq(await done({ kind: 'clear-halt', endpoint: 0x81 }), { status: 'ok' });
  eq(await done({ kind: 'reset' }), { status: 'ok' });
  eq(d.calls.filter(([n]) => n !== 'claimInterface'), [
    ['transferIn', 1, 64], ['transferOut', 2, 4], ['isochronousTransferIn', 3, [4, 4]],
    ['isochronousTransferOut', 3, 8, [4, 4]], ['clearHalt', 'in', 1], ['reset'],
  ]);
});

test('a configuration selected claims its interfaces; 0 lets them go', async () => {
  const d = fakeUsb({ interfaces: [
    { interfaceNumber: 0, claimed: false, alternate: { endpoints: [] } },
    { interfaceNumber: 1, claimed: false, alternate: { endpoints: [] } }] });
  const run = usbRunner(d);
  eq(await run.run({ kind: 'select-configuration', value: 1 }), { status: 'ok' });
  eq(d.calls, [['selectConfiguration', 1], ['claimInterface', 0], ['claimInterface', 1]]);
  d.calls.length = 0;
  eq(await run.run({ kind: 'select-configuration', value: 0 }), { status: 'ok' });
  eq(d.calls, [['releaseInterface', 0], ['releaseInterface', 1]], 'WebUSB cannot unconfigure, so it lets go');
  const guarded = fakeUsb({ results: { claimInterface: Object.assign(new Error('protected'), { name: 'SecurityError' }) } });
  eq(await usbRunner(guarded).run({ kind: 'select-configuration', value: 1 }), { status: 'ok' }, 'an interface not claimed fails only what uses it');
});

test('an interface\'s alternate setting is selected, claimed first', async () => {
  const d = fakeUsb();
  eq(await usbRunner(d).run({ kind: 'select-interface', interface: 0, alternate: 1 }), { status: 'ok' });
  eq(d.calls, [['claimInterface', 0], ['selectAlternateInterface', 0, 1]]);
});

test('a control transfer goes with its setup decoded, its interface or endpoint claimed first', async () => {
  const d = fakeUsb();
  const run = usbRunner(d);
  const c = await run.run({ kind: 'control-in', setup: Uint8Array.from([0xc1, 0x01, 0x34, 0x12, 0x00, 0x00, 0x10, 0x00]), length: 64 });
  eq([c.status, Array.from(c.data)], ['ok', [1, 2]]);
  eq(d.calls, [['claimInterface', 0], ['controlTransferIn', { requestType: 'vendor', recipient: 'interface', request: 1, value: 0x1234, index: 0 }, 16]],
    'wLength is what WebUSB sends, within the length core has room for');
  d.calls.length = 0;
  d.configuration.interfaces[0].claimed = false;
  eq(await run.run({ kind: 'control-out', setup: Uint8Array.from([0x22, 0x05, 0, 0, 0x02, 0x00, 0x02, 0x00]), data: Uint8Array.from([7, 7]) }), { status: 'ok', written: 2 });
  eq(d.calls, [['claimInterface', 0], ['controlTransferOut', { requestType: 'class', recipient: 'endpoint', request: 5, value: 0, index: 2 }, 2]],
    'the endpoint\'s interface claimed');
  d.calls.length = 0;
  await run.run({ kind: 'control-in', setup: Uint8Array.from([0xc0, 0x33, 0, 0, 0, 0, 4, 0]), length: 4 });
  eq(d.calls, [['controlTransferIn', { requestType: 'vendor', recipient: 'device', request: 0x33, value: 0, index: 0 }, 4]], 'nothing to claim for the device');
});

test('SET_CONFIGURATION, SET_INTERFACE and CLEAR_FEATURE(ENDPOINT_HALT) go as the WebUSB calls that do them', async () => {
  const d = fakeUsb();
  const run = usbRunner(d);
  eq(await run.run({ kind: 'control-out', setup: Uint8Array.from([0x00, 9, 1, 0, 0, 0, 0, 0]), data: new Uint8Array(0) }), { status: 'ok', written: 0 });
  eq(await run.run({ kind: 'control-out', setup: Uint8Array.from([0x01, 11, 2, 0, 0, 0, 0, 0]), data: new Uint8Array(0) }), { status: 'ok', written: 0 });
  eq(await run.run({ kind: 'control-out', setup: Uint8Array.from([0x02, 1, 0, 0, 0x81, 0, 0, 0]), data: new Uint8Array(0) }), { status: 'ok', written: 0 });
  eq(d.calls, [['selectConfiguration', 1], ['claimInterface', 0], ['selectAlternateInterface', 0, 2], ['clearHalt', 'in', 1]]);
});

test('a standard request WebUSB will not send is answered as a stall, never sent', async () => {
  const d = fakeUsb();
  const run = usbRunner(d);
  eq(await run.run({ kind: 'control-out', setup: Uint8Array.from([0x00, 3, 1, 0, 0, 0, 0, 0]), data: new Uint8Array(0) }), { status: 'stall' }, 'SET_FEATURE(DEVICE_REMOTE_WAKEUP)');
  eq(await run.run({ kind: 'control-out', setup: Uint8Array.from([0x00, 5, 9, 0, 0, 0, 0, 0]), data: new Uint8Array(0) }), { status: 'stall' }, 'SET_ADDRESS');
  eq(await run.run({ kind: 'control-in', setup: Uint8Array.from([0x80, 0x40, 0, 0, 0, 0, 1, 0]), length: 1 }), { status: 'stall' }, 'no standard request of that number');
  eq(await run.run({ kind: 'control-in', setup: Uint8Array.from([0xe0, 1, 0, 0, 0, 0, 1, 0]), length: 1 }), { status: 'stall' }, 'a reserved type');
  eq(d.calls, []);
});

test('WebUSB\'s statuses are the completion\'s, and a thrown error is one too', async () => {
  const fail = (name) => Object.assign(new Error(name), { name });
  const statusOf = async (result) => (await usbRunner(fakeUsb({ results: { transferIn: result } })).run({ kind: 'transfer-in', endpoint: 0x81, length: 8 })).status;
  eq(await statusOf({ status: 'stall', data: null }), 'stall');
  eq(await statusOf({ status: 'babble', data: new DataView(new Uint8Array(8).buffer) }), 'babble');
  eq(await statusOf(fail('NetworkError')), 'error');
  eq(await statusOf(fail('NotFoundError')), 'error');
  eq(await statusOf(fail('AbortError')), 'cancelled', 'a transfer a configuration change or reset cut off');
  eq(await statusOf(fail('SecurityError')), 'stall', 'a request the browser refused, as a device refuses one');
  eq((await usbRunner(fakeUsb()).run({ kind: 'mystery' })).status, 'error');
});

test('the late answer of a read the server cancelled is the next read of that endpoint, in order', async () => {
  // WebUSB cannot abort one transfer, so a read Windows gave up on (a
  // timeout of its own) still takes the device's next answer; dropped, the
  // reads after it came back short by it (measured on Windows 10 with the
  // virtual test device: every echo short by a packet).
  const finishers = [];
  const d = fakeUsb({ results: { transferIn: () => new Promise((resolve) => { finishers.push(resolve); }) } });
  const run = usbRunner(d);
  const stale = run.run({ kind: 'transfer-in', endpoint: 0x81, length: 512 }, 1);
  await settle();
  eq(run.cancel(1), true);
  eq(await stale, { status: 'cancelled' });
  // The next read waits behind the one still due rather than asking again.
  const next = run.run({ kind: 'transfer-in', endpoint: 0x81, length: 2 }, 2);
  await settle();
  eq(d.calls.filter((c) => c[0] === 'transferIn').length, 1, 'no second transfer while one is due');
  finishers[0]({ status: 'ok', data: new DataView(new Uint8Array([7, 8, 9]).buffer) });
  eq(await next, { status: 'ok', data: new Uint8Array([7, 8]) });
  eq(await run.run({ kind: 'transfer-in', endpoint: 0x81, length: 8 }, 3), { status: 'ok', data: new Uint8Array([9]) }, 'the rest, kept');
  const fresh = run.run({ kind: 'transfer-in', endpoint: 0x81, length: 4 }, 4);
  await settle();
  eq(d.calls.filter((c) => c[0] === 'transferIn').length, 2, 'nothing kept: a transfer of its own');
  finishers[1]({ status: 'ok', data: new DataView(new Uint8Array([1]).buffer) });
  eq(await fresh, { status: 'ok', data: new Uint8Array([1]) });
});

test('a request cancelled completes as cancelled at once', async () => {
  let finish;
  const d = fakeUsb({ results: { transferIn: () => new Promise((resolve) => { finish = resolve; }) } });
  const run = usbRunner(d);
  const pending = run.run({ kind: 'transfer-in', endpoint: 0x81, length: 8 }, 41);
  await settle();
  eq(run.cancel(41), true);
  eq(await pending, { status: 'cancelled' });
  finish({ status: 'ok', data: new DataView(new Uint8Array(8).buffer) });
  await settle();
  eq(run.cancel(41), false, 'nothing left to cancel');
  eq(run.cancel(99), false);
});

test('an interface that cannot be claimed is tried once a configuration, not at every transfer', async () => {
  const logged = [];
  const d = fakeUsb({ results: { claimInterface: Object.assign(new Error('protected'), { name: 'SecurityError' }) } });
  const run = usbRunner(d, { log: (level, ...parts) => logged.push(level + ' ' + parts.join(' ')) });
  for (let i = 0; i < 5; i++) await run.run({ kind: 'transfer-in', endpoint: 0x81, length: 8 });
  eq(d.calls.filter(([n]) => n === 'claimInterface').length, 1);
  eq(logged.filter((l) => l.startsWith('warn')).length, 1);
  await run.run({ kind: 'select-configuration', value: 1 });
  eq(d.calls.filter(([n]) => n === 'claimInterface').length, 2, 'tried again for the new configuration');
});

test('a device whose transfers keep failing writes a bounded number of lines', async () => {
  const logged = [];
  const d = fakeUsb({ results: { transferIn: Object.assign(new Error('gone'), { name: 'NotFoundError' }) } });
  const run = usbRunner(d, { log: (level, ...parts) => logged.push(parts.join(' ')) });
  for (let i = 0; i < 100; i++) eq((await run.run({ kind: 'transfer-in', endpoint: 0x81, length: 8 })).status, 'error');
  eq(logged.filter((l) => l.includes('failed')).length, 17, 'sixteen said, then one line that says the rest are not');
});

test('no line the runner writes carries a transfer\'s bytes', async () => {
  const logged = [];
  const d = fakeUsb({ results: { claimInterface: Object.assign(new Error('busy'), { name: 'NetworkError' }) } });
  const run = usbRunner(d, { log: (level, ...parts) => logged.push(parts.map(String).join(' ')) });
  await run.run({ kind: 'transfer-out', endpoint: 0x02, data: Uint8Array.from([0xde, 0xad, 0xbe, 0xef]) });
  await run.run({ kind: 'control-out', setup: Uint8Array.from([0x00, 3, 1, 0, 0, 0, 0, 0]), data: new Uint8Array(0) });
  ok(logged.length > 0, 'something is said');
  ok(logged.every((l) => !/dead|beef|0xde|\b222\b|\b173\b|\b190\b|\b239\b/i.test(l)), logged.join(' / '));
});

// ── The worklet ──────────────────────────────────────────────────────────

test('the worklet posts each render quantum\'s planes, copied and transferred, and keeps running', async () => {
  const registered = {};
  globalThis.AudioWorkletProcessor = class { constructor() { this.port = { posted: [], postMessage(m, t) { this.posted.push([m, t]); } }; } };
  globalThis.registerProcessor = (name, cls) => { registered[name] = cls; };
  await import('./mic-worklet.mjs');
  const Processor = registered[MIC_WORKLET_NAME];
  ok(Processor, 'registered under the name devices.mjs makes its node with');
  const p = new Processor();
  const left = Float32Array.from({ length: 128 }, (_, i) => i / 128), right = new Float32Array(128).fill(-0.5);
  eq(p.process([[left, right]], [], {}), true);
  const [message, transfer] = p.port.posted[0];
  eq(message.length, 2);
  ok(message[0] !== left && message[0][5] === left[5] && message[1][0] === -0.5, 'copies, since the browser reuses its buffers');
  ok(transfer[0] === message[0].buffer && transfer[1] === message[1].buffer, 'transferred, not copied again');
  eq(p.process([[]], [], {}), true, 'no input yet: nothing posted');
  eq(p.process([], [], {}), true);
  eq(p.port.posted.length, 1);
});

// ── A folder ──
const named = (name) => Object.assign(new Error('a name no line may hold'), { name });
// A FileSystemDirectoryHandle over `tree`, a value a name: an object for a
// folder, a string for a file's text. `calls` counts what is asked of it.
function fakeFolder(tree, name = 'root', calls = { lists: 0, files: 0, atOnce: 0, most: 0 }) {
  const handleOf = (key) => {
    const value = tree[key];
    if (typeof value === 'object' && !value.error) return fakeFolder(value, key, calls);
    return {
      kind: 'file', name: key,
      async getFile() {
        calls.files += 1;
        calls.atOnce += 1;
        calls.most = Math.max(calls.most, calls.atOnce);
        await Promise.resolve();
        calls.atOnce -= 1;
        if (value.error) throw named(value.error);
        const text = new TextEncoder().encode(tree[key]);
        const snapshot = tree[key];
        return {
          size: text.length, lastModified: 1000 + text.length,
          slice: (from, to) => ({
            async arrayBuffer() {
              if (tree[key] !== snapshot) throw named('NotReadableError');
              return text.slice(from, to).buffer;
            },
          }),
        };
      },
    };
  };
  const get = (kind) => async (key) => {
    if (calls.denied) throw named('NotAllowedError');
    if (key.startsWith('~')) throw named('TypeError');
    if (!Object.hasOwn(tree, key)) throw named('NotFoundError');
    const handle = handleOf(key);
    if (handle.kind !== kind) throw named('TypeMismatchError');
    return handle;
  };
  return {
    kind: 'directory', name, calls,
    getFileHandle: get('file'), getDirectoryHandle: get('directory'),
    queryPermission: async () => (calls.denied === 'all' ? 'prompt' : 'granted'),
    async* entries() {
      calls.lists += 1;
      for (const key of Object.keys(tree)) yield [key, handleOf(key)];
    },
  };
}
// A server over `tree`, and each answer it gave as an array.
function folderOver(tree) {
  const said = [];
  const answer = {
    found: (...a) => said.push(['found', ...a]),
    listed: (ask, names, folders, sizes, modified) => said.push(['listed', ask, names, [...folders], [...sizes], [...modified]]),
    read: (ask, bytes) => said.push(['read', ask, new TextDecoder().decode(bytes)]),
    failed: (...a) => said.push(['failed', ...a]),
  };
  const clock = { t: 0 };
  let lost = 0;
  const root = fakeFolder(tree);
  const server = folderServer(root, { answer, lost: () => { lost += 1; }, now: () => clock.t });
  const last = async (event) => { await server.ask(event); return said[said.length - 1]; };
  return { server, said, clock, calls: root.calls, last, lost: () => lost };
}

test('folder: a path is found in any case, a file with its size and time, and the folder itself', async () => {
  const f = folderOver({ Docs: { 'Å 日本.txt': 'hello', deep: { x: 'y' } }, a: '1' });
  eq(await f.last({ kind: 'find', ask: 1, file: 1, path: [] }), ['found', 1, '', true, 0, 0]);
  eq(await f.last({ kind: 'find', ask: 2, file: 2, path: ['Docs', 'Å 日本.txt'] }), ['found', 2, 'Å 日本.txt', false, 5, 1005]);
  eq(f.calls.lists, 0, 'spelled as it is: no folder read');
  eq(await f.last({ kind: 'find', ask: 3, file: 3, path: ['DOCS', 'å 日本.TXT'] }), ['found', 3, 'Å 日本.txt', false, 5, 1005]);
  eq(await f.last({ kind: 'find', ask: 4, file: 4, path: ['docs', 'Deep'] }), ['found', 4, 'deep', true, 0, 0]);
});
test('folder: what is not there says whether it is the name or its folder', async () => {
  const f = folderOver({ sub: { a: '1' }, plain: '2', locked: { error: 'NotAllowedError' }, bad: { error: 'NotReadableError' } });
  const why = async (...path) => (await f.last({ kind: 'find', ask: 1, file: 1, path })).slice(2);
  eq(await why('gone'), ['not-found']);
  eq(await why('sub', 'gone'), ['not-found']);
  eq(await why('gone', 'a'), ['no-folder']);
  eq(await why('plain', 'a'), ['no-folder'], 'a file is no folder');
  eq(await why('~$plain'), ['not-found'], 'a name the browser hands no handle for');
  eq(await why('locked'), ['denied']);
  eq(await why('bad'), ['denied']);
  eq(f.lost(), 0, 'one file out of reach is not the folder lost');
});
test('folder: names read for one spelled in another case are gone by for a moment, for a bounded number of folders', async () => {
  const tree = Object.fromEntries(Array.from({ length: FOLDER_NAMES_KEPT + 1 }, (_, i) => ['d' + i, {}]));
  const f = folderOver(tree);
  const ask = (folder) => f.last({ kind: 'find', ask: 1, file: 1, path: [folder, 'desktop.ini'] });
  await ask('d0');
  await ask('d0');
  eq(f.calls.lists, 1);
  f.clock.t = FOLDER_NAMES_KEPT_MS - 1;
  tree.d0['Desktop.ini'] = 'new';
  eq((await ask('d0'))[0], 'failed');
  f.clock.t = FOLDER_NAMES_KEPT_MS;
  eq((await ask('d0'))[2], 'Desktop.ini');
  eq(f.calls.lists, 2);
  for (let i = 1; i <= FOLDER_NAMES_KEPT; i++) await ask('d' + i);
  delete tree.d0['Desktop.ini'];
  eq((await ask('d0'))[0], 'failed', 'read again, since it was let go of');
});
test('folder: a list has each file with its size and time, but one that cannot be read, a few asked at a time', async () => {
  const f = folderOver({ sub: {}, a: 'one', locked: { error: 'NotReadableError' }, b: 'three' });
  await f.last({ kind: 'find', ask: 1, file: 9, path: [] });
  eq(await f.last({ kind: 'list', ask: 2, file: 9 }), ['listed', 2, ['sub', 'a', 'b'], [1, 0, 0], [0, 3, 5], [0, 1003, 1005]]);
  const many = folderOver(Object.fromEntries(Array.from({ length: 200 }, (_, i) => ['f' + i, 'x'])));
  await many.last({ kind: 'find', ask: 1, file: 1, path: [] });
  eq((await many.last({ kind: 'list', ask: 2, file: 1 }))[2].length, 200);
  eq([many.calls.files, many.calls.most], [200, FOLDER_FILES_AT_ONCE]);
  eq(await many.last({ kind: 'list', ask: 3, file: 7 }), ['failed', 3, 'no-folder'], 'nothing it has open');
});
test('folder: every part read is of the file as it was found, and a file changed since gives none', async () => {
  const tree = { a: 'hello world' };
  const f = folderOver(tree);
  await f.last({ kind: 'find', ask: 1, file: 1, path: ['a'] });
  eq(await f.last({ kind: 'read', ask: 2, file: 1, offset: 6, length: 5 }), ['read', 2, 'world']);
  eq(await f.last({ kind: 'read', ask: 3, file: 1, offset: 6, length: 6 }), ['failed', 3, 'changed'], 'never short');
  tree.a = 'HELLO WORLD';
  eq(await f.last({ kind: 'read', ask: 4, file: 1, offset: 0, length: 5 }), ['failed', 4, 'changed']);
  await f.last({ kind: 'find', ask: 5, file: 2, path: ['a'] });
  eq(await f.last({ kind: 'read', ask: 6, file: 2, offset: 0, length: 5 }), ['read', 6, 'HELLO']);
  eq(f.server.stats(), { files: 2, folders: 0, bytes: 10 });
  await f.server.ask({ kind: 'closed', file: 2 });
  eq(await f.last({ kind: 'read', ask: 7, file: 2, offset: 0, length: 5 }), ['failed', 7, 'changed'], 'let go of');
});
test('folder: a permission taken back is said once, and nothing is answered after stop', async () => {
  const f = folderOver({ a: '1' });
  f.calls.denied = 'all';
  eq(await f.last({ kind: 'find', ask: 1, file: 1, path: ['a'] }), ['failed', 1, 'denied']);
  await f.last({ kind: 'find', ask: 2, file: 2, path: ['a'] });
  await settle();
  eq(f.lost(), 1);
  f.calls.denied = '';
  const before = f.said.length;
  const asked = f.server.ask({ kind: 'find', ask: 3, file: 3, path: ['a'] });
  f.server.stop();
  await asked;
  await f.server.ask({ kind: 'find', ask: 4, file: 4, path: ['a'] });
  eq(f.said.length, before);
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
