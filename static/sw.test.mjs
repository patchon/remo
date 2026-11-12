// Unit tests for sw.js, the service worker a streamed Save goes through
// (docs/design/2026-10-24-large-files-stream-to-disk.md, 2). Any ES module
// runtime with console.log, Response, ReadableStream and MessageChannel
// will do:
//   node static/sw.test.mjs
//   deno run --allow-read=static static/sw.test.mjs
// `make test_js` runs every static/*.test.mjs in whichever runtime is
// installed. sw.js is a classic worker script: it is read here as text and
// run against a fake of the worker's global scope (`self`), its timers the
// test's, so what is tested is the file the proxy serves. Where the runtime
// cannot read the file or lacks the Fetch and Streams objects the worker
// answers with, the tests are reported as skipped and the run fails,
// unless REMO_JS_ALLOW_SKIP=1 says a skip is acceptable (BR-30).

const failures = [];
const pending = [];
// Each test settles before the next starts: they share no state, but a
// failure then reads as the one that failed.
function test(name, fn) {
  pending.push(name);
  pending.push(fn);
}
function eq(actual, expected, what) {
  const a = JSON.stringify(actual), b = JSON.stringify(expected);
  if (a !== b) throw new Error((what ? what + ': ' : '') + 'got ' + a + ', expected ' + b);
}

/// The text of `name` beside this file, or `{ reason }` where it cannot be
/// read, in node or deno, the runtimes `make test_js` runs.
async function sibling(name) {
  if (typeof Deno !== 'undefined') {
    const url = new URL(name, import.meta.url);
    if (Deno.permissions.querySync({ name: 'read', path: url }).state !== 'granted') {
      return { reason: 'deno run needs --allow-read to read ' + name };
    }
    return { text: Deno.readTextFileSync(url) };
  }
  if (typeof process !== 'undefined' && process.versions && process.versions.node) {
    const { readFileSync } = await import('node:fs');
    try {
      return { text: readFileSync(new URL(name, import.meta.url), 'utf8') };
    } catch (e) {
      return { text: null, missing: e.message };
    }
  }
  return { reason: 'could not read ' + name + ': this runtime is neither node nor deno' };
}

/// Whether the environment variable `name` is `1`, as input.test.mjs reads it.
async function envFlag(name) {
  if (typeof Deno !== 'undefined') {
    if (Deno.permissions.querySync({ name: 'env', variable: name }).state !== 'granted') return false;
    return Deno.env.get(name) === '1';
  }
  if (typeof process !== 'undefined' && process.env) return process.env[name] === '1';
  return false;
}

const SCOPE = 'https://testhost.example/rdp/';

/// sw.js run against a fake ServiceWorkerGlobalScope: `self` with its
/// registration's `scope`, `skipWaiting` and `clients.claim` recorded on
/// `log`, and timers the test runs (`elapse(ms)`). Answers the worker,
/// whose `dispatch(type, event)` runs its listeners.
function worker(text, scope = SCOPE) {
  const listeners = {};
  const log = [];
  const timers = [];
  let now = 0;
  const self = {
    registration: { scope },
    addEventListener: (type, fn) => { (listeners[type] = listeners[type] || []).push(fn); },
    skipWaiting: () => { log.push('skipWaiting'); return Promise.resolve(); },
    clients: { claim: () => { log.push('claim'); return Promise.resolve(); } },
  };
  const setTimer = (fn, ms) => { timers.push({ fn, due: now + ms }); return timers.length; };
  const clearTimer = (id) => { if (timers[id - 1]) timers[id - 1].cleared = true; };
  // The worker's own console, which it must never call (Clipboard privacy).
  const console = new Proxy({}, { get: (t, k) => () => { log.push('console.' + String(k)); } });
  // eslint-disable-next-line no-new-func
  new Function('self', 'setTimeout', 'clearTimeout', 'console', text)(self, setTimer, clearTimer, console);
  return {
    self, log, listeners,
    dispatch(type, event) { for (const fn of listeners[type] || []) fn(event); return event; },
    elapse(ms) {
      now += ms;
      for (const t of timers) if (!t.cleared && !t.done && t.due <= now) { t.done = true; t.fn(); }
    },
  };
}

/// A fetch event for `url`, recording what the worker answers it with.
function fetchEvent(url) {
  return { request: { url }, answered: null, respondWith(p) { this.answered = Promise.resolve(p); } };
}

/// The page's side of a stream's MessageChannel: every message the worker
/// posts, and a promise of the next.
function pagePort(port) {
  const got = [];
  let wake = null;
  port.onmessage = (e) => { got.push(e.data); if (wake) { const w = wake; wake = null; w(); } };
  return {
    port, got,
    next: () => new Promise((resolve) => {
      const take = () => resolve(got.shift());
      if (got.length) take(); else wake = take;
    }),
  };
}

/// The page's message that names a stream, as the worker's message event
/// carries it, its port the channel's second.
function streamMessage(id, name, size, channel) {
  return { data: { kind: 'stream', id, name, size }, ports: [channel.port2] };
}

/// A MessageChannel, closed once every test has run: an open port keeps
/// node's event loop, and so the run, alive.
const opened = [];
function openChannel() {
  const made = new MessageChannel();
  opened.push(made);
  return made;
}

const ID = '3f2a9c4e-1b7d-4e8a-9f60-2c5b8d1e7a43';
const bytes = (...values) => new Uint8Array(values).buffer;

function tests(text) {
  test('install takes over at once and activate claims the pages in scope', async () => {
    const w = worker(text);
    w.dispatch('install', {});
    let waited = null;
    w.dispatch('activate', { waitUntil: (p) => { waited = p; } });
    await waited;
    eq(w.log, ['skipWaiting', 'claim']);
  });

  // Service Workers, the static routing API (InstallEvent.addRoutes): the
  // first rule whose condition matches a request decides where it goes, so
  // a page load in scope never waits for this worker to start
  // (R1-54 in docs/audit/2026-11-06-release-review/).
  test('install routes __stream/ to the worker and every other request to the network, where the browser takes routes', async () => {
    const w = worker(text);
    const added = [];
    let waited = null;
    w.dispatch('install', { addRoutes: (rules) => { added.push(rules); return Promise.resolve(); }, waitUntil: (p) => { waited = p; } });
    if (typeof URLPattern !== 'function') {
      eq(added, [], 'a runtime without URLPattern: no routes, every fetch reaching the listener');
      return;
    }
    await waited;
    eq(added.length, 1, 'one call, in install');
    const [rules] = added;
    eq(rules.map((r) => r.source), ['fetch-event', 'network'], 'in order');
    eq(rules.map((r) => Object.keys(r.condition)), [['urlPattern'], ['urlPattern']], 'URL patterns alone');
    const routed = (url) => rules.find((r) => r.condition.urlPattern.test(url)).source;
    eq(routed(SCOPE + '__stream/' + ID), 'fetch-event', 'a streamed Save');
    for (const url of [SCOPE, SCOPE + 'index.html', SCOPE + 'input.mjs', SCOPE + 'store.mjs', SCOPE + 'video-worker.mjs',
      SCOPE + 'sw.js', SCOPE + 'version.json', SCOPE + 'proxy.json', SCOPE + 'favicon.ico', SCOPE + 'robot-at-laptop.webp', SCOPE + 'robot-flying.webp', SCOPE + 'robot-reconnecting.webp', SCOPE + 'robot-saved.webp', SCOPE + 'robot-error.webp', SCOPE + 'robot-peeking.webp', SCOPE + 'pkg/rdp_wasm.js',
      SCOPE + 'pkg/rdp_wasm_bg.wasm', SCOPE + '__streams/' + ID, SCOPE + 'x/__stream/' + ID,
      'https://testhost.example/__stream/' + ID, 'https://other.example/rdp/__stream/' + ID]) {
      eq(routed(url), 'network', url);
    }
    eq(w.log, ['skipWaiting'], 'and it takes over as before');
  });

  test('a browser that refuses the routes, or has none, still installs and takes over', async () => {
    for (const addRoutes of [
      () => Promise.reject(new TypeError('a rule this browser does not take')),
      () => { throw new TypeError('a rule this browser does not take'); },
      undefined,
    ]) {
      const w = worker(text);
      let waited = Promise.resolve();
      w.dispatch('install', { addRoutes, waitUntil: (p) => { waited = p; } });
      await waited;
      eq(w.log, ['skipWaiting'], String(addRoutes));
    }
  });

  test('every request but __stream/<id> under its scope goes to the network: no respondWith', async () => {
    const w = worker(text);
    // A stream posted, so an id it knows cannot make any of these its own.
    w.dispatch('message', streamMessage(ID, 'a.txt', 1, openChannel()));
    for (const url of [SCOPE, SCOPE + 'index.html', SCOPE + 'input.mjs', SCOPE + 'store.mjs', SCOPE + 'sw.js',
      SCOPE + 'pkg/rdp_wasm.js', SCOPE + 'pkg/rdp_wasm_bg.wasm', SCOPE + 'ws?target=testhost&policy=1',
      SCOPE + '__stream/', SCOPE + '__stream', SCOPE + '__streams/' + ID, SCOPE + '__stream/' + ID + '/x',
      SCOPE + '__stream/' + ID + '?x=1', SCOPE + '__stream/' + ID + '#x', SCOPE + 'x/__stream/' + ID,
      'https://testhost.example/__stream/' + ID, 'https://other.example/rdp/__stream/' + ID, SCOPE + '__stream/a%2Fb']) {
      eq(w.dispatch('fetch', fetchEvent(url)).answered, null, url);
    }
    eq(w.log, [], 'and nothing said');
  });

  test('a posted stream is answered as a download of what the page hands over, a chunk a pull', async () => {
    const w = worker(text);
    const channel = openChannel();
    const page = pagePort(channel.port1);
    w.dispatch('message', streamMessage(ID, 'report åäö "1";%.iso', 6, channel));
    const event = w.dispatch('fetch', fetchEvent(SCOPE + '__stream/' + ID));
    const response = await event.answered;
    eq(await page.next(), { kind: 'started' }, 'the page told the fetch came');
    // RFC 6266 4.3 with RFC 8187's ext-value: every byte but attr-char
    // percent-encoded, so no quote, semicolon or space can end the field.
    eq([response.status, response.headers.get('content-type'), response.headers.get('content-disposition'), response.headers.get('content-length')],
       [200, 'application/octet-stream', "attachment; filename*=UTF-8''report%20%C3%A5%C3%A4%C3%B6%20%221%22%3B%25.iso", '6']);
    const reader = response.body.getReader();
    const read = reader.read();
    eq(await page.next(), { kind: 'pull' }, 'a read asks the page for the next chunk');
    page.port.postMessage({ kind: 'keepalive' });
    page.port.postMessage({ kind: 'chunk', bytes: bytes(1, 2, 3, 4) });
    eq(Array.from((await read).value), [1, 2, 3, 4]);
    const second = reader.read();
    eq(await page.next(), { kind: 'pull' });
    page.port.postMessage({ kind: 'chunk', bytes: bytes(5, 6) });
    eq(Array.from((await second).value), [5, 6]);
    const end = reader.read();
    eq(await page.next(), { kind: 'pull' });
    page.port.postMessage({ kind: 'end' });
    eq((await end).done, true, 'the end closes it');
    eq(w.log, [], 'nothing said');
  });

  test('the stream errors when the page says so, which the browser shows as a failed download', async () => {
    const w = worker(text);
    const channel = openChannel();
    const page = pagePort(channel.port1);
    w.dispatch('message', streamMessage(ID, 'a.bin', null, channel));
    const response = await w.dispatch('fetch', fetchEvent(SCOPE + '__stream/' + ID)).answered;
    eq(response.headers.get('content-length'), null, 'no length where none was given');
    eq(await page.next(), { kind: 'started' });
    const reader = response.body.getReader();
    const read = reader.read();
    eq(await page.next(), { kind: 'pull' });
    page.port.postMessage({ kind: 'error' });
    let failed = false;
    try { await read; } catch (_) { failed = true; }
    eq(failed, true, 'the read fails');
  });

  test('a download the browser cancels tells the page, which stops', async () => {
    const w = worker(text);
    const channel = openChannel();
    const page = pagePort(channel.port1);
    w.dispatch('message', streamMessage(ID, 'a.bin', 10, channel));
    const response = await w.dispatch('fetch', fetchEvent(SCOPE + '__stream/' + ID)).answered;
    eq(await page.next(), { kind: 'started' });
    const reader = response.body.getReader();
    reader.read().catch(() => {});
    eq(await page.next(), { kind: 'pull' });
    await reader.cancel();
    eq(await page.next(), { kind: 'cancel' });
  });

  test('a fetch that comes before its message waits for it, and one whose message never comes is a 404', async () => {
    // The page posts the message and then adds the iframe, but the two are
    // separate tasks to the worker, which may be started by either.
    const w = worker(text);
    const early = w.dispatch('fetch', fetchEvent(SCOPE + '__stream/' + ID));
    const channel = openChannel();
    const page = pagePort(channel.port1);
    w.elapse(9_000);
    w.dispatch('message', streamMessage(ID, 'a.bin', 1, channel));
    eq((await early.answered).status, 200, 'its message came within the wait');
    eq(await page.next(), { kind: 'started' });
    const never = w.dispatch('fetch', fetchEvent(SCOPE + '__stream/0000'));
    w.elapse(10_000);
    const response = await never.answered;
    eq([response.status, response.body], [404, null], 'past the wait: nothing to download');
  });

  test('an id is answered once and held only until a fetch takes it or the wait ends', async () => {
    const w = worker(text);
    const channel = openChannel();
    const page = pagePort(channel.port1);
    w.dispatch('message', streamMessage(ID, 'a.bin', 1, channel));
    eq((await w.dispatch('fetch', fetchEvent(SCOPE + '__stream/' + ID)).answered).status, 200);
    eq(await page.next(), { kind: 'started' });
    const again = w.dispatch('fetch', fetchEvent(SCOPE + '__stream/' + ID));
    w.elapse(10_000);
    eq((await again.answered).status, 404, 'taken: a second fetch of it gets nothing');
    // Posted and never fetched: let go once the wait ends, its port closed.
    const lost = openChannel();
    const other = pagePort(lost.port1);
    w.dispatch('message', streamMessage('1111', 'b.bin', 1, lost));
    w.elapse(10_000);
    const late = w.dispatch('fetch', fetchEvent(SCOPE + '__stream/1111'));
    w.elapse(10_000);
    eq([(await late.answered).status, other.got], [404, []], 'let go, nothing sent on its port');
  });

  test('a message that names no stream does nothing: a keepalive, a claim, a stray, one without its port', async () => {
    // A claim is not honoured: after a hard reload a claimed page's iframe
    // still went to the network in Firefox 158 (2026-10-24), so such a page
    // keeps the too-large line rather than a Save that fails.
    const w = worker(text);
    for (const data of [{ kind: 'keepalive' }, { kind: 'keepalive', id: ID }, { kind: 'claim' }, null, 'ping', { kind: 'stream', id: ID, name: 'a', size: 1 }, { kind: 'stream', id: 7 }]) {
      w.dispatch('message', { data, ports: [], waitUntil: () => { w.log.push('waitUntil'); } });
    }
    const event = w.dispatch('fetch', fetchEvent(SCOPE + '__stream/' + ID));
    w.elapse(10_000);
    eq([(await event.answered).status, w.log], [404, []]);
  });

  test('a keepalive naming a stream is answered on its port with whether this worker holds it: posted or served, not after its end, never by a worker started again', async () => {
    // docs/design/2026-10-24-large-files-stream-to-disk.md, "A worker that
    // is gone": the page reads a worker that does not know its stream as
    // the one that served the download gone, since a stopped worker
    // starts again for the next message with nothing of what it held.
    const ask = (of, id) => {
      const c = openChannel();
      const p = pagePort(c.port1);
      of.dispatch('message', { data: { kind: 'keepalive', id }, ports: [c.port2] });
      return Promise.race([p.next(), new Promise((resolve) => setTimeout(() => resolve('no answer'), 500))]);
    };
    const w = worker(text);
    eq(await ask(w, ID), { kind: 'alive', known: false }, 'never named: a worker started again holds nothing');
    const channel = openChannel();
    const page = pagePort(channel.port1);
    w.dispatch('message', streamMessage(ID, 'a.bin', 4, channel));
    eq(await ask(w, ID), { kind: 'alive', known: true }, 'posted');
    const response = await w.dispatch('fetch', fetchEvent(SCOPE + '__stream/' + ID)).answered;
    eq(await page.next(), { kind: 'started' });
    eq(await ask(w, ID), { kind: 'alive', known: true }, 'being served');
    const reader = response.body.getReader();
    const read = reader.read();
    eq(await page.next(), { kind: 'pull' });
    page.port.postMessage({ kind: 'chunk', bytes: bytes(1, 2, 3, 4) });
    await read;
    const end = reader.read();
    eq(await page.next(), { kind: 'pull' });
    page.port.postMessage({ kind: 'end' });
    eq((await end).done, true);
    eq(await ask(w, ID), { kind: 'alive', known: false }, 'ended: held no longer');
    // Errored by the page, or cancelled by the browser: held no longer.
    const errored = openChannel();
    const erroredPage = pagePort(errored.port1);
    w.dispatch('message', streamMessage(ID + '-error', 'b.bin', 1, errored));
    const failing = (await w.dispatch('fetch', fetchEvent(SCOPE + '__stream/' + ID + '-error')).answered).body.getReader();
    eq(await erroredPage.next(), { kind: 'started' });
    const failed = failing.read().catch(() => {});
    eq(await erroredPage.next(), { kind: 'pull' });
    erroredPage.port.postMessage({ kind: 'error' });
    await failed;
    eq(await ask(w, ID + '-error'), { kind: 'alive', known: false }, 'errored');
    const cancelled = openChannel();
    const cancelledPage = pagePort(cancelled.port1);
    w.dispatch('message', streamMessage(ID + '-cancel', 'c.bin', 1, cancelled));
    const dropping = (await w.dispatch('fetch', fetchEvent(SCOPE + '__stream/' + ID + '-cancel')).answered).body.getReader();
    eq(await cancelledPage.next(), { kind: 'started' });
    eq(await cancelledPage.next(), { kind: 'pull' }, 'the stream asks for its first chunk as it starts');
    await dropping.cancel();
    eq(await cancelledPage.next(), { kind: 'cancel' });
    eq(await ask(w, ID + '-cancel'), { kind: 'alive', known: false }, 'cancelled');
    // Named and posted, then let go once the wait for its fetch ends.
    const late = openChannel();
    pagePort(late.port1);
    w.dispatch('message', streamMessage(ID + '-late', 'd.bin', 1, late));
    eq(await ask(w, ID + '-late'), { kind: 'alive', known: true }, 'posted, waiting for its fetch');
    w.elapse(10_000);
    eq(await ask(w, ID + '-late'), { kind: 'alive', known: false }, 'let go');
    eq(w.log, [], 'nothing said');
  });

  test('sw.js keeps nothing and says nothing: no storage, no cache, no console, no fetch of its own', () => {
    // Clipboard privacy (CLAUDE.md): a file's name and bytes pass through
    // the worker to the download, and nothing of them stays or is logged.
    const code = text.replace(/\/\*[\s\S]*?\*\//g, '').split('\n').map((l) => l.replace(/\/\/.*$/, '')).join('\n');
    for (const name of ['console', 'caches', 'indexedDB', 'localStorage', 'sessionStorage', 'importScripts', 'clients.matchAll', 'cookieStore']) {
      eq(code.includes(name), false, name);
    }
    eq(/(?<![\w$.'"])fetch\s*\(/.test(code), false, 'no fetch of its own');
  });
}

const sw = await sibling('sw.js');
const missing = ['Response', 'ReadableStream', 'MessageChannel'].filter((name) => typeof globalThis[name] !== 'function');
const reason = sw.reason || (missing.length ? 'this runtime has no ' + missing.join(', ') : '');
if (reason) {
  console.log('skip - sw.js # ' + reason);
  if (!(await envFlag('REMO_JS_ALLOW_SKIP'))) failures.push('sw.js (' + reason + ')');
} else if (sw.text === null) {
  failures.push('sw.js');
  console.log('not ok - sw.js\n  ' + sw.missing);
} else {
  tests(sw.text);
  for (let i = 0; i < pending.length; i += 2) {
    const [name, fn] = [pending[i], pending[i + 1]];
    try {
      await fn();
      console.log('ok - ' + name);
    } catch (e) {
      failures.push(name);
      console.log('not ok - ' + name + '\n  ' + (e && e.message ? e.message : e));
    }
  }
}
for (const { port1, port2 } of opened) { port1.close(); port2.close(); }
if (failures.length) throw new Error(failures.length + ' sw.js test(s) failed: ' + failures.join(', '));
console.log('all sw.js tests passed');
