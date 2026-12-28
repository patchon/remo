// The page's engines for devices of this computer's in the session
// (docs/design/2026-12-03-camera-microphone-and-usb.md, sections 3 to 5): a
// camera the remote desktop sees as a camera (MS-RDPECAM), a microphone it
// hears as a microphone (MS-RDPEAI), USB devices it takes as USB
// (MS-RDPEUSB), and a folder it reads files from (MS-RDPEFS,
// docs/design/2026-12-28-a-folder-of-this-computers.md). Core speaks the
// protocols; these turn what it asks for into what the browser's own APIs do
// (getUserMedia, WebCodecs' VideoEncoder, AudioWorklet, WebUSB, File System
// Access) and hand back what core sends on.
//
// Every browser object is injected, so node tests all of it
// (static/devices.test.mjs), as input.mjs's surfaceDecoders is tested; nothing
// here touches the DOM, and the page (index.html) wires each engine to its
// controls and to the controller.
//
// What a device carries is the person's, as the clipboard is (CLAUDE.md,
// Devices from this computer): no line written through `log` carries a
// camera picture, microphone sound, a USB transfer's bytes or a shared
// folder's names or contents, only states, formats, counts, sizes and the
// names of errors. `log(level, ...parts)` is
// the page's pageLog: a console method's name, then parts joined by spaces.

// ── The camera (MS-RDPECAM) ──────────────────────────────────────────────

/// The sizes a 16:9 camera is offered at, largest first (the design, 3).
export const CAMERA_SIZES_WIDE = [[1280, 720], [960, 540], [640, 360]];
/// The sizes a 4:3 camera is offered at, largest first.
export const CAMERA_SIZES_STANDARD = [[640, 480], [320, 240]];
/// The most frames a second offered, and the rate offered for a camera
/// that says none.
export const CAMERA_MAX_FPS = 30;

// A size or rate the browser reports, if it is one.
function positive(value) {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : undefined;
}
function rangeMax(range) {
  return range && typeof range === 'object' ? positive(range.max) : undefined;
}

/// The media types to offer of a camera, from its track's settings and
/// capabilities (MediaStreamTrack's getSettings() and getCapabilities(),
/// either of which may lack a field, or be missing): H.264 at each standard
/// size of the camera's own shape that its picture reaches, largest first,
/// at its frame rate, as `{ format: 'h264', width, height, fpsNumerator,
/// fpsDenominator }`, the contract's shape for `add_camera`.
///
/// The picture is the settings' size, what the track gives now, since a
/// size above it would only be scaled up; where the settings say none, the
/// capabilities' largest; with neither, 640 x 480, what browsers give a
/// camera asked for no size. Its shape is 16:9 when its ratio is nearer
/// 16:9 than 4:3, and 4:3 otherwise; a camera standing on its side (a
/// phone's, in portrait) is offered the sizes turned. A camera smaller
/// than every standard size of its shape is offered its own size, made even
/// for H.264's 4:2:0 and at least 16 pixels a side, so that the list is
/// never empty and never larger than the camera. The rate is the settings',
/// else the capabilities' highest, else 30, at most 30 and rounded to a
/// whole number: the server asks for each sample itself, so the rate only
/// says how often it may.
export function cameraMediaTypes(settings, capabilities) {
  const s = settings && typeof settings === 'object' ? settings : {};
  const c = capabilities && typeof capabilities === 'object' ? capabilities : {};
  let width = positive(s.width), height = positive(s.height);
  if (width === undefined || height === undefined) {
    width = rangeMax(c.width);
    height = rangeMax(c.height);
  }
  if (width === undefined || height === undefined) {
    width = 640;
    height = 480;
  }
  const turned = height > width;
  const long = turned ? height : width, short = turned ? width : height;
  const wide = long / short >= (16 / 9 + 4 / 3) / 2;
  let sizes = (wide ? CAMERA_SIZES_WIDE : CAMERA_SIZES_STANDARD).filter(([w, h]) => w <= long && h <= short);
  if (sizes.length === 0) sizes = [[Math.max(16, long - (long % 2)), Math.max(16, short - (short % 2))]];
  const rate = positive(s.frameRate) ?? rangeMax(c.frameRate) ?? CAMERA_MAX_FPS;
  const fps = Math.max(1, Math.min(CAMERA_MAX_FPS, Math.round(rate)));
  return sizes.map(([w, h]) => ({
    format: 'h264', width: turned ? h : w, height: turned ? w : h, fpsNumerator: fps, fpsDenominator: 1,
  }));
}

/// H.264's levels, ITU-T H.264 Table A-1: level_idc, MaxMBPS (macroblocks a
/// second), MaxFS (macroblocks a frame) and MaxBR in Table A-1's unit, 1000
/// bits a second (cpbBrVclFactor for Constrained Baseline, A.3.1). Level 1b
/// is left out: Constrained Baseline says it with level 1.1's level_idc and
/// constraint_set3_flag (7.4.2.1.1), which the codec string's 0xE0 does not
/// set, and level 1.1 takes everything level 1b takes.
export const H264_LEVELS = [
  [10, 1485, 99, 64], [11, 3000, 396, 192], [12, 6000, 396, 384], [13, 11880, 396, 768],
  [20, 11880, 396, 2000], [21, 19800, 792, 4000], [22, 20250, 1620, 4000],
  [30, 40500, 1620, 10000], [31, 108000, 3600, 14000], [32, 216000, 5120, 20000],
  [40, 245760, 8192, 20000], [41, 245760, 8192, 50000], [42, 522240, 8704, 50000],
  [50, 589824, 22080, 135000], [51, 983040, 36864, 240000], [52, 2073600, 36864, 240000],
  [60, 4177920, 139264, 240000], [61, 8355840, 139264, 480000], [62, 16711680, 139264, 800000],
];

/// The codec string of Constrained Baseline (`avc1.42E0xx`: profile_idc 66
/// with constraint_set0, 1 and 2, RFC 6381 3.3) at the lowest level of
/// Table A-1 that takes a picture of `width` x `height` at `fps` frames a
/// second and, where given, `bitrate` bits a second: the frame's
/// macroblocks within MaxFS, each side within Sqrt(MaxFS * 8), the
/// macroblocks a second within MaxMBPS and the bit rate within MaxBR
/// (A.3.1, items a, f and h, and Table A-1). A picture no level takes has
/// none: null.
export function h264Codec(width, height, fps, bitrate = 0) {
  // Constrained Baseline codes frames alone (frame_mbs_only_flag is 1), so
  // FrameHeightInMbs is the picture's height in macroblocks (7.4.2.1.1).
  const across = Math.ceil(width / 16), down = Math.ceil(height / 16);
  const frame = across * down;
  for (const [idc, maxMbps, maxFs, maxBr] of H264_LEVELS) {
    const side = Math.sqrt(maxFs * 8);
    if (frame <= maxFs && across <= side && down <= side && frame * fps <= maxMbps && bitrate <= maxBr * 1000) {
      return 'avc1.42E0' + idc.toString(16).toUpperCase().padStart(2, '0');
    }
  }
  return null;
}

/// The bit rate a camera's stream is encoded at: about 0.1 bit a pixel a
/// frame, which keeps a talking head sharp at 720p (2.8 Mbit/s at 30
/// frames), and at least 300 kbit/s, below which a small picture blurs.
export function cameraBitrate(width, height, fps) {
  return Math.max(300000, Math.round(0.1 * width * height * fps));
}

/// The VideoEncoder configuration for a media type the server started a
/// stream in (the design, 3): Constrained Baseline at the level its size,
/// rate and bit rate need, Annex B, so each chunk is the access unit a
/// Sample Response carries with its parameter sets in band, and
/// 'realtime', which keeps each picture's delay short. A media type that is
/// not H.264, or that no level takes, is a TypeError.
export function cameraEncoderConfig(mediaType) {
  const m = mediaType || {};
  if (m.format !== 'h264') throw new TypeError('camera: only H.264 is encoded, not ' + m.format);
  const fps = positive(m.fpsNumerator) && positive(m.fpsDenominator) ? m.fpsNumerator / m.fpsDenominator : CAMERA_MAX_FPS;
  const bitrate = cameraBitrate(m.width, m.height, fps);
  const codec = h264Codec(m.width, m.height, fps, bitrate);
  if (!codec) throw new TypeError('camera: no H.264 level takes ' + m.width + 'x' + m.height + ' at ' + fps);
  return {
    codec, width: m.width, height: m.height, framerate: fps, bitrate,
    latencyMode: 'realtime', avc: { format: 'annexb' }, hardwareAcceleration: 'no-preference',
  };
}

/// How long a sample waits for a picture newer than the one sent last
/// before it sends that one again: about three frames of a camera at 30,
/// so a camera that slows in the dark still answers every sample.
export const CAMERA_NEW_FRAME_MS = 100;
/// How long a sample waits for the camera's first picture: the page opens
/// the camera only once the server starts a stream, so that its light is
/// on only while the remote application uses it, and a camera takes a
/// while to give its first picture. Under the 2 s gnome-remote-desktop
/// waits for samples it is owed once it decides to stop.
export const CAMERA_FIRST_FRAME_MS = 1500;
/// How long a sample waits for the encoder to hand back its picture.
/// WebCodecs' 'realtime' lets an encoder drop a frame (7.11), and a frame
/// dropped is a picture that never comes; an encoder takes a few
/// milliseconds for one it keeps, and the server wants each sample within a
/// frame or two.
export const CAMERA_ENCODE_MS = 200;

/// The largest sample gnome-remote-desktop 51.0 takes of a picture of
/// `width` x `height`: its H.264 decoder's buffer is 256 KiB and 400 bytes
/// a macroblock (grd-decode-session-sw-avc.c, MAX_BASE_SIZE), and a larger
/// sample fails to load into it (grd-sample-buffer.c), so the stream loses
/// that picture. MS-RDPECAM sets no limit of its own.
export function cameraSampleLimit(width, height) {
  return 262144 + 400 * Math.ceil(width / 16) * Math.ceil(height / 16);
}
/// A keyframe at least this often, so a decoder that lost its place has
/// one soon (the design, 3).
export const CAMERA_KEYFRAME_MS = 2000;

/// One camera of this computer's, shared with the session (the design, 3).
/// deps: `getUserMedia(constraints)` (navigator.mediaDevices'),
/// `MediaStreamTrackProcessor` (Chrome's, optional), `VideoFrame`,
/// `VideoEncoder`, `createVideo()` (a new <video> element, for a browser
/// without MediaStreamTrackProcessor: the sharer plays the camera in it,
/// and the page may keep it out of sight), `now()` (performance.now),
/// `setTimeout`, `clearTimeout` and `log`. The page opens the camera at
/// the server's `started` and closes it at `stopped`, so that its light is
/// on only while the remote application uses it.
///
/// - `open(deviceId)` opens the camera named (the browser's choice with
///   none), asking for up to 1280 x 720 at 30 frames, and resolves with
///   `{ mediaStream, settings, capabilities, mediaTypes }`: the stream for
///   the page's own preview, also `mediaStream` on the sharer, what the
///   track says of itself, and the media types to offer (cameraMediaTypes).
///   Opening again opens the camera named instead, and the streams going
///   take their pictures from it. The page hears the camera unplugged by
///   the track's own `ended`.
/// - `start(stream, mediaType)` makes and configures the encoder of the
///   server's stream `stream` (an index) in `mediaType`, rejecting where
///   the browser cannot encode it; a stream started again starts afresh.
///   A sample asked before it has resolved waits for it.
/// - `sample(stream)` resolves with one encoded access unit, a Uint8Array
///   of Annex B NAL units, of the newest picture the camera gave: one
///   newer than the last sent, waiting for one at most CAMERA_NEW_FRAME_MS
///   and then the last again, so the server, which asks for each picture,
///   gets one every time, and with no wait where the server has asked again
///   behind it, which keeps a backlog from adding a frame's delay. A
///   keyframe at the first sample after start and every
///   CAMERA_KEYFRAME_MS. It rejects, and the page answers
///   camera_sample_failed, when the camera has given no picture in
///   CAMERA_FIRST_FRAME_MS (whether or not the camera is open yet, since the
///   page opens it at `started`), the encoder none in CAMERA_ENCODE_MS, the
///   encoder failed, or its picture was past cameraSampleLimit; the next
///   sample after one is a keyframe, from a new encoder after a failure,
///   and after a keyframe past the limit at half the bit rate. Samples are
///   answered one at a time in the order asked, one encode each, which is
///   the order the server pairs them with its requests in
///   (gnome-remote-desktop keeps two to eight asked at once).
/// - `stop()` stops every stream's encoding and keeps the camera open, for
///   the server's Stop Streams; samples still waiting reject.
/// - `close()` stops everything, the camera's track too, which turns its
///   light off.
/// - `stats()` is what Statistics shows: `{ samples, bytes, keyframes,
///   encodeMs, encodeMsAverage, dropped, repeated, failed }`, samples sent
///   and their bytes, the keyframes among them, the encoder's time for the
///   last and on average, the camera's pictures let go unsent, pictures sent
///   again, and samples failed.
export function cameraSharer({
  getUserMedia, MediaStreamTrackProcessor, VideoFrame, VideoEncoder, createVideo,
  now, setTimeout, clearTimeout, log = () => {},
}) {
  let mediaStream = null;
  let source = null;
  // Counts opens and closes, so that an open still waiting for the
  // browser when a close or another open comes lets its camera go rather
  // than turning it on after the person turned it off.
  let opening = 0;
  const streams = new Map();
  const stats = { samples: 0, bytes: 0, keyframes: 0, encodeMs: 0, encodeMsTotal: 0, dropped: 0, repeated: 0, failed: 0 };
  let lastTimestamp = -1;
  // What wakes a waiting sample, one waker a stream that waits: a new
  // picture, the server asking again behind it, or the stream stopped.
  const wakers = new Set();
  function poke() {
    for (const wake of [...wakers]) wake();
  }

  // A timestamp for each frame handed to the encoder, in microseconds and
  // rising, so a picture sent again is a frame of its own and the encoder's
  // answer is matched to its sample by it.
  function stamp() {
    lastTimestamp = Math.max(lastTimestamp + 1, Math.round(now() * 1000));
    return lastTimestamp;
  }

  // The camera's pictures as Chrome's MediaStreamTrackProcessor hands them
  // over: only the newest is held, every other closed at once, since each
  // holds a buffer of the camera's pool (and on most systems GPU memory),
  // and a camera whose buffers are all held stops.
  function processorSource(t) {
    const processor = new MediaStreamTrackProcessor({ track: t });
    const reader = processor.readable.getReader();
    let held = null, sent = true, closed = false;
    (async () => {
      for (;;) {
        let read;
        try {
          read = await reader.read();
        } catch (e) {
          if (!closed) log('warn', 'camera: the camera stopped giving pictures:', e);
          return;
        }
        if (read.done) return;
        if (closed) {
          read.value.close();
          continue;
        }
        if (held) {
          held.close();
          if (!sent) stats.dropped += 1;
        }
        held = read.value;
        sent = false;
        poke();
      }
    })();
    return {
      hasAny: () => held !== null,
      hasNew: () => held !== null && !sent,
      take(timestamp) {
        sent = true;
        return new VideoFrame(held, { timestamp });
      },
      close() {
        closed = true;
        reader.cancel().catch(() => {});
        if (held) held.close();
        held = null;
      },
    };
  }

  // The camera's pictures off a <video> element playing the stream, for a
  // browser without MediaStreamTrackProcessor: a frame is made of the
  // picture it shows when a sample wants one (WebCodecs 9.4.2), and a new
  // picture is known by requestVideoFrameCallback where the browser has it.
  // Without it every sample takes the picture shown, new or not, and so it
  // does where the callback has not come in a second of pictures: a browser
  // may call it only for a video it composites, and the element is the
  // page's to place.
  function videoSource(stream) {
    const video = createVideo();
    video.muted = true;
    video.playsInline = true;
    video.srcObject = stream;
    const played = video.play();
    if (played && typeof played.catch === 'function') played.catch(() => {});
    let counted = typeof video.requestVideoFrameCallback === 'function';
    let shown = 0, taken = 0, closed = false, dataSince = null;
    if (counted) {
      const onFrame = () => {
        if (closed) return;
        shown += 1;
        video.requestVideoFrameCallback(onFrame);
        poke();
      };
      video.requestVideoFrameCallback(onFrame);
    }
    // HAVE_CURRENT_DATA: before it the element has no picture to make a
    // frame of.
    const hasAny = () => {
      const any = video.readyState >= 2;
      if (any && dataSince === null) dataSince = now();
      if (counted && any && shown === 0 && now() - dataSince >= 1000) counted = false;
      return any;
    };
    return {
      hasAny,
      hasNew: () => hasAny() && (!counted || shown > taken),
      take(timestamp) {
        taken = shown;
        return new VideoFrame(video, { timestamp });
      },
      close() {
        closed = true;
        video.srcObject = null;
      },
    };
  }

  // Waits until `poke` or `ms`, whichever is first.
  function nap(ms) {
    return new Promise((resolve) => {
      const wake = () => {
        wakers.delete(wake);
        clearTimeout(timer);
        resolve();
      };
      const timer = setTimeout(wake, ms);
      wakers.add(wake);
    });
  }

  // The frame a sample sends, the caller's to close: a new picture, or the
  // last one again, by the rule `sample` documents, or null with none.
  async function picture(st) {
    const first = !source || !source.hasAny();
    const deadline = now() + (first ? CAMERA_FIRST_FRAME_MS : CAMERA_NEW_FRAME_MS);
    for (;;) {
      if (st.stopped) return null;
      if (source && source.hasNew()) return source.take(stamp());
      if (source && source.hasAny() && st.queue.length > 1) break;
      const left = deadline - now();
      if (left <= 0) break;
      await nap(left);
    }
    if (st.stopped || !source || !source.hasAny()) return null;
    stats.repeated += 1;
    return source.take(stamp());
  }

  function makeEncoder(st) {
    const made = new VideoEncoder({
      output: (chunk) => {
        if (st.encoder !== made) return;
        const waiter = st.awaiting;
        if (waiter && chunk.timestamp === waiter.timestamp) {
          st.awaiting = null;
          const bytes = new Uint8Array(chunk.byteLength);
          chunk.copyTo(bytes);
          waiter.resolve({ bytes, key: chunk.type === 'key' });
        } else {
          // A picture no sample waits for, its own having given up: the
          // server never gets it, yet the encoder's next pictures refer to
          // it, so the stream starts over with a keyframe.
          st.needKey = true;
        }
      },
      error: (e) => {
        if (st.encoder !== made) return;
        log('warn', 'camera: the encoder failed, so the next sample makes a new one:', e);
        st.encoder = null;
        st.needKey = true;
        const waiter = st.awaiting;
        st.awaiting = null;
        if (waiter) waiter.reject(e);
      },
    });
    try {
      made.configure(st.config);
    } catch (e) {
      made.close();
      throw e;
    }
    st.encoder = made;
    st.needKey = true;
  }

  function closeEncoder(st) {
    const e = st.encoder;
    st.encoder = null;
    if (e && e.state !== 'closed') {
      try {
        e.close();
      } catch (_) {
        /* closed already */
      }
    }
  }

  async function encodeOne(st) {
    if (st.stopped) throw new Error('camera: the stream stopped');
    if (!st.encoder) makeEncoder(st);
    const frame = await picture(st);
    if (!frame) throw new Error(st.stopped ? 'camera: the stream stopped' : 'camera: no picture from the camera');
    if (st.stopped || !st.encoder) {
      frame.close();
      throw new Error('camera: the stream stopped');
    }
    const keyFrame = st.needKey || now() - st.lastKeyAt >= CAMERA_KEYFRAME_MS;
    const timestamp = frame.timestamp;
    const began = now();
    const answer = new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (st.awaiting !== waiter) return;
        st.awaiting = null;
        st.needKey = true;
        reject(new Error('camera: the encoder gave no picture in time'));
      }, CAMERA_ENCODE_MS);
      const waiter = {
        timestamp,
        resolve: (got) => { clearTimeout(timer); resolve(got); },
        reject: (e) => { clearTimeout(timer); reject(e); },
      };
      st.awaiting = waiter;
    });
    try {
      // The encoder scales a frame of another size to the one configured
      // (WebCodecs 7.8: it "MUST scale any VideoFrame whose visible width
      // differs"), and keeps a clone of what it is given (6.5, step 5), so
      // the frame is closed here whatever happens.
      st.encoder.encode(frame, { keyFrame });
    } catch (e) {
      if (st.awaiting) st.awaiting.reject(e);
      st.awaiting = null;
      st.needKey = true;
    } finally {
      frame.close();
    }
    const got = await answer;
    const limit = cameraSampleLimit(st.config.width, st.config.height);
    if (got.bytes.length > limit) {
      // The server would refuse it and lose the picture the next ones
      // refer to: a keyframe follows, and a keyframe this large is made
      // again at half the bit rate, since another would be as large.
      st.needKey = true;
      if (got.key) {
        st.config = { ...st.config, bitrate: Math.max(100000, Math.round(st.config.bitrate / 2)) };
        closeEncoder(st);
        log('warn', 'camera: a keyframe of ' + got.bytes.length + ' bytes is past the ' + limit + ' the server takes, so the bit rate is now ' + st.config.bitrate);
      }
      throw new Error('camera: a picture of ' + got.bytes.length + ' bytes is past the ' + limit + ' the server takes');
    }
    const ms = now() - began;
    if (got.key) {
      st.needKey = false;
      st.lastKeyAt = began;
      stats.keyframes += 1;
    }
    stats.samples += 1;
    stats.bytes += got.bytes.length;
    stats.encodeMs = ms;
    stats.encodeMsTotal += ms;
    return got.bytes;
  }

  // Answers the stream's samples one at a time, in the order asked.
  async function pump(st) {
    if (st.busy) return;
    st.busy = true;
    try {
      await st.ready;
    } catch (e) {
      for (const ask of st.queue.splice(0)) ask.reject(e);
      st.busy = false;
      return;
    }
    while (st.queue.length) {
      const ask = st.queue[0];
      try {
        ask.resolve(await encodeOne(st));
      } catch (e) {
        // A sample the server's Stop Streams cut off is no failure.
        if (!st.stopped) stats.failed += 1;
        ask.reject(e);
      }
      st.queue.shift();
    }
    st.busy = false;
  }

  function stopStream(index, why) {
    const st = streams.get(index);
    if (!st) return;
    streams.delete(index);
    st.stopped = true;
    closeEncoder(st);
    if (st.awaiting) {
      const waiter = st.awaiting;
      st.awaiting = null;
      waiter.reject(new Error(why));
    }
    // The sample being made rejects on its own once its wait ends; the
    // ones behind it go now.
    for (const ask of st.queue.splice(st.busy ? 1 : 0)) ask.reject(new Error(why));
    poke();
  }

  function letCameraGo() {
    if (source) source.close();
    source = null;
    if (mediaStream) for (const t of mediaStream.getTracks()) t.stop();
    mediaStream = null;
  }

  function stopAll() {
    for (const index of [...streams.keys()]) stopStream(index, 'camera: the streams stopped');
  }

  return {
    get mediaStream() {
      return mediaStream;
    },
    async open(deviceId) {
      if (!MediaStreamTrackProcessor && !createVideo) throw new Error('camera: no way to read the camera\'s pictures');
      const video = { width: { ideal: 1280 }, height: { ideal: 720 }, frameRate: { ideal: 30 } };
      if (deviceId) video.deviceId = { exact: deviceId };
      const mine = ++opening;
      const got = await getUserMedia({ audio: false, video });
      const t = got.getVideoTracks()[0];
      if (mine !== opening) {
        for (const other of got.getTracks()) other.stop();
        throw new Error('camera: closed while it opened');
      }
      if (!t) {
        for (const other of got.getTracks()) other.stop();
        throw new Error('camera: the camera gave no video track');
      }
      letCameraGo();
      mediaStream = got;
      source = MediaStreamTrackProcessor ? processorSource(t) : videoSource(got);
      // A sample that waits for the camera's first picture looks again.
      poke();
      const settings = typeof t.getSettings === 'function' ? t.getSettings() : {};
      const capabilities = typeof t.getCapabilities === 'function' ? t.getCapabilities() : {};
      const mediaTypes = cameraMediaTypes(settings, capabilities);
      log('debug', 'camera: opened at ' + settings.width + 'x' + settings.height + ', offering ' + mediaTypes.length + ' sizes');
      return { mediaStream: got, settings, capabilities, mediaTypes };
    },
    start(stream, mediaType) {
      let config;
      try {
        config = cameraEncoderConfig(mediaType);
      } catch (e) {
        return Promise.reject(e);
      }
      stopStream(stream, 'camera: the stream started again');
      const st = {
        config, encoder: null, queue: [], busy: false, stopped: false,
        needKey: true, lastKeyAt: -Infinity, awaiting: null, ready: null,
      };
      streams.set(stream, st);
      st.ready = (async () => {
        if (typeof VideoEncoder.isConfigSupported === 'function') {
          const support = await VideoEncoder.isConfigSupported(config);
          if (!support || !support.supported) {
            throw new Error('camera: this browser cannot encode ' + config.width + 'x' + config.height + ' H.264 (' + config.codec + ')');
          }
        }
        if (streams.get(stream) !== st) throw new Error('camera: the stream stopped');
        makeEncoder(st);
        log('debug', 'camera: stream ' + stream + ' encodes ' + config.width + 'x' + config.height + ' at ' + config.framerate + ' frames, ' + config.codec + ', ' + config.bitrate + ' bit/s');
      })();
      st.ready.catch(() => {});
      return st.ready;
    },
    sample(stream) {
      const st = streams.get(stream);
      if (!st) return Promise.reject(new Error('camera: stream ' + stream + ' is not started'));
      return new Promise((resolve, reject) => {
        st.queue.push({ resolve, reject });
        if (st.queue.length > 1) poke();
        pump(st);
      });
    },
    stop: stopAll,
    close() {
      opening += 1;
      stopAll();
      letCameraGo();
    },
    stats() {
      const answered = stats.samples;
      return {
        samples: stats.samples, bytes: stats.bytes, keyframes: stats.keyframes,
        encodeMs: stats.encodeMs, encodeMsAverage: answered ? stats.encodeMsTotal / answered : 0,
        dropped: stats.dropped, repeated: stats.repeated, failed: stats.failed,
      };
    },
  };
}

// ── The microphone (MS-RDPEAI) ───────────────────────────────────────────

/// The name static/mic-worklet.mjs registers its processor under.
export const MIC_WORKLET_NAME = 'remo-mic';
/// The longest the silence timer waits between runs; it runs once a
/// packet's length where packets are shorter (gnome-remote-desktop asks for
/// 10 ms), and each run sends every packet due by the clock, so the pace is
/// the format's whatever the timer's own.
export const MIC_TICK_MS = 20;
/// The most silence a late timer sends at once, a few packets: the pace
/// starts over from then. gnome-remote-desktop drops what it has queued
/// past 200 ms, so a burst would only be dropped, or held as a delay
/// behind which the person's voice would come; a hidden tab's timers run
/// once a second, and the page may hand the sharer a worker's setInterval,
/// which a hidden tab does not slow so.
export const MIC_CATCH_UP_MS = 40;
/// The packet's length where the server names none (an Open PDU's
/// FramesPerPacket of 0): 10 ms, what gnome-remote-desktop asks for.
export const MIC_DEFAULT_PACKET_MS = 10;
/// A capture that has posted nothing for this long has stopped, and the
/// timer paces the packets again.
export const MIC_CAPTURE_QUIET_MS = 100;

// One float sample as a 16-bit one: clamped to full scale, -1 to -32768
// and 1 to 32767, rounded to the nearest with halves upward; not a number
// is silence.
function int16Of(s) {
  if (!(s > -1)) return s <= -1 ? -32768 : 0;
  if (s >= 1) return 32767;
  return Math.round(s < 0 ? s * 32768 : s * 32767);
}

/// `frames` frames of Float32 `planes`, one a channel as the Web Audio API
/// gives them, as interleaved 16-bit little-endian PCM of `channels`, 1 or
/// 2 (MS-RDPEAI 2.2.2.4's Data PDU of a WAVE_FORMAT_PCM format): mono is
/// the mean of every plane, stereo the first two, and a mono capture is
/// heard on both sides. No plane is silence.
export function pcm16(planes, frames, channels) {
  const out = new Uint8Array(frames * channels * 2);
  const view = new DataView(out.buffer);
  const n = planes.length;
  for (let i = 0; i < frames; i++) {
    for (let ch = 0; ch < channels; ch++) {
      let s = 0;
      if (n > 0 && channels === 1) {
        for (let p = 0; p < n; p++) s += planes[p][i] || 0;
        s /= n;
      } else if (n > 0) {
        s = planes[Math.min(ch, n - 1)][i] || 0;
      }
      view.setInt16((i * channels + ch) * 2, int16Of(s), true);
    }
  }
  return out;
}

/// `planes` mixed to `channels` planes by pcm16's rule, before resampling,
/// so that a stereo capture sent as mono is resampled once.
export function mixPlanes(planes, channels) {
  const n = planes.length;
  if (n === 0) return [];
  if (channels === 2) return [planes[0], planes[Math.min(1, n - 1)]];
  if (n === 1) return [planes[0]];
  const frames = planes[0].length;
  const out = new Float32Array(frames);
  for (let i = 0; i < frames; i++) {
    let s = 0;
    for (let p = 0; p < n; p++) s += planes[p][i];
    out[i] = s / n;
  }
  return [out];
}

// The resampler's filter: a windowed sinc (Blackman window) with this many
// zero crossings each side, its cutoff this share of the lower rate's
// Nyquist frequency, sampled this many times an input sample. Where the
// rates' ratio has few phases (48 to 44.1 kHz has 147, 48 to 16 kHz one),
// each phase's taps are worked out once, up to this many in all.
const RESAMPLE_ZERO_CROSSINGS = 16;
const RESAMPLE_ROLLOFF = 0.9;
const RESAMPLE_TABLE_STEPS = 128;
const RESAMPLE_MOST_BANKED = 1 << 20;

function gcd(a, b) {
  while (b) [a, b] = [b, a % b];
  return a;
}

/// A resampler of one stream of sound from `fromRate` to `toRate`, fed a
/// block at a time: `process(planes)` takes one Float32Array a channel and
/// gives back as many, holding what it still needs of each block for the
/// next, so the joins are seamless: any cut of the stream gives the same
/// output, sample for sample.
///
/// Band-limited interpolation (a windowed sinc, its cutoff below the lower
/// rate's Nyquist frequency, so going down to 8 or 16 kHz does not fold a
/// voice's high frequencies back as noise), each output sample's taps
/// normalised to a sum of 1, so a constant stays the constant. Output j
/// stands at input sample j * fromRate / toRate exactly, the position kept
/// as a whole number and a fraction over toRate, so a long run neither
/// drifts nor gains; it comes out once the input reaches the filter's half
/// width past it, a delay of 16 cycles of the cutoff (about 0.4 ms at
/// 44.1 kHz, 2 ms going down to 8 kHz). The stream starts from silence.
export function resampler(fromRate, toRate) {
  const rounded = [Math.round(fromRate), Math.round(toRate)];
  if (!(rounded[0] > 0 && rounded[1] > 0)) throw new TypeError('resampler: rates must be positive');
  if (rounded[0] === rounded[1]) return { process: (planes) => planes.map((p) => Float32Array.from(p)) };
  // The rates' ratio in lowest terms: an output's phase, frac / to, is
  // then one of `to` values, which repeat.
  const g = gcd(rounded[0], rounded[1]);
  const from = rounded[0] / g, to = rounded[1] / g;
  // The cutoff in cycles an input sample, and the filter's half width in
  // input samples.
  const cutoff = 0.5 * Math.min(1, to / from) * RESAMPLE_ROLLOFF;
  const half = RESAMPLE_ZERO_CROSSINGS / (2 * cutoff);
  const reach = Math.ceil(half);
  const taps = 2 * reach;
  const steps = RESAMPLE_TABLE_STEPS;
  const table = new Float32Array((reach + 2) * steps + 2);
  for (let i = 0; i < table.length; i++) {
    const d = i / steps;
    if (d >= half) continue;
    const x = 2 * cutoff * d;
    const sinc = x === 0 ? 1 : Math.sin(Math.PI * x) / (Math.PI * x);
    const u = d / half;
    table[i] = 2 * cutoff * sinc * (0.42 + 0.5 * Math.cos(Math.PI * u) + 0.08 * Math.cos(2 * Math.PI * u));
  }
  const kernel = (index) => {
    const i = Math.floor(index), a = index - i;
    return table[i] * (1 - a) + table[i + 1] * a;
  };
  // The taps of an output at phase `frac / to`, written into `into` at
  // `at`, their sum 1: input samples whole - reach + 1 to whole + reach,
  // those up to whole at distances m + phase, those after at m + 1 - phase.
  const tapsAt = (into, at, frac) => {
    const phase = frac / to;
    let sum = 0;
    for (let m = 0; m < reach; m++) {
      const left = kernel((m + phase) * steps);
      const right = kernel((m + 1 - phase) * steps);
      into[at + reach - 1 - m] = left;
      into[at + reach + m] = right;
      sum += left + right;
    }
    for (let k = 0; k < taps; k++) into[at + k] /= sum;
  };
  const bank = to * taps <= RESAMPLE_MOST_BANKED ? new Float32Array(to * taps) : null;
  if (bank) for (let f = 0; f < to; f++) tapsAt(bank, f * taps, f);
  const weights = new Float32Array(taps);
  // The input held, one buffer a channel: `length` samples from `start`
  // (counting from the stream's first), `reach` samples of silence before
  // the first. The next output stands at `whole + frac / to`.
  let buffers = null;
  let length = 0, start = -reach;
  let whole = 0, frac = 0;
  return {
    process(planes) {
      const channels = planes.length;
      const frames = channels ? planes[0].length : 0;
      if (!buffers || buffers.length !== channels) {
        // A first block, or one of another channel count, which starts
        // from silence where it stands.
        length = buffers ? length : reach;
        buffers = planes.map(() => new Float32Array(Math.max(length + frames, 4096)));
      }
      if (length + frames > buffers[0].length) {
        buffers = buffers.map((b) => {
          const grown = new Float32Array(Math.max(2 * b.length, length + frames));
          grown.set(b.subarray(0, length));
          return grown;
        });
      }
      for (let ch = 0; ch < channels; ch++) buffers[ch].set(planes[ch].subarray(0, frames), length);
      length += frames;
      const end = start + length;
      // As many outputs as the input now reaches past by the half width.
      let count = 0;
      for (let w = whole, f = frac; w + reach < end; count++) {
        f += from;
        w += Math.floor(f / to);
        f %= to;
      }
      const out = planes.map(() => new Float32Array(count));
      for (let j = 0; j < count; j++) {
        let w = weights, base = 0;
        if (bank) {
          w = bank;
          base = frac * taps;
        } else {
          tapsAt(weights, 0, frac);
        }
        const first = whole - reach + 1 - start;
        for (let ch = 0; ch < channels; ch++) {
          const b = buffers[ch];
          let acc = 0;
          for (let k = 0; k < taps; k++) acc += b[first + k] * w[base + k];
          out[ch][j] = acc;
        }
        frac += from;
        whole += Math.floor(frac / to);
        frac %= to;
      }
      // Keep what the next output's taps still reach back to.
      const drop = Math.min(whole - reach + 1 - start, length);
      if (drop > 0) {
        for (const b of buffers) b.copyWithin(0, drop, length);
        length -= drop;
        start += drop;
      }
      return out;
    },
  };
}

/// Collects PCM bytes and hands out whole packets of `framesPerPacket`
/// frames of `blockAlign` bytes, what the server asked for in its Open PDU
/// (MS-RDPEAI 2.2.2.3): `push(bytes)` gives back the packets it completed,
/// each a new Uint8Array, and keeps the rest; `pending` is how many bytes it
/// keeps.
export function packetizer(framesPerPacket, blockAlign) {
  const size = framesPerPacket * blockAlign;
  let packet = new Uint8Array(size);
  let filled = 0;
  return {
    push(bytes) {
      const packets = [];
      let at = 0;
      while (at < bytes.length) {
        const n = Math.min(size - filled, bytes.length - at);
        packet.set(bytes.subarray(at, at + n), filled);
        filled += n;
        at += n;
        if (filled === size) {
          packets.push(packet);
          packet = new Uint8Array(size);
          filled = 0;
        }
      }
      return packets;
    },
    get pending() {
      return filled;
    },
  };
}

/// The microphone of this computer's, for the session (the design, 4).
/// deps: `getUserMedia`, `AudioContext` and `AudioWorkletNode` (the
/// constructors), `workletUrl` (static/mic-worklet.mjs), `now()`
/// (performance.now), `setInterval`, `clearInterval` and `log`.
///
/// - `start(format, framesPerPacket, send)` begins the packets the remote
///   desktop records from, in `format` (`{ channels, sampleRate,
///   bitsPerSample, blockAlign }`, the contract's, 16-bit PCM of one or two
///   channels) of exactly `framesPerPacket` frames each (MS-RDPEAI 2.2.2.3;
///   0, a server that names no size, is MIC_DEFAULT_PACKET_MS worth),
///   `send(bytes)` called with each, a Uint8Array the receiver copies (the
///   zeros of silence may be the same array each time), at the format's pace
///   in real time. Silence until the microphone is open and shared, so an
///   application recording in the session gets a microphone that is quiet
///   rather than one that fails. gnome-remote-desktop opens the channel
///   only while an application records, so the page calls this at each
///   `open` and `stop()` at each `closed`. Called again, the format changes
///   from the next packet. A format it cannot make is a TypeError.
/// - `open(deviceId)` opens the microphone named (the browser's choice with
///   none), with the browser's echo cancellation, noise suppression and
///   gain control, through an AudioWorklet at the AudioContext's own rate,
///   resampled to the format's here.
/// - `share(on)` whether the packets carry the microphone or silence; the
///   capture runs either way while open, so `level()` moves for the
///   person's meter before they share.
/// - `level()` the last block's peak, 0 to 1, and 0 with no microphone.
/// - `close()` lets the microphone go: its track stopped, which turns the
///   browser's indicator off, and the AudioContext closed. Packets started
///   go on, as silence from the timer.
/// - `stop()` sends nothing more, for the server's Close or the session's
///   end; the microphone stays open until `close()`.
/// - `stats()` `{ packets, bytes, silence }`: packets sent, their bytes, and
///   how many were silence.
///
/// The packets are paced by the capture while one runs, a packet each time
/// the sound in hand fills one, on the sound card's clock, and by a timer
/// on `now()` when none does: before the microphone is open, after it is
/// closed, and when the capture goes quiet for MIC_CAPTURE_QUIET_MS (an
/// AudioContext the browser suspended).
export function micSharer({
  getUserMedia, AudioContext, AudioWorkletNode, workletUrl, now, setInterval, clearInterval, log = () => {},
}) {
  let capture = null;
  // Counts opens and closes, as the camera's sharer does.
  let opening = 0;
  let shared = false;
  let peak = 0;
  let format = null, framesPerPacket = 0, send = null;
  let silence = null;
  // The capture's way to packets: its rate's resampler and a packetizer,
  // made again for a new format or rate.
  let pipe = null;
  let timer = null;
  // The timer's pace: packets sent since `anchor`, a time on `now()`.
  let anchor = 0, paced = 0;
  let lastBlockAt = -Infinity;
  let captureLeads = false;
  const stats = { packets: 0, bytes: 0, silence: 0 };

  function emit(packet, silent) {
    stats.packets += 1;
    stats.bytes += packet.length;
    if (silent) stats.silence += 1;
    send(packet);
  }

  function packetMs() {
    return framesPerPacket * 1000 / format.sampleRate;
  }

  function close() {
    opening += 1;
    if (!capture) return;
    const { stream, context, source, node } = capture;
    capture = null;
    node.port.onmessage = null;
    try {
      source.disconnect();
      node.disconnect();
    } catch (_) {
      /* the context is going anyway */
    }
    for (const t of stream.getTracks()) t.stop();
    if (typeof context.close === 'function') context.close().catch(() => {});
    peak = 0;
  }

  function tick() {
    if (!format) return;
    const t = now();
    if (capture && t - lastBlockAt < MIC_CAPTURE_QUIET_MS) return;
    if (captureLeads) {
      // The capture went quiet: the timer takes over from its last block.
      captureLeads = false;
      pipe = null;
      anchor = Number.isFinite(lastBlockAt) ? lastBlockAt : t;
      paced = 0;
    }
    let due = Math.floor((t - anchor) / packetMs()) - paced;
    const most = Math.ceil(MIC_CATCH_UP_MS / packetMs());
    if (due > most) {
      due = most;
      anchor = t;
      paced = -most;
    }
    for (let i = 0; i < due; i++) emit(silence, true);
    paced += Math.max(0, due);
  }

  function block(planes) {
    if (!Array.isArray(planes) || planes.length === 0 || !(planes[0] instanceof Float32Array)) return;
    let p = 0;
    for (const plane of planes) {
      for (let i = 0; i < plane.length; i++) {
        const a = Math.abs(plane[i]);
        if (a > p) p = a;
      }
    }
    peak = p;
    lastBlockAt = now();
    if (!format || !capture) return;
    captureLeads = true;
    const rate = capture.context.sampleRate;
    if (!pipe || pipe.rate !== rate) {
      pipe = { rate, resample: resampler(rate, format.sampleRate), pack: packetizer(framesPerPacket, format.blockAlign) };
    }
    const frames = planes[0].length;
    const heard = shared ? planes : planes.map(() => new Float32Array(frames));
    const out = pipe.resample.process(mixPlanes(heard, format.channels));
    const bytes = pcm16(out, out.length ? out[0].length : 0, format.channels);
    for (const packet of pipe.pack.push(bytes)) emit(packet, !shared);
  }

  return {
    start(fmt, frames, sendFn) {
      const f = fmt || {};
      const channels = f.channels;
      if (channels !== 1 && channels !== 2) throw new TypeError('microphone: one or two channels, not ' + channels);
      if (f.bitsPerSample !== undefined && f.bitsPerSample !== 16) throw new TypeError('microphone: 16-bit PCM, not ' + f.bitsPerSample);
      if (!(f.sampleRate >= 1000 && f.sampleRate <= 384000)) throw new TypeError('microphone: no sample rate of ' + f.sampleRate);
      if (!(Number.isInteger(frames) && frames >= 0 && frames <= 65536)) throw new TypeError('microphone: no packet of ' + frames + ' frames');
      if (typeof sendFn !== 'function') throw new TypeError('microphone: send is not a function');
      format = { channels, sampleRate: f.sampleRate, blockAlign: channels * 2 };
      framesPerPacket = frames || Math.max(1, Math.round(f.sampleRate * MIC_DEFAULT_PACKET_MS / 1000));
      send = sendFn;
      silence = new Uint8Array(framesPerPacket * format.blockAlign);
      pipe = null;
      anchor = now();
      paced = 0;
      captureLeads = false;
      if (timer !== null) clearInterval(timer);
      timer = setInterval(tick, Math.max(5, Math.min(MIC_TICK_MS, packetMs())));
      log('debug', 'microphone: sending ' + channels + ' channels at ' + f.sampleRate + ' Hz, ' + framesPerPacket + ' frames a packet');
    },
    async open(deviceId) {
      close();
      const mine = opening;
      const audio = { echoCancellation: true, noiseSuppression: true, autoGainControl: true };
      if (deviceId) audio.deviceId = { exact: deviceId };
      const stream = await getUserMedia({ audio, video: false });
      let context = null;
      try {
        if (mine !== opening) throw new Error('microphone: closed while it opened');
        context = new AudioContext();
        await context.audioWorklet.addModule(workletUrl);
        if (mine !== opening) throw new Error('microphone: closed while it opened');
        const source = context.createMediaStreamSource(stream);
        // One output, silent, to the destination: a node no output pulls
        // may not be rendered at all.
        const node = new AudioWorkletNode(context, MIC_WORKLET_NAME, {
          numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [1], channelCountMode: 'max',
        });
        node.port.onmessage = (event) => block(event.data);
        source.connect(node);
        node.connect(context.destination);
        capture = { stream, context, source, node };
        if (context.state === 'suspended' && typeof context.resume === 'function') context.resume().catch(() => {});
        log('debug', 'microphone: opened at ' + context.sampleRate + ' Hz');
      } catch (e) {
        for (const t of stream.getTracks()) t.stop();
        if (context && typeof context.close === 'function') context.close().catch(() => {});
        throw e;
      }
    },
    share(on) {
      shared = !!on;
    },
    level() {
      return capture ? peak : 0;
    },
    close,
    stop() {
      if (timer !== null) clearInterval(timer);
      timer = null;
      format = null;
      send = null;
      pipe = null;
      captureLeads = false;
    },
    stats() {
      return { packets: stats.packets, bytes: stats.bytes, silence: stats.silence };
    },
  };
}

// ── USB devices (MS-RDPEUSB) ─────────────────────────────────────────────

// bmRequestType's type and recipient (USB 2.0 9.3.1) as WebUSB names them;
// the reserved values have no name.
const REQUEST_TYPES = ['standard', 'class', 'vendor', null];
const RECIPIENTS = ['device', 'interface', 'endpoint', 'other'];

/// An 8-byte setup packet (USB 2.0 9.3: bmRequestType, bRequest, wValue,
/// wIndex and wLength, the words little-endian) as `{ direction,
/// requestType, recipient, request, value, index, length }`, the type and
/// recipient as WebUSB's USBControlTransferParameters spell them, null for
/// one USB reserves.
export function usbSetup(setup) {
  const b = (i) => setup[i] || 0;
  const type = b(0);
  return {
    direction: type & 0x80 ? 'in' : 'out',
    requestType: REQUEST_TYPES[(type >> 5) & 3],
    recipient: RECIPIENTS[type & 0x1f] || null,
    request: b(1),
    value: b(2) | (b(3) << 8),
    index: b(4) | (b(5) << 8),
    length: b(6) | (b(7) << 8),
  };
}

/// Whether a device runs at high speed, which MS-RDPEUSB's ADD_DEVICE
/// says and WebUSB does not tell: from its descriptors as read, which
/// describe it at the speed it runs at (USB 2.0 9.6.3, against the other
/// speed's configuration of 9.6.4). A device of USB before 2.0 is not; a
/// bulk endpoint is 512 bytes at high speed and at most 64 at full speed
/// (USB 2.0 5.8.3), so any bulk endpoint says which; with none, endpoint
/// zero is 64 bytes at high speed (5.5.3), and a device whose is not runs
/// at full speed. bcdUSB alone says 2.0 for a full-speed device of USB 2.0
/// too, such as most microcontroller boards.
export function usbHighSpeed(deviceDescriptor, configurations) {
  const d = deviceDescriptor;
  const bcd = (d[2] || 0) | ((d[3] || 0) << 8);
  if (bcd < 0x0200) return false;
  for (const c of configurations) {
    for (let at = 0; at + 1 < c.length;) {
      const length = c[at];
      if (length < 2) break;
      // An endpoint descriptor (9.6.6): bmAttributes' low bits 2 are bulk.
      if (c[at + 1] === 5 && length >= 7 && at + 6 < c.length && (c[at + 3] & 3) === 2) {
        return ((c[at + 4] | (c[at + 5] << 8)) & 0x7ff) >= 512;
      }
      at += length;
    }
  }
  return d[7] === 64;
}

// A transfer result's bytes as a fresh Uint8Array, empty for none.
function bytesOf(view) {
  if (!view) return new Uint8Array(0);
  return new Uint8Array(view.buffer.slice(view.byteOffset, view.byteOffset + view.byteLength));
}

// A string descriptor's UTF-16LE text (USB 2.0 9.6.7), NULs a device pads
// it with left out.
function stringOf(bytes) {
  const length = Math.min(bytes[0] || 0, bytes.length);
  let text = '';
  for (let at = 2; at + 1 < length; at += 2) text += String.fromCharCode(bytes[at] | (bytes[at + 1] << 8));
  let cut = text.length;
  while (cut > 0 && text.charCodeAt(cut - 1) === 0) cut -= 1;
  return text.slice(0, cut);
}

/// What core needs of a device the person picked, `usb_add`'s `info`: a
/// WebUSB USBDevice already opened, read with standard GET_DESCRIPTOR
/// control transfers (USB 2.0 9.4.3): the device descriptor (18 bytes),
/// each configuration descriptor whole (its first 9 bytes for
/// wTotalLength, then all of them), and the manufacturer, product and
/// serial strings in the device's first language (string descriptor 0),
/// US English where it has it, each the browser's own reading of it where
/// the device will not give it and left out where neither has one.
/// `highSpeed` by usbHighSpeed. A device with no configuration selected is
/// given its first, since WebUSB refuses a control transfer to an
/// unconfigured device. A descriptor refused or read wrong rejects.
export async function usbDescriptors(device) {
  if (!device.configuration && device.configurations && device.configurations.length) {
    await device.selectConfiguration(device.configurations[0].configurationValue);
  }
  const get = async (type, number, language, length) => {
    const r = await device.controlTransferIn(
      { requestType: 'standard', recipient: 'device', request: 6, value: (type << 8) | number, index: language }, length);
    if (r.status !== 'ok') throw new Error('usb: the device refused descriptor ' + type + '.' + number + ' (' + r.status + ')');
    return bytesOf(r.data);
  };
  const device18 = await get(1, 0, 0, 18);
  if (device18.length < 18 || device18[0] < 18 || device18[1] !== 1) {
    throw new Error('usb: the device descriptor came as ' + device18.length + ' bytes that are not one');
  }
  const deviceDescriptor = device18.slice(0, 18);
  const configurations = [];
  for (let i = 0; i < deviceDescriptor[17]; i++) {
    const head = await get(2, i, 0, 9);
    if (head.length < 9 || head[1] !== 2) throw new Error('usb: configuration ' + i + ' is not a configuration descriptor');
    const total = head[2] | (head[3] << 8);
    if (total < 9) throw new Error('usb: configuration ' + i + ' says it is ' + total + ' bytes');
    const whole = total === head.length ? head : await get(2, i, 0, total);
    if (whole.length < total) throw new Error('usb: configuration ' + i + ' came as ' + whole.length + ' of its ' + total + ' bytes');
    configurations.push(whole.slice(0, total));
  }
  const indexes = { manufacturer: deviceDescriptor[14], product: deviceDescriptor[15], serial: deviceDescriptor[16] };
  let language = null;
  if (indexes.manufacturer || indexes.product || indexes.serial) {
    try {
      const zero = await get(3, 0, 0, 255);
      const languages = [];
      for (let at = 2; at + 1 < Math.min(zero[0] || 0, zero.length); at += 2) languages.push(zero[at] | (zero[at + 1] << 8));
      language = languages.includes(0x0409) ? 0x0409 : (languages[0] ?? null);
    } catch (_) {
      /* no strings: the browser's own readings stand */
    }
  }
  const read = async (number, fallback) => {
    if (number && language !== null) {
      try {
        const text = stringOf(await get(3, number, language, 255));
        if (text) return text;
      } catch (_) {
        /* the browser's reading stands */
      }
    }
    return typeof fallback === 'string' && fallback ? fallback : undefined;
  };
  const info = { deviceDescriptor, configurations };
  const manufacturer = await read(indexes.manufacturer, device.manufacturerName);
  const product = await read(indexes.product, device.productName);
  const serial = await read(indexes.serial, device.serialNumber);
  if (product !== undefined) info.product = product;
  if (manufacturer !== undefined) info.manufacturer = manufacturer;
  if (serial !== undefined) info.serial = serial;
  info.highSpeed = usbHighSpeed(deviceDescriptor, configurations);
  return info;
}

// The standard requests WebUSB sends from the device (its "check the
// validity of the control transfer parameters", 6.2): GET_STATUS,
// GET_DESCRIPTOR, GET_CONFIGURATION, GET_INTERFACE and SYNCH_FRAME, every
// standard request to the device USB 2.0 defines (Table 9-4). It sends no
// standard request to it.
const STANDARD_IN = new Set([0x00, 0x06, 0x08, 0x0a, 0x0c]);

// How many failed operations a device's runner says in Logs.
const USB_FAILURES_SAID = 16;

// How a WebUSB call that threw ended, as a completion's status: a transfer
// a configuration change or a reset cut off (WebUSB's AbortError) as the
// host cancels it; a request the browser refused (SecurityError) as a
// device refuses one it does not support, with a stall (USB 2.0 9.2.7), so
// the remote driver goes on as it would; everything else an error.
function statusOfError(e) {
  const name = e && e.name;
  if (name === 'AbortError') return 'cancelled';
  if (name === 'SecurityError') return 'stall';
  return 'error';
}

/// Runs what the server asks of one device the person shared (the design,
/// 5), each `op` of the contract's (`{ kind, ... }`, core's UsbOp) as the
/// WebUSB call that does it, `device` an opened USBDevice. deps: `{ log }`.
///
/// - `run(op, request)` resolves with the contract's completion, `{ status,
///   data?, written?, packets? }`, and never rejects: WebUSB's 'ok',
///   'stall' and 'babble' are the status, and a call that threw is
///   'cancelled', 'stall' or 'error' (statusOfError). `request`, the
///   server's id for it, is what `cancel` names.
/// - `cancel(request)` completes a request still running as 'cancelled'
///   at once and answers true, or false where none runs. WebUSB cannot
///   abort one transfer (only all of an interface's, by changing its
///   setting, or the device's, by a reset), so the transfer goes on, and a
///   read's answer, when it comes, is the next read of that endpoint's: a
///   read waits behind one still due, takes what it brought, and leaves
///   what it does not take for the read after. A host's driver gives up on
///   a read by a timeout of its own, and a dropped answer left every read
///   after it short by it (measured on Windows 10, 2026-12-04).
///
/// A standard SET_CONFIGURATION, SET_INTERFACE or CLEAR_FEATURE of an
/// endpoint's halt sent as a control transfer goes as selectConfiguration,
/// selectAlternateInterface or clearHalt, and any other standard request
/// WebUSB will not send is answered as a stall without being sent. A
/// control transfer to an interface or an endpoint, and a transfer on an
/// endpoint, claims the interface first where it is not, as WebUSB
/// requires; a configuration selected claims all of its interfaces, each
/// that cannot be (a protected class, a driver of this computer's holding
/// it) failing only what uses it.
export function usbRunner(device, { log = () => {} } = {}) {
  const running = new Map();
  // The reads WebUSB is doing now by the server's request id, so that a
  // cancel can keep the answer still due for the endpoint's next read.
  const reading = new Map();
  // By IN endpoint address: `due`, the answers of cancelled reads still to
  // come, and `kept`, what came that no read has taken yet.
  const inbound = new Map();
  const inboundOf = (endpoint) => {
    let state = inbound.get(endpoint);
    if (!state) {
      state = { due: null, kept: null };
      inbound.set(endpoint, state);
    }
    return state;
  };
  // The interfaces of the configuration selected that could not be
  // claimed, tried again only once another configuration is selected: a
  // driver polling a protected interface would otherwise try and say so at
  // every transfer.
  const unclaimable = new Set();
  // Operations that threw, said for the first USB_FAILURES_SAID alone, so
  // a device gone with transfers queued does not fill Logs.
  let failuresSaid = 0;

  function interfaceOf(number) {
    const c = device.configuration;
    return c ? c.interfaces.find((i) => i.interfaceNumber === number) : undefined;
  }
  function interfaceOfEndpoint(address) {
    const c = device.configuration;
    if (!c) return undefined;
    const direction = address & 0x80 ? 'in' : 'out';
    return c.interfaces.find((i) => i.alternate && (i.alternate.endpoints || [])
      .some((e) => e.endpointNumber === (address & 0x0f) && e.direction === direction));
  }
  async function claim(iface) {
    if (!iface || iface.claimed || unclaimable.has(iface.interfaceNumber)) return;
    try {
      await device.claimInterface(iface.interfaceNumber);
    } catch (e) {
      unclaimable.add(iface.interfaceNumber);
      log('warn', 'usb: interface ' + iface.interfaceNumber + ' could not be claimed:', e && e.name ? e.name : e);
    }
  }
  async function releaseAll() {
    const c = device.configuration;
    for (const iface of c ? c.interfaces : []) {
      if (iface.claimed) await device.releaseInterface(iface.interfaceNumber);
    }
  }
  async function selectConfiguration(value) {
    // WebUSB cannot unconfigure a device, and a reset would not either,
    // since this computer's own USB stack configures a device again after
    // one; for 0 the interfaces are let go, which is what the remote driver
    // leaves the device for. Before another configuration they are let go
    // too, since a system's USB stack may refuse to change the
    // configuration of a device whose interfaces are held (libusb's
    // documentation of libusb_set_configuration warns of it).
    await releaseAll();
    if (value === 0) return;
    await device.selectConfiguration(value);
    unclaimable.clear();
    for (const iface of device.configuration ? device.configuration.interfaces : []) await claim(iface);
  }
  async function selectInterface(number, alternate) {
    await claim(interfaceOf(number));
    await device.selectAlternateInterface(number, alternate);
  }
  const clearHalt = (endpoint) => device.clearHalt(endpoint & 0x80 ? 'in' : 'out', endpoint & 0x0f);

  async function control(s) {
    if (!s.requestType || !s.recipient) {
      log('debug', 'usb: a control transfer of a reserved type or recipient answered as a stall');
      return { status: 'stall' };
    }
    if (s.recipient === 'interface') await claim(interfaceOf(s.index & 0xff));
    if (s.recipient === 'endpoint') await claim(interfaceOfEndpoint(s.index & 0xff));
    return { requestType: s.requestType, recipient: s.recipient, request: s.request, value: s.value, index: s.index };
  }

  async function perform(op, track) {
    switch (op && op.kind) {
      case 'select-configuration':
        // A configuration's endpoints are new ones: nothing kept carries over.
        inbound.clear();
        await selectConfiguration(op.value);
        return { status: 'ok' };
      case 'select-interface':
        // An alternate setting's endpoints are new ones too (WebUSB aborts
        // the interface's transfers as it selects one).
        inbound.clear();
        await selectInterface(op.interface, op.alternate);
        return { status: 'ok' };
      case 'control-in': {
        const s = usbSetup(op.setup);
        if (s.requestType === 'standard' && !STANDARD_IN.has(s.request)) {
          log('debug', 'usb: standard request ' + s.request + ' from the device answered as a stall, WebUSB sends no such request');
          return { status: 'stall' };
        }
        const setup = await control(s);
        if (setup.status) return setup;
        const r = await device.controlTransferIn(setup, Math.min(op.length, s.length));
        return { status: r.status, data: bytesOf(r.data) };
      }
      case 'control-out': {
        const s = usbSetup(op.setup);
        if (s.requestType === 'standard') {
          // WebUSB sends no standard request to the device (6.2), and these
          // three are what its own calls do (USB 2.0 9.4.7, 9.4.10, 9.4.1).
          if (s.recipient === 'device' && s.request === 9) {
            await selectConfiguration(s.value & 0xff);
            return { status: 'ok', written: 0 };
          }
          if (s.recipient === 'interface' && s.request === 11) {
            await selectInterface(s.index & 0xff, s.value & 0xff);
            return { status: 'ok', written: 0 };
          }
          if (s.recipient === 'endpoint' && s.request === 1 && s.value === 0) {
            await clearHalt(s.index & 0xff);
            return { status: 'ok', written: 0 };
          }
          log('debug', 'usb: standard request ' + s.request + ' to the device answered as a stall, WebUSB sends no such request');
          return { status: 'stall' };
        }
        const setup = await control(s);
        if (setup.status) return setup;
        const r = await device.controlTransferOut(setup, op.data);
        return { status: r.status, written: r.bytesWritten };
      }
      case 'transfer-in': {
        await claim(interfaceOfEndpoint(op.endpoint));
        const state = inboundOf(op.endpoint);
        while (state.due) {
          const due = state.due;
          await due;
          if (state.due === due) state.due = null;
        }
        if (state.kept) {
          const take = state.kept.slice(0, op.length);
          const rest = state.kept.subarray(take.length);
          state.kept = rest.length ? rest : null;
          return { status: 'ok', data: take };
        }
        const transfer = device.transferIn(op.endpoint & 0x0f, op.length);
        if (track) track(op.endpoint, transfer);
        const r = await transfer;
        return { status: r.status, data: bytesOf(r.data) };
      }
      case 'transfer-out': {
        await claim(interfaceOfEndpoint(op.endpoint));
        const r = await device.transferOut(op.endpoint & 0x0f, op.data);
        return { status: r.status, written: r.bytesWritten };
      }
      case 'isoch-in': {
        await claim(interfaceOfEndpoint(op.endpoint));
        const r = await device.isochronousTransferIn(op.endpoint & 0x0f, op.packets);
        const parts = r.packets.map((p) => bytesOf(p.data));
        const data = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
        let at = 0;
        for (const p of parts) {
          data.set(p, at);
          at += p.length;
        }
        return { status: 'ok', data, packets: r.packets.map((p, i) => ({ status: p.status, length: parts[i].length })) };
      }
      case 'isoch-out': {
        await claim(interfaceOfEndpoint(op.endpoint));
        const r = await device.isochronousTransferOut(op.endpoint & 0x0f, op.data, op.packets);
        const packets = r.packets.map((p) => ({ status: p.status, length: p.bytesWritten }));
        return { status: 'ok', written: packets.reduce((n, p) => n + p.length, 0), packets };
      }
      case 'clear-halt':
        await clearHalt(op.endpoint);
        return { status: 'ok' };
      case 'reset':
        // Whatever reads had kept or still awaited is the reset device's.
        inbound.clear();
        await device.reset();
        return { status: 'ok' };
      default:
        log('warn', 'usb: no operation ' + (op && op.kind));
        return { status: 'error' };
    }
  }

  return {
    run(op, request) {
      return new Promise((resolve) => {
        let settled = false;
        const settle = (completion) => {
          if (settled) return;
          settled = true;
          if (request !== undefined && running.get(request) === settle) running.delete(request);
          resolve(completion);
        };
        if (request !== undefined) running.set(request, settle);
        const track = request === undefined ? null : (endpoint, transfer) => reading.set(request, { endpoint, transfer });
        perform(op, track).then((completion) => {
          reading.delete(request);
          settle(completion);
        }, (e) => {
          reading.delete(request);
          failuresSaid += 1;
          if (failuresSaid <= USB_FAILURES_SAID) {
            log('debug', 'usb: ' + (op && op.kind) + ' failed: ' + (e && e.name ? e.name : 'error'));
          } else if (failuresSaid === USB_FAILURES_SAID + 1) {
            log('debug', 'usb: more operations failed, not said');
          }
          settle({ status: statusOfError(e) });
        });
      });
    },
    cancel(request) {
      const settle = running.get(request);
      if (!settle) return false;
      running.delete(request);
      const read = reading.get(request);
      if (read) {
        reading.delete(request);
        // Its answer is still due from the device: kept for the endpoint's
        // next read, which waits for it.
        const state = inboundOf(read.endpoint);
        const before = state.due;
        const due = read.transfer.then((r) => {
          const bytes = r && r.status === 'ok' ? bytesOf(r.data) : new Uint8Array(0);
          if (!bytes.length) return;
          if (!state.kept) {
            state.kept = bytes;
            return;
          }
          const joined = new Uint8Array(state.kept.length + bytes.length);
          joined.set(state.kept);
          joined.set(bytes, state.kept.length);
          state.kept = joined;
        }, () => {});
        state.due = before ? Promise.all([before, due]) : due;
      }
      settle({ status: 'cancelled' });
      return true;
    },
  };
}

// ── A folder (docs/design/2026-12-28-a-folder-of-this-computers.md) ──

/// How long a folder's names, read to find one spelled in another case, are
/// gone by before they are read again: a file manager asks for the same few
/// files that are not there (a folder's settings, its picture) in every
/// folder it draws.
export const FOLDER_NAMES_KEPT_MS = 2000;
/// How many folders' names are kept at a time.
export const FOLDER_NAMES_KEPT = 16;
/// How many files of a list are asked for their size and time at once.
export const FOLDER_FILES_AT_ONCE = 32;

/// Answers what the remote desktop asks of the folder `root`, a
/// FileSystemDirectoryHandle the person picked, read-only: nothing here
/// writes, creates or removes. `ask(event)` takes the wasm's onDrive events
/// of the kinds 'find', 'list', 'read' and 'closed' (js-contract), and each
/// question is answered once through `answer`: `found(ask, name, folder,
/// size, modified)`, `listed(ask, names, folders, sizes, modified)`,
/// `read(ask, bytes)`, or `failed(ask, why)`, `why` one of 'not-found',
/// 'no-folder', 'denied' and 'changed'. Nothing is answered after `stop()`.
/// `lost()` is called once, when the browser no longer lets the page read
/// the folder.
///
/// A file found is the File of that moment, a snapshot (File System 2.2.2,
/// getFile; File API 4): every part read of it is of one version, and once
/// the file on disk has changed a read fails rather than give bytes of two.
/// A name is looked up as it is spelled first and then in any case, as
/// Windows compares names. A file that cannot be read is left out of a
/// list. What the folder holds goes to `answer` alone: the counts of
/// `stats()` name nothing.
export function folderServer(root, { answer, lost = () => {}, now = () => performance.now() }) {
  const open = new Map();
  // A folder's names in lower case, each with its handle, by the folder's
  // path: when they were read, and the promise of them.
  const names = new Map();
  const counts = { files: 0, folders: 0, bytes: 0 };
  let stopped = false;
  let lostSaid = false;

  const failure = (why) => Object.assign(new Error(why), { why });
  // Why a question has no answer. An error that is not the engine's own is
  // the browser's, by its name (Web IDL 2.8.1): what its message says may
  // name a file, so it goes nowhere.
  function whyOf(e, missing) {
    if (e && typeof e.why === 'string') return e.why;
    const name = e && e.name;
    if (name === 'NotFoundError' || name === 'TypeMismatchError' || name === 'TypeError') return missing;
    if (name === 'NotAllowedError' || name === 'SecurityError') checkAllowed();
    return 'denied';
  }
  // One file may be out of reach (a system's own) while the folder is not.
  async function checkAllowed() {
    let state = 'granted';
    try { state = await root.queryPermission({ mode: 'read' }); } catch (_) { /* not asked about: taken as granted */ }
    if (state === 'granted' || lostSaid || stopped) return;
    lostSaid = true;
    lost();
  }

  function namesIn(folder, path) {
    const key = path.join('/');
    const kept = names.get(key);
    if (kept && now() - kept.at < FOLDER_NAMES_KEPT_MS) return kept.read;
    const read = (async () => {
      const found = new Map();
      for await (const [name, handle] of folder.entries()) {
        const lower = name.toLowerCase();
        if (!found.has(lower)) found.set(lower, handle);
      }
      return found;
    })();
    names.delete(key);
    names.set(key, { at: now(), read });
    while (names.size > FOLDER_NAMES_KEPT) names.delete(names.keys().next().value);
    return read;
  }

  // What `name` is in `folder`, itself at `path`: a handle, or undefined.
  async function childOf(folder, path, name) {
    for (const get of ['getFileHandle', 'getDirectoryHandle']) {
      try {
        return await folder[get](name);
      } catch (e) {
        // A folder where a file was asked for, nothing of that name, or a
        // name this browser hands out no handle for (File System 2.3.2).
        const next = e && ['TypeMismatchError', 'NotFoundError', 'TypeError'].includes(e.name);
        if (!next) throw e;
        if (e.name !== 'TypeMismatchError') break;
      }
    }
    return (await namesIn(folder, path)).get(name.toLowerCase());
  }

  async function find({ ask, file, path }) {
    let at = root;
    for (let i = 0; i < path.length; i++) {
      const last = i === path.length - 1;
      let child;
      try {
        child = at.kind === 'directory' ? await childOf(at, path.slice(0, i), path[i]) : undefined;
      } catch (e) {
        throw failure(whyOf(e, 'no-folder'));
      }
      if (!child) throw failure(last && at.kind === 'directory' ? 'not-found' : 'no-folder');
      at = child;
    }
    const name = path.length ? at.name : '';
    if (at.kind === 'directory') {
      return () => {
        open.set(file, { folder: at, path });
        answer.found(ask, name, true, 0, 0);
      };
    }
    const found = await at.getFile();
    return () => {
      open.set(file, { file: found });
      counts.files += 1;
      answer.found(ask, name, false, found.size, found.lastModified);
    };
  }

  async function list({ ask, file }) {
    const held = open.get(file);
    if (!held || !held.folder) throw failure('no-folder');
    const handles = [];
    for await (const [, handle] of held.folder.entries()) handles.push(handle);
    const rows = new Array(handles.length);
    let next = 0;
    // Each takes the next file until there are none.
    const worker = async () => {
      while (next < handles.length && !stopped) {
        const i = next;
        next += 1;
        const handle = handles[i];
        if (handle.kind === 'directory') {
          rows[i] = [handle.name, 1, 0, 0];
          continue;
        }
        try {
          const f = await handle.getFile();
          rows[i] = [handle.name, 0, f.size, f.lastModified];
        } catch (_) { /* gone since, or not to be read: left out */ }
      }
    };
    await Promise.all(Array.from({ length: Math.min(FOLDER_FILES_AT_ONCE, handles.length) }, worker));
    const whole = rows.filter(Boolean);
    return () => {
      counts.folders += 1;
      answer.listed(ask, whole.map((r) => r[0]), Uint8Array.from(whole, (r) => r[1]),
        Float64Array.from(whole, (r) => r[2]), Float64Array.from(whole, (r) => r[3]));
    };
  }

  async function read({ ask, file, offset, length }) {
    const held = open.get(file);
    if (!held || !held.file) throw failure('changed');
    let bytes;
    try {
      bytes = new Uint8Array(await held.file.slice(offset, offset + length).arrayBuffer());
    } catch (e) {
      // NotReadableError: no longer the file that was opened (File API 4).
      throw failure(e && e.name === 'NotAllowedError' ? whyOf(e, 'denied') : 'changed');
    }
    if (bytes.length !== length) throw failure('changed');
    return () => {
      counts.bytes += length;
      answer.read(ask, bytes);
    };
  }

  const questions = { find, list, read };
  return {
    ask(event) {
      if (stopped) return Promise.resolve();
      if (event.kind === 'closed') {
        open.delete(event.file);
        return Promise.resolve();
      }
      const question = questions[event.kind];
      if (!question) return Promise.resolve();
      return question(event).then((say) => { if (!stopped) say(); }, (e) => {
        if (!stopped) answer.failed(event.ask, whyOf(e, 'not-found'));
      });
    },
    stop() {
      stopped = true;
      open.clear();
      names.clear();
    },
    stats: () => ({ ...counts }),
  };
}
