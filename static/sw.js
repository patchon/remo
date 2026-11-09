// The service worker a streamed Save goes through
// (docs/design/2026-10-24-large-files-stream-to-disk.md, 2). A remote copy
// of files too large to hold in the tab is saved by a hidden iframe whose
// src is `__stream/<id>` under this worker's scope: the worker answers that
// navigation with a download (Content-Disposition: attachment) over a
// ReadableStream, each chunk of which the page hands over a MessageChannel
// as it fetches it from the session. Every other request goes to the
// network as if the worker were not here: where the browser takes static
// routes it goes there without starting the worker, and elsewhere the
// fetch listener calls no respondWith for it. The worker never serves the
// page, its modules, the wasm or the WebSocket.
//
// It keeps nothing and logs nothing (Clipboard privacy, CLAUDE.md): an id
// is held from the page's message to the fetch that takes it, or until the
// wait for the other ends, and a file's name and bytes pass through to the
// download. A classic script, run once per worker start.
'use strict';

/// The path under the scope a streamed Save's iframe navigates to, its id
/// after it.
const STREAM_PATH = '__stream/';

/// How long a posted stream waits for its fetch, and a fetch for its
/// stream's message: the page posts and then adds the iframe, but the two
/// reach the worker as separate tasks (a message event and a fetch event),
/// either of which may be the one that starts it.
const STREAM_WAIT_MS = 10_000;

/// Streams the page posted that no fetch has taken yet, by id: `{ name,
/// size, port, timer }`.
const posted = new Map();
/// Fetches waiting for their stream's message, by id: `{ take, timer }`.
const awaited = new Map();

/// Where the browser sends a request in scope without asking this worker
/// (Service Workers, the static routing API: InstallEvent.addRoutes, the
/// first rule whose condition matches deciding): a streamed Save's
/// `__stream/` to the fetch event, every other request to the network, so
/// a page load never waits for a worker start only to be let go (R1-54 in
/// docs/audit/2026-11-06-release-review/). The fetch listener still checks
/// the id exactly.
function routes(scope) {
  return [
    { condition: { urlPattern: new URLPattern(STREAM_PATH + '*', scope) }, source: 'fetch-event' },
    { condition: { urlPattern: new URLPattern({}) }, source: 'network' },
  ];
}

// Take over at once, as a new version does too: a Save under way in a page
// is served by the worker that answered its fetch, whatever comes after.
// The routes are added where the browser has them; a browser without them,
// or one that refuses a rule, still installs, every fetch in scope then
// starting the worker as before.
self.addEventListener('install', (event) => {
  self.skipWaiting();
  if (typeof event.addRoutes !== 'function' || typeof URLPattern !== 'function') return;
  try {
    event.waitUntil(Promise.resolve(event.addRoutes(routes(self.registration.scope))).catch(() => {}));
  } catch {
    // A rule refused as it was read: no routes, as in a browser without them.
  }
});
self.addEventListener('activate', (event) => { event.waitUntil(self.clients.claim()); });

/// The id of a request for a streamed Save, or null for every other
/// request: exactly the scope, `__stream/` and an id of letters, digits and
/// hyphens, with no query, fragment or further path.
function streamId(url, scope) {
  const prefix = scope + STREAM_PATH;
  if (typeof url !== 'string' || !url.startsWith(prefix)) return null;
  const id = url.slice(prefix.length);
  return /^[0-9A-Za-z-]{1,64}$/.test(id) ? id : null;
}

/// `name` as RFC 8187's ext-value in UTF-8, for Content-Disposition's
/// filename* (RFC 6266, 4.3): every byte that is not an attr-char (RFC 8187,
/// 3.2.1) percent-encoded, so no quote, semicolon or space in a name can end
/// the field.
function extValue(name) {
  let out = '';
  for (const byte of new TextEncoder().encode(name)) {
    const c = String.fromCharCode(byte);
    out += /[A-Za-z0-9!#$&+\-.^_`|~]/.test(c) ? c : '%' + byte.toString(16).toUpperCase().padStart(2, '0');
  }
  return out;
}

/// Streams a fetch took and is serving, by id, until each ends, errors or
/// is cancelled: what a keepalive's answer counts as held.
const serving = new Set();

// The page's message naming a stream: its id, the file's name, its size
// (null where not known) and the port its chunks come over. A keepalive's
// dispatch is what keeps a worker running (Service Workers, "Service
// Worker Lifetime"); one that names a stream and brings a port is answered
// on it with whether this worker holds that stream, posted or being served
// (the design, "A worker that is gone"): a worker the browser stopped
// starts again for the next message with nothing of what it held, and the
// page reads that as the download's end. Any other message does nothing.
self.addEventListener('message', (event) => {
  const m = event.data;
  const port = event.ports && event.ports[0];
  if (!m || typeof m !== 'object') return;
  if (m.kind === 'keepalive') {
    if (port && typeof m.id === 'string') {
      port.postMessage({ kind: 'alive', known: posted.has(m.id) || serving.has(m.id) });
      port.close();
    }
    return;
  }
  if (m.kind !== 'stream' || typeof m.id !== 'string' || !port) return;
  const stream = {
    id: m.id,
    name: typeof m.name === 'string' && m.name !== '' ? m.name : 'file',
    size: Number.isSafeInteger(m.size) && m.size >= 0 ? m.size : null,
    port,
  };
  const waiter = awaited.get(m.id);
  if (waiter) {
    awaited.delete(m.id);
    clearTimeout(waiter.timer);
    waiter.take(stream);
    return;
  }
  // An id posted twice: the first stands.
  if (posted.has(m.id)) { port.close(); return; }
  stream.timer = setTimeout(() => {
    if (posted.get(m.id) !== stream) return;
    posted.delete(m.id);
    port.close();
  }, STREAM_WAIT_MS);
  posted.set(m.id, stream);
});

self.addEventListener('fetch', (event) => {
  const id = streamId(event.request.url, self.registration.scope);
  if (id === null) return;
  event.respondWith(take(id).then((stream) => (stream ? download(stream) : new Response(null, { status: 404 }))));
});

/// The stream posted for `id`, taken so no second fetch has it, or null
/// once the wait for its message ends.
function take(id) {
  const stream = posted.get(id);
  if (stream) {
    posted.delete(id);
    clearTimeout(stream.timer);
    return Promise.resolve(stream);
  }
  if (awaited.has(id)) return Promise.resolve(null);
  return new Promise((resolve) => {
    const timer = setTimeout(() => { awaited.delete(id); resolve(null); }, STREAM_WAIT_MS);
    awaited.set(id, { take: resolve, timer });
  });
}

/// The download of `stream`: a Response over a ReadableStream whose pull
/// asks the page for the next chunk (`pull`) and waits for it (`chunk`,
/// its ArrayBuffer transferred), until the page says `end`, or `error` for
/// a Save stopped, which the browser shows as a failed download. A download
/// the browser cancels tells the page (`cancel`). The page is told the
/// fetch came (`started`), so it knows the worker took it. The stream is
/// held in `serving` from here to its end, for the keepalives' answers.
function download({ id, name, size, port }) {
  let pulled = null;
  let done = false;
  serving.add(id);
  const settle = () => {
    const resolve = pulled;
    pulled = null;
    if (resolve) resolve();
  };
  const over = () => {
    done = true;
    serving.delete(id);
    port.close();
    settle();
  };
  const body = new ReadableStream({
    start(controller) {
      port.onmessage = (event) => {
        const m = event.data;
        if (done || !m || typeof m !== 'object') return;
        if (m.kind === 'chunk' && m.bytes instanceof ArrayBuffer) {
          controller.enqueue(new Uint8Array(m.bytes));
          settle();
        } else if (m.kind === 'end') {
          controller.close();
          over();
        } else if (m.kind === 'error') {
          controller.error(new Error('the Save was stopped'));
          over();
        }
      };
      port.postMessage({ kind: 'started' });
    },
    pull() {
      if (done) return undefined;
      return new Promise((resolve) => {
        pulled = resolve;
        port.postMessage({ kind: 'pull' });
      });
    },
    cancel() {
      if (done) return;
      port.postMessage({ kind: 'cancel' });
      over();
    },
  });
  const headers = {
    'Content-Type': 'application/octet-stream',
    'Content-Disposition': `attachment; filename*=UTF-8''${extValue(name)}`,
  };
  if (size !== null) headers['Content-Length'] = String(size);
  return new Response(body, { headers });
}
