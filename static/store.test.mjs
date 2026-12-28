// Unit tests for store.mjs. Any ES module runtime with console.log will do:
//   node static/store.test.mjs
//   deno run static/store.test.mjs
// `make test_js` runs every static/*.test.mjs in whichever runtime is
// installed. A failing test throws at the end, so the runtime exits non-zero
// and `make check` fails.
import { scopeChip, connectionColour,
  PREFS_KEY, PREFS_VERSION, THEMES,
  defaultPrefs, parsePrefs, serialisePrefs, normaliseTheme, loadPrefs, savePrefs,
  DISPLAY_CHOICES, DEFAULT_DISPLAY, FIT_TO_WINDOW, displaySize, normaliseDisplay,
  displayChoiceFor, sizeLocked, followsWindow, settleResize,
  // Imported under another name: TWO_MONITORS below is a layout fixture.
  TWO_MONITORS as SPLIT, displayLayout,
  CONNECTIONS_KEY, CONNECTIONS_VERSION, DEFAULT_PORT,
  defaultConnections, parseConnections, serialiseConnections, normaliseConnection,
  loadConnections, saveConnections, nextConnectionId, upsertConnection,
  removeConnection, findConnection,
  formatDuration,
} from './store.mjs';
// The namespace import lets a test for a helper that does not exist yet
// reference it and fail on its own, rather than failing the whole module at
// import, as input.test.mjs does.
import * as store from './store.mjs';
import { ALL_SCREENS_PREFIX, CLIPBOARD_MARKER_TITLE } from './input.mjs';
// As `store` is, for a name the test reads before it exists.
import * as input from './input.mjs';

const failures = [];
function test(name, fn) {
  try {
    fn();
    console.log('ok - ' + name);
  } catch (e) {
    failures.push(name);
    console.log('not ok - ' + name + '\n  ' + e.message);
  }
}
function eq(actual, expected, what) {
  const a = JSON.stringify(actual), b = JSON.stringify(expected);
  if (a !== b) throw new Error((what ? what + ': ' : '') + 'got ' + a + ', expected ' + b);
}

// ── Theme values ───────────────────────────────────────────────────────────

test('THEMES is the closed set of themes, Moss first and the default (docs/design/2026-10-26-island.md, Look)', () => {
  eq(THEMES, ['moss', 'adwaita', 'silver', 'steel', 'graphite', 'plum']);
  eq(store.THEME_OPTIONS, [
    { value: 'moss', label: 'Moss' }, { value: 'adwaita', label: 'Adwaita' }, { value: 'silver', label: 'Silver' },
    { value: 'steel', label: 'Steel' }, { value: 'graphite', label: 'Graphite' }, { value: 'plum', label: 'Plum' },
  ], 'each with its words');
});

test('normaliseTheme keeps a known theme and falls back to Moss', () => {
  for (const t of THEMES) eq(normaliseTheme(t), t);
  // Anything the page did not write -- an older build's light or dark, a
  // hand-edited value, a type that is not a string -- is the default.
  for (const junk of ['', 'MOSS', 'auto', 'dark', 'solarized', null, undefined, 7, {}, []]) {
    eq(normaliseTheme(junk), 'moss', String(junk));
  }
});

test('LIGHT_DARK is System, Light and Dark, and normaliseLightDark falls back to the system', () => {
  eq(store.LIGHT_DARK, ['auto', 'light', 'dark']);
  for (const v of store.LIGHT_DARK) eq(store.normaliseLightDark(v), v);
  for (const junk of ['', 'DARK', 'moss', null, undefined, 7, {}, []]) eq(store.normaliseLightDark(junk), 'auto', String(junk));
});

test("a stored theme of auto, light or dark is an older build's Light or dark, and the theme Moss", () => {
  // Until 2026-10-26 `theme` held System, Light or Dark. Read without the
  // move, a browser that chose Dark would come back on the system's choice.
  for (const old of ['auto', 'light', 'dark']) {
    const p = parsePrefs(JSON.stringify({ v: PREFS_VERSION, theme: old }));
    eq([p.theme, p.lightDark], ['moss', old], old);
  }
  // A lightDark of its own wins over an old theme beside it.
  const both = parsePrefs(JSON.stringify({ v: PREFS_VERSION, theme: 'dark', lightDark: 'light' }));
  eq([both.theme, both.lightDark], ['moss', 'light'], 'both');
  const named = parsePrefs(JSON.stringify({ v: PREFS_VERSION, theme: 'plum', lightDark: 'dark' }));
  eq([named.theme, named.lightDark], ['plum', 'dark'], 'a theme and its Light or dark');
  // Written back, the theme is a theme's name and lightDark goes only when
  // it is not the system's, so an older build reads a theme it does not
  // know, which it takes as following the system.
  eq(JSON.parse(serialisePrefs(parsePrefs(JSON.stringify({ v: PREFS_VERSION, theme: 'dark' })))),
     { v: PREFS_VERSION, theme: 'moss', lightDark: 'dark', swapAltMeta: false, lastUsed: null }, 'moved and written');
  eq('lightDark' in JSON.parse(serialisePrefs(defaultPrefs())), false, 'the system: not written');
});

// ── This browser's settings ────────────────────────────────────────────────

/// The file transfer settings' defaults
/// (docs/design/2026-10-24-file-transfer-settings.md, 6).
const FILE_PREFS = Object.freeze({ filesClearAfter: true, filesBundle: true, filesArchive: 'zip' });

test('defaultPrefs follows the system and swaps nothing', () => {
  // Use all screens' tab is the platform's: a window on macOS, fullscreen
  // elsewhere, and elsewhere is what a left-out platform means.
  const bar = { barEdge: 'top', barAlong: 0.5, barTabAt: null, barTabSize: 'normal', barHints: 0, barMark: null, barHide: false, barWho: true, barOrder: null, barClipboard: 'files', askDisconnect: false, pinchSmaller: false, sharpShrink: false, debugNewest: true, debugWrap: true, debugClock: false, decoder: 'prefer-software', monitorTipAll: true, fixIsoKeys: true, soundVisual: 'glow', soundPresets: {}, topicSettings: 'display', topicSession: 'details' };
  eq(defaultPrefs(), { v: PREFS_VERSION, theme: 'moss', lightDark: 'auto', swapAltMeta: false, allScreensTab: 'fullscreen', lastUsed: null, ...bar });
  eq(defaultPrefs(true), { v: PREFS_VERSION, theme: 'moss', lightDark: 'auto', swapAltMeta: false, allScreensTab: 'window', lastUsed: null, ...bar });
  eq(defaultPrefs(false), defaultPrefs());
});

test('the visualizer and its presets are this browser\'s, each stored only when not the default (docs/design/2026-11-10-sound-and-pointer-numbers.md, 8)', () => {
  const read = (raw) => parsePrefs(JSON.stringify({ v: PREFS_VERSION, ...raw }));
  eq([read({}).soundVisual, read({ soundVisual: 'bars' }).soundVisual, read({ soundVisual: 'disco' }).soundVisual, read({ soundVisual: 'none' }).soundVisual, read({ soundVisual: 'wave' }).soundVisual],
     ['glow', 'bars', 'glow', 'none', 'glow'], 'Wave, gone, reads as Glow');
  eq(read({ soundPresets: { glow: 'fire', bars: 'nope', disco: 'x', wave: 'musializer' } }).soundPresets, { glow: 'fire' }, 'only a known preset of a known visualizer');
  for (const odd of ['fire', null, [], 7]) eq(read({ soundPresets: odd }).soundPresets, {}, JSON.stringify(odd));
  const written = (p) => JSON.parse(serialisePrefs({ ...defaultPrefs(), ...p }));
  eq(['soundVisual' in written({ soundVisual: 'glow' }), written({ soundVisual: 'bars' }).soundVisual], [false, 'bars']);
  eq(written({ soundPresets: { glow: 'musializer', bars: 'slim' } }).soundPresets, { bars: 'slim' }, 'a first preset is the default: not written');
  eq('soundPresets' in written({ soundPresets: { glow: 'musializer' } }), false);
});

test("Sound's ? says what the page shows and how to choose, in the page's words (docs/design/2026-11-10-sound-and-pointer-numbers.md, 11)", () => {
  const paras = store.soundHelp();
  eq(paras.length >= 3, true, 'a few paragraphs');
  for (const para of paras) eq([/[.]$/.test(para), para.includes(';'), (para.match(/\(/g) || []).length <= 1], [true, false, true], para);
  const all = paras.join(' ');
  for (const words of ['visualizer', 'low', 'high', 'volume', 'tabs', 'thumbnails', 'muted', 'play remote audio']) eq(all.toLowerCase().includes(words), true, words);
});

test("Sound's ? ends on a line in bold on what the visualizer is for, a little wry, then thanks to musializer", () => {
  // docs/design/2026-11-10-sound-page-volume-password-notices.md, 1.
  eq(store.soundHelpNote(), 'The visualizer has one job: to show that sound is flowing from the remote desktop to your browser. '
    + "It does nothing else. It's pretty neat, though, isn't it?");
  eq(store.soundHelpThanks(), { before: "Its look is inspired by Tsoding's ", link: { text: 'musializer', href: 'https://github.com/tsoding/musializer', rel: 'noreferrer' },
    after: '. Do check out the original.' });
  eq([...store.soundHelp(), store.soundHelpNote()].filter((p) => /picture/i.test(p)), [], 'the visualizer, never the picture');
});

test('the visualizer turned off says so, and how to turn it back on', () => {
  eq(store.VISUAL_OFF_LINE, { title: 'The visualizer is turned off', subtitle: 'Choose Glow, Bars or Mountains above to turn it back on' });
});

test('the session window\'s last topics are this browser\'s, and sessionTopicFor takes one only where it is offered', () => {
  const read = (raw) => parsePrefs(JSON.stringify({ v: PREFS_VERSION, ...raw }));
  eq([read({}).topicSettings, read({}).topicSession], ['display', 'details']);
  eq([read({ topicSettings: 'sound' }).topicSettings, read({ topicSettings: 'monitor' }).topicSettings, read({ topicSession: 'logs' }).topicSession, read({ topicSession: 'sound' }).topicSession],
     ['sound', 'display', 'logs', 'details'], 'a topic of its own view alone');
  const written = (p) => JSON.parse(serialisePrefs({ ...defaultPrefs(), ...p }));
  eq(['topicSettings' in written({ topicSettings: 'display' }), written({ topicSettings: 'clipboard' }).topicSettings, written({ topicSession: 'statistics' }).topicSession],
     [false, 'clipboard', 'statistics']);
  eq(store.SESSION_VIEWS, { session: ['details', 'statistics', 'monitor', 'logs'], settings: ['display', 'sound', 'clipboard', 'devices', 'keyboard', 'connection', 'appearance', 'about'] });
  // Devices is listed before connecting too, since a connection remembers
  // whether it shares the camera and the microphone, and that has to be
  // within reach without a session
  // (docs/design/2026-12-03-camera-microphone-and-usb.md, 11): for half a
  // day it was a session's alone, by a list that is gone.
  eq(store.SESSION_ONLY_TOPICS, undefined);
  eq([read({ topicSettings: 'devices' }).topicSettings, written({ topicSettings: 'devices' }).topicSettings, store.sessionTopicFor('settings', 'devices', true)],
     ['devices', 'devices', 'devices'], "remembered as a session's last settings topic, on a touch screen too");
  eq([store.sessionTopicFor('settings', 'sound', false), store.sessionTopicFor('session', 'monitor', false)], ['sound', 'monitor']);
  eq(store.sessionTopicFor('settings', 'keyboard', true), 'display', 'no Keyboard topic on a touch screen');
  eq([store.sessionTopicFor('settings', 'logs', false), store.sessionTopicFor('session', undefined, false)], ['display', 'details'], 'another view\'s, or none: the first');
});

test('prefs survive a round trip', () => {
  // On macOS 'fullscreen' is the value that is stored, so this proves one
  // stored value is kept.
  const prefs = { v: PREFS_VERSION, theme: 'plum', lightDark: 'dark', swapAltMeta: true, allScreensTab: 'fullscreen', lastUsed: 3,
    barEdge: 'bottom', barAlong: 0.25, barTabAt: 0, barTabSize: 'small', barHints: 2, barMark: 'line', barHide: true, barWho: true, barOrder: null, barClipboard: 'copies', askDisconnect: true, pinchSmaller: true, sharpShrink: true, debugNewest: false, debugWrap: false, debugClock: true, decoder: 'prefer-software', monitorTipAll: false, fixIsoKeys: false,
    soundVisual: 'mountains', soundPresets: { glow: 'neon', bars: 'led' }, topicSettings: 'sound', topicSession: 'monitor' };
  eq(parsePrefs(serialisePrefs(prefs, true), true), prefs);
});

test("Reconnect automatically and the file settings are a connection's now, and settingsLeftInPrefs reads what an older build stored", () => {
  // docs/design/2026-10-26-island.md, Settings: the four move from the
  // prefs into every saved entry, once (the page's load), and the prefs
  // never write them again.
  const MOVED = ['reconnect', 'filesClearAfter', 'filesBundle', 'filesArchive'];
  eq(MOVED.filter((k) => k in defaultPrefs()), [], 'no longer prefs');
  eq(MOVED.filter((k) => k in parsePrefs(JSON.stringify({ v: PREFS_VERSION, reconnect: false, filesArchive: 'tar' }))), [], 'nor read as prefs');
  eq(MOVED.filter((k) => k in JSON.parse(serialisePrefs({ ...defaultPrefs(), reconnect: false, filesArchive: 'tar' }))), [], 'nor written');
  eq(store.settingsLeftInPrefs(JSON.stringify({ v: PREFS_VERSION, theme: 'moss' })), null, 'none left');
  eq(store.settingsLeftInPrefs(JSON.stringify({ v: PREFS_VERSION, reconnect: false, filesArchive: 'tar' })),
     { reconnect: false, filesArchive: 'tar' }, 'what was stored, and only what was');
  // Each read as the prefs read it: only false is off, and a zip unless tar.
  eq(store.settingsLeftInPrefs(JSON.stringify({ v: PREFS_VERSION, reconnect: 'no', filesClearAfter: false, filesBundle: 0, filesArchive: 'rar' })),
     { reconnect: true, filesClearAfter: false, filesBundle: true, filesArchive: 'zip' }, 'repaired');
  for (const bad of [null, undefined, '', 'junk', '[]', '"x"', JSON.stringify({ v: PREFS_VERSION + 1, reconnect: false })]) {
    eq(store.settingsLeftInPrefs(bad), null, String(bad));
  }
});

test('parsePrefs falls back to the defaults for anything unreadable', () => {
  // localStorage.getItem returns null when the key was never written, and a
  // browser with storage blocked can hand back junk or throw before this.
  for (const bad of [null, undefined, '', 'not json', '[]', '"dark"', '42', '{']) {
    eq(parsePrefs(bad), defaultPrefs(), JSON.stringify(bad));
  }
});

test('parsePrefs discards a version it does not understand', () => {
  // The alternative is reading a future shape as if it were this one. The
  // list is small and cheap to rebuild; a wrong theme is not worth a crash.
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION + 1, theme: 'dark' })), defaultPrefs());
  eq(parsePrefs(JSON.stringify({ theme: 'dark' })), defaultPrefs());
});

test("the tab's own place is stored only once the tab has been moved, a share held to 0..1", () => {
  // docs/design/2026-10-29-hide-the-bar.md, "The tab, smaller, and a
  // handle": null, the default, is the middle of the bar's stretch.
  const at = (barTabAt) => parsePrefs(JSON.stringify({ v: PREFS_VERSION, barTabAt })).barTabAt;
  eq([at(undefined), at(null), at('corner'), at(Number.NaN)], [null, null, null, null], 'none, or not a number: the middle');
  eq([at(0), at(0.44), at(1), at(-2), at(7)], [0, 0.44, 1, 0, 1], 'a share, held to 0..1');
  const stored = (barTabAt) => JSON.parse(serialisePrefs({ ...defaultPrefs(), barTabAt }));
  eq(['barTabAt' in stored(null), stored(0).barTabAt, stored(0.5).barTabAt], [false, 0, 0.5], 'written while it has a place, 0 and the middle included');
});

test("the tab's size is Normal unless Small was chosen, stored only then", () => {
  // docs/design/2026-10-29-hide-the-bar.md, "The tab's two sizes": Normal is
  // the default (the maintainer, 2026-10-29).
  const read = (raw) => parsePrefs(JSON.stringify({ v: PREFS_VERSION, ...raw })).barTabSize;
  eq([read({}), read({ barTabSize: 'small' }), read({ barTabSize: 'normal' })], ['normal', 'small', 'normal']);
  for (const odd of ['Small', 'large', true, 1, null, '']) eq(read({ barTabSize: odd }), 'normal', JSON.stringify(odd) + ' is Normal');
  const written = (barTabSize) => JSON.parse(serialisePrefs({ ...defaultPrefs(), barTabSize }));
  eq(['barTabSize' in written('normal'), 'barTabSize' in written('big'), written('small').barTabSize], [false, false, 'small'], 'the default not written');
});

test('parsePrefs repairs a field of the wrong type and keeps the rest', () => {
  const stored = JSON.stringify({
    v: PREFS_VERSION, theme: 'nonsense', swapAltMeta: 'yes', allScreensTab: 'yes', lastUsed: 'seven', extra: 'ignored',
  });
  // 'yes' is no switch's value: off, as the defaults have it (BR-41).
  eq(parsePrefs(stored), { v: PREFS_VERSION, theme: 'moss', lightDark: 'auto', swapAltMeta: false, allScreensTab: 'fullscreen', lastUsed: null,
    barEdge: 'top', barAlong: 0.5, barTabAt: null, barTabSize: 'normal', barHints: 0, barMark: null, barHide: false, barWho: true, barOrder: null, barClipboard: 'files', askDisconnect: false, pinchSmaller: false, sharpShrink: false, debugNewest: true, debugWrap: true, debugClock: false, decoder: 'prefer-software', monitorTipAll: true, fixIsoKeys: true, soundVisual: 'glow', soundPresets: {}, topicSettings: 'display', topicSession: 'details' });
});

test('serialisePrefs writes the known keys and nothing else', () => {
  // Whatever the caller hands over, only these four reach storage: a stray
  // field here would be a field that outlives the code that understood it.
  const out = JSON.parse(serialisePrefs({
    v: PREFS_VERSION, theme: 'steel', swapAltMeta: false, lastUsed: null,
    password: 'hunter2', token: 'abc',
  }));
  eq(Object.keys(out).sort(), ['lastUsed', 'swapAltMeta', 'theme', 'v']);
  // And allScreensTab, when it is not the platform's default.
  const chosen = JSON.parse(serialisePrefs({
    v: PREFS_VERSION, theme: 'steel', lightDark: 'light', swapAltMeta: false, allScreensTab: 'fullscreen', lastUsed: null,
    password: 'hunter2', token: 'abc',
  }, true));
  eq(Object.keys(chosen).sort(), ['allScreensTab', 'lastUsed', 'lightDark', 'swapAltMeta', 'theme', 'v']);
});

test("the session bar's edge, place and hint count are stored only when not the default, and repaired when odd", () => {
  // docs/design/2026-10-20-bar-at-any-edge.md: top, the middle, no hint shown.
  const keys = (p) => Object.keys(JSON.parse(serialisePrefs({ ...defaultPrefs(), ...p })));
  eq(['barEdge', 'barAlong', 'barHints'].filter((k) => keys({}).includes(k)), [], 'the defaults: none written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(), barEdge: 'left', barAlong: 0.75, barHints: 1 })),
     { v: PREFS_VERSION, theme: 'moss', swapAltMeta: false, lastUsed: null, barEdge: 'left', barAlong: 0.75, barHints: 1 });
  const read = (fields) => { const p = parsePrefs(JSON.stringify({ v: PREFS_VERSION, ...fields })); return [p.barEdge, p.barAlong, p.barHints]; };
  eq(read({}), ['top', 0.5, 0], 'absent: the defaults');
  eq(read({ barEdge: 'diagonal', barAlong: 'far', barHints: 'many' }), ['top', 0.5, 0], 'the wrong types');
  eq(read({ barEdge: 'right', barAlong: 7, barHints: 99 }), ['right', 1, 3], 'held to 0..1 and to BAR_HINT_SESSIONS');
  eq(read({ barAlong: -1, barHints: -2 }), ['top', 0, 0]);
  eq(read({ barAlong: Infinity, barHints: 1.5 }), ['top', 0.5, 0], 'not finite, not whole');
});

test('hiding the session bar is off unless switched on, and stored only then', () => {
  // docs/design/2026-10-29-hide-the-bar.md: only true is on, and an older
  // build's barKeep, the other way round, is not read.
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION })).barHide, false, 'absent');
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, barHide: true })).barHide, true, 'on');
  for (const odd of ['true', 1, 'yes', null]) {
    eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, barHide: odd })).barHide, false, JSON.stringify(odd) + ' is no on');
  }
  for (const barKeep of [true, false]) {
    const read = parsePrefs(JSON.stringify({ v: PREFS_VERSION, barKeep }));
    eq([read.barHide, 'barKeep' in read], [false, false], `barKeep: ${barKeep} is not read`);
  }
  eq('barHide' in JSON.parse(serialisePrefs({ ...defaultPrefs(), barHide: false })), false, 'off: not written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(), barHide: true })).barHide, true, 'on: written');
  eq('barKeep' in JSON.parse(serialisePrefs({ ...defaultPrefs(), barKeep: true })), false, 'nor the old key');
});

test('who you are connected as shows on the bar unless switched off, and is stored only then', () => {
  // docs/design/2026-11-12-bar-name-and-marks.md.
  eq([store.defaultPrefs().barWho, parsePrefs(JSON.stringify({ v: PREFS_VERSION })).barWho, parsePrefs(JSON.stringify({ v: PREFS_VERSION, barWho: false })).barWho,
      parsePrefs(JSON.stringify({ v: PREFS_VERSION, barWho: 'no' })).barWho], [true, true, false, true]);
  eq(['barWho' in JSON.parse(serialisePrefs(store.defaultPrefs())), JSON.parse(serialisePrefs({ ...store.defaultPrefs(), barWho: false })).barWho], [false, false]);
  // The bar's order, stored only when it is not the default, read through
  // normaliseBarOrder (docs/design/2026-11-14-bar-order-and-a-window-that-floats.md).
  const moved = ['conn', 'sep1', 'audio', 'pin', 'keys', 'clipboard', 'devices', 'settings', 'sep2', 'full', 'kbd', 'disconnect'];
  eq([store.defaultPrefs().barOrder, parsePrefs(JSON.stringify({ v: PREFS_VERSION, barOrder: moved })).barOrder, parsePrefs(JSON.stringify({ v: PREFS_VERSION, barOrder: 'pin' })).barOrder],
     [null, moved, null]);
  eq(['barOrder' in JSON.parse(serialisePrefs(store.defaultPrefs())), JSON.parse(serialisePrefs({ ...store.defaultPrefs(), barOrder: moved })).barOrder,
      'barOrder' in JSON.parse(serialisePrefs({ ...store.defaultPrefs(), barOrder: moved.slice().sort() && ['conn', 'sep1', 'pin'] }))], [false, moved, false]);
});

test("Logs' newest first is on unless switched off, and stored only then", () => {
  // The maintainer's ask of 2026-10-28: the lines of an attempt read as a
  // story, oldest first, until this browser asks otherwise.
  // Newest first by default since 2026-11-11 (the maintainer's ask): only
  // an explicit false is oldest first, and only that is written.
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION })).debugNewest, true, 'absent: newest first');
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, debugNewest: false })).debugNewest, false, 'off');
  for (const odd of ['false', 0, null, true]) eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, debugNewest: odd })).debugNewest, true, JSON.stringify(odd));
  eq('debugNewest' in JSON.parse(serialisePrefs({ ...defaultPrefs(), debugNewest: true })), false, 'on: not written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(), debugNewest: false })).debugNewest, false, 'off: written');
});

test("Logs shows each line's time since Connect unless Time of day is on, stored only then", () => {
  // docs/design/2026-12-18-logs-time-of-day.md, the maintainer's ask of 2026-12-18.
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION })).debugClock, false, 'absent: the time since Connect');
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, debugClock: true })).debugClock, true, 'on');
  for (const odd of ['true', 1, null, false]) eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, debugClock: odd })).debugClock, false, JSON.stringify(odd));
  eq('debugClock' in JSON.parse(serialisePrefs({ ...defaultPrefs(), debugClock: false })), false, 'off: not written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(), debugClock: true })).debugClock, true, 'on: written');
});

test("Logs' long lines wrap unless Wrap lines is off, stored only then", () => {
  // The maintainer's asks of 2026-10-28: a toggle, then on by default.
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION })).debugWrap, true, 'absent');
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, debugWrap: false })).debugWrap, false, 'off');
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, debugWrap: true })).debugWrap, true, 'on, as the build that had it off by default stored it');
  for (const odd of ['false', 0, null]) eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, debugWrap: odd })).debugWrap, true, JSON.stringify(odd));
  eq('debugWrap' in JSON.parse(serialisePrefs({ ...defaultPrefs(), debugWrap: true })), false, 'on: not written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(), debugWrap: false })).debugWrap, false, 'off: written');
});

test("Monitor's crosshair and tooltip are on every chart unless set to the chart under the pointer, stored only then", () => {
  // The maintainer's asks of 2026-11-05: a toggle between the two, every
  // chart as the crosshair was first built.
  const read = (raw) => parsePrefs(JSON.stringify({ v: PREFS_VERSION, ...raw })).monitorTipAll;
  eq([read({}), read({ monitorTipAll: false }), read({ monitorTipAll: true })], [true, false, true]);
  for (const odd of ['false', 0, null]) eq(read({ monitorTipAll: odd }), true, JSON.stringify(odd));
  eq('monitorTipAll' in JSON.parse(serialisePrefs({ ...defaultPrefs(), monitorTipAll: true })), false, 'every chart: not written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(), monitorTipAll: false })).monitorTipAll, false, 'the one chart: written');
});

test('Correct the § and < keys is on unless switched off, stored only then', () => {
  // docs/design/2026-11-05-mac-iso-keys.md: this browser's, since it is
  // about the keyboard in front of it.
  const read = (raw) => parsePrefs(JSON.stringify({ v: PREFS_VERSION, ...raw })).fixIsoKeys;
  eq([read({}), read({ fixIsoKeys: false }), read({ fixIsoKeys: true })], [true, false, true]);
  for (const odd of ['false', 0, null]) eq(read({ fixIsoKeys: odd }), true, JSON.stringify(odd));
  eq('fixIsoKeys' in JSON.parse(serialisePrefs({ ...defaultPrefs(), fixIsoKeys: true })), false, 'on: not written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(), fixIsoKeys: false })).fixIsoKeys, false, 'off: written');
});

test("Show the clipboard button is For files unless For every copy or Always was chosen, stored only then", () => {
  // docs/design/2026-10-29-clipboard-button.md (the maintainer's ask of
  // 2026-10-29): an older build's true, the settings on the bar, is Always.
  const read = (raw) => parsePrefs(JSON.stringify({ v: PREFS_VERSION, ...raw })).barClipboard;
  eq([read({}), read({ barClipboard: 'copies' }), read({ barClipboard: 'always' }), read({ barClipboard: true })], ['files', 'copies', 'always', 'always']);
  for (const odd of ['true', 1, 'yes', null, false, 'Always', 'files']) eq(read({ barClipboard: odd }), 'files', JSON.stringify(odd) + ' is For files');
  const written = (barClipboard) => JSON.parse(serialisePrefs({ ...defaultPrefs(), barClipboard }));
  eq(['barClipboard' in written('files'), 'barClipboard' in written(true), written('copies').barClipboard, written('always').barClipboard],
     [false, false, 'copies', 'always'], 'the default not written, nor an old true but as Always');
});

test("what shows where the session bar hides is the line, nothing, or the tab by default, stored only when chosen", () => {
  // The Island's In a session (the maintainer's asks of 2026-10-28), then
  // docs/design/2026-10-29-hide-the-bar.md: Tab, Line or None on every
  // screen, absent the tab.
  const read = (raw) => parsePrefs(JSON.stringify({ v: PREFS_VERSION, ...raw })).barMark;
  eq(read({}), null, 'absent: the default');
  eq([read({ barMark: 'line' }), read({ barMark: 'none' })], ['line', 'none']);
  for (const odd of ['tab', 'Line', true, 1, null, '']) eq(read({ barMark: odd }), null, JSON.stringify(odd) + ' is the default');
  // An older build's switch: on was the line.
  eq([read({ barLine: true }), read({ barLine: false }), read({ barLine: 'true' })], ['line', null, null], 'barLine: only true was on');
  eq(read({ barMark: 'line', barMark: 'none' }), 'none', 'a choice made since wins');
  const written = (barMark) => JSON.parse(serialisePrefs({ ...defaultPrefs(), barMark }));
  eq(['barMark' in written(null), written('line').barMark, written('none').barMark], [false, 'line', 'none'], 'the default not written');
  eq('barLine' in written('line'), false, 'nor the old key');
});

// ── Use all screens: the tab's window ──────────────────────────────────────
// Item 6 (docs/design/2026-09-28-use-all-screens-window.md, "The choice this
// browser remembers"): `allScreensTab`, whose default is the platform's.

/// A storage that keeps what it is given, as localStorage does.
function memoryStorage() {
  const kept = new Map();
  return {
    getItem: (k) => (kept.has(k) ? kept.get(k) : null),
    setItem: (k, v) => { kept.set(k, String(v)); },
  };
}

/// Each platform with its default and the other value.
const PLATFORMS = [
  { mac: true, name: 'macOS', dflt: 'window', other: 'fullscreen' },
  { mac: false, name: 'elsewhere', dflt: 'fullscreen', other: 'window' },
];

test("allScreensTab is read as a closed set, anything else as the platform's default", () => {
  for (const { mac, name, dflt } of PLATFORMS) {
    for (const tab of ['window', 'fullscreen']) {
      eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, allScreensTab: tab }), mac).allScreensTab, tab, `${name}, ${tab}`);
    }
    for (const junk of ['FULLSCREEN', true, 'true', 'false', 1, null, {}]) {
      const stored = JSON.stringify({ v: PREFS_VERSION, allScreensTab: junk });
      eq(parsePrefs(stored, mac).allScreensTab, dflt, `${name}, ${stored}`);
    }
    eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION }), mac).allScreensTab, dflt, `${name}, no field`);
  }
});

test("serialisePrefs leaves allScreensTab out while it is the platform's default", () => {
  // So a browser that never chose follows its platform's default when a
  // desk pass changes it, rather than the default it had when it last saved.
  const base = { v: PREFS_VERSION, theme: 'moss', swapAltMeta: false, lastUsed: null };
  for (const { mac, name, dflt, other } of PLATFORMS) {
    eq('allScreensTab' in JSON.parse(serialisePrefs({ ...base, allScreensTab: dflt }, mac)), false, name);
    eq(JSON.parse(serialisePrefs({ ...base, allScreensTab: other }, mac)).allScreensTab, other, name);
    for (const tab of [dflt, other]) {
      const prefs = { v: PREFS_VERSION, theme: 'graphite', lightDark: 'light', swapAltMeta: true, allScreensTab: tab, lastUsed: 3,
        barEdge: 'top', barAlong: 0.5, barTabAt: null, barTabSize: 'normal', barHints: 0, barMark: null, barHide: false, barWho: true, barOrder: null, barClipboard: 'files', askDisconnect: false, pinchSmaller: false, sharpShrink: false, debugNewest: true, debugWrap: true, debugClock: false, decoder: 'prefer-software', monitorTipAll: true, fixIsoKeys: true, soundVisual: 'glow', soundPresets: {}, topicSettings: 'display', topicSession: 'details' };
      eq(parsePrefs(serialisePrefs(prefs, mac), mac), prefs, `${name}, ${tab}`);
    }
  }
  // Left out, the platform is not macOS.
  eq(JSON.parse(serialisePrefs({ ...base, allScreensTab: 'window' })).allScreensTab, 'window');
  eq('allScreensTab' in JSON.parse(serialisePrefs({ ...base, allScreensTab: 'fullscreen' })), false);
});

test("prefs stored before the field keep the rest and read the platform's default, at version 1", () => {
  // A field added with its default is not a bump: parsePrefs has no
  // migration, so a 2 would reset the theme, Swap Alt and Meta and lastUsed.
  // Neither allScreensTab nor reconnect was there: each reads as its default.
  // Its theme was then System, Light or Dark, read now as Light or dark.
  eq(PREFS_VERSION, 1);
  const before = JSON.stringify({ v: 1, theme: 'dark', swapAltMeta: true, lastUsed: 4 });
  for (const { mac, name, dflt } of PLATFORMS) {
    eq(parsePrefs(before, mac), { v: 1, theme: 'moss', lightDark: 'dark', swapAltMeta: true, allScreensTab: dflt, lastUsed: 4,
      barEdge: 'top', barAlong: 0.5, barTabAt: null, barTabSize: 'normal', barHints: 0, barMark: null, barHide: false, barWho: true, barOrder: null, barClipboard: 'files', askDisconnect: false, pinchSmaller: false, sharpShrink: false, debugNewest: true, debugWrap: true, debugClock: false, decoder: 'prefer-software', monitorTipAll: true, fixIsoKeys: true, soundVisual: 'glow', soundPresets: {}, topicSettings: 'display', topicSession: 'details' }, name);
  }
});

test('asking before disconnecting is off unless switched on, and stored only then', () => {
  // docs/design/2026-10-22-bar-popovers.md, 7: only true is on.
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION })).askDisconnect, false, 'absent');
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, askDisconnect: true })).askDisconnect, true, 'on');
  for (const odd of ['true', 1, 'yes', null]) {
    eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, askDisconnect: odd })).askDisconnect, false, JSON.stringify(odd) + ' is no on');
  }
  eq('askDisconnect' in JSON.parse(serialisePrefs({ ...defaultPrefs(), askDisconnect: false })), false, 'off: not written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(), askDisconnect: true })).askDisconnect, true, 'on: written');
});

test("a pinch making the desktop smaller is off unless switched on, this browser's, and stored only then", () => {
  // docs/design/2026-10-20-phone-step-3.md, A view made smaller: only true
  // is on.
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION })).pinchSmaller, false, 'absent');
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, pinchSmaller: true })).pinchSmaller, true, 'on');
  for (const odd of ['true', 1, 'yes', null]) {
    eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, pinchSmaller: odd })).pinchSmaller, false, JSON.stringify(odd) + ' is no on');
  }
  eq('pinchSmaller' in JSON.parse(serialisePrefs({ ...defaultPrefs(), pinchSmaller: false })), false, 'off: not written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(), pinchSmaller: true })).pinchSmaller, true, 'on: written');
});

test("sharper shrinking is off unless switched on, this browser's, and stored only then", () => {
  // docs/design/2026-12-14-more-space-on-a-computer.md, 8: the person's to
  // try; only true is on.
  eq(defaultPrefs().sharpShrink, false, 'off by default');
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION })).sharpShrink, false, 'absent');
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, sharpShrink: true })).sharpShrink, true, 'on');
  for (const odd of ['true', 1, 'yes', null]) {
    eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, sharpShrink: odd })).sharpShrink, false, JSON.stringify(odd) + ' is no on');
  }
  eq('sharpShrink' in JSON.parse(serialisePrefs({ ...defaultPrefs(), sharpShrink: false })), false, 'off: not written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(), sharpShrink: true })).sharpShrink, true, 'on: written');
});

test("an entry's typing is one of four modes, Whole key presses unless it says another, an older build's Automatic among what reads so, and its Steady typing as When released", () => {
  // docs/design/2026-11-04-typing-modes.md (the maintainer's ask of
  // 2026-11-04, and their word of 2026-12-07 for the default: a key cut off
  // from its release when the connection dropped typed 50 to 80 spaces).
  eq(store.TYPING_MODES.map((m) => [m.value, m.label]),
     [['whole', 'Whole key presses'], ['as-typed', 'As you type'], ['by-network', 'Automatic'], ['steady', 'When released']]);
  eq([store.TYPING_DEFAULT, store.TYPING_AUTOMATIC], ['whole', 'by-network']);
  // Each row says in one line what it does: a phrase, no full stop.
  for (const m of store.TYPING_MODES) eq([typeof m.sub, m.sub.length > 20, /[.;]/.test(m.sub), /^[A-Z]/.test(m.sub)], ['string', true, false, true], m.value);
  const read = (fields) => normaliseConnection({ host: 'testhost', ...fields }).typing;
  eq([read({}), read({ typing: 'whole' }), read({ typing: 'as-typed' }), read({ typing: 'steady' }), read({ typing: 'by-network' })],
     ['whole', 'whole', 'as-typed', 'steady', 'by-network']);
  // `auto` was the default every entry carried until 2026-12-07, chosen or
  // not, so it is read as the default is now; Automatic chosen since is
  // stored under a spelling of its own.
  eq(read({ typing: 'auto' }), 'whole', "an older build's default");
  eq([read({ steadyTyping: true }), read({ steadyTyping: false }), read({ steadyTyping: true, typing: 'whole' })], ['steady', 'whole', 'whole'],
     "an older build's switch, where a mode is not said");
  for (const odd of ['WHOLE', 1, null, 'tap', ['by-network']]) eq(read({ typing: odd }), 'whole', JSON.stringify(odd));
  eq('steadyTyping' in normaliseConnection({ host: 'testhost', steadyTyping: true }), false, 'the switch is not kept');
});

test('typingMode is how keys go now: whole key presses unless another mode is chosen, Automatic as you type until a round trip of 0.3 s', () => {
  eq(store.TYPING_STALL_MS, 300);
  eq([store.typingMode('by-network', false), store.typingMode('by-network', true)], ['as-typed', 'whole']);
  for (const m of ['as-typed', 'whole', 'steady']) eq([store.typingMode(m, false), store.typingMode(m, true)], [m, m], m);
  for (const other of ['junk', 'auto', undefined, null]) {
    eq([store.typingMode(other, false), store.typingMode(other, true)], ['whole', 'whole'], `${other}: the default, whatever the network`);
  }
  eq([0, 1, 299, 300, 950].map(store.typingStalls), [false, false, false, true, true]);
  for (const none of [undefined, null, NaN, '400', -1]) eq(store.typingStalls(none), false, String(none));
  eq([store.typingWords('by-network', false), store.typingWords('by-network', true), store.typingWords('as-typed'), store.typingWords('whole', true), store.typingWords('steady')],
     ['Automatic, as you type', 'Automatic, whole key presses while the network is unsteady', 'As you type', 'Whole key presses', 'When released']);
  eq([store.typingWords('auto', true), store.typingWords(undefined, false)], ['Whole key presses', 'Whole key presses'], 'anything else is the default');
});

test('a connection keeps its playback volume (0-100, default 100) and whether it starts muted', () => {
  // docs/design/2026-11-01-sound-settings.md, A: volume is a percent, clamped
  // and rounded; absent or out of range reads as 100. Start muted is a bool,
  // off unless true.
  const vol = (v) => normaliseConnection({ host: 'testhost', volume: v }).volume;
  eq([vol(undefined), vol(100), vol(0), vol(60), vol(60.4), vol(60.6)], [100, 100, 0, 60, 60, 61]);
  for (const odd of [-1, 101, 'loud', null, NaN, [50]]) eq(vol(odd), 100, JSON.stringify(odd) + ' reads as 100');
  const sm = (v) => normaliseConnection({ host: 'testhost', startMuted: v }).startMuted;
  // Nothing stored is a connection never heard: muted until the person
  // turns the sound on, which is then remembered
  // (docs/design/2026-11-10-sound-and-pointer-numbers.md, 5).
  eq([sm(undefined), sm(true), sm(false), sm('true'), sm(1)], [true, true, false, true, true]);
  // Remember the volume, on unless stored false
  // (docs/design/2026-11-10-sound-page-volume-password-notices.md, 2).
  const rs = (v) => normaliseConnection({ host: 'testhost', rememberSound: v }).rememberSound;
  eq([rs(undefined), rs(true), rs(false), rs('false'), rs(0)], [true, true, false, true, true]);
  // Keep sound whole on a shaky connection, on unless stored false
  // (docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md, 3).
  const sw = (v) => normaliseConnection({ host: 'testhost', soundWhole: v }).soundWhole;
  eq([sw(undefined), sw(true), sw(false), sw('false'), sw(0)], [true, true, false, true, true]);
});

test('startsMuted: a session starts as the last left it while Remember the volume is on, and muted while it is off', () => {
  // docs/design/2026-11-10-sound-page-volume-password-notices.md, 2: the
  // first session of a connection is muted (startMuted is true until the
  // speaker writes otherwise), every one after it as it was left.
  eq([store.startsMuted({ rememberSound: true, startMuted: true }), store.startsMuted({ rememberSound: true, startMuted: false })], [true, false], 'remembered');
  eq([store.startsMuted({ rememberSound: false, startMuted: true }), store.startsMuted({ rememberSound: false, startMuted: false })], [true, true], 'not remembered: muted');
  eq(store.startsMuted(normaliseConnection({ host: 'testhost' })), true, 'a connection never heard: muted');
  eq(store.startsMuted(normaliseConnection({ host: 'testhost', startMuted: false })), false, 'one left playing: playing');
  for (const odd of [null, undefined, 7, {}]) eq(store.startsMuted(odd), true, JSON.stringify(odd) + ': muted');
});

test("rememberSoundLine: Remember the volume's subtitle says what the switch does as it stands", () => {
  eq([store.rememberSoundLine(true), store.rememberSoundLine(false)],
     ['Each session starts at the volume you left it at', 'Each session starts with sound muted']);
});

test("Reconnect automatically and the file transfer settings are an entry's, their defaults unless set otherwise", () => {
  // docs/design/2026-10-24-file-transfer-settings.md, 6, and the reconnect
  // design's default, now per connection (docs/design/2026-10-26-island.md):
  // on unless switched off, the archive a zip unless tar is chosen; a stored
  // value of the wrong shape is the default.
  const read = (fields) => normaliseConnection({ host: 'testhost', ...fields });
  const four = (e) => [e.reconnect, e.filesClearAfter, e.filesBundle, e.filesArchive];
  eq(four(read({})), [true, true, true, 'zip'], 'absent');
  eq(four(read({ reconnect: false, filesClearAfter: false, filesBundle: false, filesArchive: 'tar' })), [false, false, false, 'tar'], 'set');
  for (const odd of ['false', 0, null, 'no']) {
    eq(four(read({ reconnect: odd, filesClearAfter: odd, filesBundle: odd })), [true, true, true, 'zip'], JSON.stringify(odd) + ' is no off');
  }
  for (const odd of ['TAR', 'tgz', 'zip ', 7, null, true, ['tar']]) eq(read({ filesArchive: odd }).filesArchive, 'zip', JSON.stringify(odd));
  // The archive's choices, for the page's hidden select, a zip first.
  eq(store.FILE_ARCHIVES, ['zip', 'tar']);
  eq(store.FILE_ARCHIVE_OPTIONS, [{ value: 'zip', label: 'Zip' }, { value: 'tar', label: 'Tar' }]);
});

test('savePrefs then loadPrefs keeps the value that is stored, on each platform', () => {
  for (const { mac, name, dflt, other } of PLATFORMS) {
    const storage = memoryStorage();
    eq(savePrefs(storage, { ...defaultPrefs(mac), allScreensTab: other }, mac), true, name);
    eq(JSON.parse(storage.getItem(PREFS_KEY)).allScreensTab, other, name + ', written');
    eq(loadPrefs(storage, mac).allScreensTab, other, name + ', read back');
    eq(savePrefs(storage, defaultPrefs(mac), mac), true, name);
    eq('allScreensTab' in JSON.parse(storage.getItem(PREFS_KEY)), false, name + ', the default not written');
    eq(loadPrefs(storage, mac).allScreensTab, dflt, name + ', the default read back');
  }
});

test("every fallback to the defaults gives the platform's", () => {
  // A fallback that forgot the platform would give macOS the fullscreen.
  for (const { mac, name, dflt, other } of PLATFORMS) {
    const defaults = defaultPrefs(mac);
    eq(defaults.allScreensTab, dflt, name);
    for (const bad of [null, undefined, '', 'not json', '[]', '"dark"', '42', '{']) {
      eq(parsePrefs(bad, mac), defaults, `${name}, ${JSON.stringify(bad)}`);
    }
    eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION + 1, allScreensTab: other }), mac), defaults, name + ', a version it does not know');
    eq(loadPrefs({ getItem() { throw new Error('SecurityError'); } }, mac), defaults, name + ', storage that throws');
    eq(loadPrefs(memoryStorage(), mac), defaults, name + ', nothing stored');
  }
});

test("the switch's hint names the platform's default, the one defaultPrefs gives", () => {
  // The switch reads `this window fullscreen too`, so it is on for
  // 'fullscreen'. A default that differs by platform with no word of it
  // reads as a bug to whoever meets the other one.
  // That it is this browser's, for every connection, is the page's
  // heading, so the hint says only the default.
  // Why a Mac differs, said on every platform (the maintainer, 2026-10-27).
  eq(store.allScreensTabHint(true), "Off by default on a Mac, where Cmd+Tab can't return to a full-screen window");
  eq(store.allScreensTabHint(false), "On by default, but off on a Mac, where Cmd+Tab can't return to a full-screen window");
  for (const { mac, name } of PLATFORMS) {
    const on = defaultPrefs(mac).allScreensTab === 'fullscreen';
    const says = store.allScreensTabHint(mac);
    if (!says.includes(on ? 'On by default' : 'Off by default')) throw new Error(`${name}: ${says}`);
  }
});

// ── Display size ───────────────────────────────────────────────────────────
// The desktop in device pixels is core's (the wasm's desktop_pixels, R2 of
// docs/design/2026-10-02-page-geometry-onto-core.md), handed to displaySize
// and displayLayout as `pixels`; these tests give them a fake that records
// what it was asked and answers what each test needs, and core's own answers
// are pinned in remo-wasm/src/canvas.rs. What is tested here is the
// page's part: the CSS size it asks about, and its policy on top of the
// answer (the fallback, the 640 x 480 floor, the 8192 ceiling, even sides).

/// A fake of the wasm's `desktop_pixels(width, height, ratio)`: `answer`
/// gives what it returns, at a scale of 100 unless it says otherwise, and
/// `pixels.calls` keeps each call's arguments.
function fakePixels(answer) {
  const calls = [];
  const pixels = (width, height, ratio) => {
    calls.push([width, height, ratio]);
    return { scale: 100, ...answer(width, height, ratio) };
  };
  pixels.calls = calls;
  return pixels;
}

/// Core's answer at a ratio of 1, where every rule is the identity.
const asIs = () => fakePixels((width, height) => ({ width, height }));

test('every fixed choice parses to the pair it names', () => {
  // Over the exported list rather than DISPLAY_CHOICES less a list of skips,
  // which every choice that is not a size had to join (Use all screens
  // broke it, item 5 of the browser multi-monitor design). The second
  // assertion keeps the loop honest: every choice is a fixed size or one of
  // the three that are not.
  for (const choice of store.FIXED_CHOICES) {
    const [w, h] = choice.split('×').map((part) => parseInt(part.trim(), 10));
    const pixels = asIs();
    eq(displaySize(choice, { width: 800, height: 600 }, 1, pixels), { width: w, height: h, scale: 100 }, choice);
    eq(pixels.calls, [[w, h, 1]], choice + ': core is asked about the pair, not the viewport');
  }
  eq(DISPLAY_CHOICES.filter((c) => !store.FIXED_CHOICES.includes(c)),
     [FIT_TO_WINDOW, store.FIT_LITTLE_MORE_SPACE, store.FIT_SOME_MORE_SPACE, store.FIT_MORE_SPACE, SPLIT, store.ALL_SCREENS]);
});

test("Fit with more space is the window's shape with twice the window a side of desktop on it", () => {
  // docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md, 7 and 8:
  // the one larger choice kept (the maintainer, 2026-12-09), what most
  // space was for a day. More of the desktop fits, everything on it is
  // smaller, and a pinch zooms in.
  eq(store.FIT_MORE_SPACE, 'Fit to browser window, more space');
  eq('FIT_MOST_SPACE' in store, false, 'one larger choice, not two');
  eq([FIT_TO_WINDOW, store.FIT_MORE_SPACE, 'Fit to browser window, most space', '1280 × 800', SPLIT, store.ALL_SCREENS, undefined, null, 7].map(store.fitTimes),
     [1, 2, null, null, null, null, null, null, null], 'how many times the window a side, null for a choice that is not the window');
  // And a computer's two smaller amounts
  // (docs/design/2026-12-14-more-space-on-a-computer.md, 2).
  eq([store.FIT_LITTLE_MORE_SPACE, store.FIT_SOME_MORE_SPACE].map(store.fitTimes), [1.25, 1.5]);
  const phone = { width: 448, height: 857 };
  const more = asIs();
  eq(displaySize(store.FIT_MORE_SPACE, phone, 1, more), { width: 896, height: 1714, scale: 100 }, 'more space');
  eq(more.calls, [[896, 1714, 1]], 'core is asked about whole numbers');
  // Turned, the window's other shape.
  eq(displaySize(store.FIT_MORE_SPACE, { width: 857, height: 448 }, 1, asIs()), { width: 1714, height: 896, scale: 100 });
  // A window so small that twice it is under the smallest desktop keeps
  // its shape: as many times as the floor asks, both ways.
  eq(displaySize(store.FIT_MORE_SPACE, { width: 300, height: 600 }, 1, asIs()), { width: 640, height: 1280, scale: 100 },
     'a narrow window: the floor across, and the same times down');
  eq(displaySize(store.FIT_MORE_SPACE, { width: 900, height: 200 }, 1, asIs()), { width: 2160, height: 480, scale: 100 }, 'and a low one');
  // The same whether or not the screen is a touch screen: a computer runs
  // it only where a connection has it, as the desktop it is.
  eq(displaySize(store.FIT_MORE_SPACE, phone, 1, asIs(), true), { width: 896, height: 1714, scale: 100 });
  // On a display of two pixels to one, with core's scale, as Fit is.
  const dense = fakePixels((w, h, r) => ({ width: w * r, height: h * r, scale: 200 }));
  eq(displaySize(store.FIT_MORE_SPACE, { width: 800, height: 600 }, 2, dense), { width: 3200, height: 2400, scale: 200 });
  eq(dense.calls, [[1600, 1200, 2]]);
  // A window that cannot be measured is the default size, as for Fit.
  for (const bad of [null, undefined, {}, { width: 0, height: 600 }, { width: 800.5, height: 600 }]) {
    eq(displaySize(store.FIT_MORE_SPACE, bad, 1, asIs()), { width: 1280, height: 800, scale: 100 }, JSON.stringify(bad));
  }
  // The ceiling stands.
  eq(displaySize(store.FIT_MORE_SPACE, { width: 5000, height: 3000 }, 1, asIs()), { width: 8192, height: 6000, scale: 100 });
  // No size is ever named by it: it is the window's.
  eq(displayChoiceFor(896, 1714), null);
  eq(normaliseDisplay(store.FIT_MORE_SPACE), store.FIT_MORE_SPACE, 'a stored one is kept');
});

test("a connection stored with most space, the day it was offered, reads as more space", () => {
  // 2026-12-08 to 2026-12-09, on testhost's deployment: most space was twice
  // the window, which is what more space is now, so the connection keeps the
  // desktop it asked for under the name that stays.
  eq(normaliseDisplay('Fit to browser window, most space'), store.FIT_MORE_SPACE);
  eq(DISPLAY_CHOICES.includes('Fit to browser window, most space'), false, 'and is offered nowhere');
  // Nothing else is read as another choice.
  for (const other of ['Fit to browser window, least space', 'most space', '', undefined, null, 7, {}]) {
    eq(normaliseDisplay(other), store.DEFAULT_DISPLAY, JSON.stringify(other));
  }
});

test("on a touch screen Fit keeps the window's shape where the smallest desktop is larger than the window", () => {
  // The same design, 8 (decided 2026-12-09): a touch screen shows its
  // desktop whole and scaled to fit, and a phone's Fit was the floor's width
  // with the window's height, 640 x 856 in a window of 448 x 857, shown
  // 448 x 599 with black over and under it. With the window's shape it is
  // as many times the window as the floor asks, both ways, and fills it.
  const phone = { width: 448, height: 857 };
  const upright = asIs();
  eq(displaySize(FIT_TO_WINDOW, phone, 1, upright, true), { width: 640, height: 1224, scale: 100 }, 'a phone upright');
  eq(upright.calls, [[640, 1224, 1]], 'core is asked about whole numbers');
  // On its side the height is what the floor holds, and the width follows.
  eq(displaySize(FIT_TO_WINDOW, { width: 857, height: 380 }, 1, asIs(), true), { width: 1082, height: 480, scale: 100 }, 'a phone on its side');
  // A window no smaller than the smallest desktop is the desktop, as ever.
  eq(displaySize(FIT_TO_WINDOW, { width: 820, height: 1106 }, 1, asIs(), true), { width: 820, height: 1106, scale: 100 }, 'a tablet');
  eq(displaySize(FIT_TO_WINDOW, { width: 640, height: 480 }, 1, asIs(), true), { width: 640, height: 480, scale: 100 });
  // A computer's Fit is the window as it is, each side held to the floor:
  // a desktop larger than its window only scrolls there.
  for (const computer of [false, undefined, 'yes', 1]) {
    eq(displaySize(FIT_TO_WINDOW, phone, 1, asIs(), computer), { width: 640, height: 856, scale: 100 }, String(computer));
  }
  eq(displaySize(FIT_TO_WINDOW, phone, 1, asIs()), { width: 640, height: 856, scale: 100 }, 'and said nothing, a computer');
  // A fixed size is the pair it names on either.
  eq(displaySize('1024 × 768', phone, 1, asIs(), true), { width: 1024, height: 768, scale: 100 });
  // The ceiling stands, and a window that cannot be measured is the default.
  eq(displaySize(FIT_TO_WINDOW, { width: 9000, height: 400 }, 1, asIs(), true), { width: 8192, height: 480, scale: 100 });
  eq(displaySize(FIT_TO_WINDOW, null, 1, asIs(), true), { width: 1280, height: 800, scale: 100 });
});

test("a computer is offered three amounts of more space after Fit, each the window's shape that many times over", () => {
  // docs/design/2026-12-14-more-space-on-a-computer.md (the maintainer's ask
  // of 2026-12-14): a quarter more, half again and twice the window a side,
  // the last the phone's own, for the maintainer to try and keep what suits.
  eq([store.FIT_LITTLE_MORE_SPACE, store.FIT_SOME_MORE_SPACE],
     ['Fit to browser window, a little more space', 'Fit to browser window, some more space']);
  const at = (choice) => DISPLAY_CHOICES.indexOf(choice);
  eq([at(store.FIT_LITTLE_MORE_SPACE), at(store.FIT_SOME_MORE_SPACE), at(store.FIT_MORE_SPACE), at(SPLIT)],
     [at(FIT_TO_WINDOW) + 1, at(FIT_TO_WINDOW) + 2, at(FIT_TO_WINDOW) + 3, at(FIT_TO_WINDOW) + 4], 'after Fit, smallest first');
  // Half the maintainer's display of 2026-12-14, 3440 x 1440 at 100 %, as
  // their browser window was, and the whole of it.
  const half = { width: 1720, height: 1300 };
  eq(displaySize(store.FIT_LITTLE_MORE_SPACE, half, 1, asIs()), { width: 2150, height: 1624, scale: 100 }, 'a quarter more, even sides');
  eq(displaySize(store.FIT_SOME_MORE_SPACE, half, 1, asIs()), { width: 2580, height: 1950, scale: 100 }, 'half again');
  eq(displaySize(store.FIT_MORE_SPACE, half, 1, asIs()), { width: 3440, height: 2600, scale: 100 }, 'twice');
  const whole = { width: 3440, height: 1300 };
  eq(displaySize(store.FIT_LITTLE_MORE_SPACE, whole, 1, asIs()), { width: 4300, height: 1624, scale: 100 }, 'the whole display, past 4096 across');
  // A window under the smallest desktop keeps its shape, as on a phone.
  eq(displaySize(store.FIT_LITTLE_MORE_SPACE, { width: 400, height: 300 }, 1, asIs()), { width: 640, height: 480, scale: 100 });
  // It is the window's, as Fit is, and no size is named by it.
  for (const choice of [store.FIT_LITTLE_MORE_SPACE, store.FIT_SOME_MORE_SPACE]) {
    eq(followsWindow(choice, null), true, choice);
    eq(normaliseDisplay(choice), choice, 'a stored one is kept: ' + choice);
  }
  eq(displayChoiceFor(2150, 1624), null);
});

test("a touch screen is offered its one larger choice, and a computer all three", () => {
  // The phone's more space stays its one (docs/design/2026-12-08-a-zoom-of-
  // the-desktops-own-pixels.md, 8); a computer has the two smaller amounts
  // beside it (docs/design/2026-12-14-more-space-on-a-computer.md). A choice
  // a connection has shows wherever it is, so the list never shows nothing
  // chosen.
  const smaller = [store.FIT_LITTLE_MORE_SPACE, store.FIT_SOME_MORE_SPACE];
  for (const choice of smaller) {
    eq([store.moreSpaceHidden(choice, true, false), store.moreSpaceHidden(choice, true, true)], [true, false], 'a touch screen: ' + choice);
    eq([store.moreSpaceHidden(choice, false, false), store.moreSpaceHidden(choice, false, true)], [false, false], 'a computer: ' + choice);
  }
  eq([store.moreSpaceHidden(store.FIT_MORE_SPACE, true, false), store.moreSpaceHidden(store.FIT_MORE_SPACE, false, false)], [false, false], 'more space on both');
  eq(store.moreSpaceHidden(store.FIT_LITTLE_MORE_SPACE, undefined, false), false, 'unsaid is a computer');
  // Every other choice is not this rule's to hide.
  for (const choice of [FIT_TO_WINDOW, '1280 × 800', SPLIT, store.ALL_SCREENS]) {
    eq([store.moreSpaceHidden(choice, true, false), store.moreSpaceHidden(choice, false, false)], [false, false], choice);
  }
});

test("the More space row says what the amount chosen does: everything shrunk on a computer, the screen's shape on a touch screen", () => {
  // The effect for the person (docs/design/2026-10-19-wording.md): what a
  // quarter more, half again and twice the window a side do to what is on
  // the desktop, and what None is (docs/design/2026-12-14-more-space-on-a-computer.md, 9).
  const amounts = [FIT_TO_WINDOW, store.FIT_LITTLE_MORE_SPACE, store.FIT_SOME_MORE_SPACE, store.FIT_MORE_SPACE];
  eq(amounts.map((c) => store.sizeLine(c, false)),
     ['The desktop is the size of this window', 'Everything at 80 % of its size', 'Everything at two thirds of its size',
      'Everything at half its size']);
  eq(amounts.map((c) => store.sizeLine(c, true)),
     ['The desktop has the shape of this screen', 'Everything at 80 % of its size', 'Everything at two thirds of its size',
      'Everything at half its size, and a pinch zooms in'], 'a touch screen: its two, and the others where a connection has one');
  for (const choice of ['1280 × 800', SPLIT, store.ALL_SCREENS, undefined, null]) {
    eq([store.sizeLine(choice, false), store.sizeLine(choice, true)], ['', ''], String(choice));
  }
});

test('Desktop size draws Fit and each amount of more space as one row, Fit\'s', () => {
  for (const choice of [FIT_TO_WINDOW, store.FIT_LITTLE_MORE_SPACE, store.FIT_SOME_MORE_SPACE, store.FIT_MORE_SPACE]) {
    eq(store.sizeRow(choice), FIT_TO_WINDOW, choice);
  }
  for (const choice of [...store.FIXED_CHOICES, SPLIT, store.ALL_SCREENS]) eq(store.sizeRow(choice), choice, choice);
});

test('the More space row offers None and three amounts on a computer, None and More on a touch screen', () => {
  // In the order shown, by their short names
  // (docs/design/2026-12-14-more-space-on-a-computer.md, 9).
  eq([...store.MORE_SPACE_NAMES], [[FIT_TO_WINDOW, 'None'], [store.FIT_LITTLE_MORE_SPACE, 'A little'],
    [store.FIT_SOME_MORE_SPACE, 'Some'], [store.FIT_MORE_SPACE, 'More']]);
  const all = [FIT_TO_WINDOW, store.FIT_LITTLE_MORE_SPACE, store.FIT_SOME_MORE_SPACE, store.FIT_MORE_SPACE];
  eq(store.moreSpaceAmounts(false, FIT_TO_WINDOW), all, 'a computer');
  eq(store.moreSpaceAmounts(false, store.FIT_MORE_SPACE), all);
  eq(store.moreSpaceAmounts(true, FIT_TO_WINDOW), [FIT_TO_WINDOW, store.FIT_MORE_SPACE], 'a touch screen');
  // A connection that has a computer's amount keeps it offered, so the row
  // never shows nothing chosen.
  eq(store.moreSpaceAmounts(true, store.FIT_SOME_MORE_SPACE), [FIT_TO_WINDOW, store.FIT_SOME_MORE_SPACE, store.FIT_MORE_SPACE]);
});

test('an amount of more space says it is softer where the screen shows its desktop shrunk or enlarged', () => {
  // `shown` is how many of this screen's pixels show each of the desktop's
  // (the maintainer's ask of 2026-12-14, after a display at 100 % showed
  // every amount soft: docs/design/2026-12-14-more-space-on-a-computer.md, 6).
  const lines = (shown) => [store.FIT_LITTLE_MORE_SPACE, store.FIT_SOME_MORE_SPACE, store.FIT_MORE_SPACE].map((c) => store.sizeLine(c, false, shown));
  const plain = ['Everything at 80 % of its size', 'Everything at two thirds of its size', 'Everything at half its size'];
  const softer = plain.map((line) => line + ' and softer on this screen');
  eq(lines(1), plain, 'a pixel of the screen to each of the desktop\'s: pixel for pixel');
  eq(lines(undefined), plain, 'nothing known: nothing claimed');
  eq(lines(null), plain);
  eq(lines(0.8), softer, 'a display at 100 % a quarter more: each pixel shrunk to 0.8');
  eq(lines(0.914), softer, 'a display at 200 % a quarter more at 175 %: shrunk a little, still softer');
  eq(lines(0.995), plain, 'a pixel short over a window, rounding alone, is no shrink');
  eq(lines(1 / 0.95), plain, 'enlarged by a twentieth, which the density steps take as sharp');
  eq(lines(1.6), softer, 'full resolution off at 200 %: enlarged, softer');
  eq([store.FIT_LITTLE_MORE_SPACE, store.FIT_MORE_SPACE].map((c) => store.sizeLine(c, true, 0.5)),
     ['Everything at 80 % of its size', 'Everything at half its size, and a pinch zooms in'], 'a touch screen says nothing of it');
  eq(store.sizeLine(FIT_TO_WINDOW, false, 0.5), 'The desktop is the size of this window', 'nor does None');
});

test('fit takes the viewport it is given', () => {
  const pixels = asIs();
  eq(displaySize(FIT_TO_WINDOW, { width: 1600, height: 900 }, 1, pixels), { width: 1600, height: 900, scale: 100 });
  eq(pixels.calls, [[1600, 900, 1]]);
});

test('the ratio goes to core as the page read it, never as a percent', () => {
  // R3: core takes devicePixelRatio as the fraction it stands for, so 2/3
  // is 2/3 and not 0.67. A ratio that is no display's goes as it is too:
  // core reads it as 1, and the page has no rule of its own for it.
  for (const ratio of [2, 2 / 3, 4 / 3, 1.1, 0.9, 1, undefined, NaN, 0, -1]) {
    for (const choice of [FIT_TO_WINDOW, '1024 × 768']) {
      const pixels = asIs();
      displaySize(choice, { width: 800, height: 600 }, ratio, pixels);
      eq(pixels.calls.length, 1, choice + ' at ' + ratio);
      if (!Object.is(pixels.calls[0][2], ratio)) throw new Error(`${choice} at ${ratio}: core got ${pixels.calls[0][2]}`);
    }
  }
});

test('the scale is core\'s answer\'s', () => {
  const pixels = fakePixels(() => ({ width: 2560, height: 1600, scale: 200 }));
  eq(displaySize('1280 × 800', null, 2, pixels), { width: 2560, height: 1600, scale: 200 });
});

test('fit rounds down to an even size', () => {
  // A desktop of an odd width is not representable in H.264's 4:2:0 chroma
  // planes, and a server that pads to even leaves the mouse on a different
  // grid from the picture. Core rounds to the nearest device pixel (D1),
  // and the page's even rounding goes on top of what it answers.
  eq(displaySize(FIT_TO_WINDOW, { width: 1439, height: 901 }, 1, asIs()), { width: 1438, height: 900, scale: 100 });
  const odd = fakePixels(() => ({ width: 1583, height: 991 }));
  eq(displaySize(FIT_TO_WINDOW, { width: 1439, height: 901 }, 1.1, odd), { width: 1582, height: 990, scale: 100 });
});

test('the page rounds nothing before core: 585 CSS px at 110% is core\'s 644', () => {
  // Pinned on purpose where it used to be 642: the page's own rounding down
  // was the copy D1 retired. Core's answer for it is pinned in canvas.rs;
  // here the page hands over the whole CSS size and keeps an even answer.
  const core = fakePixels(() => ({ width: 644, height: 644, scale: 110 }));
  eq(displaySize(FIT_TO_WINDOW, { width: 585, height: 585 }, 1.1, core), { width: 644, height: 644, scale: 110 });
  eq(core.calls, [[585, 585, 1.1]]);
});

test('fit stays inside what the protocol and a desktop can carry', () => {
  // desktopWidth and desktopHeight are 16-bit (MS-RDPBCGR 2.2.1.3.2), and a
  // window too small to hold a desktop still has to produce a usable one.
  // Core holds a side only to a session's u16, so the floor and the ceiling
  // are the page's, applied to its answer.
  eq(displaySize(FIT_TO_WINDOW, { width: 40, height: 20 }, 1, asIs()), { width: 640, height: 480, scale: 100 });
  eq(displaySize(FIT_TO_WINDOW, { width: 99999, height: 99999 }, 1, asIs()), { width: 8192, height: 8192, scale: 100 });
  // 1024 x 768 at 25% is 256 x 192 in core, and the page's floor after it.
  const quarter = fakePixels(() => ({ width: 256, height: 192 }));
  eq(displaySize('1024 × 768', null, 0.25, quarter), { width: 640, height: 480, scale: 100 });
  const huge = fakePixels(() => ({ width: 65535, height: 9601, scale: 500 }));
  eq(displaySize('1920 × 1080', null, 5, huge), { width: 8192, height: 8192, scale: 500 });
});

// ── A touch screen's density ───────────────────────────────────────────────
// docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md: how many
// pixels a touch screen's desktop is asked for to each pixel of what it looks
// like. The measure is core's (the wasm's desktop_density); the steps, the
// bound and when a step is given up are the page's, held here.

test("a touch screen's density is the least step that leaves the picture no more than a twentieth short", () => {
  const looks = { width: 640, height: 856 };
  // 1176 of the display's pixels over 640 of the desktop's: 1.75 leaves the
  // picture a twentieth short, which is taken as sharp; 1.85 is past that.
  eq(store.densityFor(1.8375, null, looks), 1.75);
  eq(store.densityFor(1.75, null, looks), 1.75);
  eq(store.densityFor(1.85, null, looks), 2);
  // A desktop with more pixels than the display shows of it is asked as it is.
  eq(store.densityFor(0.92, null, { width: 1280, height: 800 }), 1);
  eq(store.densityFor(1.05, null, looks), 1);
  eq(store.densityFor(1.06, null, looks), 1.25);
  // Every step is one a Windows server has, least first.
  eq(store.DENSITY_STEPS, [1, 1.25, 1.5, 1.75, 2, 2.25, 2.5, 3, 3.5, 4, 4.5, 5]);
});

test("a touch screen's desktop is asked for no more pixels than a 4K screen has", () => {
  eq(store.DENSE_PIXELS_MOST, 3840 * 2160);
  // 640 x 856 at 3.5 is 2240 x 2996, 6.7 million; at 4, 8.8 million.
  eq(store.densestStep({ width: 640, height: 856 }), 3.5);
  eq(store.densestStep({ width: 1280, height: 800 }), 2.5);
  eq(store.densestStep({ width: 1920, height: 1080 }), 2, 'the bound itself is within it');
  eq(store.densestStep({ width: 3840, height: 2400 }), 1, 'never under the desktop as it is');
  // A zoom past the bound is the densest step, whatever it would take.
  eq(store.densityFor(7, null, { width: 640, height: 856 }), 3.5);
  eq(store.densityFor(7, null, { width: 1280, height: 800 }), 2.5);
});

test('a density running is kept until the picture is short of it or a quarter past it', () => {
  const looks = { width: 640, height: 856 };
  // Zoomed in: the step the zoom needs.
  eq(store.densityFor(3.3, 1.75, looks), 3.5);
  // Zoomed back out: what is shown needs far fewer pixels, so they are let go.
  eq(store.densityFor(1.69, 3.5, looks), 1.75);
  // A little under the step running is no reason for the remote desktop to
  // draw itself again: 1.9 would be 2, and 2.25 is not a quarter more.
  eq(store.densityFor(1.9, 2.25, looks), 2.25);
  eq(store.densityFor(1.8, 2.25, looks), 1.75, 'a quarter more a side is');
  // The running step is kept where nothing can be measured.
  for (const none of [0, NaN, undefined, -1]) {
    eq(store.densityFor(none, 2.5, looks), 2.5, String(none));
    eq(store.densityFor(none, null, looks), 1, String(none));
  }
});

test('a dense desktop is what it looks like at the ratio, under the same policy', () => {
  const core = fakePixels((width, height, ratio) => ({ width: Math.round(width * ratio), height: Math.round(height * ratio), scale: Math.round(ratio * 100) }));
  eq(store.denseSize({ width: 640, height: 856 }, 1.75, core), { width: 1120, height: 1498, scale: 175 });
  eq(core.calls, [[640, 856, 1.75]]);
  // Even sides, as every desktop the page asks for has.
  eq(store.denseSize({ width: 642, height: 858 }, 1.25, core), { width: 802, height: 1072, scale: 125 });
  eq(store.denseSize({ width: 1280, height: 800 }, 1, asIs()), { width: 1280, height: 800, scale: 100 });
});

test('an unreadable choice falls back to the default size', () => {
  for (const junk of ['', 'enormous', null, undefined, 7, {}]) {
    const pixels = asIs();
    eq(displaySize(junk, { width: 1600, height: 900 }, 1, pixels), { width: 1280, height: 800, scale: 100 }, String(junk));
    eq(pixels.calls, [[1280, 800, 1]], String(junk));
  }
});

test('a viewport the page could not measure falls back too', () => {
  // A fraction among them: the page measures whole CSS px (innerWidth), and
  // desktop_pixels refuses anything else, which on the way to a connection
  // the user asked for would be an error where a size will do.
  for (const bad of [null, undefined, {}, { width: 0, height: 0 }, { width: NaN, height: 900 },
                     { width: -5, height: 900 }, { width: 1439.5, height: 900 }, { width: 2 ** 32, height: 900 }]) {
    const pixels = asIs();
    eq(displaySize(FIT_TO_WINDOW, bad, 1, pixels), { width: 1280, height: 800, scale: 100 }, JSON.stringify(bad));
    eq(pixels.calls, [[1280, 800, 1]], JSON.stringify(bad));
  }
});

// ── Saved connections ──────────────────────────────────────────────────────

/// The four settings that moved from the prefs into each entry, at their
/// defaults (docs/design/2026-10-26-island.md, Settings).
const ENTRY_MOVED = Object.freeze({ reconnect: true, filesClearAfter: true, filesBundle: true, filesArchive: 'zip' });

/// A stored entry has exactly these keys, and a password is not among them.
const CONNECTION_KEYS = [
  'audio', 'cameraDevice', 'cameraTypes', 'clipboard', 'clipboardAuto', 'clipboardControls', 'clipboardDirection', 'clipboardLimit', 'colour',
  'density', 'display', 'domain', 'filesArchive', 'filesBundle', 'filesClearAfter', 'host', 'id', 'microphoneDevice', 'name', 'openProgram', 'port',
  'programArguments', 'programName', 'reconnect',
  'rememberSound', 'shareCamera', 'shareMicrophone', 'sharePrinter', 'soundWhole', 'startMuted', 'typing', 'usedAt', 'user', 'volume',
];

/// What a connection shares of this computer's devices, at its defaults:
/// nothing, by the browser's own choice of camera and microphone
/// (docs/design/2026-12-03-camera-microphone-and-usb.md, 11).
const ENTRY_SHARES = Object.freeze({ shareCamera: false, shareMicrophone: false, sharePrinter: false, cameraDevice: '', microphoneDevice: '', cameraTypes: Object.freeze([]),
  openProgram: false, programName: '', programArguments: '' });

function conn(over) {
  return Object.assign({
    id: 1, name: 'testhost', host: 'testhost', port: 3389, user: 'testuser',
    domain: '', display: '1280 × 800', audio: false, density: true,
    clipboard: false, clipboardDirection: 'both', clipboardAuto: false, clipboardControls: 'strip', clipboardLimit: 2,
    ...ENTRY_MOVED, typing: 'whole', usedAt: 0, colour: null, volume: 100, startMuted: false, rememberSound: true, soundWhole: true,
    ...ENTRY_SHARES,
  }, over || {});
}

test('normaliseDisplay keeps a known choice and falls back to the default', () => {
  for (const choice of DISPLAY_CHOICES) eq(normaliseDisplay(choice), choice);
  for (const junk of ['', '800 × 600', null, undefined, 7, {}]) {
    eq(normaliseDisplay(junk), DEFAULT_DISPLAY, String(junk));
  }
});

test('defaultConnections is an empty list at the current version', () => {
  eq(defaultConnections(), { v: CONNECTIONS_VERSION, items: [] });
});

test('connections survive a round trip', () => {
  const stored = { v: CONNECTIONS_VERSION, items: [conn(), conn({ id: 2, name: 'win11', host: '10.0.0.21', port: 3390, domain: 'WORKGROUP', display: 'Fit to browser window', audio: true })] };
  eq(parseConnections(serialiseConnections(stored)), stored);
});

test('parseConnections falls back to the defaults for anything unreadable', () => {
  for (const bad of [null, undefined, '', 'not json', '[]', '"testhost"', '42', '{']) {
    eq(parseConnections(bad), defaultConnections(), JSON.stringify(bad));
  }
});

test('parseConnections discards a version it does not understand', () => {
  eq(parseConnections(JSON.stringify({ v: CONNECTIONS_VERSION + 1, items: [conn()] })), defaultConnections());
  eq(parseConnections(JSON.stringify({ items: [conn()] })), defaultConnections());
});

test('parseConnections repairs a field of the wrong type and keeps the entry', () => {
  // One hand-edited field is not a reason to throw the whole list away: the
  // entry keeps what is readable and the rest becomes what the form defaults to.
  const stored = JSON.stringify({
    v: CONNECTIONS_VERSION,
    items: [{ id: 4, host: 'testhost', port: 'nope', user: 7, display: 'enormous', audio: 'yes', extra: 'ignored' }],
  });
  eq(parseConnections(stored).items, [{
    id: 4, name: 'testhost', host: 'testhost', port: DEFAULT_PORT, user: '',
    domain: '', display: DEFAULT_DISPLAY, audio: false, density: true,
    clipboard: false, clipboardDirection: 'both', clipboardAuto: false, clipboardControls: 'strip', clipboardLimit: 2,
    ...ENTRY_MOVED, typing: 'whole', usedAt: 0, colour: null, volume: 100, startMuted: true, rememberSound: true, soundWhole: true,
    ...ENTRY_SHARES,
  }]);
});

test("devicesHelp says whose the two switches are, when the devices are on, when the browser asks and what USB cannot carry", () => {
  // docs/design/2026-12-03-camera-microphone-and-usb.md, 11.
  const paras = store.devicesHelp();
  eq(paras.length, 4);
  eq([/remembered for this connection/.test(paras[0]), /you have not used before starts with neither/.test(paras[0])], [true, true], 'the connection\'s, and never a new one\'s');
  eq([/only while an application there uses them, and for a moment as you turn a switch on/.test(paras[1]), /mark while anything is shared, with a light while it is in use/.test(paras[1])], [true, true]);
  eq(/The browser asks before a camera or a microphone is first used/.test(paras[2]), true);
  eq([/one session at a time/.test(paras[3]), /cannot share a smart card reader/.test(paras[3])], [true, true]);
  // Sentences each with a full stop, no semicolon chains (the wording design).
  eq(paras.filter((p) => !p.endsWith('.') || p.includes(';')), []);
});

test('a connection remembers whether what is printed there comes here, off unless stored on', () => {
  // docs/design/2026-12-27-printing-to-this-computer.md, 4 and 8.
  const read = (v) => normaliseConnection({ host: 'testhost', sharePrinter: v }).sharePrinter;
  eq([read(true), read(undefined)], [true, false]);
  for (const junk of ['true', 1, {}, null]) eq(read(junk), false, JSON.stringify(junk));
  eq(JSON.parse(serialiseConnections({ v: CONNECTIONS_VERSION, items: [conn({ sharePrinter: true })] })).items[0].sharePrinter, true);
});

test('printerHelp says where the printer works, how paper is chosen, and that nothing opens or saves by itself', () => {
  const paras = store.printerHelp();
  eq(paras.length, 4);
  eq([/printer named remo/.test(paras[0]), /Windows 10 and 11, and Windows Server 2016 and later/.test(paras[1]), /xrdp and GNOME Remote Desktop take no printer/.test(paras[1])], [true, true, true]);
  eq(/choose A4 in the print dialog/.test(paras[2]), true);
  eq([/Nothing opens or is saved until you press/.test(paras[3]), /until the session ends/.test(paras[3])], [true, true]);
  eq(paras.filter((p) => !p.endsWith('.') || p.includes(';')), []);
});

test('folderHelp says what a shared folder gives, who can read it, for how long, and where it is', () => {
  const paras = store.folderHelp();
  eq(paras.length, 3);
  eq([/Nothing in it can be changed/.test(paras[0]), /every program on the remote desktop can read all of it/.test(paras[1]), /until you stop it or the session ends/.test(paras[1]),
      /under This PC/.test(paras[2]), /thinclient_drives/.test(paras[2]), /GNOME Remote Desktop takes no folder/.test(paras[2])], [true, true, true, true, true, true]);
  eq(paras.filter((p) => !p.endsWith('.') || p.includes(';')), []);
});

test("Statistics' Devices says how much of a shared folder was read, never what", () => {
  const rows = store.statisticsGroups({ devices: { folder: { state: 'Shared, read-only', files: 12, folders: 3, bytes: 84998 } } }, {})
    .find((g) => g.title === 'Devices').rows.map((r) => r.key + '=' + r.value);
  eq(rows, ['Folder=Shared, read-only', 'Files opened / folders listed=12 / 3', 'Read from the folder=83.0 KiB']);
});

test("Statistics' Devices says whether the printer is there and how much came, never what", () => {
  const rows = store.statisticsGroups({ devices: { printer: { state: 'Print to the printer named remo on the remote desktop', prints: 2, bytes: 84998 } } }, {})
    .find((g) => g.title === 'Devices').rows.map((r) => r.key + '=' + r.value);
  eq(rows, ['Printer=Print to the printer named remo on the remote desktop', 'Prints received=2, 83.0 KiB']);
});

test('a connection remembers whether it shares the camera and the microphone, and which, off unless stored on', () => {
  // docs/design/2026-12-03-camera-microphone-and-usb.md, 11: the two
  // switches of Settings' Devices are the connection's, as the person left
  // them, and so is the camera and the microphone chosen, by the id the
  // browser gives each (Media Capture and Streams 9.2.1, deviceId), '' the
  // browser's own choice.
  const read = (fields) => { const e = normaliseConnection({ host: 'testhost', ...fields }); return [e.shareCamera, e.shareMicrophone, e.cameraDevice, e.microphoneDevice]; };
  eq(read({}), [false, false, '', ''], 'absent: nothing shared');
  eq(read({ shareCamera: true, shareMicrophone: true, cameraDevice: 'a1b2c3', microphoneDevice: 'default' }), [true, true, 'a1b2c3', 'default'], 'kept');
  // Only the exact true shares: an entry saved before the field, a
  // hand-edited value, anything else is off, the safe reading.
  for (const junk of ['true', 1, 'yes', {}, [], null]) eq(read({ shareCamera: junk, shareMicrophone: junk }).slice(0, 2), [false, false], JSON.stringify(junk));
  // An id is what a browser gives: printable characters with no blank, at
  // most 256 of them. Anything else is the browser's own choice.
  const id = (v) => normaliseConnection({ host: 'testhost', cameraDevice: v, microphoneDevice: v }).cameraDevice;
  eq([id('E3B0c442/98fc+1c1==')], ['E3B0c442/98fc+1c1=='], 'hex or base64');
  eq([id('x'.repeat(256)).length, id('x'.repeat(257))], [256, ''], 'at most 256');
  eq([id('two words'), id('line\nbreak'), id('é'), id(7), id(null), id({}), id('')], ['', '', '', '', '', '', ''], 'nothing else');
  const stored = JSON.parse(serialiseConnections({ v: CONNECTIONS_VERSION, items: [conn({ shareCamera: true, cameraDevice: 'cam-a' })] })).items[0];
  eq([stored.shareCamera, stored.shareMicrophone, stored.cameraDevice, stored.microphoneDevice], [true, false, 'cam-a', ''], 'written with the entry');
  // What the camera gave when it was last read, each size as its width,
  // height and frames a second, so that a sign-in can offer it without
  // turning it on: whole numbers within what a camera gives, at most 8
  // sizes, or none of it.
  const types = (v) => normaliseConnection({ host: 'testhost', cameraTypes: v }).cameraTypes;
  eq(types([[1280, 720, 30], [640, 360, 30]]), [[1280, 720, 30], [640, 360, 30]], 'kept');
  eq([types(undefined), types('1280x720'), types([]), types([[1280, 720]]), types([[1280, 720, 30], [0, 0, 0]]), types([[1280.5, 720, 30]]),
      types([[9000, 720, 30]]), types([[1280, 720, 500]]), types([['1280', 720, 30]]), types(Array.from({ length: 9 }, () => [640, 480, 30]))],
     [[], [], [], [], [], [], [], [], [], []], 'anything else: none, and the camera is read again');
  const mine = [[1280, 720, 30]];
  eq(normaliseConnection({ host: 'testhost', cameraTypes: mine }).cameraTypes === mine, false, 'a copy, never the list handed in');
});

// ── The Island: what a connection remembers (docs/design/2026-10-26-island.md, Settings) ──

test('an entry keeps when its last session went live and its colour, neither of them secret', () => {
  const read = (fields) => { const e = normaliseConnection({ host: 'testhost', ...fields }); return [e.usedAt, e.colour]; };
  eq(read({}), [0, null], 'absent: never used, no colour picked');
  eq(read({ usedAt: 1793030000000, colour: 11 }), [1793030000000, 11], 'kept');
  eq(read({ colour: 0 }), [0, 0], 'the first colour is a colour');
  eq(read({ usedAt: -5, colour: 16 }), [0, null], 'out of range');
  eq(read({ usedAt: '1793030000000', colour: '3' }), [0, null], 'the wrong types');
  eq(read({ usedAt: 1.5, colour: 2.5 }), [0, null], 'not whole');
});

test('byRecentUse puts the entry used most recently first, and those never used after in the order they were saved', () => {
  const items = [conn({ id: 1, usedAt: 100 }), conn({ id: 2 }), conn({ id: 3, usedAt: 300 }), conn({ id: 4 })];
  eq(store.byRecentUse(items).map((e) => e.id), [3, 1, 2, 4]);
  eq(items.map((e) => e.id), [1, 2, 3, 4], 'the list itself is left as it was');
  eq(store.byRecentUse(null), [], 'nothing');
});

test('a connection opens one program only where it says so, and keeps its name when it does not (docs/design/2026-12-28-one-program-in-the-tab.md, 5)', () => {
  const read = (over) => normaliseConnection({ host: 'testhost', ...over });
  eq([read({}).openProgram, read({ openProgram: 'yes' }).openProgram, read({ openProgram: true }).openProgram], [false, false, true]);
  eq(read({ programName: 'notepad', programArguments: 'a.txt' }).programName, 'notepad', 'kept while off');
  eq([read({ programName: 7 }).programName, read({ programName: 'a\0b' }).programName, read({ programName: 'a'.repeat(259) }).programName], ['', '', ''],
     'what core would refuse is no name');
  const asked = (over) => store.programAsked({ openProgram: true, display: 'Fit to browser window', programName: 'notepad', programArguments: '', ...over });
  eq(asked({ programArguments: ' a.txt ' }).program, { name: 'notepad', arguments: 'a.txt' });
  eq(asked({ openProgram: false }), { program: null, error: '', line: '', warn: false }, 'the whole desktop');
  // Two windows have no one program to fill them.
  for (const display of [store.TWO_MONITORS, store.ALL_SCREENS]) {
    const two = asked({ display, programName: '' });
    eq([two.program, two.error, two.warn], [null, '', true], display);
  }
  for (const programName of ['', ' ', '||']) {
    const none = asked({ programName });
    eq([none.program, none.error !== ''], [null, true], 'Connect asks for a name');
  }
});

test('a program is called by its short name or its file', () => {
  for (const [name, title] of [['notepad', 'notepad'], ['||notepad', 'notepad'], ['Word 2026', 'Word 2026'],
    ['C:\\Windows\\System32\\Notepad.EXE', 'Notepad'], [' ', ''], ['||', ''], [undefined, '']]) {
    eq(store.programTitle(name), title);
  }
});

test("newEntrySettings is the last-used entry's settings, never what names a computer", () => {
  // Decision 3: a new connection starts with the settings of the one used last.
  const items = [conn({ id: 1, usedAt: 100, display: 'Fit to browser window' }),
    conn({ id: 2, usedAt: 200, host: 'other', name: 'Other', user: 'me', domain: 'CORP', audio: true, clipboard: true,
      clipboardDirection: 'to-local', colour: 5 })];
  const d = store.newEntrySettings(items);
  eq(Object.keys(d), ['display', 'audio', 'volume', 'startMuted', 'rememberSound', 'soundWhole', 'density', 'clipboard', 'clipboardDirection', 'clipboardAuto', 'clipboardControls',
    'clipboardLimit', 'reconnect', 'filesClearAfter', 'filesBundle', 'filesArchive', 'typing', 'shareCamera', 'shareMicrophone', 'sharePrinter', 'cameraDevice', 'microphoneDevice', 'cameraTypes',
    'openProgram', 'programName', 'programArguments'],
     'the settings, and no name, target, domain, colour or id');
  eq([d.display, d.audio, d.clipboard, d.clipboardDirection], ['1280 × 800', true, true, 'to-local'], "the last one's");
  const fresh = normaliseConnection({});
  eq(store.newEntrySettings([]), Object.fromEntries(Object.keys(d).map((k) => [k, fresh[k]])), 'nothing saved: the defaults');
  // A new connection carries volume and start-muted too, so the card does
  // not fall to the range input's midpoint (the bug the session Volume
  // slider surfaced: volume read 50, not the 100 default).
  eq(store.newEntrySettings([]).volume, 100, 'a new connection is full volume, not the range midpoint');
  eq(store.newEntrySettings([]).startMuted, true, 'and muted until the person turns the sound on');
  // A new connection's first session is muted whatever the last one's was
  // left as, and takes Remember the volume as a setting
  // (docs/design/2026-11-10-sound-page-volume-password-notices.md, 2).
  const left = store.newEntrySettings([conn({ id: 1, usedAt: 5, startMuted: false, rememberSound: false })]);
  eq([left.startMuted, left.rememberSound], [true, false], 'first session muted; the switch carried');
  eq(store.newEntrySettings([conn({ id: 1, usedAt: 5, soundWhole: false })]).soundWhole, false, 'Keep sound whole carried as well');
  // A new connection never starts with this computer's camera or
  // microphone shared, whatever the last one shares: a computer connected
  // to for the first time is given neither until the person turns it on
  // there. Which camera and microphone they use is carried, as a setting is
  // (docs/design/2026-12-03-camera-microphone-and-usb.md, 11).
  const shares = store.newEntrySettings([conn({ id: 1, usedAt: 5, shareCamera: true, shareMicrophone: true, cameraDevice: 'cam-a', microphoneDevice: 'mic-b' })]);
  eq([shares.shareCamera, shares.shareMicrophone, shares.cameraDevice, shares.microphoneDevice], [false, false, 'cam-a', 'mic-b'], 'never shared from the start');
  eq(store.newEntrySettings([conn({ id: 1, usedAt: 5, sharePrinter: true })]).sharePrinter, false, 'nor printing here');
  const programs = store.newEntrySettings([conn({ id: 1, usedAt: 5, openProgram: true, programName: 'notepad', programArguments: 'a.txt' })]);
  eq([programs.openProgram, programs.programName, programs.programArguments], [false, '', ''], "nor another computer's program");
  // Never used, the newest saved is the last one.
  eq(store.newEntrySettings([conn({ id: 1 }), conn({ id: 2, audio: true })]).audio, true, 'the newest');
});

test('recordLive stores a typed target when its session goes live, named by its host, with the settings it ran with', () => {
  // Decision 1: an attempt that never went live stores nothing, since the
  // page calls this only at go-live.
  const ran = { host: 'typed.example', port: 3390, user: 'me', domain: 'CORP', display: 'Fit to browser window', audio: true,
    density: false, clipboard: true, clipboardDirection: 'to-remote', clipboardAuto: false, clipboardControls: 'keep',
    password: 'hunter2' };
  const { items, entry } = store.recordLive([conn()], ran, 1793030000000);
  eq(items.length, 2, 'one more');
  eq(entry, normaliseConnection({ ...ran, id: 2, name: 'typed.example', usedAt: 1793030000000 }), 'named by its host, used now');
  eq([items[1] === entry, items[0]], [true, conn()], 'appended, the others as they were');
  eq(JSON.stringify(items).includes('hunter2'), false, 'no password');
});

test("newConnectionColour: the theme's colour, else the nearest no saved connection uses, the cooler side first", () => {
  // docs/design/2026-11-11-theme-coloured-connections.md.
  eq(store.THEME_HUES, { moss: 5, adwaita: 11, silver: 11, steel: 10, graphite: null, plum: 13 }, "each theme's colour; Graphite's accent has no hue");
  eq(store.THEMES.filter((t) => !(t in store.THEME_HUES)), [], 'every theme named');
  eq(store.newConnectionColour('adwaita', []), 11, 'nothing saved: the theme\'s own');
  const coloured = (...cs) => cs.map((colour, k) => conn({ id: k + 1, colour }));
  eq(store.newConnectionColour('adwaita', coloured(11)), 10, 'the theme\'s taken: one step cooler');
  eq(store.newConnectionColour('adwaita', coloured(11, 10)), 12, 'then one step warmer');
  eq(store.newConnectionColour('adwaita', coloured(11, 10, 12)), 9, 'then two steps cooler');
  eq(store.newConnectionColour('moss', coloured(5, 4, 6, 3, 7)), 2, 'Moss the same way');
  eq(store.newConnectionColour('plum', coloured(...Array.from({ length: 16 }, (_, k) => k))), 13, 'all sixteen in use: the theme\'s own');
  // A connection never coloured by hand counts by the colour its id gives.
  const fromId = conn({ id: 1, colour: null });
  eq(store.connectionColour(fromId), 10, 'id 1 is colour 10');
  eq(store.newConnectionColour('steel', [fromId]), 9, "its id's colour taken too");
  eq([store.newConnectionColour('graphite', []), store.newConnectionColour(undefined, []), store.newConnectionColour('nonsense', [])], [null, null, null],
     'no hue to match: none, its id deciding as before');
});

test("recordLive keeps a new connection's colour, the theme's nearest free one, and leaves a saved one's as it was", () => {
  const ran = { host: 'typed.example', user: 'me' };
  eq(store.recordLive([], ran, 1, undefined, 'plum').entry.colour, 13, 'the theme\'s own, kept');
  eq(store.recordLive([conn({ id: 1, colour: 13 })], ran, 1, undefined, 'plum').entry.colour, 12, 'the nearest free one');
  eq([store.recordLive([], ran, 1, undefined, 'graphite').entry.colour, store.recordLive([], ran, 1).entry.colour], [null, null],
     'Graphite, or no theme: none, the id deciding');
  const held = conn({ id: 1, host: 'typed.example', user: 'me', colour: null });
  eq(store.recordLive([held], ran, 9, undefined, 'plum').entry.colour, null, 'a saved connection keeps the colour it had');
});

test("recordLive marks the entry that holds the target used, and leaves its settings to what was stored as they changed", () => {
  const items = [conn({ id: 1 }), conn({ id: 2, host: 'other', name: 'Other', user: 'me', audio: true })];
  const ran = conn({ id: 0, host: 'other', user: 'me', audio: false });
  const r = store.recordLive(items, ran, 5000);
  eq([r.items.length, r.entry.id, r.entry.usedAt, r.entry.audio, r.entry.name], [2, 2, 5000, true, 'Other'], 'used now, nothing else');
  eq(items[1].usedAt, 0, 'the list passed in is left as it was');
  // A host's name is the same in any case (RFC 4343); the user and port are
  // part of what a target is, so another user is another entry.
  eq(store.recordLive(items, { ...ran, host: 'OTHER' }, 6000).entry.id, 2, "the host's case");
  const admin = store.recordLive(items, { ...ran, user: 'admin' }, 7000);
  eq([admin.items.length, admin.entry.id, admin.entry.user], [3, 3, 'admin'], 'another user');
  eq(store.recordLive(items, { ...ran, port: 3390 }, 8000).items.length, 3, 'another port');
});

test('entryFor is the saved connection a target calls, by the rule going live records it by, however the field spells it', () => {
  // R4-06 (docs/audit/2026-11-06-release-review/): the card chose by the
  // spelling connectionAddress writes, going live by meaning, so a target
  // typed with :3389, a host in another case or a DOMAIN\ ran as a new
  // connection and was recorded as the saved one.
  const items = [conn({ id: 1, host: 'work.example', user: 'alice' }), conn({ id: 2, host: 'home.example', user: 'bob', port: 3390 })];
  const at = (text) => (store.entryFor(items, store.parseTarget(text)) || {}).id || null;
  eq(['alice@work.example', 'alice@work.example:3389', 'alice@WORK.Example', 'CORP\\alice@work.example', ' alice@work.example '].map(at),
     [1, 1, 1, 1, 1], 'as written, with the default port, the host in any case, a domain before the user, spaces around');
  eq(['bob@home.example:3390', 'bob@home.example', 'Alice@work.example', 'alice@work.example:3390', 'work.example', 'alice@'].map(at),
     [2, null, null, null, null, null], 'its own port; another port, user (a user is its own) or no host is none');
  eq([store.entryFor(items, { error: 'x' }), store.entryFor(null, store.parseTarget('alice@work.example')), store.entryFor(items, null)],
     [null, null, null], 'a target that does not read, or no list');
  // recordLive holds the same entry as used.
  eq(store.recordLive(items, { ...store.parseTarget('alice@WORK.example:3389'), display: '1280 × 800' }, 5000).entry.id, 1, 'going live, the same one');
});

test('targetKey is one string for one connection, by the rule that tells connections apart', () => {
  // R1-42 (docs/audit/2026-11-06-release-review/): the page keeps what it
  // asked the browser per connection, and a key that changed once a typed
  // target was saved asked again.
  const key = (text) => store.targetKey(store.parseTarget(text));
  const work = key('alice@work.example');
  eq(['alice@work.example:3389', 'alice@WORK.example', 'CORP\\alice@work.example'].map(key), [work, work, work], 'its spellings');
  eq(store.targetKey(conn({ host: 'Work.Example', user: 'alice', port: 3389 })), work, 'a saved entry calling it');
  eq(['Alice@work.example', 'alice@work.example:3390', 'bob@work.example'].map((t) => key(t) === work), [false, false, false], 'another user or port');
  // A user principal name has an @ of its own, and an IPv6 host colons.
  eq([key('a@b@c') === key('a@b@c'), store.targetKey({ user: 'a@b', host: 'c' }) === store.targetKey({ user: 'a', host: 'b@c' }),
      store.targetKey({ host: 'fe80::1', port: 3389 }) === store.targetKey({ host: 'fe80::1:3389' })], [true, false, false], 'never two in one');
});

test('chipsShown is the card\'s chips: at most `max`, the most recently used first, the chosen one always among them', () => {
  const items = [1, 2, 3, 4, 5, 6, 7, 8].map((id) => conn({ id, usedAt: id * 100 }));
  eq(store.chipsShown(items, 8, 6).map((e) => e.id), [8, 7, 6, 5, 4, 3], 'the newest six, the chosen among them');
  eq(store.chipsShown(items, 1, 6).map((e) => e.id), [1, 8, 7, 6, 5, 4], 'an older chosen one takes the first place');
  eq(store.chipsShown(items, null, 4).map((e) => e.id), [8, 7, 6, 5], 'four on a phone');
  eq(store.chipsShown(items.slice(0, 2), 1, 6).map((e) => e.id), [2, 1], 'fewer than the room: all, in order of use');
});

test('usedWords says when an entry was last used, by calendar day, and nothing for never', () => {
  // Local days, as the person reads them: built from local dates so the
  // test holds in any timezone.
  const at = (d, h) => new Date(2026, 9, d, h).getTime();
  const now = at(26, 9);
  eq(store.usedWords(at(26, 1), now), 'Used today');
  eq(store.usedWords(at(25, 23), now), 'Used yesterday');
  eq(store.usedWords(at(23, 12), now), 'Used 3 days ago');
  eq(store.usedWords(new Date(2026, 8, 30, 12).getTime(), now), 'Used 26 days ago', 'across a month');
  eq(store.usedWords(0, now), '', 'never');
  eq(store.usedWords(at(27, 1), now), 'Used today', 'a clock set back: not "in the future"');
});

test("connectionColour is the colour picked, or one taken from the entry's id, never changing and different for neighbours", () => {
  eq(store.COLOUR_COUNT, 16);
  eq(store.connectionColour(conn({ id: 3, colour: 11 })), 11, 'picked');
  eq(store.connectionColour(conn({ id: 3, colour: 0 })), 0, 'the first colour picked');
  const taken = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16].map((id) => store.connectionColour(conn({ id })));
  eq(new Set(taken).size, 16, 'sixteen entries in a row, sixteen colours');
  eq(store.connectionColour(conn({ id: 3 })), store.connectionColour(conn({ id: 3, name: 'renamed' })), 'the id, not the name');
  for (const odd of [null, undefined, {}]) eq(Number.isInteger(store.connectionColour(odd)), true, 'something to draw for ' + JSON.stringify(odd));
});

test('savedMatches finds entries by name or target, in any case, and all for nothing typed', () => {
  const items = [conn({ id: 1, name: 'Workstation' }), conn({ id: 2, name: 'Lab VM 18', host: 'lab-vm-18.example.com', user: 'me' }),
    conn({ id: 3, name: 'Build box', host: 'build.example.com' })];
  eq(store.savedMatches(items, '').map((e) => e.id), [1, 2, 3], 'nothing typed');
  eq(store.savedMatches(items, '  vm 18 ').map((e) => e.id), [2], 'by name, trimmed and in any case');
  eq(store.savedMatches(items, 'EXAMPLE.COM').map((e) => e.id), [2, 3], 'by target');
  eq(store.savedMatches(items, 'me@lab').map((e) => e.id), [2], 'as the field writes it');
  eq(store.savedMatches(items, 'nothing like it'), [], 'none');
});

test('an entry without an id never takes a later entry\'s explicit one (BR-21)', () => {
  const stored = JSON.stringify({ v: CONNECTIONS_VERSION, items: [{ host: 'a' }, { id: 1, host: 'b' }] });
  eq(parseConnections(stored).items.map((e) => [e.host, e.id]), [['a', 2], ['b', 1]]);
  // A duplicate keeps the first of its id, and the gap-filling skips both.
  const dup = JSON.stringify({ v: CONNECTIONS_VERSION, items: [{ host: 'a' }, { id: 1, host: 'b' }, { id: 1, host: 'c' }, { id: 2, host: 'd' }] });
  eq(parseConnections(dup).items.map((e) => [e.host, e.id]), [['a', 3], ['b', 1], ['c', 4], ['d', 2]]);
});

test('an entry with no name is named after its host', () => {
  eq(normaliseConnection({ host: 'testhost' }).name, 'testhost');
  eq(normaliseConnection({ name: '   ', host: 'testhost' }).name, 'testhost');
  eq(normaliseConnection({ name: 'work box', host: 'testhost' }).name, 'work box');
});

test('a port outside what the protocol carries falls back', () => {
  // The port is half of the target the proxy resolves and allowlists, so a
  // value that is not a port at all must not reach it.
  for (const bad of [0, -1, 65536, 1.5, '', 'ssh', null, NaN]) {
    eq(normaliseConnection({ host: 'testhost', port: bad }).port, DEFAULT_PORT, String(bad));
  }
  eq(normaliseConnection({ host: 'testhost', port: '3390' }).port, 3390);
  eq(normaliseConnection({ host: 'testhost', port: 65535 }).port, 65535);
});

test('parseConnections drops an entry with no host', () => {
  // Nothing can be done with it: the card cannot connect and the row would
  // read "  :3389 · ...". It can only come from a hand-edited key.
  const stored = JSON.stringify({
    v: CONNECTIONS_VERSION,
    items: [conn(), { id: 2, name: 'broken' }, { id: 3, name: 'blank', host: '   ' }],
  });
  eq(parseConnections(stored).items, [conn()]);
});

test('parseConnections gives every entry an id of its own', () => {
  // lastUsed and every row action address an entry by id, so a duplicated or
  // junk id would edit or delete the wrong connection.
  const stored = JSON.stringify({
    v: CONNECTIONS_VERSION,
    items: [
      { id: 2, host: 'a' }, { id: 2, host: 'b' }, { id: 'x', host: 'c' }, { host: 'd' },
    ],
  });
  const ids = parseConnections(stored).items.map((it) => it.id);
  eq(ids.length, 4);
  eq(new Set(ids).size, 4, 'ids are unique');
  for (const id of ids) {
    if (!Number.isInteger(id) || id < 1) throw new Error('not a usable id: ' + id);
  }
});

test('parseConnections survives items that are not a list, or not objects', () => {
  eq(parseConnections(JSON.stringify({ v: CONNECTIONS_VERSION, items: 'testhost' })), defaultConnections());
  eq(parseConnections(JSON.stringify({ v: CONNECTIONS_VERSION, items: [null, 7, 'x', []] })).items, []);
});

test('serialiseConnections writes the known keys and nothing else', () => {
  const out = JSON.parse(serialiseConnections({
    v: CONNECTIONS_VERSION, items: [conn({ token: 'abc' })], extra: 'ignored',
  }));
  eq(Object.keys(out).sort(), ['items', 'v']);
  eq(Object.keys(out.items[0]).sort(), CONNECTION_KEYS);
});

test('no serialised connection carries a password, whatever is passed in', () => {
  // The one property this key has to hold: the card clears Password when an
  // entry is chosen, and nothing here may put one back.
  const hostile = [
    conn({ password: 'hunter2' }),
    conn({ pass: 'hunter2' }),
    conn({ credentials: { password: 'hunter2' } }),
    conn({ name: 'password' }),
    { host: 'testhost', password: 'hunter2' },
  ];
  for (const item of hostile) {
    const items = JSON.parse(serialiseConnections({ v: CONNECTIONS_VERSION, items: [item] })).items;
    eq(Object.keys(items[0]).sort(), CONNECTION_KEYS, JSON.stringify(item));
  }
});

test('nextConnectionId is one past the highest in use', () => {
  eq(nextConnectionId([]), 1);
  eq(nextConnectionId([conn({ id: 1 }), conn({ id: 7 }), conn({ id: 3 })]), 8);
  // A hole left by a delete is not reused: an id that came back would point
  // lastUsed at a connection the user never chose.
  eq(nextConnectionId([conn({ id: 4 })]), 5);
});

test('a connection id is never given again, the highest a delete left free included', () => {
  // T1-17 of docs/audit/2026-11-06-release-review/: one past the highest in
  // use gave a deleted highest id to the next new connection, so another
  // tab's live session, still holding that id, wrote into it.
  const two = { v: CONNECTIONS_VERSION, items: [conn({ id: 1 }), conn({ id: 2, name: 'work', host: 'work' })] };
  const left = parseConnections(serialiseConnections(store.withItems(two, removeConnection(two.items, 2))));
  eq([left.items.map((e) => e.id), left.next], [[1], 3], 'the mark kept through storage');
  eq(nextConnectionId(left.items, left.next), 3);
  const made = store.recordLive(left.items, { host: 'lab.example', user: 'eve', port: 3389 }, 5, left.next);
  eq(made.entry.id, 3, 'a new connection takes an id never given');
  eq(upsertConnection(left.items, { host: 'new', name: 'new' }, left.next).saved.id, 3);
  // A list whose ids say it all is stored as before, and a mark that is
  // not a count, or says less than the ids, is read as none.
  eq(JSON.parse(serialiseConnections(two)).next, undefined);
  eq(store.withItems(two, two.items), two);
  for (const next of [0, -4, 2, 1.5, '9', null, 2 ** 60]) {
    eq(parseConnections(JSON.stringify({ v: CONNECTIONS_VERSION, items: two.items, next })), two, JSON.stringify(next));
  }
});

test('upsertConnection replaces the entry with the same id', () => {
  const items = [conn({ id: 1 }), conn({ id: 2, name: 'win11', host: '10.0.0.21' })];
  const { items: next, saved } = upsertConnection(items, conn({ id: 2, name: 'win11 vm', host: '10.0.0.22' }));
  eq(next.length, 2);
  eq(next[1].host, '10.0.0.22');
  eq(saved.id, 2);
  eq(items[1].host, '10.0.0.21', 'the list handed in is left alone');
});

test('upsertConnection appends an entry with no id, and hands back the id it got', () => {
  const items = [conn({ id: 3 })];
  const { items: next, saved } = upsertConnection(items, { host: 'new', name: 'new' });
  eq(next.length, 2);
  eq(saved.id, 4);
  eq(next[1].id, 4);
  // An id that names no entry is an append too, not a silent no-op.
  eq(upsertConnection(items, conn({ id: 99 })).items.length, 2);
});

test('updateConnection changes the fields given of the entry named, the rest as stored, and brings back no entry gone', () => {
  // R4-04 (docs/audit/2026-11-06-release-review/): a change made in one tab
  // of the page goes over the list as stored now, so it carries only what
  // it changes, and an entry another tab deleted stays deleted.
  const items = [conn({ id: 1 }), conn({ id: 2, name: 'win11', host: '10.0.0.21', colour: 11, audio: true })];
  const { items: next, saved } = store.updateConnection(items, 2, { name: 'win11 vm' });
  eq([next.length, saved.id, saved.name, saved.colour, saved.audio, next[1] === saved, next[0] === items[0]],
     [2, 2, 'win11 vm', 11, true, true, true], 'its name, its colour and settings as stored, the others the same objects');
  eq(items[1].name, 'win11', 'the list handed in is left alone');
  const gone = store.updateConnection(items, 3, { name: 'back' });
  eq([gone.items === items, gone.saved], [true, null], 'an id that names nothing: nothing appended, the list itself');
  eq(store.updateConnection(items, 1, { id: 9, colour: 99 }).saved, normaliseConnection(conn({ id: 1 })),
     'the id stays its own, and a value out of range reads as the default');
  eq(store.updateConnection(null, 1, {}), { items: [], saved: null }, 'no list');
});

test('removeConnection takes out exactly the one named', () => {
  const items = [conn({ id: 1 }), conn({ id: 2 }), conn({ id: 3 })];
  eq(removeConnection(items, 2).map((it) => it.id), [1, 3]);
  eq(removeConnection(items, 99).map((it) => it.id), [1, 2, 3]);
  eq(items.length, 3, 'the list handed in is left alone');
});

test('findConnection answers with the entry or nothing', () => {
  const items = [conn({ id: 1 }), conn({ id: 2, name: 'win11' })];
  eq(findConnection(items, 2).name, 'win11');
  for (const miss of [99, null, undefined, '2', {}]) {
    eq(findConnection(items, miss), null, String(miss));
  }
  eq(findConnection(null, 1), null);
});

test('an entry that predates the density field still gets the sharp default', () => {
  // The field was added after people had saved connections. Absent must
  // mean on: it costs nothing on an ordinary display (the scale is 100 and
  // nothing is sent), and on a high-DPI one it is what everybody wants.
  const stored = JSON.stringify({
    v: CONNECTIONS_VERSION,
    items: [{ id: 1, host: 'testhost', display: '1280 × 800' }],
  });
  eq(parseConnections(stored).items[0].density, true);
});

test('standard resolution is kept off, and is not confused with absent', () => {
  // The whole point of the switch is someone on a slow link choosing a
  // pixel budget, so "off" has to survive a round trip.
  const off = JSON.stringify({
    v: CONNECTIONS_VERSION,
    items: [{ id: 1, host: 'testhost', density: false }],
  });
  eq(parseConnections(off).items[0].density, false);
  eq(parseConnections(serialiseConnections(parseConnections(off))).items[0].density, false);
  // The rule is deliberately narrow: only an explicit `false` turns it off.
  // Anything else -- absent, or a hand-edited value of the wrong type --
  // takes the default, because the default is the harmless one.
  for (const junk of ['no', 0, null, {}, 'false']) {
    const odd = JSON.stringify({ v: CONNECTIONS_VERSION, items: [{ id: 1, host: 'g', density: junk }] });
    eq(parseConnections(odd).items[0].density, true, JSON.stringify(junk));
  }
});

// ── The clipboard's four fields (docs/design/2026-09-28-clipboard.md) ────
// "Settings and storage": a switch, a direction, Chrome's automatic mode and
// the control-character mode, per connection, since whether to trust a
// server with the clipboard is a property of the server. No migration: an
// entry saved before them reads as off.

/// One stored entry as a browser keeps it, with `fields` as given.
function stored(fields) {
  return JSON.stringify({ v: CONNECTIONS_VERSION, items: [{ id: 1, host: 'testhost', ...fields }] });
}
const readBack = (fields) => parseConnections(stored(fields)).items[0];

test('an entry that predates the clipboard fields reads as off, both ways, key-driven and strip', () => {
  const e = readBack({ display: '1280 × 800', audio: true, density: false });
  eq([e.clipboard, e.clipboardDirection, e.clipboardAuto, e.clipboardControls], [false, 'both', false, 'strip']);
  eq(CONNECTIONS_VERSION, 1, 'no version bump, as for density');
});

test('the clipboard fields survive a round trip, each value', () => {
  for (const clipboardDirection of ['both', 'to-remote', 'to-local']) {
    for (const clipboardControls of ['strip', 'strip-bidi', 'keep']) {
      for (const [clipboard, clipboardAuto] of [[true, true], [true, false], [false, true]]) {
        const list = { v: CONNECTIONS_VERSION, items: [conn({ clipboard, clipboardDirection, clipboardAuto, clipboardControls })] };
        eq(parseConnections(serialiseConnections(list)), list, JSON.stringify(list.items[0]));
      }
    }
  }
});

test('a large text given up for a newer offer is counted as no offer refused', () => {
  const tally = store.clipboardTally({ measure: () => 0 });
  tally.event({ kind: 'offer', outcome: 'given-up', bytes: 0, image: false, files: false, clear: false });
  tally.event({ kind: 'offer', outcome: 'sent', bytes: 12 });
  tally.event({ kind: 'offer', outcome: 'not-ready', bytes: 12 });
  const c = tally.counts();
  eq([c.offersSent, c.offersAlreadyThere, c.offersRefused], [1, 0, 1]);
});

test('the largest text is one of three sizes, 2 MiB unless the entry names another', () => {
  // docs/design/2026-11-23-a-paste-in-slices.md, 14.
  eq(store.CLIPBOARD_LIMITS, [2, 8, 32]);
  eq(store.CLIPBOARD_LIMIT_OPTIONS, [{ value: '2', label: '2 MiB' }, { value: '8', label: '8 MiB' }, { value: '32', label: '32 MiB' }]);
  eq(readBack({}).clipboardLimit, 2, 'an entry that predates the field');
  for (const mib of [2, 8, 32]) {
    eq(readBack({ clipboardLimit: mib }).clipboardLimit, mib);
    eq(store.normaliseClipboardLimit(String(mib)), mib, "a control's value");
    eq(store.clipboardLimitBytes(mib), mib * 1048576);
    const list = { v: CONNECTIONS_VERSION, items: [conn({ clipboardLimit: mib })] };
    eq(parseConnections(serialiseConnections(list)), list, `${mib} survives a round trip`);
  }
  for (const junk of [0, 1, 4, 16, 64, 2.5, -8, '', ' ', 'big', '2 MiB', true, null, undefined, [8], { mib: 8 }, NaN, Infinity]) {
    eq(readBack({ clipboardLimit: junk }).clipboardLimit, 2, JSON.stringify(junk));
    eq(store.clipboardLimitBytes(junk), 2 * 1048576, JSON.stringify(junk));
  }
  // A connection not yet saved starts with the last one's, as with every setting.
  eq(store.newEntrySettings([conn({ usedAt: 5, clipboardLimit: 32 })]).clipboardLimit, 32);
});

test('the switch is on only for an explicit true, absent being off', () => {
  // It is the one control between a server and this computer's clipboard,
  // so a hand-edited 'false' or 'no' must not read as sharing, as only an
  // explicit true turns automatic mode on.
  eq(readBack({ clipboard: true }).clipboard, true);
  for (const off of [undefined, false, 0, '', null, 'true', 'false', 'no', 'yes', 1, {}, [], [true]]) {
    eq(readBack({ clipboard: off }).clipboard, false, JSON.stringify(off));
  }
});

test('the direction keeps its three spellings and reads anything else as both ways', () => {
  // So turning the switch off and on keeps a direction the user chose, and
  // a value a later build adds is at worst both ways.
  for (const d of ['both', 'to-remote', 'to-local']) eq(readBack({ clipboardDirection: d }).clipboardDirection, d);
  for (const junk of ['To-Remote', 'to_remote', ' to-local', 'remote', '', null, 1, {}, []]) {
    eq(readBack({ clipboardDirection: junk }).clipboardDirection, 'both', JSON.stringify(junk));
  }
});

test('automatic mode is on only for an explicit true', () => {
  eq(readBack({ clipboardAuto: true }).clipboardAuto, true);
  for (const junk of [undefined, 'true', 1, 'yes', {}, [], null, false]) {
    eq(readBack({ clipboardAuto: junk }).clipboardAuto, false, JSON.stringify(junk));
  }
});

test("control characters: only the exact spelling 'keep' keeps them, and anything unreadable is 'strip'", () => {
  // Decision 9: a closed set matched exactly, no trimming and no case
  // folding, so keep is never a default and never a repair.
  eq(readBack({}).clipboardControls, 'strip', 'an entry that predates the field');
  for (const mode of ['strip', 'strip-bidi', 'keep']) eq(readBack({ clipboardControls: mode }).clipboardControls, mode);
  for (const junk of [true, 1, null, {}, [], '', 'KEEP', 'Keep', ' keep', 'keep ', 'strip_bidi', 'none', ['keep']]) {
    eq(readBack({ clipboardControls: junk }).clipboardControls, 'strip', JSON.stringify(junk));
  }
});

test("control characters: 'keep' is kept with the switch off and with the direction to the remote", () => {
  // The field survives the switch going off and on, and the direction away
  // and back, so the mode the user chose comes back with them.
  for (const over of [{ clipboard: false }, { clipboard: true, clipboardDirection: 'to-remote' }]) {
    const e = readBack({ ...over, clipboardControls: 'keep' });
    eq(e.clipboardControls, 'keep', JSON.stringify(over));
    eq(parseConnections(serialiseConnections({ v: CONNECTIONS_VERSION, items: [e] })).items[0].clipboardControls, 'keep');
  }
});

/// A JSON value, biased toward the neighbours of the three spellings.
function jsonValue(next) {
  const near = ['keep', 'strip', 'strip-bidi', 'Keep', 'KEEP', 'kee', 'keepp', ' keep', 'keep\n', 'kéep', 'strip bidi'];
  const pick = (list) => list[Math.floor(next() * list.length)];
  switch (Math.floor(next() * 8)) {
    case 0: return pick(near);
    case 1: return pick(near).slice(0, Math.floor(next() * 6));
    case 2: return pick(near) + String.fromCharCode(Math.floor(next() * 0x80));
    case 3: return Math.floor(next() * 10) - 5;
    case 4: return next() < 0.5;
    case 5: return null;
    case 6: return [pick(near)];
    default: return { [pick(near)]: pick(near) };
  }
}

test("control characters: over any JSON value the repair is one of the three, and 'keep' only for 'keep'", () => {
  const next = rng(0xc11b);
  for (let i = 0; i < 2000; i++) {
    const value = jsonValue(next);
    const mode = readBack({ clipboardControls: value }).clipboardControls;
    if (!['strip', 'strip-bidi', 'keep'].includes(mode)) throw new Error(`${JSON.stringify(value)} read as ${mode}`);
    if ((mode === 'keep') !== (value === 'keep')) throw new Error(`${JSON.stringify(value)} read as ${mode}`);
  }
});

test('the Control characters select is shown only while the switch is on and text can come here', () => {
  // Hidden, not disabled, where it can act on nothing: off, or to the
  // remote only. The card's window reads its own switch and direction;
  // the session window reads the session's.
  const shown = (clipboard, clipboardDirection) => store.clipboardControlsShown({ clipboard, clipboardDirection });
  eq([shown(true, 'both'), shown(true, 'to-local'), shown(true, 'to-remote')], [true, true, false]);
  eq([shown(false, 'both'), shown(false, 'to-local'), shown(false, 'to-remote')], [false, false, false]);
  // A direction it cannot read is both ways, as the stored field reads it.
  eq(shown(true, 'sideways'), true);
  eq(shown(true, undefined), true);
  // And the switch as the stored field reads it: on only for true.
  for (const off of ['true', 'false', 1, {}]) eq(shown(off, 'both'), false, JSON.stringify(off));
  for (const junk of [null, undefined, 'form', 7]) eq(store.clipboardControlsShown(junk), false, String(junk));
});

test('the Direction select offers the three directions in their own words, as Statistics names them', () => {
  // The card's window and the session window share the list, and
  // Statistics' Direction row reads the same words.
  eq(store.CLIPBOARD_DIRECTION_OPTIONS, [
    { value: 'both', label: 'Both ways' },
    { value: 'to-remote', label: 'Only to the remote desktop' },
    { value: 'to-local', label: 'Only from the remote desktop' },
  ]);
  eq(store.CLIPBOARD_DIRECTION_OPTIONS.map((o) => o.value), store.CLIPBOARD_DIRECTIONS);
  for (const o of store.CLIPBOARD_DIRECTION_OPTIONS) {
    const rows = store.statisticsGroups({ clipboard: { direction: o.value } }).find((g) => g.title === 'Clipboard').rows;
    eq(rows.find((r) => r.key === 'Direction').value, o.label.toLowerCase(), o.value);
  }
});

test("the session window's Direction is off, and needs a reconnect, in a session without the channel", () => {
  // The channel is named at login, so a session without it cannot take a
  // direction. The reason is in each option's own text as well as the
  // title, for the reason twoMonitorsOption gives: an open select is a
  // native menu on macOS, which shows no title. The state is the
  // session's: whether its login asked for the channel, and whether the
  // login got it, which the wasm reports ({ kind: 'channel', open }).
  eq(store.clipboardDirectionControl({ asked: true, channel: true }),
    { disabled: false, title: '', options: store.CLIPBOARD_DIRECTION_OPTIONS });
  for (const state of [{ asked: false, channel: false }, { asked: false }, {}, { channel: 'true' }, { channel: 1 },
    { asked: true, channel: null }, { asked: 'true', channel: false }, { asked: 'true' }, undefined, null, true, 7]) {
    eq(store.clipboardDirectionControl(state), {
      disabled: true,
      title: CLIPBOARD_MARKER_TITLE,
      options: [
        { value: 'both', label: 'Both ways (reconnect to share)' },
        { value: 'to-remote', label: 'Only to the remote desktop (reconnect to share)' },
        { value: 'to-local', label: 'Only from the remote desktop (reconnect to share)' },
      ],
    }, JSON.stringify(state));
  }
});

test("the session window's Direction says the server gave no channel, in a session that asked and got none", () => {
  // Asking is not having: a server may give cliprdr no id, or one core's
  // login refuses as another channel's, and the session then shares
  // nothing. A reconnect is not what it needs, and the menu must not say
  // it shares a clipboard it does not have (CLAUDE.md, "Never claim more
  // than the spec grants").
  eq(store.clipboardDirectionControl({ asked: true, channel: false }), {
    disabled: true,
    title: 'The server offers no clipboard for this session.',
    options: [
      { value: 'both', label: 'Both ways (not offered by the server)' },
      { value: 'to-remote', label: 'Only to the remote desktop (not offered by the server)' },
      { value: 'to-local', label: 'Only from the remote desktop (not offered by the server)' },
    ],
  });
  eq(input.CLIPBOARD_REFUSED_TITLE, 'The server offers no clipboard for this session.');
});

test("the session window's Direction waits for a login that asked and has not said, a redirect's included", () => {
  // Between a redirect and its login's report the session has no channel
  // and has not been told whether it will get one; a reconnect is not what
  // it needs, and the menu must not say it shares a clipboard it may not
  // have.
  for (const state of [{ asked: true }, { asked: true, channel: undefined }]) {
    eq(store.clipboardDirectionControl(state), {
      disabled: true,
      title: 'Waiting for sign-in to finish.',
      options: [
        { value: 'both', label: 'Both ways (waiting for sign-in)' },
        { value: 'to-remote', label: 'Only to the remote desktop (waiting for sign-in)' },
        { value: 'to-local', label: 'Only from the remote desktop (waiting for sign-in)' },
      ],
    }, JSON.stringify(state));
  }
});

test("the Share clipboard switch's hint names a Mac's two pastes only on a Mac", () => {
  // Off a Mac Ctrl+V is both the local paste and the remote chord, so
  // there is nothing to tell apart. A direction that lets text go to the
  // remote, or none the helper knows, which a stored entry reads as both.
  // Files cross under the switch too (the maintainer, 2026-10-27).
  for (const direction of ['both', 'to-remote', undefined, 'sideways']) {
    eq(store.clipboardSwitchHint(true, direction), 'Copy and paste text, images and files with the remote desktop. Cmd+V pastes from this computer, Ctrl+V from the remote desktop.', String(direction));
    for (const mac of [false, undefined, 'true']) {
      eq(store.clipboardSwitchHint(mac, direction), 'Copy and paste text, images and files with the remote desktop',
        `${mac}, ${direction}`);
    }
  }
});

test("the Share clipboard switch's hint, with text coming to this computer only, names the chords that bring it", () => {
  // Nothing is offered then, and the paste chord is not left to the
  // browser: Cmd+V goes to the remote as Ctrl+V and pastes the remote's
  // clipboard (review of clip/main, page-4).
  eq(store.clipboardSwitchHint(true, 'to-local'),
    "Cmd+C and Cmd+X on the remote desktop copy to this computer. Cmd+V pastes the remote desktop's own clipboard.");
  for (const mac of [false, undefined, 'true']) {
    eq(store.clipboardSwitchHint(mac, 'to-local'),
      "Ctrl+C and Ctrl+X on the remote desktop copy to this computer. Ctrl+V pastes the remote desktop's own clipboard.", String(mac));
  }
});

test("the clipboard's ? says how copies cross and where remote files go, and names no key to paste with", () => {
  // docs/design/2026-10-26-island.md, A ? (the maintainer, 2026-10-27):
  // Sync automatically named only where its row shows (`auto` true). A
  // terminal's paste went on 2026-11-04 (the maintainer: how a person
  // pastes on the remote desktop is theirs).
  const words = (auto) => [
    "A copy on the remote desktop comes here when you make it with a key or a click, since a browser lets a page write this computer's clipboard only then. "
      + 'A copy on this computer goes over when you paste it on the remote desktop.'
      + (auto ? ' With Sync automatically on, the browser lets copies cross without a key press while this tab has focus.' : ''),
    "Files copied on the remote desktop can't be pasted here, since a browser can't put files on this computer's clipboard. "
      + 'The clipboard button on the session bar brings them here to save. In Chrome you can also drag them into a folder. '
      + 'To send files there, drop them on the remote desktop.',
    'Largest text is the most text one copy may hold, either way. A larger text is not copied, and the session bar says so. '
      + 'A large text takes a moment to cross, and the paste waits for it. '
      + 'Pasting more than 8 MiB at once can interrupt the sound from the remote desktop for a moment.',
  ];
  eq(store.clipboardHelp(true), words(true));
  for (const auto of [false, undefined, 'true']) {
    eq(store.clipboardHelp(auto), words(false), `${auto}: no word of a switch that is not there`);
  }
  // On a touch screen (the maintainer's phone, 2026-12-07): a paste on the
  // remote desktop makes no paste event here without a keyboard, so a copy
  // made here goes over with Sync automatically alone, and where the
  // browser has none, not at all.
  const first = "A copy on the remote desktop comes here when you make it with a key or a click, since a browser lets a page write this computer's clipboard only then. ";
  eq(store.clipboardHelp(true, true)[0], first
    + 'Without a keyboard, a copy made here goes over only with Sync automatically on, which lets copies cross without a key press while this tab has focus.');
  eq(store.clipboardHelp(false, true)[0], first + 'Without a keyboard, this browser cannot send a copy made here.');
  eq([store.clipboardHelp(true, true).slice(1), store.clipboardHelp(false, true).slice(1)], [words(true).slice(1), words(false).slice(1)]);
  for (const touch of [false, undefined, 'true', 1]) eq(store.clipboardHelp(true, touch), words(true), `${touch}: not a touch screen`);
  for (const para of [...store.clipboardHelp(true, true), ...store.clipboardHelp(false, true)]) {
    eq([/[.]$/.test(para), para.includes(';'), /channel|negotiat|bidi/i.test(para)], [true, false, false], para);
  }
  // The page's wording rules (docs/design/2026-10-19-wording.md): sentences
  // each ending in a full stop, no semicolon chains, the page's words, and
  // no browser named for what Chromium's all have.
  for (const para of store.clipboardHelp(true)) {
    eq([/[.]$/.test(para), para.includes(';'), /channel|negotiat|bidi/i.test(para), /Chrome lets/.test(para)], [true, false, false, false], para);
  }
});

test("Modifier keys' ? says what Swap Alt and Meta swaps, for which keyboard, and where the keys this computer keeps are", () => {
  // The maintainer's ask of 2026-10-29 (docs/design/2026-10-26-island.md, A ?).
  eq(store.swapKeysHelp(), [
    'Meta is the Cmd key on a Mac keyboard and the Windows key on a PC keyboard. '
      + 'With Swap Alt and Meta on, the remote desktop gets Alt when you press Meta, and the Windows key when you press Alt.',
    'On a Mac keyboard Cmd sits next to the space bar, where a PC keyboard has Alt. '
      + "Swapped, that key works as Alt and Option works as the Windows key, so the remote desktop's Alt shortcuts are where a PC keyboard has them. "
      + 'With a PC keyboard, leave it off.',
    'This computer keeps some shortcuts for itself, such as the one that switches windows. '
      + 'Keys on the session bar sends Alt+Tab and the Windows key to the remote desktop instead.',
  ]);
  // The page's wording rules (docs/design/2026-10-19-wording.md).
  for (const para of store.swapKeysHelp()) eq([/[.]$/.test(para), para.includes(';'), (para.match(/\(/g) || []).length <= 1], [true, false, true], para);
});

test("Mac keyboard's ? says what macOS swaps, what the switch sends, and when to turn it off", () => {
  // docs/design/2026-11-05-mac-iso-keys.md, The switch.
  eq(store.isoKeysHelp(), [
    'On a Mac keyboard with a key left of Z, macOS reports that key and the one left of 1 the other way round, '
      + 'so without this the remote desktop types § when you press < and < when you press §.',
    'With it on, the remote desktop gets the keys you press, and its own keyboard layout decides what they type, as for every other key. '
      + 'Whether your keyboard is affected is read from what the two keys type on this computer.',
    'If § and < come out the wrong way round with it on, turn it off. '
      + 'That can happen on a Mac keyboard with no key left of Z under a layout that puts < left of 1.',
  ]);
  for (const para of store.isoKeysHelp()) eq([/[.]$/.test(para), para.includes(';'), (para.match(/\(/g) || []).length <= 1], [true, false, true], para);
});

test("Typing's ? says why a letter repeats by itself, and what each of the four modes does and costs", () => {
  // docs/design/2026-11-04-typing-modes.md: 0.3 s is TYPING_STALL_MS and
  // KEY_TAP_HOLD_MS, half a second GNOME's default delay. The default
  // first, as the list has them.
  eq(store.typingHelp(), [
    'A letter can come out many times while you type, as if its key were held down. '
      + 'The remote desktop repeats a key it has been told is pressed and has not yet heard released, on GNOME after half a second by default. '
      + "When a slow network holds a key's release back that long, the letter repeats until the release arrives. "
      + 'When the connection drops between the two, it repeats until the connection is back.',
    'Whole key presses sends each key pressed and released together, in one message, the moment you press it, with no wait. '
      + 'A pause or a lost connection can delay a letter but not repeat it. A key you hold repeats at the rate this computer repeats keys. '
      + 'The remote desktop never sees a key held down, which games and keys you hold to do something need. '
      + 'Shift, Ctrl, Alt and the Windows key still go as you press and release them.',
    'As you type sends each press and each release the moment it happens. '
      + 'Holding a key works everywhere, but a letter can repeat by itself on a shaky network or when the connection drops.',
    "Automatic sends each key as you type until the connection's round trip is 0.3 seconds or more, "
      + 'then sends whole key presses until the round trips have been steady for two minutes. '
      + 'It cannot see a connection that drops with no warning, so a letter can still repeat then.',
    'When released holds each key back until you let go of it, then sends it whole, so each letter arrives about a tenth of a second late. '
      + 'A key you hold longer than 0.3 seconds is sent as pressed then, so a held Backspace or arrow key still repeats, starting 0.3 seconds later.',
    'Keys and the phone keyboard send each character whole, whichever of these is chosen.',
  ]);
  for (const para of store.typingHelp()) eq([/[.]$/.test(para), para.includes(';'), (para.match(/\(/g) || []).length <= 1], [true, false, true], para);
  eq(store.steadyTypingHelp, undefined, 'one ? for the four');
});

test("Clipboard button's ? says what its box shows and what each of the three choices does", () => {
  // docs/design/2026-10-29-clipboard-button.md (the maintainer's ask of 2026-10-29).
  eq(store.clipShowHelp(true), [
    "The clipboard button on the session bar opens a box with what is on the remote desktop's clipboard: what kind of copy it is and how big, "
      + 'and for files, Save and a row you can drag into a folder. A dot on the button means something new is there.',
    'For files shows it only when there is something to do: files copied on the remote desktop waiting to be saved, '
      + 'your files on their way there, or control characters being kept.',
    'For new copies also shows it when anything is copied on the remote desktop, until you have opened its box and closed it again. '
      + 'Always keeps it on the bar, with the dot on each new copy.',
  ]);
  // Where a row cannot be dragged out (Firefox and Safari: dragsFilesOut),
  // the ? does not say it can (R2-23 of docs/audit/2026-11-06-release-review/).
  const without = store.clipShowHelp(false);
  eq([without[0].includes('drag'), without[0].includes('for files, Save to your Downloads folder.'), without.slice(1)],
     [false, true, store.clipShowHelp(true).slice(1)], 'no drag where there is none');
  eq(store.clipShowHelp().join(' ').includes('drag'), false, 'nor with nothing said of it');
  for (const para of [...store.clipShowHelp(true), ...without]) eq([/[.]$/.test(para), para.includes(';'), (para.match(/\(/g) || []).length <= 1], [true, false, true], para);
});

test('Control characters is two switches: each mode and the switches that show it', () => {
  // docs/design/2026-10-21-no-native-dropdowns.md: Remove control
  // characters, off for keep, and Also remove reordering characters.
  eq(store.switchesFromControls('strip'), { remove: true, bidi: false });
  eq(store.switchesFromControls('strip-bidi'), { remove: true, bidi: true });
  eq(store.switchesFromControls('keep'), { remove: false, bidi: false });
  eq(store.controlsFromSwitches({ remove: true, bidi: false }), 'strip');
  eq(store.controlsFromSwitches({ remove: true, bidi: true }), 'strip-bidi');
  eq(store.controlsFromSwitches({ remove: false, bidi: false }), 'keep');
  eq(store.controlsFromSwitches({ remove: false, bidi: true }), 'keep', 'off is keep, whatever the second says');
  for (const mode of store.CLIPBOARD_CONTROLS) {
    eq(store.controlsFromSwitches(store.switchesFromControls(mode)), mode, mode + ' both ways');
  }
  // As the stored value's repair reads it: never keep.
  for (const junk of [undefined, null, '', 'KEEP', ' keep', 'none', 7, {}]) {
    eq(store.switchesFromControls(junk), { remove: true, bidi: false }, JSON.stringify(junk));
  }
  // Only a switch really on is on: no truthy stand-in turns keep off.
  eq(store.controlsFromSwitches({ remove: 'false', bidi: false }), 'keep');
  eq(store.controlsFromSwitches({}), 'keep');
});

test("the Control characters switches' subtitles: the first says the cost of keep while it is off", () => {
  const removing = "Text copied from the remote desktop can't carry escape sequences that run commands in a terminal";
  eq(store.controlsRemoveHint('strip'), removing);
  eq(store.controlsRemoveHint('strip-bidi'), removing);
  eq(store.controlsRemoveHint('keep'), 'Unsafe: an escape sequence in copied text, pasted into a terminal, can run commands');
  for (const junk of [undefined, null, '', 'KEEP', 7]) {
    eq(store.controlsRemoveHint(junk), removing, JSON.stringify(junk));
  }
  eq(store.CONTROLS_BIDI_HINT,
    "Text can't show in a different order than it was written. Some right-to-left text may change.");
});

test("the hidden select's options carry their meaning in their own text, strip first", () => {
  // The select is hidden, the mode's home behind the two switches; its
  // options still say what each does, for whatever reads them.
  eq(store.CLIPBOARD_CONTROLS_OPTIONS, [
    { value: 'strip', label: 'Remove control characters' },
    { value: 'strip-bidi', label: 'Remove control characters and reordering characters' },
    { value: 'keep', label: 'Keep everything (unsafe in a terminal)' },
  ]);
  eq(store.CLIPBOARD_CONTROLS_OPTIONS.map((o) => o.value), store.CLIPBOARD_CONTROLS);
});

test('no stored object ever carries clipboard content, whatever a caller passes', () => {
  // CLAUDE.md: clipboard contents are never stored. A marker in every
  // field that is not the user's own text (name, host, user and domain
  // hold what the card's fields hold, which the page never fills from the
  // clipboard), and under the names a caller might use for it, never
  // reaches remo.connections or remo.prefs.
  const next = rng(0x5eed);
  for (let i = 0; i < 200; i++) {
    const marker = 'clip-' + Math.floor(next() * 1e9).toString(36) + '-åäö-😀';
    const hostile = {
      id: marker, port: marker, display: marker, audio: marker, density: marker,
      clipboard: marker, clipboardDirection: marker, clipboardAuto: marker, clipboardControls: marker,
      text: marker, clipboardText: marker, remoteText: marker, offer: marker, password: marker,
    };
    const entry = { name: 'testhost', host: 'testhost', user: 'testuser', domain: '', ...hostile };
    const json = serialiseConnections({ v: CONNECTIONS_VERSION, items: [entry], text: marker });
    eq(Object.keys(JSON.parse(json).items[0]).sort(), CONNECTION_KEYS);
    if (json.includes(marker) || json.includes(JSON.stringify(marker).slice(1, -1))) throw new Error('stored: ' + json);
    const prefs = serialisePrefs({ theme: marker, lightDark: marker, swapAltMeta: marker, allScreensTab: marker, lastUsed: marker, ...hostile }, next() < 0.5);
    if (prefs.includes(marker) || prefs.includes(JSON.stringify(marker).slice(1, -1))) throw new Error('stored: ' + prefs);
  }
});

// ── Remote Desktop licences ─────────────────────────────────────────────────
// docs/design/2026-12-28-remote-desktop-licensing.md: one ID for this browser,
// kept from the moment a server first asks, and the licences it was issued.

/// A keeper over a storage, as the page makes one: `random` counts up from
/// `first`, and `kept` is the wasm's rule in small, one licence a first byte.
function keeperOver(storage, first = 1) {
  const random = (n) => new Uint8Array(n).fill(first++);
  const kept = (held, issued) => [...held.filter((h) => h[0] !== issued[0]), issued];
  return store.licenseKeeper({ storage, random, kept });
}
const storageOf = (map = new Map()) => ({ map, getItem: (k) => (map.has(k) ? map.get(k) : null), setItem: (k, v) => map.set(k, v) });
const bytesOf = (list) => list.map((l) => [...l]);

test('this browser has one ID for licence servers, kept once a server asks and not before', () => {
  const storage = storageOf();
  const keeper = keeperOver(storage);
  const asked = keeper.identity();
  eq([...asked.hardware], Array(16).fill(1));
  eq(asked.name, 'remo-010101', 'six characters of the ID');
  eq(asked.held, []);
  eq([...keeper.identity().hardware], [...asked.hardware], 'the same at the next Connect of this page');
  eq(storage.map.size, 0, 'nothing is kept while no server has asked');

  keeper.heard({ kind: 'asked' });
  eq([...storage.map.keys()], ['remo.licenses']);
  eq(JSON.parse(storage.map.get('remo.licenses')), { v: 1, id: '01'.repeat(16), held: [] });
  eq([...keeperOver(storage, 9).identity().hardware], [...asked.hardware], 'the same after a reload');
});

test('a licence issued is kept, given back at the next login, and replaced by the next one', () => {
  const storage = storageOf();
  const keeper = keeperOver(storage);
  keeper.identity();
  keeper.heard({ kind: 'asked' });
  keeper.heard({ kind: 'issued', license: new Uint8Array([7, 0, 255]) });
  keeper.heard({ kind: 'issued', license: new Uint8Array([8, 1]) });
  eq(bytesOf(keeperOver(storage, 9).identity().held), [[7, 0, 255], [8, 1]]);
  keeper.identity();
  keeper.heard({ kind: 'issued', license: new Uint8Array([7, 2]) });
  eq(bytesOf(keeperOver(storage, 9).identity().held), [[8, 1], [7, 2]]);
  // One as long as a licence can be.
  const long = new Uint8Array(65535).map((_, i) => (i * 7) % 256);
  long[0] = 9;
  keeper.heard({ kind: 'issued', license: long });
  eq([...keeperOver(storage, 9).identity().held[2]], [...long]);
});

test('two tabs asked at once end with one ID, and no licence of the other one', () => {
  const storage = storageOf();
  const [first, second] = [keeperOver(storage, 1), keeperOver(storage, 2)];
  first.identity();
  second.identity();
  first.heard({ kind: 'asked' });
  second.heard({ kind: 'asked' });
  second.heard({ kind: 'issued', license: new Uint8Array([7]) });
  eq(JSON.parse(storage.map.get('remo.licenses')), { v: 1, id: '01'.repeat(16), held: [] },
     'a licence is good for the ID it was issued to alone');
  eq([...second.identity().hardware], Array(16).fill(1), 'the second tab goes by the kept one from then on');
});

test('where nothing can be kept, the ID and the licences are this page\'s for its life', () => {
  for (const storage of [null, { getItem() { throw new Error('SecurityError'); }, setItem() { throw new Error('SecurityError'); } },
                         { getItem: () => null, setItem() { throw new Error('QuotaExceededError'); } }]) {
    const keeper = keeperOver(storage);
    keeper.identity();
    keeper.heard({ kind: 'asked' });
    keeper.heard({ kind: 'issued', license: new Uint8Array([7]) });
    const again = keeper.identity();
    eq([...again.hardware], Array(16).fill(1));
    eq(bytesOf(again.held), [[7]]);
  }
});

test('a licence the server says is no good is dropped, and the ID it was issued to kept', () => {
  const end = (name) => `the server ended the session: the Client Access License stored by the client is in an invalid format (${name}, 0x00000105)`;
  for (const [text, dropped] of [
    [end('ERRINFO_LICENSE_BAD_CLIENT_LICENSE'), true],
    [end('ERRINFO_LICENSE_HWID_DOESNT_MATCH_LICENSE'), true],
    [end('ERRINFO_LICENSE_CANT_UPGRADE_LICENSE'), true],
    // Nothing wrong with the licence: the server has none, or no server.
    [end('ERRINFO_LICENSE_NO_LICENSE'), false],
    [end('ERRINFO_LICENSE_NO_LICENSE_SERVER'), false],
    ['Protocol error: licensing failed: dwErrorCode=0x00000008 dwStateTransition=0x00000001', false],
    ['', false], [undefined, false],
  ]) {
    const storage = storageOf();
    const keeper = keeperOver(storage);
    keeper.identity();
    keeper.heard({ kind: 'asked' });
    eq(keeper.ended(text), false, 'nothing kept, nothing to drop');
    keeper.heard({ kind: 'issued', license: new Uint8Array([7]) });
    eq(keeper.ended(text), dropped, String(text));
    const next = keeperOver(storage, 9).identity();
    eq([...next.hardware], Array(16).fill(1));
    eq(bytesOf(next.held), dropped ? [] : [[7]]);
  }
});

test('an ID cleared from the browser with the site\'s data stays cleared, an open page included', () => {
  const storage = storageOf();
  const keeper = keeperOver(storage);
  keeper.identity();
  keeper.heard({ kind: 'asked' });
  storage.map.clear();
  eq([...keeper.identity().hardware], Array(16).fill(2));
});

test('stored licences that are not what this page writes are read as none', () => {
  const id = '0a'.repeat(16);
  const none = { id: null, held: [] };
  for (const text of [null, '', 'x', 'null', '[]', '{}', '7', JSON.stringify({ v: 2, id, held: [] }), JSON.stringify({ v: 1, id: 'A', held: [] }),
                      JSON.stringify({ v: 1, id: 7, held: ['Bw=='] }), JSON.stringify({ v: 1, id: id + '0a', held: [] })]) {
    eq(store.parseLicenses(text), none, String(text));
  }
  // A list with something else in it keeps what can be read.
  const read = store.parseLicenses(JSON.stringify({ v: 1, id, held: ['Bw==', 7, null, '%', { a: 1 }] }));
  eq(read.id, id);
  eq(bytesOf(read.held), [[7]]);
  eq(bytesOf(store.parseLicenses(JSON.stringify({ v: 1, id, held: 'Bw==' })).held), []);
});

test('connectionAddress reads user@host, with a port only when it is not the default', () => {
  // The card's Saved rows and the session's name for itself: short, so the
  // port goes only where the address needs it.
  const address = (over) => store.connectionAddress(conn(over));
  eq(address(), 'testuser@testhost');
  eq(address({ port: 3390 }), 'testuser@testhost:3390');
  eq(address({ user: '' }), 'testhost', 'no user');
  eq(store.connectionAddress({ user: 'u', host: 'h' }), 'u@h', 'no port, as Connect has it');
  eq(store.connectionAddress(null), '');
  // An IPv6 address is bracketed, as the card's field and the proxy read
  // one: unbracketed, its last group would be read as the port.
  eq(store.connectionAddress({ user: 'u', host: 'fe80::1', port: 3390 }), 'u@[fe80::1]:3390');
  eq(store.connectionAddress({ host: '::1' }), '[::1]');
});

// ── The card's one field ───────────────────────────────────────────────────
// docs/design/2026-10-19-one-field-card.md: `Connect to` takes
// user@host:port, read here, and connectionAddress writes it back.

test('parseTarget reads user@host:port, 3389 when no port is given', () => {
  const parse = (t) => store.parseTarget(t);
  eq(parse('rdp@127.0.0.1'), { user: 'rdp', host: '127.0.0.1', port: 3389 });
  eq(parse('rdp@127.0.0.1:3390'), { user: 'rdp', host: '127.0.0.1', port: 3390 });
  eq(parse('testhost.example'), { user: '', host: 'testhost.example', port: 3389 }, 'no user: the server asks for none');
  eq(parse('  rdp@testhost  '), { user: 'rdp', host: 'testhost', port: 3389 }, 'trimmed');
  // A user principal name keeps its own @: the host is after the last one.
  eq(parse('alice@corp.example@host:3389'), { user: 'alice@corp.example', host: 'host', port: 3389 });
  // A leading DOMAIN\ is the domain, apart from the user (D-17, 2026-10-31;
  // until then it was kept in the user, which NTLM then refused whole).
  eq(parse('CORP\\alice@host'), { user: 'alice', host: 'host', port: 3389, domain: 'CORP' }, 'a DOMAIN\\user');
  eq(parse(' corp \\ alice @host'), { user: 'alice', host: 'host', port: 3389, domain: 'corp' }, 'trimmed around the backslash');
  eq(typeof parse('\\alice@host').error, 'string', 'no domain before the backslash');
  eq(typeof parse('CORP\\@host').error, 'string', 'no user after the backslash');
  eq(typeof parse('a\\b\\c@host').error, 'string', 'two backslashes');
  eq(parse('alice@host'), { user: 'alice', host: 'host', port: 3389 }, 'no domain key without one');
});

test('parseTarget reads an IPv6 address only in brackets', () => {
  const parse = (t) => store.parseTarget(t);
  eq(parse('u@[fe80::1]:3390'), { user: 'u', host: 'fe80::1', port: 3390 });
  eq(parse('[::1]'), { user: '', host: '::1', port: 3389 });
  // Unbracketed, `fe80::1:3389` is a bare address or another one with a
  // port: the page cannot tell, so it says how to write it (BR-9).
  const bare = parse('u@fe80::1:3389');
  eq(typeof bare.error, 'string', 'an error');
  eq(/\[fe80::1\]/.test(bare.error) || /brackets/.test(bare.error), true, bare.error);
  eq(typeof parse('[::1').error, 'string', 'no closing bracket');
  eq(typeof parse('[::1]x').error, 'string', 'junk after the bracket');
});

test('parseTarget says what is wrong in the status line\'s words', () => {
  const error = (t) => store.parseTarget(t).error;
  eq(error(''), 'Enter user@host to connect to');
  eq(error('   '), 'Enter user@host to connect to');
  eq(error('rdp@'), 'Enter a host after the @');
  eq(error('rdp@:3389'), 'Enter a host after the @');
  // The port rule proxyTarget had (BR-10): 1 to 65535, digits only.
  for (const bad of ['h:0', 'h:65536', 'h:33a', 'h:3389.5', 'h:', 'h:-1', 'h:123456', 'h:03389']) {
    eq(error(bad), 'Enter a port from 1 to 65535', bad);
  }
  eq(error('my host'), "A host can't contain spaces", 'a space in the host');
  eq(error(undefined), 'Enter user@host to connect to', 'not a string');
});

test("targetPortGiven says whether the text names a port, which the field's faint :3389 follows", () => {
  const given = (t) => store.targetPortGiven(t);
  for (const yes of ['h:3390', 'u@h:1', 'u@[fe80::1]:3389', 'u@h:']) eq(given(yes), true, yes);
  for (const no of ['', 'h', 'u@h', 'u@[fe80::1]', 'a@b:c@h', undefined]) eq(given(no), false, String(no));
});

// The host:port fixtures the proxy's one reader is held to as well
// (remo-proxy/src/policy.rs, HOST_PORT_FIXTURES; a test there reads this
// table entry for entry): [input, host, port] with null for no port, or
// [input, null] for a refusal (ARCH-001, D-4).
const HOST_PORT_FIXTURES = [
  ['rdp.example', 'rdp.example', null],
  ['rdp.example:3389', 'rdp.example', 3389],
  ['192.0.2.10:3389', '192.0.2.10', 3389],
  ['[2001:db8::10]:3389', '2001:db8::10', 3389],
  ['[::1]', '::1', null],
  ['host:65535', 'host', 65535],
  ['fe80::1:3389', null],
  ['[::1', null],
  ['[::1]x', null],
  ['', null],
  [':3389', null],
  ['host:', null],
  ['host:0', null],
  ['host:65536', null],
  ['host:03389', null],
  ['host:+3389', null],
];

test("parseTarget reads host:port by the proxy's fixtures", () => {
  for (const [input, host, port] of HOST_PORT_FIXTURES) {
    const r = store.parseTarget('u@' + input);
    if (host === null) eq(typeof r.error, 'string', input);
    else eq(r, { user: 'u', host, port: port ?? DEFAULT_PORT }, input);
  }
});

test('parseTarget reads back what connectionAddress writes (property)', () => {
  const next = rng(0x5eed1);
  const pick = (s) => s[Math.floor(next() * s.length)];
  const word = (chars, min, max) => {
    const n = min + Math.floor(next() * (max - min + 1));
    let w = '';
    for (let i = 0; i < n; i++) w += pick(chars);
    return w;
  };
  // No backslash: a leading DOMAIN\ is the domain since D-17, so no stored
  // user carries one, and connectionAddress writes the user alone.
  const userChars = 'abcdefghijklmnopqrstuvwxyzABC0123456789._-@';
  const nameChars = 'abcdefghijklmnopqrstuvwxyz0123456789-.';
  for (let i = 0; i < 500; i++) {
    const kind = Math.floor(next() * 3);
    const host = kind === 0 ? word(nameChars, 1, 20).replace(/^[.-]+/, 'a')
      : kind === 1 ? [0, 0, 0, 0].map(() => Math.floor(next() * 256)).join('.')
      : ['fe80', word('0123456789abcdef', 1, 4), '', word('0123456789abcdef', 1, 4)].join(':');
    const entry = {
      user: next() < 0.2 ? '' : word(userChars, 1, 16),
      host,
      port: next() < 0.5 ? DEFAULT_PORT : 1 + Math.floor(next() * 65535),
    };
    const text = store.connectionAddress(entry);
    eq(store.parseTarget(text), { user: entry.user, host: entry.host, port: entry.port }, text);
  }
});

// ── The card's Options row and Saved list ──────────────────────────────────

test('formatDuration drops the units a session has not reached', () => {
  eq(formatDuration(0), '0s');
  eq(formatDuration(9_400), '9s');
  eq(formatDuration(252_000), '4m 12s');
  eq(formatDuration(3_600_000), '1h 0m 0s');
  eq(formatDuration(7_384_000), '2h 3m 4s');
});

test('formatDuration answers for a clock the page has not started', () => {
  for (const junk of [null, undefined, NaN, -1, 'ages', {}]) {
    eq(formatDuration(junk), '—', String(junk));
  }
});

// ── What the page is (CLAUDE.md, Browser page) ──────────────────────────────

test('parseProxyInfo reads whether the proxy takes the page\'s debug lines, and anything unreadable is no', () => {
  // CLAUDE.md, the proxy section: the buttons that send them show only
  // where the proxy says it logs them.
  eq(store.parseProxyInfo('{"debugLines":true}'), { debugLines: true });
  eq(store.parseProxyInfo('{"debugLines":false}'), { debugLines: false });
  for (const bad of ['', 'not json', '[]', 'null', '{}', '{"debugLines":"yes"}', '{"debugLines":1}']) {
    eq(store.parseProxyInfo(bad), { debugLines: false }, JSON.stringify(bad));
  }
});

test('parseVersion reads the build\'s version.json, and anything unreadable is no version', () => {
  const sha = 'c0ffee4d9a1b2c3d4e5f60718293a4b5c6d7e8f9';
  const v = store.parseVersion(JSON.stringify({ commit: sha, date: '2026-10-28T21:33:58+01:00', dirty: false }));
  eq(v, { commit: sha, short: 'c0ffee4d', date: '2026-10-28T21:33:58+01:00', dirty: false });
  eq(store.versionLine(v), 'remo c0ffee4d', 'under the card');
  eq(store.versionLine({ ...v, dirty: true }), 'remo c0ffee4d (changed)', 'a build with local changes');
  eq(store.parseVersion(JSON.stringify({ commit: sha, date: 7, dirty: 'yes' })), { commit: sha, short: 'c0ffee4d', date: null, dirty: false },
     'a date or a flag of the wrong shape is none');
  for (const bad of ['', 'not json', '[]', 'null', JSON.stringify({ commit: null }), JSON.stringify({ commit: 'main' }),
    JSON.stringify({ commit: sha.toUpperCase() }), JSON.stringify({ commit: sha + '<b>' })]) {
    eq(store.parseVersion(bad), null, JSON.stringify(bad));
  }
  eq(store.versionLine(null), '', 'nothing said without one');
});

test("sourceLink: About's link to the source, the repository's root whatever the build", () => {
  // docs/design/2026-11-11-about-links-and-a-fuller-visualizer.md, 2: the
  // build's own commit is the commit's link (commitLink), which still
  // offers that source (AGPL-3.0 section 13).
  const sha = 'c0ffee4d9a1b2c3d4e5f60718293a4b5c6d7e8f9';
  const v = store.parseVersion(JSON.stringify({ commit: sha, date: '2026-10-28T21:33:58+01:00', dirty: false }));
  const repo = { href: 'https://github.com/patchon/remo', text: 'GitHub', title: "remo's source on GitHub" };
  eq([store.sourceLink(v), store.sourceLink({ ...v, dirty: true }), store.sourceLink(null)], [repo, repo, repo]);
});

test("commitLink: About's commit, its first 12 linking the commit on GitHub, none without a commit", () => {
  // docs/design/2026-11-11-about-links-and-a-fuller-visualizer.md, 2.
  const sha = 'c0ffee4d9a1b2c3d4e5f60718293a4b5c6d7e8f9';
  const v = store.parseVersion(JSON.stringify({ commit: sha, date: '2026-10-28T21:33:58+01:00', dirty: false }));
  eq(store.commitLink(v), { href: 'https://github.com/patchon/remo/commit/' + sha, text: 'c0ffee4d9a1b', title: 'Commit ' + sha + ' on GitHub' });
  for (const none of [null, undefined, { commit: null }]) eq(store.commitLink(none), null, JSON.stringify(none));
});

test('versionDate is a commit date as the About says it, in local time', () => {
  const at = new Date(2026, 9, 28, 21, 33, 58);
  eq(store.versionDate(at.toISOString()), '2026-10-28 21:33');
  eq([store.versionDate(null), store.versionDate('soon')], ['—', '—']);
});

// ── What the page hands Statistics ─────────────────────────────────────────

/// Everything the page hands Statistics when a session is up and healthy
/// (sessionNumbers).
function liveState(over) {
  return Object.assign({
    width: 1280, height: 800, redirects: 0, uptimeMs: 252_000,
    queuedBytes: 0, bytesIn: 50_540_544, bytesOut: 5222,
    codec: 'avc1.64082A', decoder: 'prefer-software',
    frames: 312, dropped: 0, decodeMs: 6.42,
    heldKeys: 0, unmapped: [], lateKeys: { count: 0, longestMs: 0 }, visible: '1280 × 800 at 0,0, scale 1',
    typing: { chosen: 'whole', stalled: false },
  }, over || {});
}

/// The rows of one section, as `key=value` strings, for asserting on shape.
function rowsOf(groups, title) {
  const group = groups.find((g) => g.title === title);
  if (!group) throw new Error('no section named ' + title);
  return group.rows.map((r) => r.key + '=' + r.value);
}
const statisticsGroups = (state, rates) => store.statisticsGroups(state, rates);
const BASE = ['Network', 'Video', 'Display', 'Input'];

// ── The session window's Statistics (docs/design/2026-10-29-one-log.md,
// step 3): the `?debug=1` overlay's numbers and Details' box, one rule.

// ── Statistics' lines for the proxy's journal (docs/design/2026-10-30-test-automation.md, M1):
// one press of Statistics' Send, the pane as lines, so a phone's numbers need
// no screenshot.

test("statisticsLines writes one line a section: its title in lower case, its rows as key and value in the pane's order", () => {
  const groups = statisticsGroups(liveState());
  const lines = store.statisticsLines(groups);
  eq(lines.length, groups.length, 'one a section');
  eq(lines[0], 'network: Connection Not measured yet; Received 48.2 MiB; Sent 5.1 KiB; Queued 0 B; Redirects 0');
  eq(lines[1], 'video: Pictures 312 shown; Decoding 6.4 ms a picture; Codec H.264 (avc1.64082A); Decoder hint prefer-software');
  eq(lines, groups.map((g) => g.title.toLowerCase() + ': ' + g.rows.map((r) => r.key + ' ' + r.value).join('; ')), 'what the pane says, nothing else');
  eq(store.statisticsLines(statisticsGroups(liveState({ redirects: 1 }), { in: 1536, out: 120, pictures: 23.6 }))[0],
     'network: Connection Not measured yet; Received 48.2 MiB, 1.5 KiB a second; Sent 5.1 KiB, 120 B a second; Queued 0 B; Redirects 1', 'the rates, once measured, as drawn');
});

test('a row the pane marks as a warning says so in its line', () => {
  const lines = store.statisticsLines(statisticsGroups(liveState({ queuedBytes: 4 * 1024 * 1024 })));
  eq(lines[0], 'network: Connection Not measured yet; Received 48.2 MiB; Sent 5.1 KiB; Queued 4.0 MiB [warn]; Redirects 0');
  eq(lines.filter((l) => l.includes('[warn]')).length, 1, 'the one row that warns');
});

test('every line of statisticsLines is within the proxy\'s 300 bytes, a long section continuing under its own title with no row parted', () => {
  eq(store.DEBUG_LINE_BYTES, 300, "the proxy's NOTE_MAX_BYTES, held to it by the proxy's grammar test");
  const bytes = (s) => new TextEncoder().encode(s).length;
  // Sixteen monitors are sixteen surfaces, two rows each, well over one line.
  const surfaces = Array.from({ length: 16 }, (_, i) => ({ surfaceId: i + 1, frames: 1000 + i, dropped: i % 3, lastPictureAgoMs: 120 * i }));
  const groups = statisticsGroups(liveState({ surfaces }));
  const lines = store.statisticsLines(groups);
  const video = lines.filter((l) => l.startsWith('video: '));
  eq(video.length > 1, true, 'the video section takes more than one line');
  for (const l of lines) eq(bytes(l) <= 300, true, bytes(l) + ' bytes: ' + l);
  // Joined back, the continuation lines are the section's rows, in order, whole.
  const rows = groups.find((g) => g.title === 'Video').rows.map((r) => r.key + ' ' + r.value);
  eq(video.flatMap((l) => l.slice('video: '.length).split('; ')), rows, 'no row lost, parted or repeated');
  eq(lines.filter((l) => !l.startsWith('video: ')).length, groups.length - 1, 'the other sections one line each');
  // A row longer than a line goes alone, as it is: the sender cuts it.
  const long = [{ title: 'Input', rows: [{ key: 'Unmapped key codes', value: Array.from({ length: 60 }, (_, i) => 'Key' + i).join(', '), warn: false }, { key: 'Held keys', value: '0', warn: false }] }];
  const alone = store.statisticsLines(long);
  eq([alone.length, alone[0].startsWith('input: Unmapped key codes Key0, '), alone[1]], [2, true, 'input: Held keys 0']);
  // The bound is the caller's to lower.
  for (const l of store.statisticsLines(groups, 80)) eq(bytes(l) <= 80, true, l);
});

test('statisticsLines takes what is not a list of sections as none, and a section without rows writes no line', () => {
  for (const bad of [undefined, null, 7, 'x', {}, [null, 3, { title: 5, rows: [] }, { title: 'Empty', rows: [] }, { title: 'Odd', rows: [null, { key: 3 }, { key: 'Fine', value: 1 }] }]]) {
    const lines = store.statisticsLines(bad);
    eq(Array.isArray(lines), true);
    eq(lines.every((l) => typeof l === 'string'), true);
  }
  eq(store.statisticsLines([{ title: 'Empty', rows: [] }]), []);
  // A value that is not text is drawn as the pane draws an unknown: a dash.
  eq(store.statisticsLines([{ title: 'Odd', rows: [{ key: 'Fine', value: 1 }, { key: 'Said', value: 'yes' }] }]), ['odd: Fine —; Said yes']);
});

test('streamLine is the numbers that move, as the pane says them, in its order, leaving out what is not known', () => {
  // docs/design/2026-10-30-test-automation.md, 1b: a line every STREAM_EVERY_MS.
  eq(store.STREAM_EVERY_MS, 5000);
  eq(store.streamLine(liveState({ dropped: 3 }), { in: 1536, out: 120, pictures: 23.6 }),
     'stats: 312 shown, 24 a second, 3 skipped; decode 6.4 ms; received 1.5 KiB a second; sent 120 B a second; queued 0 B');
  eq(store.streamLine(liveState()), 'stats: 312 shown; decode 6.4 ms; queued 0 B', 'before a rate is measured, none');
  eq(store.streamLine(liveState({ queuedBytes: 4 * 1024 * 1024 }), { in: 0, out: 0, pictures: 0 }),
     'stats: 312 shown, 0 a second; decode 6.4 ms; received 0 B a second; sent 0 B a second; queued 4.0 MiB');
  eq(store.streamLine({}), 'stats: nothing yet');
  for (const bad of [undefined, null, 7, 'x', []]) eq(store.streamLine(bad, bad), 'stats: nothing yet', String(bad));
  const bytes = (t) => new TextEncoder().encode(t).length;
  eq(bytes(store.streamLine(liveState({ frames: 99999999, dropped: 99999999, decodeMs: 9999.99, queuedBytes: 2 ** 40 }),
     { in: 2 ** 40, out: 2 ** 40, pictures: 9999 })) <= store.DEBUG_LINE_BYTES, true, 'never over a line');
});

test("streamLine ends with the sound's numbers in a session that asked for sound: played, dropped and why, ran dry, buffered", () => {
  // The maintainer's ask of 2026-11-24: the totals, so that two lines say
  // what the five seconds between them cost the sound.
  eq(store.streamLine(liveState({ sound: soundState() }), { in: 1536, out: 120, pictures: 23.6 }),
     'stats: 312 shown, 24 a second; decode 6.4 ms; received 1.5 KiB a second; sent 120 B a second; queued 0 B; '
     + 'sound 3000 played; dropped 3: 2 to catch up, 1 held by the browser; ran dry 1; buffered 142 ms; target 150 ms; late up to 40 ms');
  eq(store.streamLine(liveState({ sound: soundState({ dropped: { shed: 0, held: 0, refused: 0 }, dry: 0, bufferedMs: 0 }) })),
     'stats: 312 shown; decode 6.4 ms; queued 0 B; sound 3000 played; dropped 0; ran dry 0; buffered 0 ms; target 150 ms; late up to 40 ms', 'a nought is a number');
  eq(store.streamLine(liveState()), 'stats: 312 shown; decode 6.4 ms; queued 0 B', 'no sound asked, none said');
  eq(store.streamLine(liveState({ sound: {} })), 'stats: 312 shown; decode 6.4 ms; queued 0 B', 'nothing known of it yet');
  eq(store.streamLine(liveState({ sound: soundState({ played: undefined, dropped: null, bufferedMs: -1, targetMs: undefined, lateMs: NaN }) })),
     'stats: 312 shown; decode 6.4 ms; queued 0 B; sound ran dry 1', 'what is not known is left out');
  eq(store.streamLine({ sound: soundState() }),
     'stats: sound 3000 played; dropped 3: 2 to catch up, 1 held by the browser; ran dry 1; buffered 142 ms; target 150 ms; late up to 40 ms');
  for (const junk of [null, 'x', 7, []]) eq(store.streamLine(liveState({ sound: junk })), 'stats: 312 shown; decode 6.4 ms; queued 0 B', String(junk));
  // Never over a line: where the reasons would take it past one, the
  // dropped blocks are said by their count alone.
  const bytes = (t) => new TextEncoder().encode(t).length;
  const most = 99999999;
  const long = store.streamLine(liveState({ frames: most, dropped: most, decodeMs: 9999.99, queuedBytes: 2 ** 40,
    pathRoundTrip: { ms: 99999, ageMs: 0, waitingMs: 99999999 },
    sound: soundState({ played: most, dropped: { shed: most, held: most, refused: most }, dry: most, bufferedMs: 99999, faster: most,
      slower: most, longestGapMs: 99999, targetMs: 1000, lateMs: 99999 }) }),
    { in: 2 ** 40, out: 2 ** 40, pictures: 9999 });
  eq(bytes(long) <= store.DEBUG_LINE_BYTES, true, bytes(long) + ' bytes: ' + long);
  eq(long.endsWith('; sound 99999999 played; dropped 299999997; ran dry 99999999; buffered 99999 ms'), true, long);
});

test("streamLine carries the round trip to the proxy, and the sound's target, longest gap, blocks played faster and lateness", () => {
  // docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md, 4: the
  // trace that day needed the cause beside the result.
  eq(store.streamLine(liveState({ pathRoundTrip: { ms: 42.3, ageMs: 100, waitingMs: 0 } })),
     'stats: 312 shown; decode 6.4 ms; queued 0 B; round trip to the proxy 42 ms');
  eq(store.streamLine(liveState({ pathRoundTrip: { ms: 42.3, ageMs: 100, waitingMs: 3500 } })),
     'stats: 312 shown; decode 6.4 ms; queued 0 B; round trip to the proxy 42 ms, no answer for 3 s');
  eq(store.streamLine(liveState({ sound: soundState({ faster: 159, slower: 41, dry: 3, longestGapMs: 120.4, targetMs: 452, lateMs: 380, dropped: { shed: 0, quiet: 2, held: 0, refused: 0 } }) })),
     'stats: 312 shown; decode 6.4 ms; queued 0 B; sound 3000 played; dropped 2: 2 in quiet stretches; played faster 159; played slower 41; '
     + 'ran dry 3, the longest 120 ms; buffered 142 ms; target 452 ms, grown by late sound; late up to 380 ms');
  // The silence the gaps left, in all, so two lines say what the time
  // between them cost (docs/design/2026-12-11-a-paste-that-cuts-the-sound.md).
  eq(store.streamLine(liveState({ sound: soundState({ dry: 3, longestGapMs: 120.4, silentMs: 260.2, targetMs: 452, lateMs: 380 }) })),
     'stats: 312 shown; decode 6.4 ms; queued 0 B; sound 3000 played; dropped 3: 2 to catch up, 1 held by the browser; '
     + 'ran dry 3, 260 ms of silence, the longest 120 ms; buffered 142 ms; target 452 ms, grown by late sound; late up to 380 ms');
  eq(store.streamLine(liveState({ sound: soundState({ whole: false, lateMs: 0 }) })),
     'stats: 312 shown; decode 6.4 ms; queued 0 B; sound 3000 played; dropped 3: 2 to catch up, 1 held by the browser; ran dry 1; buffered 142 ms; target 150 ms, fixed');
});

test("streamStep keeps one line of the journal's room for the stream's stop line", () => {
  eq(store.DEBUG_LINES_A_SESSION, 200, "the proxy's MAX_DEBUG_LINES, held to it by the proxy's grammar test");
  eq([store.streamStep(0), store.streamStep(198), store.streamStep(199), store.streamStep(200), store.streamStep(500)],
     ['line', 'line', 'last', 'stopped', 'stopped']);
  eq([store.streamStep(-1), store.streamStep(NaN), store.streamStep(undefined), store.streamStep(2.7, 4), store.streamStep(3, 4), store.streamStep(4, 4)],
     ['line', 'line', 'line', 'line', 'last', 'stopped'], 'nonsense counts as none; the bound is the caller\'s');
  eq(store.streamStopLine(), "stats: stopped, the server's log takes 200 lines a session");
});

test('decoderHint: the address first, then the Decoder setting, then the default; a value that is not a hint is said', () => {
  // docs/design/2026-10-30-test-automation.md, M2, and
  // docs/design/2026-10-30-decoder-setting.md.
  eq([store.DEFAULT_DECODER_HINT, store.DECODER_HINTS], ['prefer-software', ['prefer-software', 'prefer-hardware', 'no-preference']]);
  eq(store.DECODER_CHOICES.map((c) => [c.value, c.label]), [['prefer-software', 'Software'], ['prefer-hardware', 'Hardware']], 'the two choices');
  eq(store.decoderHint(''), { hint: 'prefer-software', from: 'default', reason: null });
  eq(store.decoderHint('?log=debug'), { hint: 'prefer-software', from: 'default', reason: null }, 'another key is not it');
  eq(store.decoderHint('?decoder=prefer-hardware'), { hint: 'prefer-hardware', from: 'address', reason: null });
  eq(store.decoderHint('?log=trace&decoder=no-preference'), { hint: 'no-preference', from: 'address', reason: null });
  eq(store.decoderHint('?decoder='), { hint: 'prefer-software', from: 'default', reason: null }, 'an empty value is none');
  eq(store.decoderHint('', 'prefer-hardware'), { hint: 'prefer-hardware', from: 'setting', reason: null }, 'the setting without a word from the address');
  eq(store.decoderHint('?decoder=prefer-software', 'prefer-hardware'), { hint: 'prefer-software', from: 'address', reason: null }, 'the address wins');
  eq(store.decoderHint('', 'fast'), { hint: 'prefer-software', from: 'default', reason: null }, 'a stored value that is not a hint is the default, silently');
  eq(store.decoderHint('?decoder=fast'),
     { hint: 'prefer-software', from: 'default', reason: '?decoder=fast is not one of prefer-software, prefer-hardware, no-preference; asking for prefer-software' });
  eq(store.decoderHint('?decoder=fast', 'prefer-hardware').reason, '?decoder=fast is not one of prefer-software, prefer-hardware, no-preference; asking for prefer-hardware',
     'and falls back to the setting');
  eq(store.decoderHint('?decoder=Prefer-Hardware').hint, 'prefer-software', 'the spelling is WebCodecs\' own');
  const long = store.decoderHint('?decoder=' + 'x'.repeat(500));
  eq([long.hint, long.reason.length < 140], ['prefer-software', true], 'a long value is cut in the reason');
  for (const bad of [undefined, null, 7, {}, []]) eq(store.decoderHint(bad, bad), { hint: 'prefer-software', from: 'default', reason: null }, String(bad));
});

test('the Decoder setting is this browser\'s, stored only as Hardware, and read back as the default for anything else', () => {
  eq(defaultPrefs(false).decoder, 'prefer-software');
  eq(JSON.parse(serialisePrefs(defaultPrefs(false), false)).decoder, undefined, 'the default is not written');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(false), decoder: 'prefer-hardware' }, false)).decoder, 'prefer-hardware');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(false), decoder: 'no-preference' }, false)).decoder, 'no-preference', 'the address\'s value, kept if ever stored');
  eq(JSON.parse(serialisePrefs({ ...defaultPrefs(false), decoder: 'fast' }, false)).decoder, undefined);
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, decoder: 'prefer-hardware' }), false).decoder, 'prefer-hardware');
  for (const bad of ['fast', 7, true, null, '']) eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, decoder: bad }), false).decoder, 'prefer-software', String(bad));
  eq(parsePrefs('{}', false).decoder, 'prefer-software');
});


test("stageWords: core's stages, the page's, the Windows status codes and logon errors in a person's words; an unknown name as it came", () => {
  // docs/design/2026-10-30-connect-progress.md.
  eq(Object.keys(store.STAGE_WORDS), ['negotiating', 'securing', 'authenticating', 'connecting', 'licensing', 'activating', 'ready', 'logged-on']);
  eq([store.stageWords('negotiating'), store.stageWords('securing'), store.stageWords('authenticating')],
     ['Connecting to the server', 'Securing the connection', 'Signing in']);
  eq(new Set([store.stageWords('connecting'), store.stageWords('licensing'), store.stageWords('activating')]).size, 1, 'one line for the session being set up');
  eq([store.stageWords('ready'), store.stageWords('redirecting'), store.stageWords('picture'), store.stageWords('proxy')],
     ["Signed in, waiting for the server's desktop", 'The server is handing the connection over', 'Waiting for the first picture', 'Connecting through the proxy']);
  // MS-RDPBCGR 2.2.5.2, each code in the spec's meaning.
  eq([store.stageWords('status:1025'), store.stageWords('status:1026'), store.stageWords('status:1027'), store.stageWords('status:1028')],
     ['Finding the destination computer', 'Preparing the destination computer', 'Preparing the destination computer to accept the connection', 'Redirecting to the destination computer']);
  eq([store.stageWords('status:1281'), store.stageWords('status:1282'), store.stageWords('status:1283'), store.stageWords('status:1284'), store.stageWords('status:1285')],
     ['Loading the virtual machine', 'Waking the virtual machine', 'Starting the virtual machine', 'Starting to monitor the virtual machine', 'Monitoring the virtual machine again']);
  eq(store.stageWords('status:7'), 'The server reports status 7', 'a code the spec does not name');
  // 2.2.10.1.1.4.1.1: the type first, the data where the type says it failed.
  eq(store.stageWords('logon-error:4294967295:0'), 'The server refused the sign-in');
  eq(store.stageWords('logon-error:4294967294:5'), 'The server is continuing the sign-in');
  eq(store.stageWords('logon-error:4294967288:5'), 'The server says the session is busy');
  eq(store.stageWords('logon-error:3221225506:0'), 'The server refused the sign-in: the credentials are not right', 'an NTSTATUS type with the bad-password data');
  eq(store.stageWords('logon-error:3221225506:1'), 'The server refused the sign-in: the password must be changed first');
  eq(store.stageWords('logon-error:3221225506:9'), 'The server reports a sign-in error 3221225506');
  eq(store.stageWords('logged-on'), 'Signed in to the server');
  eq([store.stageWords('something-new'), store.stageWords(''), store.stageWords(undefined), store.stageWords(7)], ['something-new', '', '', ''], 'never silent, never a throw');
  for (const words of Object.values({ ...store.STAGE_WORDS, ...store.PAGE_STAGE_WORDS, ...store.SERVER_STATUS_WORDS })) {
    eq(/^[A-Z]/.test(words) && !/\.$/.test(words), true, 'sentence case, no full stop: ' + words);
  }
});

test('whimsyPick never repeats the word shown before, ends in an ellipsis, and takes nonsense randomness as the first', () => {
  eq([store.WHIMSY_AFTER_MS, store.WHIMSY_EVERY_MS, store.WHIMSY.length >= 20, new Set(store.WHIMSY).size === store.WHIMSY.length], [1500, 2500, true, true]);
  for (const w of store.WHIMSY) eq(/^[A-Z][^.…]*$/.test(w), true, 'a word or phrase, no stop of its own: ' + w);
  const seen = new Set();
  let previous = null;
  for (let i = 0; i < 400; i++) {
    const next = store.whimsyPick(previous, (i * 0.618033) % 1);
    eq(next.endsWith('…') && next !== previous, true, 'new each time: ' + next);
    seen.add(next);
    previous = next;
  }
  eq(seen.size, store.WHIMSY.length, 'every word comes round');
  eq(store.whimsyPick(null, NaN), store.WHIMSY[0] + '…');
  eq(store.whimsyPick(store.WHIMSY[0] + '…', 0), store.WHIMSY[1] + '…', 'the one before is skipped');
});

test('connectFact: a setting read when you connect, in a session, its value and when it is set', () => {
  // docs/design/2026-11-12-one-window.md, B.
  eq([store.connectFact('Software'), store.connectFact('None')], ['Software · Set when you connect', 'None · Set when you connect']);
});

test('Statistics is in the sections the design names, in their order', () => {
  eq(statisticsGroups(liveState()).map((g) => g.title), BASE);
});

test("Devices: a section while anything is shared, of states, formats, counts and sizes alone", () => {
  // docs/design/2026-12-03-camera-microphone-and-usb.md, 2.
  eq(statisticsGroups(liveState()).map((g) => g.title).includes('Devices'), false, 'nothing shared: no section');
  eq(statisticsGroups(liveState({ devices: {} })).map((g) => g.title).includes('Devices'), false, 'an empty one: none either');
  const t = { format: 'h264', width: 1280, height: 720, fpsNumerator: 30, fpsDenominator: 1 };
  const groups = statisticsGroups(liveState({ devices: {
    camera: { state: 'In use by the remote desktop at 1280 × 720', mediaType: t, samples: 300, keyframes: 5, bytes: 1048576, encodeMs: 3.04 },
    microphone: { state: 'The remote desktop is listening', format: { tag: 1, channels: 2, sampleRate: 48000, bitsPerSample: 16, blockAlign: 4 },
      packets: 100, silence: 40, bytes: 384000, level: 0.25 },
    usb: { devices: 1, requests: 12, bytesIn: 64, bytesOut: 2048 },
  } }));
  eq(groups.map((g) => g.title), [...BASE, 'Devices'], 'after the others');
  eq(rowsOf(groups, 'Devices'), [
    'Camera=In use by the remote desktop at 1280 × 720', 'Camera format=H.264 1280 × 720 at 30 fps', 'Camera samples=300, 5 keyframes, 1.0 MiB',
    'Camera encoding=3.0 ms a sample',
    'Microphone=The remote desktop is listening', 'Microphone format=PCM 16-bit, 48 kHz, 2 channels', 'Microphone packets=100, 40 of silence, 375.0 KiB',
    'Microphone level=-12 dB',
    'USB devices=1', 'USB requests=12', 'USB in / out=64 B / 2.0 KiB',
  ]);
  // One device alone, before anything is counted: dashes, never NaN.
  eq(rowsOf(statisticsGroups(liveState({ devices: { microphone: { state: 'The remote desktop is not listening', level: 0 } } })), 'Devices'),
     ['Microphone=The remote desktop is not listening', 'Microphone format=—', 'Microphone packets=—, — of silence, —', 'Microphone level=Silence']);
  eq(rowsOf(statisticsGroups(liveState({ devices: { camera: { state: 'Shared, not in use by the remote desktop' } } })), 'Devices'),
     ['Camera=Shared, not in use by the remote desktop', 'Camera format=—', 'Camera samples=—, — keyframes, —', 'Camera encoding=—']);
  // What a device carries is never a field the rows read: a sample's bytes
  // handed in by mistake say nothing.
  const leaked = statisticsGroups(liveState({ devices: { camera: { state: 'x', bytes: new Uint8Array([83, 69, 67]), data: 'SECRET' } } }));
  eq(JSON.stringify(rowsOf(leaked, 'Devices')).includes('SECRET'), false);
});

test('Network reads both totals, their rates once measured, the queue and the redirects', () => {
  eq(rowsOf(statisticsGroups(liveState()), 'Network'), ['Connection=Not measured yet', 'Received=48.2 MiB', 'Sent=5.1 KiB', 'Queued=0 B', 'Redirects=0']);
  eq(rowsOf(statisticsGroups(liveState({ redirects: 1 }), { in: 1536, out: 120, pictures: 23.6 }), 'Network'),
     ['Connection=Not measured yet', 'Received=48.2 MiB, 1.5 KiB a second', 'Sent=5.1 KiB, 120 B a second', 'Queued=0 B', 'Redirects=1']);
});

test("connectionRating says the round trip last reported in words, its age once old, and warns from Poor", () => {
  // docs/design/2026-11-11-quiet-connection-and-rating.md, 2.
  const r = store.connectionRating;
  eq(r(undefined, undefined, false), { text: 'Not measured yet', warn: false, tone: null });
  eq(r(NaN, 0, false), { text: 'Not measured yet', warn: false, tone: null });
  eq([r(3, 0), r(14.4, 0), r(14.6, 0), r(29, 0), r(30, 0), r(79, 0), r(80, 0), r(149, 0), r(150, 0), r(299, 0), r(300, 0), r(2000, 0)].map((x) => x.text),
     ['Local (3 ms)', 'Local (14 ms)', 'Excellent (15 ms)', 'Excellent (29 ms)', 'Good (30 ms)', 'Good (79 ms)', 'Fair (80 ms)',
      'Fair (149 ms)', 'Poor (150 ms)', 'Poor (299 ms)', 'Bad (300 ms)', 'Bad (2000 ms)']);
  eq([r(149, 0).warn, r(150, 0).warn, r(300, 0).warn], [false, true, true], 'Poor and Bad warn');
  eq(store.TYPING_STALL_MS, 300, "Bad starts where Automatic typing's stall does");
  eq(r(45, 9999).text, 'Good (45 ms)', 'under 10 s: now');
  eq(r(45, 12000).text, 'Good (45 ms, 12 s ago)');
  eq(r(45, 125000).text, 'Good (45 ms, 2 min ago)');
  eq(r(45, 2 * 3600000 + 60000).text, 'Good (45 ms, 2 h ago)');
  eq(r(45, 0, true), { text: 'Not answering', warn: true, tone: 'bad' }, 'quiet, whatever was last reported');
  eq(r(undefined, undefined, true), { text: 'Not answering', warn: true, tone: 'bad' });
  // Its colour (docs/design/2026-11-12-signal-and-quiet-name.md, 3).
  eq([r(3, 0), r(20, 0), r(45, 0), r(100, 0), r(200, 0), r(400, 0)].map((x) => x.tone), ['good', 'good', 'good', 'fair', 'bad', 'bad']);
  const rows = statisticsGroups(liveState({ roundTrip: { ms: 45, ageMs: 0 } })).find((g) => g.title === 'Network').rows;
  eq(rows[0], { key: 'Connection', value: 'Good (45 ms)', warn: false, tone: 'good' }, 'the first row of Network');
  eq(statisticsGroups(liveState({ roundTrip: { ms: 45, ageMs: 0 }, quiet: true })).find((g) => g.title === 'Network').rows[0],
     { key: 'Connection', value: 'Not answering', warn: true, tone: 'bad' });
});

test('signalStep smooths the round trip as RFC 6298 does and changes level with hysteresis: down at once, up after 5 s', () => {
  // docs/design/2026-11-12-signal-and-quiet-name.md, Smoothed.
  eq([store.SIGNAL_GAIN, store.SIGNAL_MARGIN, store.SIGNAL_RISE_MS], [1 / 8, 0.15, 5000]);
  const step = store.signalStep;
  eq(step(null, 0, null), null, 'nothing reported: nothing');
  let st = step(null, 0, 70);
  eq([st.srtt, st.level, st.at], [70, 2, 0], 'the first report taken as it is: Good');
  st = step(st, 500, 400);
  eq([Math.round(st.srtt * 100) / 100, st.level], [111.25, 3], 'a spike moves it an eighth: 111 ms, 15 % past Good\'s 80 ms bound, so Fair at once');
  // A link wandering about the 80 ms bound does not flap.
  st = step(null, 0, 78);
  const levels = [];
  for (let i = 1; i <= 40; i++) { st = step(st, i * 500, i % 2 ? 84 : 76); levels.push(st.level); }
  eq([...new Set(levels)], [2], '76 and 84 ms by turns: Good throughout');
  // Down: past the bound by 15 %, at once.
  st = { srtt: 91, at: 0, level: 2, betterSince: null };
  eq(step(st, 500, null).level, 2, 'at 91 ms, under 92 (80 + 15 %): still Good');
  eq(step({ ...st, srtt: 92 }, 500, null).level, 3, 'at 92: Fair');
  // Up: 15 % inside the better level, for 5 s.
  st = { srtt: 60, at: 0, level: 3, betterSince: null };
  st = step(st, 500, null);
  eq([st.level, st.betterSince], [3, 500], 'at 60 ms, inside Good by 15 %: noted, still Fair');
  st = step(st, 5000, null);
  eq(st.level, 3, '4.5 s on: still Fair');
  st = step(st, 5500, null);
  eq([st.level, st.betterSince], [2, null], '5 s on: Good');
  st = { srtt: 75, at: 0, level: 3, betterSince: 0 };
  eq(step(st, 9000, null).betterSince, null, 'back near the bound before 5 s: the wait starts over');
  eq([step(st, 9000, null).level], [3]);
});

test('connectionRating takes the level signalStep holds, its words agreeing with the bar', () => {
  eq(store.connectionRating(91.4, 0, false, 2), { text: 'Good (91 ms)', warn: false, tone: 'good' }, 'Good held over 80 ms by the hysteresis');
  eq(store.connectionSignal(91.4, 0, false, 2), { bars: 3, tone: 'good', label: 'Good (91 ms)' });
  eq(store.connectionRating(91.4, 0, true, 2).text, 'Not answering', 'quiet first, whatever the level');
});

test("connectionSignal: the bar's bars and their colour, from the same rating as Statistics' row", () => {
  // docs/design/2026-11-12-signal-and-quiet-name.md, 2.
  const sig = store.connectionSignal;
  eq([3, 20, 45, 100, 200, 400].map((ms) => [sig(ms, 0).bars, sig(ms, 0).tone]),
     [[4, 'good'], [4, 'good'], [3, 'good'], [2, 'fair'], [1, 'bad'], [1, 'bad']]);
  eq(sig(45, 0, true), { bars: 0, tone: 'bad', label: 'Not answering' }, 'quiet');
  eq(sig(undefined, undefined), { bars: 0, tone: null, label: 'Not measured yet' }, 'nothing reported yet: no colour');
  eq(sig(45, 12000).label, 'Good (45 ms, 12 s ago)', "its words the rating's, the age included");
});

test('a queue the page is behind on is the one row of Network that warns', () => {
  // The session bar's threshold, so the two never disagree.
  const rows = statisticsGroups(liveState({ queuedBytes: 4 * 1024 * 1024 })).find((g) => g.title === 'Network').rows;
  eq(rows[3], { key: 'Queued', value: '4.0 MiB', warn: true });
  eq([rows[1].warn, rows[2].warn, rows[4].warn], [false, false, false], 'the totals are not a problem, however big');
  eq(statisticsGroups(liveState()).find((g) => g.title === 'Network').rows[3].warn, false);
});

test('Video reads the pictures shown, a second and skipped, the decode time, the codec and the decoder hint', () => {
  eq(rowsOf(statisticsGroups(liveState()), 'Video'),
     ['Pictures=312 shown', 'Decoding=6.4 ms a picture', 'Codec=H.264 (avc1.64082A)', 'Decoder hint=prefer-software']);
  eq(rowsOf(statisticsGroups(liveState({ dropped: 3 }), { in: 0, out: 0, pictures: 23.6 }), 'Video')[0], 'Pictures=312 shown, 24 a second, 3 skipped');
  // Two monitors are two H.264 streams; another codec is named as it is.
  eq(rowsOf(statisticsGroups(liveState({ codec: 'avc1.64082A, avc1.640028' })), 'Video')[2], 'Codec=H.264 (avc1.64082A, avc1.640028)');
  eq(rowsOf(statisticsGroups(liveState({ codec: 'vp8' })), 'Video')[2], 'Codec=vp8');
});

test('Video counts the pictures core painted with the ones decoded here, and names their codecs', () => {
  // SC-18 of docs/audit/2026-11-16-server-compatibility.md: a session drawn
  // in bitmap codecs read "0 shown" with its picture on screen.
  eq([store.picturesShown(312, 40), store.picturesShown(undefined, 40), store.picturesShown(5, NaN), store.picturesShown(0, 0)],
     [352, 40, 5, 0], 'the two counts together, each as far as it is known');
  eq(store.picturesShown(undefined, undefined), undefined, 'neither known is no count');
  eq(store.picturesShown(3, -1), 3, 'a count below nothing is none');
  // xrdp's: no H.264, so no decode time and no decoder hint.
  eq(rowsOf(statisticsGroups(liveState({ frames: 45, decodeMs: null, codec: '', bitmapCodecs: 'Planar, Progressive', decoder: null })), 'Video'),
     ['Pictures=45 shown', 'Decoding=—', 'Codec=Planar, Progressive', 'Decoder hint=—']);
  // A session of both names both, the H.264 streams first.
  eq(rowsOf(statisticsGroups(liveState({ bitmapCodecs: 'ClearCodec' })), 'Video')[2], 'Codec=H.264 (avc1.64082A), ClearCodec');
  eq(rowsOf(statisticsGroups(liveState({ codec: 'vp8', bitmapCodecs: 'Planar' })), 'Video')[2], 'Codec=vp8, Planar');
  // Nothing readable is nothing said.
  eq([0, null, undefined, '', ' , '].map((bitmapCodecs) => rowsOf(statisticsGroups(liveState({ bitmapCodecs })), 'Video')[2]),
     Array(5).fill('Codec=H.264 (avc1.64082A)'));
  eq(rowsOf(statisticsGroups(liveState({ codec: '', bitmapCodecs: '' })), 'Video')[2], 'Codec=—');
});

test("roundTripFeed takes the server's own round trip while it measures on its own clock, else the path's, and feeds Automatic by either", () => {
  // docs/design/2026-11-17-a-round-trip-of-our-own.md.
  eq(store.ROUND_TRIP_OWN_TICKS, 3);
  let s = null;
  const tick = (reading) => {
    const r = store.roundTripFeed(s, { serverMs: undefined, reports: 0, unprompted: 0, pathMs: undefined, answers: 0, waitingMs: undefined, ...reading });
    s = r.state;
    return r;
  };
  // xrdp: nothing of the server's, the path answering every tick.
  eq(tick({}), { state: s, source: null, value: undefined, typing: { roundTrip: undefined, reports: 0 } }, 'nothing measured yet');
  let r = tick({ pathMs: 41, answers: 1 });
  eq([r.source, r.value, r.typing], ['path', 41, { roundTrip: 41, reports: 1 }]);
  r = tick({ pathMs: 41, answers: 1 });
  eq([r.source, r.value, r.typing.reports], ['path', undefined, 1], 'no new answer: nothing fresh');
  // A ping that has waited 300 ms is a stall seen as it happens.
  r = tick({ pathMs: 41, answers: 1, waitingMs: 299 });
  eq(r.typing, { roundTrip: undefined, reports: 1 });
  r = tick({ pathMs: 41, answers: 1, waitingMs: 800 });
  eq(r.typing, { roundTrip: 800, reports: 2 }, 'a wait of 300 ms or more, fresh at each reading');
  r = tick({ pathMs: 1900, answers: 2 });
  eq([r.value, r.typing], [1900, { roundTrip: 1900, reports: 3 }], 'and its answer when it comes');
  // A ping never answered, by a proxy that answers none, is no stall.
  s = null;
  eq(tick({ waitingMs: 60000 }).typing, { roundTrip: undefined, reports: 0 });
  // Windows: a report now and then, none of its requests unprompted: the
  // path's is the connection's, and Automatic hears both.
  s = null;
  tick({});
  r = tick({ serverMs: 44, reports: 1 });
  eq([r.source, r.value], ['server', 44], "the server's word while the path has not answered");
  r = tick({ serverMs: 44, reports: 1, pathMs: 41, answers: 1 });
  eq([r.source, r.value], ['path', 41]);
  r = tick({ serverMs: 950, reports: 2, pathMs: 41, answers: 2 });
  eq([r.source, r.value, r.typing.roundTrip], ['path', 41, 950], "the worst of the fresh ones is Automatic's");
  // gnome-remote-desktop: unprompted requests on three readings, and from
  // then on its own measurement, which holds the whole way to the server.
  s = null;
  tick({});
  eq(tick({ serverMs: 3, reports: 1, unprompted: 1, pathMs: 2, answers: 1 }).source, 'path');
  eq(tick({ serverMs: 3, reports: 2, unprompted: 2, pathMs: 2, answers: 2 }).source, 'path');
  r = tick({ serverMs: 3, reports: 3, unprompted: 3, pathMs: 2, answers: 3 });
  eq([r.source, r.value], ['server', 3], 'three readings: the server keeps its own clock');
  r = tick({ serverMs: 3, reports: 3, unprompted: 3, pathMs: 2, answers: 4 });
  eq([r.source, r.value], ['server', undefined], 'and a path answer is not its fresh report');
  // A new login's counts start under the last: counted from there, the
  // server's clock to be seen again.
  r = tick({ serverMs: undefined, reports: 0, unprompted: 0, pathMs: 2, answers: 1 });
  eq([r.source, r.value], ['path', 2], "its first answer, counted from nothing");
  r = tick({ serverMs: 77, reports: 1, pathMs: 5, answers: 2 });
  eq([r.source, r.value, r.typing.roundTrip], ['path', 5, 77]);
});

test("Statistics says a round trip to the proxy is one, and has a row for each measurement there is", () => {
  eq(store.connectionRating(42, 0, false, undefined, 'path'), { text: 'Good (42 ms to the proxy)', warn: false, tone: 'good' });
  eq(store.connectionRating(42, 12000, false, undefined, 'path').text, 'Good (42 ms to the proxy, 12 s ago)');
  eq(store.connectionRating(42, 0, false, undefined, 'server').text, 'Good (42 ms)');
  eq(store.connectionSignal(42, 0, false, undefined, 'path').label, 'Good (42 ms to the proxy)');
  const network = (over) => rowsOf(statisticsGroups(liveState(over)), 'Network');
  eq(network({}).length, 5, 'none measured: no row of either');
  eq(network({ roundTrip: { ms: 41, ageMs: 200, via: 'path' }, pathRoundTrip: { ms: 41.4, ageMs: 200 } }),
     ['Connection=Good (41 ms to the proxy)', 'Received=48.2 MiB', 'Sent=5.1 KiB', 'Queued=0 B', 'Redirects=0', 'Round trip to the proxy=41 ms']);
  eq(network({ roundTrip: { ms: 3, ageMs: 200, via: 'server' }, pathRoundTrip: { ms: 2, ageMs: 100 }, serverRoundTrip: { ms: 3, ageMs: 200 } }).slice(5),
     ['Round trip to the proxy=2 ms', 'Round trip the server reports=3 ms']);
  // A Windows server's rare word, with its age; a ping still waiting.
  eq(network({ pathRoundTrip: { ms: 41, ageMs: 2600, waitingMs: 2100 }, serverRoundTrip: { ms: 44, ageMs: 71000 } }).slice(5),
     ['Round trip to the proxy=41 ms, no answer for 2 s', 'Round trip the server reports=44 ms, 1 min ago']);
});

test('Display reads the desktop and the visible area', () => {
  eq(rowsOf(statisticsGroups(liveState()), 'Display'), ['Desktop=1280 × 800', 'Visible area=1280 × 800 at 0,0, scale 1']);
  // And the scale the desktop was asked at, with what it looks like where
  // the page knows, a touch screen's
  // (docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md).
  eq(rowsOf(statisticsGroups(liveState({ width: 1120, height: 1498, scale: 1.75, looks: { width: 640, height: 856 } })), 'Display'),
     ['Desktop=1120 × 1498', 'Scale=175 %, looks like 640 × 856', 'Visible area=1280 × 800 at 0,0, scale 1']);
  eq(rowsOf(statisticsGroups(liveState({ scale: 2, looks: null })), 'Display')[1], 'Scale=200 %');
});

test('Input counts held keys, names the codes it could not map, the keys handled late, and how keys go', () => {
  eq(rowsOf(statisticsGroups(liveState({ heldKeys: 2, unmapped: ['F13', 'Lang1'] })), 'Input'),
     ['Held keys=2', 'Unmapped key codes=F13, Lang1', 'Keys handled late=0', 'Typing=Whole key presses']);
  eq(rowsOf(statisticsGroups(liveState()), 'Input'), ['Held keys=0', 'Unmapped key codes=none', 'Keys handled late=0', 'Typing=Whole key presses']);
  // docs/design/2026-11-04-typing-modes.md: which way keys go now, read
  // off typingWords.
  eq(rowsOf(statisticsGroups(liveState({ typing: { chosen: 'by-network', stalled: false } })), 'Input')[3], 'Typing=Automatic, as you type');
  eq(rowsOf(statisticsGroups(liveState({ typing: { chosen: 'by-network', stalled: true } })), 'Input')[3], 'Typing=Automatic, whole key presses while the network is unsteady');
  eq(rowsOf(statisticsGroups(liveState({ typing: { chosen: 'steady', stalled: false } })), 'Input')[3], 'Typing=When released');
  // Key events the page handled KEY_LATE_MS or more after the browser
  // stamped them (docs/design/2026-10-28-steady-typing.md).
  eq(rowsOf(statisticsGroups(liveState({ lateKeys: { count: 3, longestMs: 812.4 } })), 'Input')[2], 'Keys handled late=3, longest 812 ms');
  eq(rowsOf(statisticsGroups(liveState({ lateKeys: undefined })), 'Input')[2], 'Keys handled late=—');
});

test('Statistics says what it does not know instead of printing NaN', () => {
  // It is drawn from the moment it opens, before a decoder is configured
  // and before a picture has been drawn.
  const groups = statisticsGroups({});
  eq(rowsOf(groups, 'Network'), ['Connection=Not measured yet', 'Received=—', 'Sent=—', 'Queued=—', 'Redirects=—']);
  eq(rowsOf(groups, 'Video'), ['Pictures=—', 'Decoding=—', 'Codec=—', 'Decoder hint=—']);
  eq(rowsOf(groups, 'Display'), ['Desktop=—', 'Visible area=—']);
  eq(rowsOf(groups, 'Input'), ['Held keys=—', 'Unmapped key codes=—', 'Keys handled late=—', 'Typing=—']);
  for (const junk of [null, undefined, 'state', 7]) eq(statisticsGroups(junk).map((g) => g.title), BASE, String(junk));
  eq(rowsOf(statisticsGroups(liveState(), 'rates'), 'Network')[1], 'Received=48.2 MiB', 'rates that are not rates are none');
});

/// A session's sound as the page hands it to Statistics
/// (docs/design/2026-11-10-sound-and-pointer-numbers.md, 3).
function soundState(over) {
  return Object.assign({ state: 'Playing', codec: 'opus', rate: 48000, channels: 2, bits: 16, bytes: 1_234_567, played: 3000,
    dropped: { shed: 2, held: 1, refused: 0 }, dry: 1, longestGapMs: 0, faster: 0, slower: 0, bufferedMs: 142.4, targetMs: 150, lateMs: 40.2, whole: true,
    levelL: 48, levelR: 46 }, over || {});
}

test('a session that asked for sound has a Sound section after Video, and one that did not has none', () => {
  eq(statisticsGroups(liveState()).map((g) => g.title), BASE, 'no sound asked');
  const groups = statisticsGroups(liveState({ sound: soundState() }));
  eq(groups.map((g) => g.title), ['Network', 'Video', 'Sound', 'Display', 'Input']);
  eq(rowsOf(groups, 'Sound'), ['State=Playing', 'Format=Opus, 48 kHz, 2 channels', 'Received=1.2 MiB', 'Blocks played=3000',
    'Blocks dropped=3: 2 to catch up, 1 held by the browser', 'Played faster=0', 'Played slower=0', 'Ran dry=1', 'Buffered=142 ms', 'Target=150 ms',
    'Arriving late=up to 40 ms in the last 20 s', 'Level=-12 dB left, -14 dB right']);
  eq(rowsOf(statisticsGroups(liveState({ sound: soundState() }), { in: 0, out: 0, pictures: 0, sound: 16000 }), 'Sound')[2],
     'Received=1.2 MiB, 15.6 KiB a second', 'its rate once measured');
  for (const junk of [null, 'x', 7, []]) eq(statisticsGroups(liveState({ sound: junk })).map((g) => g.title), BASE, String(junk));
});

test("Statistics' Sound says PCM's depth, a mono level, every reason a block was dropped, and what it does not know", () => {
  const rows = (over) => rowsOf(statisticsGroups(liveState({ sound: soundState(over) })), 'Sound');
  eq(rows({ codec: 'pcm', rate: 44100, channels: 1, levelR: null })[1], 'Format=PCM 16-bit, 44.1 kHz, 1 channel');
  eq(rows({ channels: 1, levelR: null })[11], 'Level=-12 dB');
  eq(rows({ levelL: 0, levelR: 0 })[11], 'Level=Silence left, Silence right');
  eq(rows({ dropped: { shed: 0, held: 0, refused: 0 } })[4], 'Blocks dropped=0');
  eq(rows({ dropped: { shed: 0, held: 0, refused: 4 } })[4], 'Blocks dropped=4: 4 refused by the browser');
  eq(rowsOf(statisticsGroups(liveState({ sound: {} })), 'Sound'),
     ['State=—', 'Format=—', 'Received=—', 'Blocks played=—', 'Blocks dropped=—', 'Played faster=—', 'Played slower=—', 'Ran dry=—', 'Buffered=—',
       'Target=—', 'Arriving late=—', 'Level=—']);
});

test("Statistics' Sound says the target, how late sound came, the longest gap, the blocks dropped while quiet and those played faster or slower", () => {
  // docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md, 4.
  const rows = (over) => rowsOf(statisticsGroups(liveState({ sound: soundState(over) })), 'Sound');
  eq(rows({ targetMs: 452.4, lateMs: 380.2, dry: 3, longestGapMs: 120.4, faster: 159, slower: 41, dropped: { shed: 0, quiet: 4, held: 0, refused: 0 } }).slice(4, 11),
     ['Blocks dropped=4: 4 in quiet stretches', 'Played faster=159', 'Played slower=41', 'Ran dry=3, the longest 120 ms', 'Buffered=142 ms',
       'Target=452 ms, grown by late sound', 'Arriving late=up to 380 ms in the last 20 s']);
  eq(rows({ whole: false })[9], 'Target=150 ms, fixed', 'with the setting off');
  eq([rows({ lateMs: 0.4 })[10], rows({ dry: 0, longestGapMs: 300 })[7]], ['Arriving late=On time', 'Ran dry=0']);
  // With the silence the gaps left in all.
  eq([rows({ dry: 3, longestGapMs: 120.4, silentMs: 260.2 })[7], rows({ dry: 0, silentMs: 0 })[7], rows({ dry: 2, longestGapMs: 0.4, silentMs: 0.6 })[7]],
     ['Ran dry=3, 260 ms of silence, the longest 120 ms', 'Ran dry=0', 'Ran dry=2']);
  eq(rows({ dry: 1, longestGapMs: 440.2, silentMs: 440.2 })[7], 'Ran dry=1, 440 ms of silence', 'one gap is its own longest');
  eq(rows({ dropped: { shed: 2, quiet: 3, held: 1, refused: 0 } })[4], 'Blocks dropped=6: 2 to catch up, 3 in quiet stretches, 1 held by the browser');
});

/// The pointer's numbers as the page hands them to Statistics' Input.
function pointerState(over) {
  return Object.assign({ held: [], x: 812, y: 440, width: 2560, height: 1440, late: { count: 0, longestMs: 0 }, moves: 4210, wheel: 36,
    presses: 57, lastPressAgoMs: 1234 }, over || {});
}

test("Statistics' Input has the pointer's rows after the keyboard's, and a touch screen's last gesture", () => {
  const input = (over, rates) => rowsOf(statisticsGroups(liveState({ pointer: pointerState(over) }), rates), 'Input');
  const keys = ['Held keys=0', 'Unmapped key codes=none', 'Keys handled late=0', 'Typing=Whole key presses'];
  eq(input(), [...keys, 'Held buttons=none', 'Pointer=812, 440 on 2560 × 1440', 'Pointer handled late=0', 'Moves sent=4210', 'Wheel steps sent=36',
    'Presses sent=57, the last 1.2 s ago']);
  eq(input({ held: ['left', 'right'] })[4], 'Held buttons=left, right');
  eq(input({ late: { count: 2, longestMs: 140.6 } })[6], 'Pointer handled late=2, longest 141 ms');
  eq(input({}, { in: 0, out: 0, pictures: 0, moves: 119.6 })[7], 'Moves sent=4210, 120 a second');
  eq(input({ width: undefined, height: undefined })[5], 'Pointer=812, 440', 'no desktop yet');
  eq(input({ x: undefined, y: undefined })[5], 'Pointer=—', 'no move yet');
  // A touch screen's: `gesture` given, null before the first.
  eq(input({ gesture: null }).slice(10), ['Last gesture=None yet']);
  eq(input({ gesture: 'Double tap' }).slice(10), ['Last gesture=Double tap']);
  eq(rowsOf(statisticsGroups(liveState({ pointer: {} })), 'Input').slice(4),
     ['Held buttons=—', 'Pointer=—', 'Pointer handled late=—', 'Moves sent=—', 'Wheel steps sent=—', 'Presses sent=—'], 'nothing measured');
  eq(rowsOf(statisticsGroups(liveState()), 'Input'), keys, 'no pointer handed: the keyboard\'s alone, as before');
});

test("Statistics' Presses sent says how long ago the last press left the page, to a tenth of a second under a minute", () => {
  // docs/design/2026-11-10-sound-and-pointer-numbers.md, 13: a Send just
  // after a click that did nothing says whether that click left the page.
  const presses = (over) => rowsOf(statisticsGroups(liveState({ pointer: pointerState(over) })), 'Input')[9];
  eq(presses(), 'Presses sent=57, the last 1.2 s ago');
  eq(presses({ lastPressAgoMs: 40 }), 'Presses sent=57, the last 0.0 s ago', 'just now');
  eq(presses({ lastPressAgoMs: 59_949 }), 'Presses sent=57, the last 59.9 s ago');
  eq(presses({ lastPressAgoMs: 125_400 }), 'Presses sent=57, the last 2m 5s ago', 'past a minute, as a duration');
  eq(presses({ presses: 0, lastPressAgoMs: null }), 'Presses sent=0', 'none yet: no age');
  for (const age of [null, undefined, -5, NaN, 'x']) eq(presses({ lastPressAgoMs: age }), 'Presses sent=57', `an age not known: ${age}`);
  for (const n of [undefined, null, -1, 1.5, 'x']) eq(presses({ presses: n }), 'Presses sent=—', `a count not known: ${n}`);
});

test("streamLine says the presses sent, which never give way", () => {
  // The same section: two lines say how many presses went between them.
  eq(store.streamLine(liveState({ pointer: pointerState() }), { in: 1536, out: 120, pictures: 23.6 }),
     'stats: 312 shown, 24 a second; decode 6.4 ms; received 1.5 KiB a second; sent 120 B a second; queued 0 B; presses 57');
  eq(store.streamLine(liveState({ pointer: pointerState({ presses: 0 }) })), 'stats: 312 shown; decode 6.4 ms; queued 0 B; presses 0', 'a nought is a number');
  eq(store.streamLine(liveState({ pointer: pointerState({ presses: undefined }) })), 'stats: 312 shown; decode 6.4 ms; queued 0 B', 'not known, left out');
  eq(store.streamLine(liveState({ pointer: pointerState(), sound: soundState() })),
     'stats: 312 shown; decode 6.4 ms; queued 0 B; presses 57; '
     + 'sound 3000 played; dropped 3: 2 to catch up, 1 held by the browser; ran dry 1; buffered 142 ms; target 150 ms; late up to 40 ms',
     'before the sound');
  const bytes = (t) => new TextEncoder().encode(t).length;
  const long = store.streamLine(liveState({ frames: 99999999, dropped: 99999999, decodeMs: 9999.99, queuedBytes: 2 ** 40,
    pointer: pointerState({ presses: 99999999 }), sound: soundState() }), { in: 2 ** 40, out: 2 ** 40, pictures: 9999 });
  eq([bytes(long) <= store.DEBUG_LINE_BYTES, long.includes('; presses 99999999')], [true, true], 'never over a line, and still there');
});

test('a bigint byte total is a byte total', () => {
  // bytes_in and bytes_out cross from wasm as BigInt.
  eq(rowsOf(statisticsGroups(liveState({ bytesIn: 1024n, bytesOut: 0n })), 'Network').slice(1, 3), ['Received=1.0 KiB', 'Sent=0 B']);
});

test('numbersRate is how much each count grew a second between two readings, and nothing it cannot measure', () => {
  const at = (ms, bytesIn, bytesOut, frames) => ({ at: ms, bytesIn, bytesOut, frames });
  // bytes_in is a bigint, bytes_out a number: both are read.
  eq(store.numbersRate(at(1000, 1000n, 10, 5), at(3000, 5000n, 30, 53)), { in: 2000, out: 10, pictures: 24 });
  eq(store.numbersRate(undefined, at(3000, 5000n, 30, 53)), undefined, 'one reading');
  eq(store.numbersRate(at(3000, 5000n, 30, 53), at(3000, 5000n, 30, 53)), undefined, 'no time between');
  // A count that went down started over (a redirect's decoders): no rate.
  eq(store.numbersRate(at(1000, 1000n, 10, 50), at(3000, 5000n, 30, 2)), undefined, 'frames started over');
  eq(store.numbersRate(at(1000, undefined, 10, 5), at(3000, 5000n, 30, 53)), undefined, 'a count unmeasured');
  // The sound's bytes and the moves sent, where both readings have them,
  // with no say over the rest (a session without sound has the network's).
  const more = (ms, soundBytes, moves) => ({ ...at(ms, 1000n, 10, 5), soundBytes, moves });
  eq(store.numbersRate(more(1000, 4000, 100), more(3000, 36000, 300)), { in: 0, out: 0, pictures: 0, sound: 16000, moves: 100 });
  eq(store.numbersRate(more(1000, undefined, 100), more(3000, undefined, 300)), { in: 0, out: 0, pictures: 0, moves: 100 }, 'no sound');
  eq(store.numbersRate(more(1000, 4000, 300), more(3000, 36000, 100)), { in: 0, out: 0, pictures: 0, sound: 16000 }, 'the moves started over');
});

/// One surface's numbers, as the page hands them to Statistics.
function surface(surfaceId, frames, dropped, lastPictureAgoMs) {
  return { surfaceId, frames, dropped, lastPictureAgoMs };
}

test('with one surface or none Video has no surface rows', () => {
  // Every one-monitor session: the per-surface rows would repeat the
  // summed ones.
  const today = statisticsGroups(liveState());
  const one = surface(3, 312, 0, 16);
  for (const surfaces of [undefined, null, [], [one], 'junk', 7, [null], [one, null, 'x']]) {
    eq(statisticsGroups(liveState({ surfaces })), today, JSON.stringify(surfaces));
  }
});

test('with two surfaces each has its pictures and the age of its last picture', () => {
  // So a monitor that stops on its own shows, rather than hiding in a sum
  // the other keeps rising. The summed row stays, first; the surfaces
  // follow in id order, whatever order the page has them in.
  const groups = statisticsGroups(liveState({
    frames: 624, dropped: 3,
    surfaces: [surface(2, 312, 0, 14_200), surface(1, 312, 3, 16)],
  }));
  eq(rowsOf(groups, 'Video'), [
    'Pictures=624 shown, 3 skipped',
    'Surface 1=312 shown, 3 skipped', 'Surface 1 last picture=0s ago',
    'Surface 2=312 shown, 0 skipped', 'Surface 2 last picture=14s ago',
    'Decoding=6.4 ms a picture', 'Codec=H.264 (avc1.64082A)', 'Decoder hint=prefer-software',
  ]);
  for (const title of ['Network', 'Display', 'Input']) eq(rowsOf(groups, title), rowsOf(statisticsGroups(liveState()), title), title);
});

test('a surface with no picture yet says so, and one not measured says nothing', () => {
  // null is the page's "has drawn nothing": a surface waiting for its first
  // keyframe.
  const groups = statisticsGroups(liveState({
    surfaces: [surface(1, 0, 0, null), surface(2, undefined, undefined, undefined),
      surface(3, 5, 0, NaN), surface(4, 5, 0, -1)],
  }));
  eq(rowsOf(groups, 'Video').slice(1, 9), [
    'Surface 1=0 shown, 0 skipped', 'Surface 1 last picture=none yet',
    'Surface 2=—', 'Surface 2 last picture=—',
    'Surface 3=5 shown, 0 skipped', 'Surface 3 last picture=—',
    'Surface 4=5 shown, 0 skipped', 'Surface 4 last picture=—',
  ]);
});

test('a still monitor is not marked as a fault', () => {
  // At grd's greeter only the primary's picture changes, so an old last
  // picture is the normal case for the other monitor.
  const groups = statisticsGroups(liveState({ surfaces: [surface(1, 900, 0, 5), surface(2, 1, 0, 3_600_000)] }));
  for (const r of groups.find((g) => g.title === 'Video').rows) eq(r.warn, false, r.key);
  eq(rowsOf(groups, 'Video')[4], 'Surface 2 last picture=1h 0m 0s ago');
});

/// A Use all screens session as pass A of item 5's desk check reads it:
/// the laptop's view at 200% under the bar, the external display beside it, the tab
/// hidden by Cmd+Tab and the companion drawing.
function screensState(over) {
  return Object.assign({
    companionOpen: true,
    windows: [
      { fullscreen: true, visible: false, keys: 0 },
      { fullscreen: true, visible: true, keys: 2 },
    ],
    tabHiddenMs: 383_200,
    layout: [
      { left: 0, top: 0, width: 3600, height: 2172, primary: true, scale: 200 },
      { left: 3600, top: -166, width: 3840, height: 1600, primary: false, scale: 0 },
    ],
    // The layout's desktop as the wasm's layout_desktop gave it, which the
    // page keeps beside the layout (setSessionLayout).
    desktop: { width: 7440, height: 2338 },
    parts: [{ x: 0, y: 166, width: 3600, height: 2172 }, { x: 3600, y: 0, width: 3840, height: 1600 }],
    views: [{ pictures: 11_490, bitmaps: 3 }, { pictures: 11_470, bitmaps: 0 }],
  }, over || {});
}

test('without a screens state Statistics has no Screens section', () => {
  const today = statisticsGroups(liveState());
  for (const screens of [undefined, null, 'junk', 7, [], true]) {
    eq(statisticsGroups(liveState({ screens })), today, JSON.stringify(screens));
  }
});

test('a Use all screens session adds a Screens section, last, and moves no other', () => {
  const groups = statisticsGroups(liveState({ screens: screensState() }));
  eq(groups.map((g) => g.title), [...BASE, 'Screens']);
  for (const title of BASE) eq(rowsOf(groups, title), rowsOf(statisticsGroups(liveState()), title), title);
});

test('Screens reads the windows, the layout sent, the parts and what each view drew', () => {
  // What the desk check reads off the screens, since DevTools is never
  // attached.
  eq(rowsOf(statisticsGroups(liveState({ screens: screensState() })), 'Screens'), [
    'Companion=open',
    'Tab window=fullscreen, hidden, 0 keys held',
    'Companion window=fullscreen, visible, 2 keys held',
    'Tab hidden=6m 23s',
    'Layout sent=7440 × 2338, 2 monitors',
    'Monitor 0=0, 0, 3600 × 2172, primary, 200%',
    'Monitor 1=3600, -166, 3840 × 1600',
    'Part 0=0, 166, 3600 × 2172',
    'Part 1=3600, 0, 3840 × 1600',
    'View 0=11490 pictures, 3 bitmaps',
    'View 1=11470 pictures, 0 bitmaps',
  ]);
});

test('Screens says what it does not know, and a closed companion and a visible tab', () => {
  const groups = statisticsGroups(liveState({ screens: screensState({
    companionOpen: false,
    windows: [{ fullscreen: false, visible: true, keys: 1 }, null],
    tabHiddenMs: null,
    parts: [{ x: 0, y: 0, width: 3600, height: 2172 }, null],
    views: [{ pictures: 5 }],
  }) }));
  eq(rowsOf(groups, 'Screens'), [
    'Companion=closed',
    'Tab window=not fullscreen, visible, 1 keys held',
    'Companion window=—',
    'Tab hidden=no',
    'Layout sent=7440 × 2338, 2 monitors',
    'Monitor 0=0, 0, 3600 × 2172, primary, 200%',
    'Monitor 1=3600, -166, 3840 × 1600',
    'Part 0=0, 0, 3600 × 2172',
    // A monitor the server did not serve.
    'Part 1=none',
    'View 0=5 pictures, — bitmaps',
  ]);
  eq(rowsOf(statisticsGroups(liveState({ screens: {} })), 'Screens'), [
    'Companion=—', 'Tab window=—', 'Companion window=—', 'Tab hidden=—', 'Layout sent=—',
  ]);
});

test("Screens' layout sent is the desktop it is handed, not one it works out", () => {
  // The union is the wasm's layout_desktop (R2).
  const rows = (over) => rowsOf(statisticsGroups(liveState({ screens: screensState(over) })), 'Screens')
    .filter((r) => r.startsWith('Layout sent='));
  eq(rows({ desktop: { width: 1, height: 2 } }), ['Layout sent=1 × 2, 2 monitors']);
  for (const desktop of [undefined, null, {}, { width: NaN, height: 2 }, 'junk']) {
    eq(rows({ desktop }), ['Layout sent=—'], JSON.stringify(desktop));
  }
  eq(rows({ layout: [] }), ['Layout sent=—'], 'no layout');
});

test('nothing in Screens warns', () => {
  // A hidden tab and a closed companion are what the desk check sets out
  // to cause.
  const groups = statisticsGroups(liveState({ screens: screensState({ companionOpen: false }) }));
  for (const r of groups.find((g) => g.title === 'Screens').rows) eq(r.warn, false, r.key);
});

// ── Statistics' Clipboard section (docs/design/2026-09-28-clipboard.md) ──
// "What the page shows": the mode, the direction and the control-character
// mode, and counts and sizes only, never a character of the text.

/// A session that shares the clipboard, as the page hands Statistics.
function clipboardState(over) {
  return Object.assign({
    channel: true, auto: false, direction: 'both', controls: 'strip', limit: 8,
    offersSent: 3, offersAlreadyThere: 1, offersAlreadyOffered: 2, offersRefused: 0,
    textsIn: 4, textsNotCopied: 1, bytesIn: 2048, bytesOut: 9890,
    imagesIn: 2, imagesOut: 1, imagesAlreadyThere: 0, imagesAlreadyOffered: 1, imagesRefused: 1, imagesNotCopied: 1,
    imageBytesIn: 3 * 1024 * 1024, imageBytesOut: 312 * 1024,
    writes: { made: 3, held: 1, dropped: 1, failed: 0, images: { made: 1, held: 0, dropped: 1, failed: 0 } },
  }, over || {});
}

test('without a clipboard state Statistics has no Clipboard section', () => {
  const today = statisticsGroups(liveState());
  for (const clipboard of [undefined, null, 'junk', 7, [], true]) {
    eq(statisticsGroups(liveState({ clipboard })), today, JSON.stringify(clipboard));
  }
});

test('a session that shares the clipboard adds its section after Input, before Screens, and moves no other', () => {
  eq(statisticsGroups(liveState({ clipboard: clipboardState() })).map((g) => g.title), [...BASE, 'Clipboard']);
  const both = statisticsGroups(liveState({ clipboard: clipboardState(), screens: screensState() }));
  eq(both.map((g) => g.title), [...BASE, 'Clipboard', 'Screens']);
  for (const title of BASE) eq(rowsOf(both, title), rowsOf(statisticsGroups(liveState()), title), title);
});

test('Clipboard reads the channel, the modes, the offers, the texts, the bytes and the writes', () => {
  eq(rowsOf(statisticsGroups(liveState({ clipboard: clipboardState() })), 'Clipboard'), [
    'Channel=open', 'Mode=keys', 'Direction=both ways', 'Control characters=strip', 'Largest text=8 MiB',
    'Offers=3 sent, 1 already there, 2 already offered, 0 refused', 'Texts in=4, 1 not copied',
    'In / out=2.0 KiB / 9.7 KiB', 'Writes=3 made, 1 held, 1 dropped, 0 failed',
    'Images=2 in, 1 out, 0 already there, 1 already offered, 1 refused, 1 not copied', 'Image in / out=3.0 MiB / 312.0 KiB',
    'Image writes=1 made, 0 held, 1 dropped, 0 failed',
  ]);
  const other = statisticsGroups(liveState({ clipboard: clipboardState({ auto: true, direction: 'to-local', controls: 'keep' }) }));
  eq(rowsOf(other, 'Clipboard').slice(1, 4), ['Mode=automatic (Chrome)', 'Direction=only from the remote desktop', 'Control characters=keep']);
  eq(rowsOf(statisticsGroups(liveState({ clipboard: clipboardState({ direction: 'to-remote', controls: 'strip-bidi' }) })), 'Clipboard')
    .slice(2, 4), ['Direction=only to the remote desktop', 'Control characters=strip-bidi']);
});

test('sizeNotes: the row asked for says it is asked for, then that the remote desktop kept its size (SC-13)', () => {
  // MS-RDPEDISP has no acknowledgement and xrdp drops a request at its
  // sign-in window, so the Desktop size list answers a pick itself
  // (docs/design/2026-11-16-what-a-server-has-started.md, 2).
  const asked = { choice: '1920 × 1080', width: 3840, height: 2160, scale: 200, ratio: 2 };
  const kept = { choice: 'Fit to browser window', width: 3600, height: 2018, scale: 200, ratio: 2 };
  // Its words at the row's end, short, and the whole sentence for its
  // tooltip and a screen reader (the maintainer's ask of 2026-12-14: a
  // line under the title moved the list).
  eq(store.sizeNotes(asked, null), { choice: '1920 × 1080', text: 'Asking the remote desktop for this size', short: 'Asking', kind: 'asking' });
  eq(store.sizeNotes(null, kept), { choice: 'Fit to browser window', text: 'The remote desktop kept its size', short: 'Kept its size', kind: 'kept' });
  eq(store.sizeNotes(asked, kept), { choice: '1920 × 1080', text: store.SIZE_ASKING, short: store.SIZE_ASKING_SHORT, kind: 'asking' }, 'a request under way is the news');
  eq(store.sizeNotes(null, null), null);
  eq(store.sizeNotes(undefined, undefined), null);
  for (const odd of [{}, { choice: 7 }, 'Fit to browser window', 3, []]) {
    eq(store.sizeNotes(odd, odd), null, JSON.stringify(odd));
  }
  // The page's words (docs/design/2026-10-19-wording.md): one phrase, a
  // capital, no full stop, the remote desktop by its one name.
  for (const line of [store.SIZE_ASKING, store.SIZE_KEPT]) {
    eq([/^[A-Z]/.test(line), /[.…]$/.test(line), line.includes('remote desktop'), line.includes('server')], [true, false, true, false], line);
  }
  for (const short of [store.SIZE_ASKING_SHORT, store.SIZE_KEPT_SHORT]) {
    eq([/^[A-Z]/.test(short), /[.…]$/.test(short), short.length <= 13], [true, false, true], short);
  }
});

test('Clipboard says what automatic mode did with each copy it heard of, as counts, where the page hands them', () => {
  // The maintainer's phone, 2026-12-07: a copy made in another app still
  // did not reach the remote desktop, and nothing the page showed said
  // which step had not happened there. Counts alone, since the page's
  // start, sent with the pane to the server's log
  // (docs/design/2026-10-19-reconnect.md, A copy made on the way back).
  const steps = { events: true, permission: 'granted', heard: 5, kept: 2, unfocused: 1, off: 0, read: 3, caughtUp: 1, refused: 1, offered: 2, own: 0 };
  const rows = (autoSteps) => rowsOf(statisticsGroups(liveState({ clipboard: clipboardState({ auto: true, autoSteps }) })), 'Clipboard');
  eq(rows(steps).slice(-3), [
    'This browser=says when a copy is made here, reading the clipboard allowed',
    'Copies heard=5, 2 while reconnecting, 1 without the focus, 0 with no session to offer them to',
    "Clipboard reads=3, 1 once reconnected, 1 refused, 2 offered, 0 this page's own writes",
  ]);
  eq(rows(steps).length, rows(undefined).length + 3, 'three rows more, after the others');
  eq(rows({ ...steps, events: false, permission: 'prompt' }).at(-3), 'This browser=does not say when a copy is made here, reading the clipboard not allowed yet');
  eq(rows({ ...steps, permission: 'denied' }).at(-3), 'This browser=says when a copy is made here, reading the clipboard blocked');
  eq(rows({ ...steps, permission: undefined }).at(-3), 'This browser=says when a copy is made here, reading the clipboard unknown');
  eq(rows({}).slice(-3), [
    'This browser=—, reading the clipboard unknown',
    'Copies heard=—, — while reconnecting, — without the focus, — with no session to offer them to',
    "Clipboard reads=—, — once reconnected, — refused, — offered, — this page's own writes",
  ], 'what it does not know');
  for (const odd of [null, 'junk', 7, [], true]) eq(rows(odd), rows(undefined), JSON.stringify(odd) + ': no rows');
  // In the lines for the server's log too, no row parted.
  const lines = store.statisticsLines(statisticsGroups(liveState({ clipboard: clipboardState({ auto: true, autoSteps: steps }) })));
  eq(lines.filter((l) => l.startsWith('clipboard: ')).join(' ').includes('Copies heard 5, 2 while reconnecting'), true);
});

test("Clipboard's channel row says what the session has, never what it asked for", () => {
  const channel = (value) => rowsOf(statisticsGroups(liveState({ clipboard: clipboardState({ channel: value }) })), 'Clipboard')[0];
  eq(channel(true), 'Channel=open');
  eq(channel(false), 'Channel=none from the server');
  // Open and not started: the server has sent no Monitor Ready (SC-10).
  const waiting = rowsOf(statisticsGroups(liveState({ clipboard: clipboardState({ channel: true, started: false }) })), 'Clipboard')[0];
  eq(waiting, 'Channel=open, not started by the remote desktop');
  eq(rowsOf(statisticsGroups(liveState({ clipboard: clipboardState({ channel: true, started: true }) })), 'Clipboard')[0], 'Channel=open');
  eq(rowsOf(statisticsGroups(liveState({ clipboard: clipboardState({ channel: false, started: false }) })), 'Clipboard')[0], 'Channel=none from the server');
  for (const value of [undefined, null, 'true', 1, {}]) eq(channel(value), 'Channel=—', JSON.stringify(value));
});

test('Clipboard says what it does not know, and warns only of a write the browser refused', () => {
  eq(rowsOf(statisticsGroups(liveState({ clipboard: {} })), 'Clipboard'), [
    'Channel=—', 'Mode=—', 'Direction=—', 'Control characters=—', 'Largest text=—',
    'Offers=— sent, — already there, — already offered, — refused',
    'Texts in=—, — not copied', 'In / out=— / —', 'Writes=— made, — held, — dropped, — failed',
    'Images=— in, — out, — already there, — already offered, — refused, — not copied', 'Image in / out=— / —',
    'Image writes=— made, — held, — dropped, — failed',
  ]);
  const rows = (writes) => statisticsGroups(liveState({ clipboard: clipboardState({ writes }) }))
    .find((g) => g.title === 'Clipboard').rows;
  for (const r of rows({ made: 1, held: 0, dropped: 0, failed: 0 })) eq(r.warn, false, r.key);
  eq(rows({ made: 1, held: 0, dropped: 0, failed: 2 }).map((r) => r.warn),
    [false, false, false, false, false, false, false, false, true, false, false, false]);
  eq(rows({ made: 0, held: 0, dropped: 0, failed: 0, images: { made: 0, held: 0, dropped: 0, failed: 1 } }).map((r) => r.warn),
    [false, false, false, false, false, false, false, false, false, false, false, true], 'an image the browser refused');
});

test('Clipboard never shows a text it is handed, in any field', () => {
  // CLAUDE.md: clipboard contents are never shown. Every field is read from
  // a closed set, as a count or as bytes.
  const MARKER = 'clip-marker-åäö';
  const hostile = {
    channel: MARKER, auto: MARKER, direction: MARKER, controls: MARKER, text: MARKER, lastText: MARKER,
    offersSent: MARKER, offersAlreadyThere: MARKER, offersAlreadyOffered: MARKER, offersRefused: MARKER,
    textsIn: MARKER, textsNotCopied: MARKER, bytesIn: MARKER, bytesOut: MARKER,
    imagesIn: MARKER, imagesOut: MARKER, imagesAlreadyThere: MARKER, imagesAlreadyOffered: MARKER, imagesRefused: MARKER,
    imagesNotCopied: MARKER,
    imageBytesIn: MARKER, imageBytesOut: MARKER, png: MARKER, rgba: MARKER,
    writes: { made: MARKER, held: MARKER, dropped: MARKER, failed: MARKER, text: MARKER,
      images: { made: MARKER, held: MARKER, dropped: MARKER, failed: MARKER, image: MARKER } },
  };
  const shown = JSON.stringify(statisticsGroups(liveState({ clipboard: hostile })));
  if (shown.includes(MARKER)) throw new Error('shown: ' + shown);
  eq(rowsOf(statisticsGroups(liveState({ clipboard: clipboardState({ controls: 'strip-bidi' }) })), 'Clipboard')[3],
    'Control characters=strip-bidi');
});

test('the overlay and the Statistics box are gone, Statistics the one rule of both', () => {
  eq([typeof store.debugGroups, typeof store.connectionNumbers, typeof store.statisticsGroups], ['undefined', 'undefined', 'function']);
});

test("clipboardTally counts nothing for a login's channel report", () => {
  // { kind: 'channel', open } says what the session has, which the group's
  // channel row shows; it is no offer and no text.
  const tally = store.clipboardTally({ measure: () => 9 });
  const zero = tally.counts();
  for (const open of [true, false]) tally.event({ kind: 'channel', open });
  eq(tally.counts(), zero);
});

test("clipboardTally counts what onClipboard reports, and keeps no text", () => {
  // The page feeds it every onClipboard object, and a paste it refused
  // itself as an offer too large, and hands it the wasm's
  // clipboard_text_bytes, core's rule, to size a delivered text by.
  const measure = (text) => 7 * text.length;
  const tally = store.clipboardTally({ measure });
  eq(tally.counts(), {
    offersSent: 0, offersAlreadyThere: 0, offersAlreadyOffered: 0, offersRefused: 0, textsIn: 0, textsNotCopied: 0,
    bytesIn: 0, bytesOut: 0, imagesIn: 0, imagesOut: 0, imagesAlreadyThere: 0, imagesAlreadyOffered: 0, imagesRefused: 0,
    imagesNotCopied: 0, imageBytesIn: 0, imageBytesOut: 0,
  });
  const MARKER = 'tally-marker-😀';
  for (const ev of [
    { kind: 'offer', outcome: 'sent', bytes: 12 },
    { kind: 'offer', outcome: 'sent', bytes: 30 },
    { kind: 'offer', outcome: 'already-there', bytes: 12 },
    // The text the remote clipboard holds already, offered again: nothing
    // sent, and nothing refused (docs/design/2026-12-11-an-offer-sent-once.md).
    { kind: 'offer', outcome: 'still-offered', bytes: 30, leaving: false, answered: true },
    { kind: 'offer', outcome: 'not-ready', bytes: 0 },
    { kind: 'offer', outcome: 'too-large', bytes: 2_000_000 },
    { kind: 'text', text: MARKER },
    { kind: 'text', text: 'ab' },
    { kind: 'not-copied', reason: 'too-large', bytes: 3_000_000 },
    { kind: 'something new', text: MARKER },
    null, 'junk',
  ]) tally.event(ev);
  const counts = tally.counts();
  eq(counts, {
    offersSent: 2, offersAlreadyThere: 1, offersAlreadyOffered: 1, offersRefused: 2, textsIn: 2, textsNotCopied: 1,
    // What the measure it was handed says, and no size of its own.
    bytesIn: measure(MARKER) + measure('ab'), bytesOut: 42,
    imagesIn: 0, imagesOut: 0, imagesAlreadyThere: 0, imagesAlreadyOffered: 0, imagesRefused: 0, imagesNotCopied: 0,
    imageBytesIn: 0, imageBytesOut: 0,
  });
  if (JSON.stringify(counts).includes(MARKER)) throw new Error('kept the text');
  tally.clear();
  eq(tally.counts().textsIn, 0, 'a new session starts from nothing');
});

test('clipboardTally counts images apart from texts, by the sizes the wasm reports, and keeps no byte of them', () => {
  // D7 of docs/design/2026-10-17-clipboard-images.md: Statistics counts
  // images in and out, and their bytes, apart from texts.
  const tally = store.clipboardTally({ measure: () => 99 });
  const MARKER = new Uint8Array([0x6d, 0x61, 0x72, 0x6b]);
  for (const ev of [
    { kind: 'image', format: 'png', bytes: 4, width: 2, height: 1, png: MARKER },
    { kind: 'image', format: 'rgba', bytes: 8, width: 2, height: 1, rgba: MARKER },
    { kind: 'offer', outcome: 'sent', bytes: 48, image: true },
    { kind: 'offer', outcome: 'already-there', bytes: 48, image: true },
    { kind: 'offer', outcome: 'still-offered', bytes: 48, image: true, leaving: true, answered: true },
    { kind: 'offer', outcome: 'too-large', bytes: 40_000_000, image: true },
    { kind: 'offer', outcome: 'empty', bytes: 0, image: true },
    { kind: 'not-copied', reason: 'unsupported', bytes: 0 },
    { kind: 'offer', outcome: 'sent', bytes: 6, image: false },
  ]) tally.event(ev);
  const counts = tally.counts();
  eq([counts.imagesIn, counts.imageBytesIn, counts.imagesOut, counts.imageBytesOut, counts.imagesAlreadyThere,
    counts.imagesAlreadyOffered, counts.imagesRefused, counts.imagesNotCopied], [2, 12, 1, 48, 1, 1, 2, 1]);
  eq([counts.textsIn, counts.offersSent, counts.bytesOut, counts.offersAlreadyOffered, counts.offersRefused,
    counts.textsNotCopied, counts.bytesIn], [0, 1, 6, 0, 0, 0, 0], 'no image counted as a text');
  if (JSON.stringify(counts).includes('109')) throw new Error('kept a byte of an image: ' + JSON.stringify(counts));
});

test('clipboardTally counts a text whose size it cannot get, and no bytes for it', () => {
  // Statistics is a diagnosis: a measure that throws, or answers what is
  // not a size, must not stop the text being counted, or anything the page
  // does with it after the count.
  for (const measure of [() => { throw new Error('freed'); }, () => NaN, () => -2, () => '12', undefined]) {
    const tally = store.clipboardTally({ measure });
    tally.event({ kind: 'text', text: 'ab' });
    eq([tally.counts().textsIn, tally.counts().bytesIn], [1, 0], String(measure));
  }
  const bare = store.clipboardTally();
  bare.event({ kind: 'text', text: 'ab' });
  eq([bare.counts().textsIn, bare.counts().bytesIn], [1, 0], 'no measure given');
});

test('a ratio goes with every choice, fixed ones included', () => {
  // The bug this pins: displaySize ignores the viewport for a fixed choice,
  // so multiplying the viewport by the ratio scaled Fit and left fixed
  // choices at their literal size -- asked for with a 200% scale, which is
  // the same pixels with the UI twice as big and shown half as wide. A
  // fixed choice is an apparent size, asked of core at the ratio.
  for (const [choice, vp, css] of [['1024 × 768', null, [1024, 768]], ['1920 × 1080', null, [1920, 1080]],
                                   [FIT_TO_WINDOW, { width: 800, height: 600 }, [800, 600]]]) {
    const pixels = fakePixels((w, h, r) => ({ width: w * r, height: h * r, scale: 200 }));
    eq(displaySize(choice, vp, 2, pixels), { width: css[0] * 2, height: css[1] * 2, scale: 200 }, choice);
    eq(pixels.calls, [[...css, 2]], choice);
  }
});

test('a ratio of one asks for each choice as it reads', () => {
  // The whole guarantee for an ordinary display: core's rule at 1 is the
  // identity, and the page adds nothing but its policy, which every fixed
  // choice and this viewport already meet, at each amount of more space
  // too: 896 a quarter more is 1120, where 900 would be 1125, which the
  // policy's even sides make 1124.
  const vp = { width: 1600, height: 896 };
  for (const choice of DISPLAY_CHOICES) {
    const pixels = asIs();
    const size = displaySize(choice, vp, 1, pixels);
    eq([size.width, size.height], pixels.calls[0].slice(0, 2), choice);
  }
});

test('a scaled choice is still clamped and still even', () => {
  // 8192 is the protocol ceiling (MS-RDPEDISP 2.2.2.2.1), and a 3x display
  // asking for 1920 x 1080 wants 5760 x 3240 -- inside it, but 1920 at 5x
  // is not. Core's answer is whatever it is; the page's policy holds it.
  for (const [answer, expected] of [[[9600, 5400], [8192, 5400]], [[3072, 2304], [3072, 2304]],
                                    // An odd answer is rounded down, because H.264 4:2:0 has no odd size.
                                    [[1127, 845], [1126, 844]], [[0, 1], [640, 480]], [[65535, 65535], [8192, 8192]]]) {
    const pixels = fakePixels(() => ({ width: answer[0], height: answer[1] }));
    eq(displaySize('1024 × 768', null, 3, pixels), { width: expected[0], height: expected[1], scale: 100 }, String(answer));
  }
});

test('a size the server gave is named by the choice that asks for it', () => {
  // The session bar's control moves when a resize confirms it, not when a
  // choice is made, so it has to turn the size that came back into the
  // choice to show.
  eq(displayChoiceFor(1280, 800), '1280 × 800');
  eq(displayChoiceFor(1920, 1080), '1920 × 1080');
  eq(displayChoiceFor(1024, 768), '1024 × 768');
});

test('a size no fixed choice names is nobody\'s', () => {
  // A fitted desktop is whatever the window was, and a server may clamp to
  // something of its own. Neither is one of the offered sizes, and claiming
  // otherwise would move the control to a choice the user never made.
  for (const [w, h] of [[1600, 900], [1281, 800], [0, 0], [8192, 8192]]) {
    eq(displayChoiceFor(w, h), null, w + 'x' + h);
  }
  for (const junk of [null, undefined, NaN, '1280']) {
    eq(displayChoiceFor(junk, 800), null, String(junk));
  }
});

// ── Several monitors ───────────────────────────────────────────────────────

/// One monitor as connect() is given it: device pixels, the primary at (0, 0).
function monitor(left, top, width, height, primary = false) {
  return { left, top, width, height, primary, scale: 200 };
}
const ONE_MONITOR = [monitor(0, 0, 2560, 1600, true)];
const TWO_MONITORS = [monitor(0, 0, 1920, 1080, true), monitor(1920, 0, 1920, 1080)];
const THREE_MONITORS = [
  monitor(0, 0, 1920, 1080, true), monitor(1920, 0, 1920, 1080), monitor(-1600, 0, 1600, 900),
];

test('a session of one desktop is the page\'s to resize', () => {
  // No layout is how every session starts today, and a layout of one
  // monitor is sent as the single desktop it is, so neither has anything a
  // one-monitor request could fold together.
  for (const layout of [null, undefined, [], ONE_MONITOR, 'junk', {}, 7]) {
    eq(sizeLocked(layout), '', JSON.stringify(layout));
  }
});

test('a layout of several monitors is not, and the controls say why', () => {
  // Every size path asks MS-RDPEDISP for one monitor, so the Size control
  // and the density switch are off and carry this as the reason. It says
  // what the control cannot do, and not that nothing changes the layout:
  // in Use all screens' window mode the tab's monitor follows its window
  // (item 7, docs/design/2026-09-29-use-all-screens-follow.md).
  eq(sizeLocked(TWO_MONITORS), "This session has 2 monitors, so its size can't change here. Reconnect to change it.");
  eq(sizeLocked(THREE_MONITORS), "This session has 3 monitors, so its size can't change here. Reconnect to change it.");
});

test('in a session Desktop size lists two monitors and use all screens only as the choice the session runs', () => {
  // docs/design/2026-10-29-screens-choices.md: both are a layout at
  // sign-in, so a session never switches to one. A session of one desktop
  // shows neither; a session of several shows the one it runs, with the
  // whole list off (sizeLocked).
  for (const value of [SPLIT, store.ALL_SCREENS]) {
    for (const running of [DEFAULT_DISPLAY, FIT_TO_WINDOW, '1920 × 1080', undefined, null]) {
      eq(store.layoutChoiceInSession(value, running), { hidden: true, disabled: true }, value + ' in ' + running);
    }
    eq(store.layoutChoiceInSession(value, value), { hidden: false, disabled: false }, value + ', the one running');
  }
  eq(store.layoutChoiceInSession(SPLIT, store.ALL_SCREENS), { hidden: true, disabled: true }, 'two monitors in a Use all screens session');
  eq(store.layoutChoiceInSession(store.ALL_SCREENS, SPLIT), { hidden: true, disabled: true }, 'use all screens in a two monitors session');
  // The two sizeLocked turns off as a whole are not this rule's.
  eq('twoMonitorsOption' in store || 'allScreensOption' in store, false, 'the greyed (reconnect to use) options are gone');
});

test('the desktop follows the window only as one desktop with Fit chosen', () => {
  // Fit, or Fit with more space in any amount: each is the window's, so a
  // phone turned asks for its new shape.
  for (const fit of [FIT_TO_WINDOW, store.FIT_LITTLE_MORE_SPACE, store.FIT_SOME_MORE_SPACE, store.FIT_MORE_SPACE]) {
    eq(followsWindow(fit, null), true, fit);
    eq(followsWindow(fit, ONE_MONITOR), true, fit);
    // Following the window is a one-monitor request per drag, and the
    // canvas stretched to the window with no request behind it would stay
    // stretched.
    eq(followsWindow(fit, TWO_MONITORS), false, fit);
  }
  for (const choice of DISPLAY_CHOICES) {
    if (store.fitTimes(choice) !== null) continue;
    eq(followsWindow(choice, null), false, choice);
    eq(followsWindow(choice, TWO_MONITORS), false, choice);
  }
});

/// onResize's parts for `layout` as it was asked for: each monitor measured
/// from the union's top-left corner, as the wasm side reports them. What
/// the page is handed as `expected` by the wasm's layout_desktop, worked out
/// here as test data.
function partsFor(layout) {
  const left = Math.min(...layout.map((m) => m.left));
  const top = Math.min(...layout.map((m) => m.top));
  return layout.map((m) => ({ x: m.left - left, y: m.top - top, width: m.width, height: m.height }));
}
const LEAVE = { choice: null, ratio: null, status: null };

test('one desktop: a request is confirmed by the size it asked for', () => {
  // What sizeSettled did before layouts: the choice asked for is the one
  // running, at the ratio it was asked at, and "resizing to" is cleared.
  const asked = { choice: FIT_TO_WINDOW, width: 3200, height: 1800, scale: 200, ratio: 2 };
  const parts = [{ x: 0, y: 0, width: 3200, height: 1800 }];
  for (const layout of [null, ONE_MONITOR]) {
    eq(settleResize(asked, 3200, 1800, parts, layout, layout && partsFor(layout)),
       { choice: FIT_TO_WINDOW, ratio: 2, status: '' }, JSON.stringify(layout));
  }
  eq(settleResize({ choice: '1024 × 768', width: 1024, height: 768, scale: 100, ratio: 1 }, 1024, 768, [], null, null),
     { choice: '1024 × 768', ratio: 1, status: '' });
});

test('one desktop: the ratio confirmed is the one asked at, never the scale over 100', () => {
  // R3: the canvas is shown at the devicePixelRatio the desktop was asked
  // at, which core takes as the fraction it stands for. 4/3 is 133% on the
  // wire and 1.33 as a percent over 100, which would stretch 2560 pixels
  // over 1924.8 CSS px rather than 1920; and below 1 the scale is 100.
  for (const [scale, ratio] of [[133, 4 / 3], [100, 2 / 3], [100, 0.9], [110, 1.1], [200, 2]]) {
    const asked = { choice: FIT_TO_WINDOW, width: 2560, height: 1440, scale, ratio };
    eq(settleResize(asked, 2560, 1440, [], null, null).ratio, ratio, String(ratio));
  }
});

test('one desktop: another size is named if it can be, and reported if asked for', () => {
  const asked = { choice: '1920 × 1080', width: 1920, height: 1080, scale: 100, ratio: 1 };
  eq(settleResize(asked, 1280, 800, [], null, null),
     { choice: '1280 × 800', ratio: null, status: 'the server chose 1280 × 800' });
  eq(settleResize(asked, 1600, 900, [], null, null),
     { choice: null, ratio: null, status: 'the server chose 1600 × 900' });
  // Nothing asked for: the login's own size, or the server changing it on
  // its own. Named when a choice names it, and nothing said either way.
  eq(settleResize(null, 1280, 800, [], null, null), { choice: '1280 × 800', ratio: null, status: null });
  eq(settleResize(null, 1600, 900, [], null, null), LEAVE);
});

test('one desktop: the parts decide nothing', () => {
  // The desktop is the canvas, and its size is the whole answer; the parts
  // are whatever monitors the server described, which may be none.
  const asked = { choice: FIT_TO_WINDOW, width: 1600, height: 900, scale: 100, ratio: 1 };
  for (const parts of [undefined, null, [], [null], [{ x: 0, y: 0, width: 800, height: 600 }]]) {
    eq(settleResize(asked, 1600, 900, parts, null, null),
       { choice: FIT_TO_WINDOW, ratio: 1, status: '' }, JSON.stringify(parts));
    eq(settleResize(null, 1280, 800, parts, null, null),
       { choice: '1280 × 800', ratio: null, status: null }, JSON.stringify(parts));
  }
});

test('several monitors: the served layout is confirmed by its parts', () => {
  for (const [layout, width, height] of [[TWO_MONITORS, 3840, 1080], [THREE_MONITORS, 5440, 1080]]) {
    eq(settleResize(null, width, height, partsFor(layout), layout, partsFor(layout)),
       { choice: null, ratio: null, status: '' }, JSON.stringify(layout));
  }
});

test('several monitors: the parts are held to the expected ones, which the page does not work out', () => {
  // The parts a layout makes served as asked are the wasm's layout_desktop
  // (core's served_parts), handed in as `expected`: settleResize compares
  // and measures nothing. Parts that are the layout's from its own corner
  // but not what the wasm expects are not the layout asked for, and parts
  // that are the wasm's are, whatever the page would have computed.
  const expected = partsFor(TWO_MONITORS);
  const elsewhere = expected.map((p) => ({ ...p, y: p.y + 10 }));
  eq(settleResize(null, 3840, 1090, elsewhere, TWO_MONITORS, expected).status,
     'the server chose 3840 × 1090 for the 2 monitors');
  eq(settleResize(null, 3840, 1090, elsewhere, TWO_MONITORS, elsewhere).status, '');
  // With nothing expected, nothing is taken as asked.
  for (const missing of [null, undefined, []]) {
    eq(settleResize(null, 3840, 1080, expected, TWO_MONITORS, missing).status,
       'the server chose 3840 × 1080 for the 2 monitors', JSON.stringify(missing));
  }
});

test('several monitors: a union a fixed choice names is not that choice', () => {
  // Two 960 x 1080 monitors make a 1920 x 1080 desktop. Naming it after
  // the one-monitor choice would move the control to a size the session is
  // not running, and a request left waiting sets no ratio: the layout's is
  // the one the canvas keeps.
  const halves = [monitor(0, 0, 960, 1080, true), monitor(960, 0, 960, 1080)];
  const parts = partsFor(halves);
  eq(settleResize(null, 1920, 1080, parts, halves, parts), { choice: null, ratio: null, status: '' });
  const stale = { choice: '1920 × 1080', width: 1920, height: 1080, scale: 100, ratio: 1 };
  eq(settleResize(stale, 1920, 1080, parts, halves, parts), { choice: null, ratio: null, status: '' });
});

test('several monitors: a monitor left of the primary is measured from the union', () => {
  // MS-RDPBCGR 2.2.1.3.6.1 puts the primary at (0, 0) and lets another sit
  // left of it; the parts start at the union's corner, so the primary's
  // part is at x = 1600 here, and that is the layout asked for.
  const layout = [monitor(0, 0, 1920, 1080, true), monitor(-1600, 0, 1600, 900)];
  const parts = [{ x: 1600, y: 0, width: 1920, height: 1080 }, { x: 0, y: 0, width: 1600, height: 900 }];
  eq(settleResize(null, 3520, 1080, parts, layout, partsFor(layout)), { choice: null, ratio: null, status: '' });
});

test('several monitors: a monitor the server did not give is reported', () => {
  // A server without EXTENDED_CLIENT_DATA_SUPPORTED is asked for the
  // primary alone, and grd sharing a user's session reads one monitor.
  const parts = partsFor(TWO_MONITORS);
  eq(settleResize(null, 1920, 1080, [parts[0], null], TWO_MONITORS, parts),
     { choice: null, ratio: null, status: 'the server gave 1 of 2 monitors, 1920 × 1080' });
  eq(settleResize(null, 1920, 1080, [null, null], TWO_MONITORS, parts),
     { choice: null, ratio: null, status: 'the server gave 0 of 2 monitors, 1920 × 1080' });
  for (const served of [undefined, null, []]) {
    eq(settleResize(null, 1920, 1080, served, TWO_MONITORS, parts).status,
       'the server gave 0 of 2 monitors, 1920 × 1080', JSON.stringify(served));
  }
});

test('several monitors: other sizes or places are not the layout asked for', () => {
  const expected = partsFor(TWO_MONITORS);
  const [first, second] = expected;
  const narrower = Object.assign({}, second, { width: 1680 });
  eq(settleResize(null, 3600, 1080, [first, narrower], TWO_MONITORS, expected),
     { choice: null, ratio: null, status: 'the server chose 3600 × 1080 for the 2 monitors' });
  const taller = Object.assign({}, second, { height: 1200 });
  eq(settleResize(null, 3840, 1200, [first, taller], TWO_MONITORS, expected).status,
     'the server chose 3840 × 1200 for the 2 monitors');
  // The same two sizes, swapped side for side: the same union, and still
  // not what was asked.
  const swapped = [Object.assign({}, first, { x: 1920 }), Object.assign({}, second, { x: 0 })];
  eq(settleResize(null, 3840, 1080, swapped, TWO_MONITORS, expected).status,
     'the server chose 3840 × 1080 for the 2 monitors');
  const lower = Object.assign({}, second, { y: 180 });
  eq(settleResize(null, 3840, 1260, [first, lower], TWO_MONITORS, expected).status,
     'the server chose 3840 × 1260 for the 2 monitors');
});

// ── Two monitors in this window ────────────────────────────────────────────

// A seeded xorshift32, as input.test.mjs has, so a property's run is the
// same every time and a failure names the input that broke it.
function rng(seed) {
  let s = seed >>> 0 || 1;
  return () => {
    s ^= s << 13; s >>>= 0;
    s ^= s >>> 17;
    s ^= s << 5; s >>>= 0;
    return s / 0x100000000;
  };
}

/// The size of the monitors' union, worked out here rather than taken from
/// store.mjs, so the property below checks the page's union against one it
/// did not write.
function unionOf(layout) {
  const left = Math.min(...layout.map((m) => m.left));
  const top = Math.min(...layout.map((m) => m.top));
  const right = Math.max(...layout.map((m) => m.left + m.width));
  const bottom = Math.max(...layout.map((m) => m.top + m.height));
  return { width: right - left, height: bottom - top };
}

/// Throws naming the first rule `layout` breaks, of those a layout must keep
/// before connect() sends it: MS-RDPBCGR 2.2.1.3.6 (1..=16 monitors, a
/// union of 200..=32,766 either way) and 2.2.1.3.6.1 (one primary, at
/// (0, 0)); what gnome-remote-desktop closes the connection over, a side
/// outside 200..=8192 or two monitors overlapping (grd-rdp-monitor-config.c,
/// CLAUDE.md "Layouts a server takes"); whole numbers, since
/// connect() refuses a fraction; and the even widths Fit rounds to.
function checkLayout(layout) {
  if (!Array.isArray(layout) || layout.length < 1 || layout.length > 16) {
    throw new Error('not 1..=16 monitors: ' + JSON.stringify(layout));
  }
  const primaries = layout.filter((m) => m.primary === true);
  if (primaries.length !== 1) throw new Error(primaries.length + ' primaries');
  if (primaries[0].left !== 0 || primaries[0].top !== 0) throw new Error('primary off (0, 0)');
  for (const m of layout) {
    for (const k of ['left', 'top', 'width', 'height']) {
      if (!Number.isInteger(m[k])) throw new Error(k + ' is not whole: ' + m[k]);
    }
    if (m.width < 200 || m.width > 8192 || m.height < 200 || m.height > 8192) {
      throw new Error(`a side outside 200..=8192: ${m.width} x ${m.height}`);
    }
    if (m.width % 2) throw new Error('an odd width: ' + m.width);
  }
  for (let i = 0; i < layout.length; i++) {
    for (let j = i + 1; j < layout.length; j++) {
      const a = layout[i], b = layout[j];
      if (a.left < b.left + b.width && b.left < a.left + a.width
          && a.top < b.top + b.height && b.top < a.top + a.height) {
        throw new Error(`monitors ${i} and ${j} overlap`);
      }
    }
  }
  const u = unionOf(layout);
  if (u.width < 200 || u.width > 32766 || u.height < 200 || u.height > 32766) {
    throw new Error(`a union outside 200..=32766: ${u.width} x ${u.height}`);
  }
}

/// One monitor of a split, as displayLayout builds it.
function half(left, width, height, primary, scale) {
  return { left, top: 0, width, height, primary, scale };
}

test('the layout check refuses each rule it is there for', () => {
  // So the property below cannot pass by checking nothing.
  const good = [half(0, 960, 1036, true, 100), half(960, 960, 1036, false, 100)];
  checkLayout(good);
  const broken = {
    'no monitors': [],
    'seventeen': Array.from({ length: 17 }, (_, i) => half(i * 640, 640, 480, i === 0, 100)),
    'no primary': [half(0, 960, 1036, false, 100), half(960, 960, 1036, false, 100)],
    'two primaries': [half(0, 960, 1036, true, 100), half(960, 960, 1036, true, 100)],
    'primary off the origin': [half(960, 960, 1036, true, 100), half(0, 960, 1036, false, 100)],
    'a fraction': [half(0, 960.5, 1036, true, 100), half(960.5, 960.5, 1036, false, 100)],
    'a side under 200': [half(0, 198, 1036, true, 100), half(198, 198, 1036, false, 100)],
    'a side over 8192': [half(0, 8194, 1036, true, 100), half(8194, 8194, 1036, false, 100)],
    'an odd width': [half(0, 961, 1036, true, 100), half(961, 961, 1036, false, 100)],
    'an overlap': [half(0, 960, 1036, true, 100), half(958, 960, 1036, false, 100)],
    'a union over 32766': Array.from({ length: 5 }, (_, i) => half(i * 8000, 8000, 480, i === 0, 100)),
  };
  for (const [what, layout] of Object.entries(broken)) {
    let threw = false;
    try { checkLayout(layout); } catch (_) { threw = true; }
    if (!threw) throw new Error('checkLayout took ' + what);
  }
});

test('only two monitors in this window has a layout', () => {
  // Every other choice is one desktop, and null is what connect() reads as
  // absent, so its login block is the one it always was. Core is not asked.
  const vp = { width: 1920, height: 1036 };
  for (const choice of DISPLAY_CHOICES) {
    if (choice === SPLIT) continue;
    for (const ratio of [undefined, 1, 2]) {
      const pixels = asIs();
      eq(displayLayout(choice, vp, ratio, pixels), null, choice + ' at ' + ratio);
      eq(pixels.calls, [], choice + ' at ' + ratio);
    }
  }
  for (const junk of ['', 'Two monitors', SPLIT.toLowerCase(), null, undefined, 7, {}, []]) {
    eq(displayLayout(junk, vp, 1, asIs()), null, JSON.stringify(junk));
  }
});

test('two monitors split the window at its centre, the left one primary', () => {
  eq(displayLayout(SPLIT, { width: 1920, height: 1036 }, 1, asIs()), [
    { left: 0, top: 0, width: 960, height: 1036, primary: true, scale: 100 },
    { left: 960, top: 0, width: 960, height: 1036, primary: false, scale: 100 },
  ]);
  // A Mac laptop's window at 2x: core's desktop for the whole stage, halved,
  // at the scale core gives, as Fit asks for one desktop.
  const retina = fakePixels(() => ({ width: 3024, height: 1876, scale: 200 }));
  eq(displayLayout(SPLIT, { width: 1512, height: 938 }, 2, retina), [
    { left: 0, top: 0, width: 1512, height: 1876, primary: true, scale: 200 },
    { left: 1512, top: 0, width: 1512, height: 1876, primary: false, scale: 200 },
  ]);
  eq(retina.calls, [[1512, 938, 2]]);
});

test('the halves are cut from the whole stage in device pixels, from one call', () => {
  // R5: core is asked once, for the whole stage, and each half is its
  // width halved. A 1285 CSS px stage at 250% is 3212.5 device pixels,
  // 3213 in core, so each half is 1606; halving the CSS width first (642.5,
  // 642 whole) would have given 1605 in core and 1604 even.
  const core = fakePixels(() => ({ width: 3213, height: 2243, scale: 250 }));
  eq(displayLayout(SPLIT, { width: 1285, height: 897 }, 2.5, core).map((m) => [m.left, m.width, m.height, m.scale]),
     [[0, 1606, 2242, 250], [1606, 1606, 2242, 250]]);
  eq(core.calls, [[1285, 897, 2.5]], 'one call, for the whole stage');
});

test('each half takes Fit\'s policy: even, floor and ceiling', () => {
  // An odd half rounds down to even...
  eq(displayLayout(SPLIT, { width: 1283, height: 897 }, 1, asIs()).map((m) => [m.left, m.width, m.height]),
     [[0, 640, 896], [640, 640, 896]]);
  // ...whatever core answered: an odd device width halves to a fraction,
  // floored, then even...
  const odd = fakePixels(() => ({ width: 2575, height: 1291 }));
  eq(displayLayout(SPLIT, { width: 2341, height: 1174 }, 1.1, odd).map((m) => [m.left, m.width, m.height]),
     [[0, 1286, 1290], [1286, 1286, 1290]]);
  // ...a window too small for two gets two at Fit's floor, a union wider
  // than the window, which the canvas scrolls rather than squeezes...
  eq(displayLayout(SPLIT, { width: 800, height: 400 }, 1, asIs()).map((m) => [m.left, m.width, m.height]),
     [[0, 640, 480], [640, 640, 480]]);
  // ...and a huge one stops at 8192 a side, a union of 16,384 x 8,192.
  const huge = displayLayout(SPLIT, { width: 40000, height: 20000 }, 1, asIs());
  eq(huge.map((m) => [m.left, m.width, m.height]), [[0, 8192, 8192], [8192, 8192, 8192]]);
  eq(unionOf(huge), { width: 16384, height: 8192 });
});

test('a window the page could not measure still splits into Fit\'s fallback', () => {
  // Fit falls back to 1280 x 800 rather than failing, on the path to a
  // connection the user asked for; each half does the same, so the stage
  // core is asked about is two of them side by side.
  for (const bad of [null, undefined, {}, { width: 0, height: 0 }, { width: NaN, height: 900 }, { width: 1283.5, height: 897 }]) {
    const pixels = asIs();
    eq(displayLayout(SPLIT, bad, 1, pixels).map((m) => [m.left, m.width, m.height]),
       [[0, 1280, 800], [1280, 1280, 800]], JSON.stringify(bad));
    eq(pixels.calls, [[2560, 800, 1]], JSON.stringify(bad));
  }
  const retina = fakePixels(() => ({ width: 5120, height: 1600, scale: 200 }));
  eq(displayLayout(SPLIT, null, 2, retina).map((m) => [m.left, m.width, m.height, m.scale]),
     [[0, 2560, 1600, 200], [2560, 2560, 1600, 200]]);
});

test('each monitor carries the scale core gives, as connect() takes it', () => {
  for (const scale of [100, 125, 150, 200, 300]) {
    const pixels = fakePixels((w, h) => ({ width: w, height: h, scale }));
    eq(displayLayout(SPLIT, { width: 1600, height: 900 }, scale / 100, pixels).map((m) => m.scale),
       [scale, scale], String(scale));
  }
});

test('every split is a layout grd and MS-RDPBCGR 2.2.1.3.6 take, whatever core answers', () => {
  // Core's answer is any size a session's u16 holds, odd, too small and too
  // large among them; the page's policy makes a layout of it every time.
  const next = rng(0x5eed3a01);
  for (let round = 0; round < 5000; round++) {
    const pick = next();
    const vp = pick < 0.7 ? { width: Math.floor(next() * 20000), height: Math.floor(next() * 20000) }
      : pick < 0.95 ? { width: next() * 40000 - 100, height: next() * 40000 - 100 }
        : [null, undefined, {}, { width: NaN, height: 5 }][Math.floor(next() * 4)];
    const answer = { width: Math.floor(next() * 65536), height: Math.floor(next() * 65536), scale: 100 + Math.floor(next() * 401) };
    const pixels = fakePixels(() => answer);
    const ratio = next() * 5;
    const what = `round ${round}: ${JSON.stringify(vp)} at ${ratio}, core ${JSON.stringify(answer)}`;
    const layout = displayLayout(SPLIT, vp, ratio, pixels);
    try {
      checkLayout(layout);
    } catch (e) {
      throw new Error(what + ': ' + e.message);
    }
    eq(pixels.calls.length, 1, what + ': one call');
    eq(pixels.calls[0][2], ratio, what + ': at the ratio given');
    eq(layout.length, 2, what);
    const [left, right] = layout;
    eq(left.primary && !right.primary, true, what + ': the left is the primary');
    eq([right.left, right.top], [left.width, 0], what + ': the right sits against the left');
    eq([right.width, right.height], [left.width, left.height], what + ': the halves match');
    eq([left.scale, right.scale], [answer.scale, answer.scale], what);
    const width = Math.min(8192, Math.max(640, Math.floor(answer.width / 2)));
    const height = Math.min(8192, Math.max(480, answer.height));
    eq([left.width, left.height], [width - (width % 2), height - (height % 2)], what + ': half the answer, under the policy');
    const u = unionOf(layout);
    if (u.width > 16384 || u.height > 8192) throw new Error(what + ': union ' + JSON.stringify(u));
  }
});

test('two monitors in this window is offered after Fit', () => {
  // So the card, the saved-connections dialog and the session bar, which
  // all fill from this list, offer it like any other choice.
  eq(SPLIT, 'Two monitors in this window');
  // After Fit and its amounts of more space, which are the window's too.
  eq(DISPLAY_CHOICES.indexOf(SPLIT), DISPLAY_CHOICES.indexOf(store.FIT_MORE_SPACE) + 1);
  eq(DISPLAY_CHOICES.indexOf(store.FIT_LITTLE_MORE_SPACE), DISPLAY_CHOICES.indexOf(FIT_TO_WINDOW) + 1);
  eq(DISPLAY_CHOICES.filter((c) => c === SPLIT).length, 1);
});

test('a connection keeps two monitors in this window as its display', () => {
  eq(normaliseDisplay(SPLIT), SPLIT);
  const stored = { v: CONNECTIONS_VERSION, items: [conn({ display: SPLIT })] };
  eq(parseConnections(serialiseConnections(stored)), stored);
});

test('no size the server gives back is named two monitors in this window', () => {
  // It is not a size, as Fit is not: the session bar names a two-monitor
  // session by the card's choice, never by the union, and a union that
  // happens to be a fixed choice's size is still not this choice.
  eq(displayChoiceFor(2560, 800), null, 'the union of two default halves');
  const next = rng(0x5eed3a02);
  for (let round = 0; round < 2000; round++) {
    const vp = { width: Math.floor(next() * 20000), height: Math.floor(next() * 20000) };
    const ratio = next() * 5;
    const pixels = fakePixels((w, h) => ({ width: Math.round(w * ratio), height: Math.round(h * ratio) }));
    const { width, height } = unionOf(displayLayout(SPLIT, vp, ratio, pixels));
    if (displayChoiceFor(width, height) === SPLIT) {
      throw new Error(`${width} x ${height} named ${SPLIT}`);
    }
  }
  for (const [w, h] of [[1280, 800], [640, 480], [16384, 8192], [1920, 1080]]) {
    if (displayChoiceFor(w, h) === SPLIT) throw new Error(`${w} x ${h} named ${SPLIT}`);
  }
});

test('two monitors in this window is no branch of displaySize: its desktop is layout_desktop\'s', () => {
  // The union the canvas and connect()'s width and height take is the
  // wasm's layout_desktop of the layout (R2), so displaySize gives it the
  // fallback any choice that is not a size gets.
  const vp = { width: 1920, height: 1036 };
  for (const ratio of [undefined, 1, 2]) {
    const split = asIs();
    const other = asIs();
    eq(displaySize(SPLIT, vp, ratio, split), displaySize('not a choice', vp, ratio, other), 'at ' + ratio);
    eq(split.calls, [[1280, 800, ratio]], 'at ' + ratio);
  }
});

// ── Use all screens ────────────────────────────────────────────────────────
// Item 5 of docs/design/2026-09-25-browser-multi-monitor.md: the tab
// fullscreen on its screen and a companion window fullscreen on the other.

test("C's #status prefix is the choice's own name", () => {
  // allScreensFlow (input.mjs) cannot import this file, which imports it.
  eq(ALL_SCREENS_PREFIX, store.ALL_SCREENS + ': ');
});

test('use all screens is offered after two monitors in this window', () => {
  // After it, not before: the test above pins two monitors right after Fit.
  eq(store.ALL_SCREENS, 'Use all screens');
  eq(DISPLAY_CHOICES.indexOf(store.ALL_SCREENS), DISPLAY_CHOICES.indexOf(SPLIT) + 1);
  eq(DISPLAY_CHOICES.filter((c) => c === store.ALL_SCREENS).length, 1);
});

test('a connection keeps use all screens as its display, with no new stored key', () => {
  // Stored in `display` like any other choice, so the stored keys, and the
  // property that none of them is a password, stay as they are.
  eq(normaliseDisplay(store.ALL_SCREENS), store.ALL_SCREENS);
  const stored = { v: CONNECTIONS_VERSION, items: [conn({ display: store.ALL_SCREENS })] };
  eq(parseConnections(serialiseConnections(stored)), stored);
  eq(Object.keys(JSON.parse(serialiseConnections(stored)).items[0]).sort(), CONNECTION_KEYS);
});

test('no size the server gives back is named use all screens', () => {
  // Its layout comes from the screens at Connect, never from a size.
  for (const choice of store.FIXED_CHOICES) {
    const { width, height } = displaySize(choice, null, 1, asIs());
    eq(displayChoiceFor(width, height), choice);
  }
  for (const [w, h] of [[1280, 800], [7440, 2338], [5640, 1600], [3600, 2172], [3840, 1600]]) {
    if (displayChoiceFor(w, h) === store.ALL_SCREENS) throw new Error(`${w} x ${h} named it`);
  }
});

test('use all screens is no branch of the one-window layout or size', () => {
  // Its layout is core's, through the wasm's Desk, not a copy here, so
  // displayLayout has none for it. desktopFor, which the density switch
  // calls whatever the choice, gets the fallback any unknown choice gets
  // and touches no screen.
  const vp = { width: 1800, height: 1086 };
  for (const ratio of [undefined, 1, 2]) {
    eq(displayLayout(store.ALL_SCREENS, vp, ratio, asIs()), null, 'layout at ' + ratio);
    eq(displaySize(store.ALL_SCREENS, vp, ratio, asIs()), displaySize('not a choice', vp, ratio, asIs()), 'size at ' + ratio);
  }
  eq(displaySize(store.ALL_SCREENS, vp, 1, asIs()), { width: 1280, height: 800, scale: 100 });
});

/// What the page reads without prompting, on a desk where C works: Chrome
/// with both screens, the grant given, and both windows at 100%.
function screensEnv(over) {
  return Object.assign({
    getScreenDetails: true, topLevel: true, fullscreenEnabled: true,
    windowManagementAllowed: true, isExtended: true, permission: 'granted', screens: 2,
  }, over || {});
}
const ZOOM = 'set the page zoom to 100% (Cmd+0 on macOS, Ctrl+0 elsewhere;'
  + ' if that does not give 100%, Settings → Appearance → Page zoom)';

test('use all screens is available where every check passes, and says nothing', () => {
  eq(store.allScreensUnavailable(screensEnv()), '');
  // No featurePolicy to ask (Fullscreen LS's fullscreenEnabled is still
  // read), the permission not asked yet or not readable, and the screens not
  // known until it is granted: none of these is a reason.
  eq(store.allScreensUnavailable(screensEnv({ windowManagementAllowed: undefined })), '');
  for (const permission of ['prompt', undefined]) {
    eq(store.allScreensUnavailable(screensEnv({ permission, screens: undefined })), '', String(permission));
  }
  eq(store.allScreensUnavailable(screensEnv({ screens: undefined })), '', 'granted, screens not read yet');
});

test('each check gives its own reason, for the option text and for Connect', () => {
  const cases = [
    // Firefox, Safari, phones and tablets: no Window Management API.
    [{ getScreenDetails: false }, 'not in this browser'],
    // Keyboard Lock needs a top-level context.
    [{ topLevel: false }, 'not in an embedded page'],
    // Fullscreen LS: false when the policy disallows `fullscreen`.
    [{ fullscreenEnabled: false }, 'not allowed on this page'],
    [{ windowManagementAllowed: false }, 'not allowed on this page'],
    [{ isExtended: false }, 'needs a second screen'],
    [{ permission: 'denied' }, "blocked in site settings"],
    [{ screens: 3 }, 'two screens at most'],
    [{ screens: 1 }, 'needs a second screen'],
    [{ ratios: [{ window: 2.2, screen: 2 }, { window: 1, screen: 1 }] }, ZOOM],
    [{ ratios: [{ window: 2, screen: 2 }, { window: 1.1, screen: 1 }] }, ZOOM],
    // Zoomed out mixes the units just the same: 90%, either window.
    [{ ratios: [{ window: 1.8, screen: 2 }, { window: 1, screen: 1 }] }, ZOOM],
    [{ ratios: [{ window: 2, screen: 2 }, { window: 0.9, screen: 1 }] }, ZOOM],
  ];
  for (const [over, reason] of cases) {
    eq(store.allScreensUnavailable(screensEnv(over)), reason, JSON.stringify(over));
  }
});

test('a policy is told apart from a single screen', () => {
  // screen.isExtended also reads false when the policy disallows
  // window-management (Window Management 3.1.1), so the policy is checked
  // first: it is the reason a user can do nothing about with a cable.
  eq(store.allScreensUnavailable(screensEnv({ windowManagementAllowed: false, isExtended: false })),
     'not allowed on this page');
  eq(store.allScreensUnavailable(screensEnv({ fullscreenEnabled: false, isExtended: false })),
     'not allowed on this page');
});

test('the checks are read in the order the design lists them', () => {
  const all = {
    getScreenDetails: false, topLevel: false, fullscreenEnabled: false,
    windowManagementAllowed: false, isExtended: false, permission: 'denied', screens: 3,
    ratios: [{ window: 2.2, screen: 2 }],
  };
  const order = ['getScreenDetails', 'topLevel', 'fullscreenEnabled', 'isExtended', 'permission', 'screens'];
  const reasons = ['not in this browser', 'not in an embedded page', 'not allowed on this page',
    'needs a second screen', "blocked in site settings", 'two screens at most'];
  const env = Object.assign({}, all);
  for (let i = 0; i < order.length; i++) {
    eq(store.allScreensUnavailable(env), reasons[i], 'with ' + order.slice(0, i).join(', ') + ' fixed');
    env[order[i]] = screensEnv()[order[i]];
    if (order[i] === 'fullscreenEnabled') env.windowManagementAllowed = true;
  }
  eq(store.allScreensUnavailable(env), ZOOM);
});

test('a window whose ratio is not its screen\'s is zoomed, or not measured, and refused', () => {
  // A window's devicePixelRatio includes page zoom (CSSOM View) and a
  // ScreenDetailed's does not, so a zoomed window would mix units in the
  // layout. A ratio the page could not read is not one it can vouch for.
  for (const bad of [NaN, 0, -2, undefined, null, Infinity]) {
    eq(store.allScreensUnavailable(screensEnv({ ratios: [{ window: bad, screen: 2 }] })), ZOOM, String(bad));
    eq(store.allScreensUnavailable(screensEnv({ ratios: [{ window: 2, screen: bad }] })), ZOOM, String(bad));
  }
  // Ratios the page did not pass are not checked: the option is filled
  // before the screens' ratios are known, and zoom is Connect's check.
  for (const ratios of [undefined, null, [], 'x']) {
    eq(store.allScreensUnavailable(screensEnv({ ratios })), '', JSON.stringify(ratios));
  }
  eq(store.allScreensUnavailable(screensEnv({ ratios: [{ window: 1.25, screen: 1.25 }, { window: 1, screen: 1 }] })), '');
});

test('an environment the page could not read is a browser without the API', () => {
  for (const junk of [null, undefined, 7, 'env', {}]) {
    eq(store.allScreensUnavailable(junk), 'not in this browser', JSON.stringify(junk));
  }
});

const RESET = 'to allow it, reset the permission under the site information icon, left of the address bar';

test("the card's option says why it is off in its own text", () => {
  // An open select on macOS is a native menu that shows no title, so the
  // reason is in the text.
  eq(store.allScreensChoice(''), { label: 'Use all screens', disabled: false, title: '', hidden: false });
  eq(store.allScreensChoice('not in this browser', true), {
    label: 'Use all screens (not in this browser)', disabled: true,
    title: "Use all screens isn't available here: not in this browser", hidden: false,
  });
  // Blocked is the one a user can undo, and the title says where.
  eq(store.allScreensChoice("blocked in site settings"), {
    label: "Use all screens (blocked in site settings)", disabled: true,
    title: "Use all screens isn't available here: blocked in site settings; " + RESET, hidden: false,
  });
});

test("the card's option is hidden where nothing on this page makes it run, unless it is the one chosen", () => {
  // docs/design/2026-10-29-screens-choices.md.
  const hiddenFor = (unavailable, chosen) => store.allScreensChoice(unavailable, chosen).hidden;
  const outOfReach = ['not in this browser', 'not in an embedded page', 'not allowed on this page', 'needs a second screen'];
  for (const why of outOfReach) {
    eq([hiddenFor(why), hiddenFor(why, false), hiddenFor(why, true)], [true, true, false], why);
  }
  // Each is what allScreensUnavailable says for it: no API, a frame, a
  // policy, one screen before the grant and after it.
  const ok = { getScreenDetails: true, topLevel: true, fullscreenEnabled: true, isExtended: true };
  eq([
    store.allScreensUnavailable({ ...ok, getScreenDetails: false }),
    store.allScreensUnavailable({ ...ok, topLevel: false }),
    store.allScreensUnavailable({ ...ok, windowManagementAllowed: false }),
    store.allScreensUnavailable({ ...ok, isExtended: false }),
    store.allScreensUnavailable({ ...ok, screens: 1 }),
  ], [...outOfReach, 'needs a second screen']);
  // Where the person can act it stays, off with its reason.
  for (const why of [input.SITE_BLOCKED, 'two screens at most', input.ZOOM_ADVICE]) {
    eq([hiddenFor(why), store.allScreensChoice(why).disabled], [false, true], why);
  }
  eq(store.allScreensUnavailable({ ...ok, screens: 3 }), 'two screens at most');
  // Nothing wrong: shown, chosen or not.
  eq([hiddenFor(''), hiddenFor('', true)], [false, false]);
});

test("Two monitors is hidden on a touch screen, unless it is the one chosen", () => {
  // docs/design/2026-10-26-island.md, On a phone (step 8): a phone's window
  // split in two gives each remote monitor half of a small screen. Chosen,
  // it shows, so the list never shows nothing chosen.
  eq([store.twoMonitorsHidden(true, false), store.twoMonitorsHidden(true, true)], [true, false], 'a touch screen');
  eq([store.twoMonitorsHidden(false, false), store.twoMonitorsHidden(false, true)], [false, false],
     'anywhere else: it splits this window, so one screen runs it');
});

// ── Chrome's automatic mode: whether it can run here ───────────────────────
// docs/design/2026-09-28-clipboard.md, "Chrome's automatic mode": checked
// without prompting, like allScreensUnavailable.

/// What the page reads in Chrome on a desk where automatic mode works.
function clipEnv(over) {
  return Object.assign({ clipboardChange: true, topLevel: true, permission: 'prompt' }, over || {});
}

test('automatic mode is available where every check passes, and says nothing', () => {
  for (const permission of ['prompt', 'granted']) {
    eq(store.clipboardAutoUnavailable(clipEnv({ permission })), '', permission);
  }
  eq(store.clipboardAutoUnavailable(clipEnv({ policyAllowed: true })), '');
});

test('each check of automatic mode gives its own reason', () => {
  const cases = [
    // `clipboardchange` is Chrome's, 144 and later on desktop.
    [{ clipboardChange: false }, 'not in this browser'],
    // permissions.query({ name: 'clipboard-read' }) throws in Safari
    // (measured) and in Firefox, which the page reads as no state.
    [{ permission: undefined }, 'not in this browser'],
    [{ permission: 'unknown' }, 'not in this browser'],
    [{ topLevel: false }, 'not in an embedded page'],
    // A gateway's Permissions-Policy: `clipboard-read=()` or `-write=()`.
    [{ policyAllowed: false }, 'not allowed on this page'],
    [{ permission: 'denied' }, "blocked in site settings"],
  ];
  for (const [over, reason] of cases) eq(store.clipboardAutoUnavailable(clipEnv(over)), reason, JSON.stringify(over));
});

test('the checks of automatic mode are read in order, the policy before the grant', () => {
  // A policy that disallows the feature also makes the query read denied,
  // and a reset under the site-information icon would not help with it.
  const env = { clipboardChange: false, permission: 'denied', topLevel: false, policyAllowed: false };
  const order = [
    ['clipboardChange', true, 'not in an embedded page'],
    ['topLevel', true, 'not allowed on this page'],
    ['policyAllowed', true, "blocked in site settings"],
    ['permission', 'granted', ''],
  ];
  eq(store.clipboardAutoUnavailable(env), 'not in this browser');
  for (const [key, value, reason] of order) {
    env[key] = value;
    eq(store.clipboardAutoUnavailable(env), reason, 'with ' + key + ' fixed');
  }
});

test('an environment the page could not read is a browser without automatic mode', () => {
  for (const junk of [null, undefined, 7, 'env', {}]) {
    eq(store.clipboardAutoUnavailable(junk), 'not in this browser', JSON.stringify(junk));
  }
});

test("Sync automatically shows only in a browser that has it, and off with its reason where it cannot run for another", () => {
  // docs/design/2026-10-26-island.md, Clipboard (the maintainer,
  // 2026-10-27): Firefox and Safari had a switch always off, and Edge one
  // titled "(Chrome)". Where it cannot run for a reason that can be put
  // right, its subtitle is the reason, a sentence
  // (docs/design/2026-10-19-wording.md); for a grant the site's settings
  // block, how to lift the block.
  eq(store.clipboardAutoOption(''), { shown: true, disabled: false, hint: 'Copies cross without a key press while this tab has focus' });
  // On a touch screen it is the one way a copy made here is sent, and its
  // subtitle says so (the maintainer's phone, 2026-12-07); a reason it
  // cannot run is the reason, as anywhere.
  eq(store.clipboardAutoOption('', true), {
    shown: true, disabled: false,
    hint: 'Copies cross without a key press while this tab has focus. Without a keyboard, a copy made here is sent only with this on.',
  });
  eq(store.clipboardAutoOption('not in this browser', true), { shown: false, disabled: true, hint: '' });
  eq(store.clipboardAutoOption('not in an embedded page', true), store.clipboardAutoOption('not in an embedded page'));
  for (const touch of [false, undefined, 'true', 1]) eq(store.clipboardAutoOption('', touch), store.clipboardAutoOption(''), String(touch));
  eq(store.CLIPBOARD_AUTO_HINT, 'Copies cross without a key press while this tab has focus');
  eq(store.clipboardAutoOption('not in this browser'), { shown: false, disabled: true, hint: '' }, 'hidden: nothing here turns it on');
  eq(store.clipboardAutoOption('blocked in site settings'),
    { shown: true, disabled: true, hint: 'Blocked in site settings. To allow it, reset the permission under the site information icon, left of the address bar.' });
  for (const [reason, hint] of [['not in an embedded page', 'Not in an embedded page'], ['not allowed on this page', 'Not allowed on this page']]) {
    eq(store.clipboardAutoOption(reason), { shown: true, disabled: true, hint }, reason);
  }
  // Every reason the helper that finds them gives: off, and hidden for the
  // browser's alone.
  for (const [env, shown] of [[{}, false], [{ clipboardChange: true }, false], [{ clipboardChange: true, permission: 'prompt', topLevel: false }, true],
    [{ clipboardChange: true, permission: 'prompt', topLevel: true, policyAllowed: false }, true], [{ clipboardChange: true, permission: 'denied', topLevel: true }, true]]) {
    const option = store.clipboardAutoOption(store.clipboardAutoUnavailable(env));
    eq([option.shown, option.disabled], [shown, true], JSON.stringify(env));
  }
});

const SCALED = "the monitor in this window is scaled to fit it: the server did not give it the window's size";
const HIDDEN = 'the window on External Display is hidden: to bring it back, right-click Chrome in the Dock'
  + ' and choose "testuser@testhost"';

test("the hidden companion's line wins over the scaled monitor's", () => {
  // A window the user cannot see is the more urgent of the two, and the
  // scaled line comes back once it shows.
  eq(store.standingLine({ hidden: HIDDEN, scaled: true }), HIDDEN);
  eq(store.standingLine({ hidden: HIDDEN, scaled: false }), HIDDEN);
});

test('the scaled line shows alone', () => {
  eq(store.standingLine({ hidden: '', scaled: true }), SCALED);
  eq(store.standingLine({ scaled: true }), SCALED);
});

test('neither gives none', () => {
  eq(store.standingLine({ hidden: '', scaled: false }), '');
  for (const nothing of [{}, null, undefined]) eq(store.standingLine(nothing), '', String(nothing));
  // Only a text is a hidden window's line, and only true is scaled.
  eq(store.standingLine({ hidden: true, scaled: 'yes' }), '');
});

// BR-34: the hidden windows' lines and the standing line's write, out of
// the page.
test('dockHint names the Dock on macOS only', () => {
  eq(store.dockHint('the window on External Display is hidden', 'testuser@testhost', true), HIDDEN);
  eq(store.dockHint('the window on External Display is hidden', 'testuser@testhost', false), 'the window on External Display is hidden');
});

test("hiddenCompanionLine names a hidden companion, not a closed one or one nobody reads", () => {
  const c = { closed: false, hidden: true, title: 'testuser@testhost' };
  eq(store.hiddenCompanionLine(c, false, 'External Display', true), HIDDEN);
  eq(store.hiddenCompanionLine({ ...c, hidden: false }, false, 'External Display', true), '');
  eq(store.hiddenCompanionLine({ ...c, closed: true }, false, 'External Display', true), '');
  eq(store.hiddenCompanionLine(c, true, 'External Display', true), '', 'the tab hidden too');
  eq(store.hiddenCompanionLine(null, false, 'External Display', true), '');
});

test('standingWrite writes over nothing, its own line or the clipboard\'s, and clears only its own', () => {
  const w = (line, now) => store.standingWrite({ line, now, shown: 'old standing', clipboard: 'clipboard: copied' });
  eq(w(SCALED, ''), SCALED);
  eq(w(SCALED, 'old standing'), SCALED);
  eq(w(SCALED, 'clipboard: copied'), SCALED);
  eq(w(SCALED, 'Resizing to 1920 × 1080'), null, "another writer's line stays");
  eq(w('', 'old standing'), '');
  eq(w('', 'Resizing to 1920 × 1080'), null);
  eq(store.standingWrite({ line: '', now: '', shown: '', clipboard: '' }), null, 'nothing to clear');
  // A line already on the bar is not said again: each saying is an
  // activity line and, for a notice, the dot rung and the bar brought out
  // (R1-44 of docs/audit/2026-11-06-release-review/).
  eq(store.standingWrite({ line: SCALED, now: SCALED, shown: SCALED, clipboard: '' }), null, 'a line already shown');
  eq(store.standingWrite({ line: SCALED, now: SCALED, shown: 'old standing', clipboard: SCALED }), null, 'shown, by whichever writer');
});

test('a stored switch or port of the wrong type is repaired, not read loosely (BR-41)', () => {
  // `Boolean("false")` is true, and `Number()` takes hex and exponents.
  for (const junk of ['false', 'true', 1, 'yes', {}]) {
    eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, swapAltMeta: junk })).swapAltMeta, false, JSON.stringify(junk));
    eq(normaliseConnection({ id: 1, host: 'a', audio: junk }).audio, false, 'audio ' + JSON.stringify(junk));
  }
  eq(parsePrefs(JSON.stringify({ v: PREFS_VERSION, swapAltMeta: true })).swapAltMeta, true);
  eq(normaliseConnection({ id: 1, host: 'a', audio: true }).audio, true);
  for (const junk of ['0x50', '1e3', '3389.0', '+80', ' ', '']) {
    eq(normaliseConnection({ id: 1, host: 'a', port: junk }).port, DEFAULT_PORT, 'port ' + JSON.stringify(junk));
  }
  eq(normaliseConnection({ id: 1, host: 'a', port: ' 3390 ' }).port, 3390);
  eq(normaliseConnection({ id: 1, host: 'a', port: 3390 }).port, 3390);
});

// ── Storage that misbehaves ────────────────────────────────────────────────

test('loadPrefs gives the defaults when storage throws', () => {
  // A private window, or site data blocked: getItem throws rather than
  // returning null, and the page still has to render.
  const hostile = { getItem() { throw new Error('SecurityError'); } };
  eq(loadPrefs(hostile), defaultPrefs());
});

test('savePrefs reports a write the browser refused', () => {
  const written = {};
  const ok = { setItem(k, v) { written[k] = v; } };
  eq(savePrefs(ok, { v: PREFS_VERSION, theme: 'silver', lightDark: 'light', swapAltMeta: false, lastUsed: null }), true);
  eq([parsePrefs(written[PREFS_KEY]).theme, parsePrefs(written[PREFS_KEY]).lightDark], ['silver', 'light']);

  const full = { setItem() { throw new Error('QuotaExceededError'); } };
  eq(savePrefs(full, defaultPrefs()), false);
});

test('loadConnections gives the defaults when storage throws', () => {
  const hostile = { getItem() { throw new Error('SecurityError'); } };
  eq(loadConnections(hostile), defaultConnections());
});

test('saveConnections reports a write the browser refused', () => {
  const written = {};
  const ok = { setItem(k, v) { written[k] = v; } };
  eq(saveConnections(ok, { v: CONNECTIONS_VERSION, items: [conn()] }), true);
  eq(parseConnections(written[CONNECTIONS_KEY]).items[0].name, 'testhost');

  const full = { setItem() { throw new Error('QuotaExceededError'); } };
  eq(saveConnections(full, defaultConnections()), false);
});

test('pageStorage hands back the window\'s storage, or null where reading it throws', () => {
  // HTML 12.2.3: the localStorage getter itself throws a SecurityError where
  // site data is blocked, so no try around getItem can catch it (BR-3).
  const kept = { getItem() { return null; } };
  eq(store.pageStorage({ localStorage: kept }) === kept, true, 'the storage itself');
  const blocked = { get localStorage() { throw new Error('SecurityError'); } };
  eq(store.pageStorage(blocked), null, 'a getter that throws');
  eq(store.pageStorage({}), null, 'no storage at all');
  eq(store.pageStorage(undefined), null, 'no window');
  // And null is a storage the rest of the module takes.
  eq(loadPrefs(null), defaultPrefs());
  eq(savePrefs(null, defaultPrefs()), false);
  eq(loadConnections(null), defaultConnections());
  eq(saveConnections(null, defaultConnections()), false);
});

test('the storage keys are namespaced', () => {
  // localStorage is shared by everything on this origin, and the proxy serves
  // the page from the same one it serves /ws from.
  eq(PREFS_KEY, 'remo.prefs');
  eq(CONNECTIONS_KEY, 'remo.connections');
});

// ── Monitor (docs/design/2026-11-04-monitor.md) ─────────────────────────────

/// What monitorTake keeps and monitorRates answers of a reading with no
/// sound or pointer numbers (docs/design/2026-11-10-sound-and-pointer-numbers.md).
const NO_SOUND_TAKEN = { sound: null, played: null, soundDropped: null, buffered: null, levelL: null, levelR: null, moves: null };
const NO_SOUND_RATES = NO_SOUND_TAKEN;

test('monitorTake keeps the sound\'s and the pointer\'s readings as measured, null where not', () => {
  const reading = { at: 0, bytesIn: 5n, bytesOut: 6, soundBytes: 9600, soundPlayed: 50, soundDropped: 2, buffered: 142.5, levelL: 48, levelR: 0, moves: 300 };
  eq(store.monitorTake([], reading), [{ at: 0, in: 5, out: 6, frames: null, dropped: null, queued: null, decode: null,
    sound: 9600, played: 50, soundDropped: 2, buffered: 142.5, levelL: 48, levelR: 0, moves: 300 }]);
  const junk = { at: 0, bytesIn: 5n, bytesOut: 6, soundBytes: -1, soundPlayed: 'x', soundDropped: NaN, buffered: null, levelL: undefined, levelR: -3, moves: Infinity };
  eq(store.monitorTake([], junk)[0], { at: 0, in: 5, out: 6, frames: null, dropped: null, queued: null, decode: null, ...NO_SOUND_TAKEN }, 'unmeasured: null');
});

test("monitorRates gives the sound's bytes, blocks and the moves a second, and its lead and levels as read", () => {
  const r = (at, sound, played, soundDropped, moves, buffered, levelL, levelR) => ({ at, in: at, out: 0, frames: null, dropped: null, queued: null, decode: null,
    sound, played, soundDropped, buffered, levelL, levelR, moves });
  const rates = store.monitorRates([r(0, 0, 0, 0, 0, null, null, null), r(1000, 16000, 50, 1, 120, 140, 42, 40), r(2000, 32000, 100, 1, 120, 155, 30, null)]);
  eq(rates.map((p) => [p.sound, p.played, p.soundDropped, p.moves, p.buffered, p.levelL, p.levelR]),
     [[16000, 50, 1, 120, 140, 42, 40], [16000, 50, 0, 0, 155, 30, null]]);
  // A count that went down (a new login's) has no rate there.
  const again = store.monitorRates([r(0, 5000, 80, 3, 50, 1, 1, 1), r(1000, 100, 2, 0, 1, 1, 1, 1)]);
  eq([again[0].sound, again[0].played, again[0].soundDropped, again[0].moves], [null, null, null, null]);
});

test('monitorTake keeps the last 62 seconds of readings as numbers, and starts over when a total goes down', () => {
  const r = (at, bytesIn, bytesOut) => ({ at, bytesIn, bytesOut });
  eq(store.MONITOR_KEEP_MS, 62_000);
  // bytes_in is a bigint and bytes_out a number: both kept as numbers.
  const kept = (at, inB, out) => ({ at, in: inB, out, frames: null, dropped: null, queued: null, decode: null, ...NO_SOUND_TAKEN });
  let s = store.monitorTake([], r(0, 0n, 0));
  s = store.monitorTake(s, r(500, 1000n, 10));
  eq(s, [kept(0, 0, 0), kept(500, 1000, 10)]);
  // The rest of a reading as it was measured, or null (docs/design/2026-11-04-monitor.md).
  eq(store.monitorTake([], { at: 0, bytesIn: 5n, bytesOut: 6, frames: 30, dropped: 2, queued: 70, decodeMs: 6.4 }),
     [{ at: 0, in: 5, out: 6, frames: 30, dropped: 2, queued: 70, decode: 6.4, ...NO_SOUND_TAKEN }]);
  eq(store.monitorTake([], { at: 0, bytesIn: 5n, bytesOut: 6, frames: -1, dropped: 'x', queued: NaN, decodeMs: null }), [kept(0, 5, 6)], 'unmeasured: null');
  // A count unmeasured, or a reading no later than the last, is left out.
  for (const bad of [r(1000, undefined, 10), r(1000, 2000n, null), r(1000, -1, 10), r(1000, NaN, 10), r(500, 2000n, 20), r(400, 2000n, 20), null, 'x']) {
    eq(store.monitorTake(s, bad), s, JSON.stringify(bad, (_, v) => (typeof v === 'bigint' ? String(v) : v)));
  }
  // A total that went down is a new session: its readings start over.
  eq(store.monitorTake(s, r(1000, 10n, 20)), [kept(1000, 10, 20)], 'received went down');
  eq(store.monitorTake(s, r(1000, 2000n, 5)), [kept(1000, 2000, 5)], 'sent went down');
  // Older than 62 s before the newest goes.
  let long = [];
  for (let at = 0; at <= 70_000; at += 500) long = store.monitorTake(long, r(at, BigInt(at), at));
  eq([long[0].at, long.at(-1).at, long.length], [8000, 70_000, 125]);
  eq(store.monitorTake(undefined, r(0, 1, 2)), [kept(0, 1, 2)], 'no readings yet');
});

test("monitorRates is each reading's rate over the second or more before it, by numbersRate's rule, and its gauges as read", () => {
  const s = [0, 500, 1000, 1500, 2000, 2700].map((at, i) => ({ at, in: [0, 1000, 2000, 3000, 4000, 9000][i], out: [0, 0, 50, 50, 100, 100][i],
    frames: [0, 10, 25, 40, 2, 20][i], dropped: [0, 0, 1, 1, 0, 0][i], queued: [0, 0, 512, 0, null, 64][i], decode: [null, 5, 6, 6.5, 7, 7][i] }));
  eq(store.monitorRates(s), [
    { at: 1000, in: 2000, out: 50, pictures: 25, skipped: 1, queued: 512, decode: 6 },
    { at: 1500, in: 2000, out: 50, pictures: 30, skipped: 1, queued: 0, decode: 6.5 },
    // The pictures went down, a redirect's decoders starting over: none
    // for that series here, the others as ever.
    { at: 2000, in: 2000, out: 50, pictures: null, skipped: null, queued: null, decode: 7 },
    // From the reading 1000 ms or more before: 1500's, 1200 ms before.
    { at: 2700, in: 5000, out: 50 / 1.2, pictures: null, skipped: null, queued: 64, decode: 7 },
  ].map((p) => ({ ...p, ...NO_SOUND_RATES })));
  eq([store.monitorRates([]), store.monitorRates(undefined), store.monitorRates(s.slice(0, 2))], [[], [], []], 'under a second of readings');
});

test('rateScale steps up by 1, 2, 2.5 or 5 times a power of ten, in the unit formatBytes would print the most in', () => {
  const ticks = (max) => { const sc = store.rateScale(max); return [sc.top, sc.ticks.map((t) => t.text), sc.ticks.map((t) => t.value)]; };
  const KiB = 1024, MiB = 1024 * 1024;
  eq(ticks(730 * KiB), [750 * KiB, ['250 KiB', '500 KiB', '750 KiB'], [250 * KiB, 500 * KiB, 750 * KiB]]);
  eq(ticks(1.4 * MiB), [1.5 * MiB, ['0.5 MiB', '1 MiB', '1.5 MiB'], [0.5 * MiB, MiB, 1.5 * MiB]]);
  eq(ticks(300), [300, ['100 B', '200 B', '300 B'], [100, 200, 300]]);
  eq(ticks(2.1 * MiB)[1], ['1 MiB', '2 MiB', '3 MiB']);
  eq(ticks(40 * KiB)[1], ['20 KiB', '40 KiB']);
  // A top past 1024 of its unit is said in the next one.
  eq(ticks(1023.9 * KiB), [MiB, ['0.5 MiB', '1 MiB'], [0.5 * MiB, MiB]]);
  // Nothing measured, or nothing at all: a 1 KiB scale.
  for (const none of [0, -5, NaN, undefined, null, 'x']) eq(ticks(none), [KiB, ['0.5 KiB', '1 KiB'], [0.5 * KiB, KiB]], String(none));
  // Every top holds its max, in two to four steps (property).
  const next = rng(4);
  for (let i = 0; i < 2000; i++) {
    const max = next() ** 3 * 50 * MiB;
    const sc = store.rateScale(max);
    if (!(sc.top >= max && sc.ticks.length >= 2 && sc.ticks.length <= 4 && sc.ticks.at(-1).value === sc.top)) throw new Error('max ' + max + ': ' + JSON.stringify(sc));
  }
});

test("rateWords is a rate as Statistics writes it, and Statistics' Network rows use it", () => {
  eq(store.rateWords(2048), '2.0 KiB a second');
  eq(store.rateWords(0), '0 B a second');
  eq([store.rateWords(undefined), store.rateWords(NaN), store.rateWords(-1)], ['—', '—', '—']);
});

test('monitorLine places each rate by its age and size, from the last point before the left edge to the newest', () => {
  const rates = [-2000, 0, 10_000, 30_000, 59_000, 60_000].map((at, i) => ({ at, in: [5, 50, 100, 25, 200, 0][i], out: 1 }));
  const view = { now: 60_500, width: 600, height: 100, top: 200 };
  const round = (pts) => pts.map((p) => p.map((v) => Math.round(v * 1000) / 1000));
  eq(round(store.monitorLine(rates, 'in', view)), [[0, 75], [100, 50], [300, 87.5], [590, 0], [600, 100]],
     'the newest half a second late, at the right edge; the oldest the last at or left of the left edge');
  eq(round(store.monitorLine(rates, 'in', { ...view, now: 60_400 })).slice(0, 2), [[-19, 97.5], [1, 75]],
     'a point just inside the edge keeps the one before it');
  // Over the top (a scale still easing up) is held to the chart's top.
  eq(store.monitorLine([{ at: 60_000, in: 400, out: 0 }], 'in', view), [[600, 0]]);
  eq(store.monitorLine([], 'in', view), []);
});

test('monotonePath draws through every point and never swings past its neighbours (property)', () => {
  eq(store.monotonePath([]), []);
  eq(store.monotonePath([[0, 10]]), [['M', 0, 10]]);
  eq(store.monotonePath([[0, 10], [30, 40]]), [['M', 0, 10], ['C', 10, 20, 20, 30, 30, 40]], 'two points: a straight line');
  // A peak is flat at its top.
  const peak = store.monotonePath([[0, 50], [10, 0], [20, 50]]);
  eq([peak[1][4], peak[2][2]], [0, 0], 'no slope at the extreme');
  const next = rng(9);
  for (let run = 0; run < 500; run++) {
    const pts = [];
    let x = next() * 10;
    for (let i = 0, n = 2 + Math.floor(next() * 30); i < n; i++) { pts.push([x, next() < 0.2 ? pts.at(-1)?.[1] ?? 0 : next() * 100]); x += 0.5 + next() * 40; }
    const path = store.monotonePath(pts);
    if (path.length !== pts.length || path[0][0] !== 'M') throw new Error('one command a point: ' + JSON.stringify(pts));
    for (let i = 1; i < pts.length; i++) {
      const [, c1x, c1y, c2x, c2y, ex, ey] = path[i];
      const [x0, y0] = pts[i - 1], [x1, y1] = pts[i];
      const lo = Math.min(y0, y1) - 1e-9, hi = Math.max(y0, y1) + 1e-9;
      if (ex !== x1 || ey !== y1 || !(c1y >= lo && c1y <= hi && c2y >= lo && c2y <= hi) || !(c1x > x0 && c2x < x1)) {
        throw new Error(`segment ${i} of ${JSON.stringify(pts)}: ${JSON.stringify(path[i])}`);
      }
    }
  }
});

test("nearestRate, monitorPeak, monitorAgo and monitorLabel: the crosshair's point, the most in the minute and the chart's name", () => {
  const rates = [{ at: 1000, in: 10, out: 1 }, { at: 1500, in: 4096, out: 3 }, { at: 2000, in: 20, out: 2 }];
  eq([store.nearestRate(rates, 1200), store.nearestRate(rates, 1300), store.nearestRate(rates, 9000), store.nearestRate([], 5)],
     [rates[0], rates[1], rates[2], undefined]);
  eq([store.monitorPeak(rates, 'in', 1000), store.monitorPeak(rates, 'in', 1600), store.monitorPeak([], 'in', 0)], [4096, 20, undefined]);
  eq(store.monitorPeak([{ at: 0, x: null }, { at: 1, x: 3 }, { at: 2, x: NaN }], 'x', 0), 3, 'a value not measured is no most');
  eq(store.monitorPeak([{ at: 0, x: null }], 'x', 0), undefined);
  eq([0, 999, 1000, 1500, 4000, 59_400].map(store.monitorAgo), ['Now', 'Now', '1 second ago', '1 second ago', '4 seconds ago', '59 seconds ago']);
  eq(store.monitorLabel('Received', rates, 'in', 0), 'Received in the last minute: 20 B a second now, at most 4.0 KiB a second');
  eq(store.monitorLabel('Sent', [], 'out', 0), 'Sent in the last minute: nothing measured yet');
  eq(store.monitorLabel('Round trip', [{ at: 0, value: 940 }, { at: 1, value: 31 }], 'value', 0, 'ms'), 'Round trip in the last minute: 31 ms now, at most 940 ms');
  eq(store.monitorLabel('Decoding', [{ at: 0, decode: null }], 'decode', 0, 'ms'), 'Decoding in the last minute: nothing measured yet', 'nothing measured');
  eq(store.monitorLabel('Round trip', [{ at: 0, value: 940 }, { at: 1, value: 31 }], 'value', 0, 'ms', 'At least 4200 ms'),
     'Round trip in the last minute: at least 4200 ms now, at most 940 ms', 'the words for now, when the chart says them');
});

test('monitorEvents keeps what happened at moments of its own, round trips reported and keys answered, in time order for 62 seconds', () => {
  let e = store.monitorEvents([], { at: 1000, value: 40 });
  e = store.monitorEvents(e, { at: 3000, value: 950 });
  e = store.monitorEvents(e, { at: 2000, value: 31 });
  eq(e, [{ at: 1000, value: 40 }, { at: 2000, value: 31 }, { at: 3000, value: 950 }], 'in time order');
  for (const bad of [{ at: 4000, value: NaN }, { at: NaN, value: 3 }, { at: 4000, value: -1 }, null, 'x']) eq(store.monitorEvents(e, bad), e, JSON.stringify(bad));
  eq(store.monitorEvents(e, { at: 64_500, value: 1 }).map((x) => x.at), [3000, 64_500], 'older than 62 s before the newest goes');
  eq(store.monitorEvents(undefined, { at: 5, value: 1 }), [{ at: 5, value: 1 }]);
});

test('keysAnswered: each key waiting is answered by the next picture, its time from the press, and a key unanswered for 5 s forgotten', () => {
  eq(store.KEY_PICTURE_MAX_MS, 5000);
  let waiting = store.keyPressed([], 1000);
  waiting = store.keyPressed(waiting, 1100);
  eq(store.keysAnswered(waiting, 1130), { answered: [{ at: 1000, value: 130 }, { at: 1100, value: 30 }], waiting: [] }, 'one picture answers both');
  eq(store.keysAnswered([1000, 7000], 7040), { answered: [{ at: 7000, value: 40 }], waiting: [] }, 'one 6 s old: forgotten, never answered');
  eq(store.keysAnswered([], 5), { answered: [], waiting: [] });
  let many = [];
  for (let i = 0; i < 100; i++) many = store.keyPressed(many, i);
  eq([many.length, many[0]], [64, 36], 'at most 64 keys wait, the oldest let go');
  eq(store.keyPressed([1], NaN), [1], 'a press with no time');
});

test('a sound level is kept as its height above -60 dBFS, on a fixed scale of decibels, said as dBFS', () => {
  eq(store.LEVEL_FLOOR_DB, 60);
  eq([store.levelAboveFloor(0), store.levelAboveFloor(-12), store.levelAboveFloor(-60), store.levelAboveFloor(-90), store.levelAboveFloor(-Infinity)],
     [60, 48, 0, 0, 0]);
  eq([store.levelAboveFloor(3), store.levelAboveFloor(NaN), store.levelAboveFloor(null), store.levelAboveFloor('x')], [60, null, null, null], 'held to the scale; not measured, null');
  // The scale is the whole range whatever the minute's most, so a quiet
  // minute is drawn low rather than stretched to the top.
  for (const max of [undefined, 0, 12, 60, 80]) {
    eq(store.valueScale(max, 'db'), { top: 60, ticks: [{ value: 20, text: '-40 dB' }, { value: 40, text: '-20 dB' }, { value: 60, text: '0 dB' }] }, String(max));
  }
  eq([store.valueWords(48, 'db'), store.valueWords(60, 'db'), store.valueWords(59.7, 'db'), store.valueWords(0, 'db'), store.valueWords(null, 'db')],
     ['-12 dB', '0 dB', '0 dB', 'Silence', '—']);
});

test('valueScale and valueWords: a scale and words for bytes, milliseconds and a count a second', () => {
  const ticks = (max, kind) => store.valueScale(max, kind).ticks.map((t) => t.text);
  eq(ticks(730 * 1024, 'bytes'), ['250 KiB', '500 KiB', '750 KiB'], "bytes as rateScale's");
  eq([ticks(940, 'ms'), ticks(38, 'ms'), ticks(6.4, 'ms')], [['500 ms', '1000 ms'], ['20 ms', '40 ms'], ['2.5 ms', '5 ms', '7.5 ms']]);
  eq([ticks(24, 'count'), ticks(0, 'count'), ticks(0, 'ms')], [['10', '20', '30'], ['5', '10'], ['50 ms', '100 ms']], 'nothing measured: a floor');
  const next = rng(33);
  for (const kind of ['ms', 'count']) {
    for (let i = 0; i < 1000; i++) {
      const max = next() ** 3 * 5000;
      const sc = store.valueScale(max, kind);
      if (!(sc.top >= max && sc.ticks.length >= 2 && sc.ticks.length <= 4 && sc.ticks.at(-1).value === sc.top)) throw new Error(kind + ' ' + max + ': ' + JSON.stringify(sc));
    }
  }
  eq([store.valueWords(2048, 'rate'), store.valueWords(2048, 'bytes'), store.valueWords(943.4, 'ms'), store.valueWords(6.42, 'ms'), store.valueWords(23.6, 'count')],
     ['2.0 KiB a second', '2.0 KiB', '943 ms', '6.4 ms', '24 a second']);
  for (const kind of ['rate', 'bytes', 'ms', 'count']) eq(store.valueWords(null, kind), '—', kind);
});

test('autoTyping: a fresh report of a stall turns whole key presses on, two calm minutes of fresh reports turn them off, a stale one counts for nothing', () => {
  // docs/design/2026-11-04-typing-modes.md (the maintainer's ask of 2026-11-04).
  eq([store.TYPING_CALM_MS, store.TYPING_CALM_REPORTS], [120_000, 60]);
  const step = (state, at, roundTrip, reports) => store.autoTyping(state, { at, roundTrip, reports });
  let r = step(null, 0, 40, 1);
  eq([r.state.stalled, r.change], [false, null], 'a calm report: as you type');
  r = step(r.state, 500, 950, 2);
  eq([r.state.stalled, r.change], [true, 'stalled'], 'a stall');
  r = step(r.state, 1000, 950, 2);
  eq(r.change, null, 'the same report read again: nothing new');
  // Calm reports, one a second from 1 s: two minutes of them, and at least
  // 60, it switches back.
  let at = 1000, n = 2;
  for (; at < 121_000; at += 1000) { r = step(r.state, at, 30, ++n); if (r.change) break; }
  eq([r.state.stalled, r.change], [true, null], 'under two minutes of calm reports: still whole key presses');
  r = step(r.state, 121_000, 30, ++n);
  eq([r.state.stalled, r.change], [false, 'steady'], 'two calm minutes: as you type again');
  // A stale report, the desktop idle and the server measuring nothing, is no calm.
  r = step(null, 0, 950, 1);
  for (at = 1000; at <= 300_000; at += 1000) r = step(r.state, at, 30, 1);
  eq([r.state.stalled, r.change], [true, null], 'five minutes of the same report: still whole key presses');
  // Nor is its time: the two minutes start at the first fresh calm report.
  for (at = 301_000, n = 1; at < 421_000; at += 1000) r = step(r.state, at, 30, ++n);
  eq(r.state.stalled, true, 'fresh reports for under two minutes after the silence');
  r = step(r.state, 421_000, 30, ++n);
  eq(r.change, 'steady', 'two minutes of them');
  // Few reports over the two minutes are not enough either.
  r = step(null, 0, 950, 1);
  for (at = 10_000, n = 1; at <= 130_000; at += 10_000) r = step(r.state, at, 30, ++n);
  eq(r.state.stalled, true, 'a report every 10 s: 13, not 60');
  // A stall inside the calm starts the two minutes over.
  r = step(null, 0, 950, 1);
  for (at = 1000, n = 1; at <= 100_000; at += 1000) r = step(r.state, at, 30, ++n);
  r = step(r.state, 100_500, 400, ++n);
  for (at = 101_000; at <= 200_000; at += 1000) r = step(r.state, at, 30, ++n);
  eq(r.state.stalled, true, 'calm again only from the last stall');
  // A reconnect's controller counts from 0 again: the stall stands.
  r = step(null, 0, 950, 5);
  r = step(r.state, 1000, 30, 0);
  eq([r.state.stalled, r.state.reports], [true, 0], 'counted afresh from the new login');
  eq(store.autoTyping(null, { at: 0, roundTrip: 30, reports: undefined }).change, null, 'no count: nothing');
});

test('timeTicks puts a clock time every 5, 10, 15, 30 or 60 seconds, the first step that leaves the labels room', () => {
  const round = (ticks) => ticks.map((t) => [t.at, Math.round(t.x * 100) / 100]);
  // A 600 px minute: 15 s steps are 150 px apart.
  eq(round(store.timeTicks(1_000_037_500, 60_000, 600, 120)),
     [[1_000_035_000, 575], [1_000_020_000, 425], [1_000_005_000, 275], [999_990_000, 125]].reverse(),
     'on whole 15 s of the clock, sliding left as time passes');
  eq(store.timeTicks(1_000_037_500, 60_000, 600, 40).map((t) => t.at % 5000), [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 'room for every 5 s');
  eq(store.timeTicks(1_000_037_500, 60_000, 348, 100).map((t) => t.at % 30_000), [0, 0], "a phone's narrow chart: every 30 s");
  eq(store.timeTicks(1_000_037_500, 60_000, 100, 200).length, 1, 'past every step: a minute apart');
  for (const bad of [[NaN, 60_000, 600, 50], [1e9, 0, 600, 50], [1e9, 60_000, 0, 50]]) eq(store.timeTicks(...bad), [], JSON.stringify(bad));
});

test('pathYAt is the height of a monotonePath at x, its points exact and nothing past its ends', () => {
  const pts = [[0, 100], [10, 50], [20, 50], [40, 0]];
  const path = store.monotonePath(pts);
  for (const [x, y] of pts) eq(Math.round(store.pathYAt(path, x) * 1e9) / 1e9, y, `at its point ${x}`);
  eq(store.pathYAt(path, 15), 50, 'flat between two equal points');
  const mid = store.pathYAt(path, 5);
  eq(mid > 50 && mid < 100, true, 'between its neighbours');
  eq([store.pathYAt(path, -1), store.pathYAt(path, 41), store.pathYAt([], 3), store.pathYAt(store.monotonePath([[0, 7]]), 0)], [undefined, undefined, undefined, 7]);
  // A cubic whose control points sit at thirds of its width is linear in x,
  // so the height read at x is the curve's own (property).
  const next = rng(21);
  for (let run = 0; run < 200; run++) {
    const p = [];
    let x = 0;
    for (let i = 0; i < 12; i++) { p.push([x, next() * 100]); x += 1 + next() * 30; }
    const c = store.monotonePath(p);
    for (let i = 1; i < c.length; i++) {
      const [, , , , , x1] = c[i];
      const x0 = c[i - 1][c[i - 1][0] === 'M' ? 1 : 5];
      for (const t of [0.25, 0.5, 0.75]) {
        const [, c1x, c1y, c2x, c2y, ex, ey] = c[i];
        const y0 = c[i - 1][c[i - 1][0] === 'M' ? 2 : 6];
        const bx = (1 - t) ** 3 * x0 + 3 * (1 - t) ** 2 * t * c1x + 3 * (1 - t) * t * t * c2x + t ** 3 * ex;
        const by = (1 - t) ** 3 * y0 + 3 * (1 - t) ** 2 * t * c1y + 3 * (1 - t) * t * t * c2y + t ** 3 * ey;
        if (Math.abs(store.pathYAt(c, bx) - by) > 1e-6) throw new Error(`run ${run}, segment ${i}, t ${t}: ${store.pathYAt(c, bx)} against ${by}; x1 ${x1}`);
      }
    }
  }
});

test('roundTripTail: the last report held to now while fresh, and while the server asks and nothing comes back, a round trip of at least the silence', () => {
  // docs/design/2026-11-04-monitor.md, measured on testhost 2026-11-04: grd
  // asks for a round trip every 0.7 s even idle and reports every 1.4 s;
  // during a stall toward it, it went on asking (32 requests in 4 s) and
  // reported nothing. Requests with no report, `measuring`, are the round
  // trip long now, at least the silence less the second its measurements
  // may be apart; with no request either, nothing is known but the last.
  eq([store.RTT_QUIET_MS, store.RTT_MEASURE_EVERY_MS], [2500, 1000]);
  const reports = [{ at: 1000, value: 40 }, { at: 2400, value: 45 }, { at: 3800, value: 50 }];
  eq(store.roundTripTail(reports, 4800, true), { waiting: false, rising: false, value: 50, since: 1000, points: [{ at: 3800, value: 50 }, { at: 4800, value: 50 }] },
     'fresh: held flat to now');
  eq(store.roundTripTail(reports, 6300, true).waiting, false, '2.5 s: still fresh');
  eq(store.roundTripTail(reports, 7800, true), { waiting: true, rising: true, value: 3000, since: 4000,
    points: [{ at: 3800, value: 50 }, { at: 4850, value: 50 }, { at: 7800, value: 3000 }] }, 'asking, 4 s with no report: at least 3 s, rising from where the silence passed the last value');
  eq(store.roundTripTail(reports, 7800, false), { waiting: true, rising: false, value: 50, since: 4000, points: [{ at: 3800, value: 50 }, { at: 7800, value: 50 }] },
     'not asking either (a stall toward the browser, output suppressed): the last value held');
  // After a big report, the silence climbs past it only once it is longer.
  const big = [...reports.slice(0, 2), { at: 3800, value: 6000 }];
  eq(store.roundTripTail(big, 6800, true), { waiting: true, rising: true, value: 6000, since: 3000, points: [{ at: 3800, value: 6000 }, { at: 6800, value: 6000 }] },
     'still the last value: flat');
  eq([store.roundTripTail([], 5, true), store.roundTripTail(undefined, 5, true)], [undefined, undefined]);
  eq(store.roundTripTail(reports, 2500, true).points, [{ at: 3800, value: 50 }], 'a moment before the last report: nothing after it');
});

test("a connection's settings are named by its chip: its name and colour, or New connection", () => {
  // The maintainer's ask of 2026-10-28: the chip says whose the settings
  // are, where it said "This connection" under a line naming it.
  eq(scopeChip({ id: 4, name: 'Workstation', colour: 3 }), { name: 'Workstation', hue: 3, title: 'Remembered for Workstation as you change them' });
  eq(scopeChip({ id: 7, name: 'Build box' }).hue, connectionColour({ id: 7 }), 'its colour taken from its id until picked');
  eq(scopeChip(null), { name: 'New connection', hue: null, title: 'Saved with the connection when its session goes live' }, 'no entry yet');
  eq(scopeChip(undefined, { name: 'testuser@testhost', title: '' }), { name: 'testuser@testhost', hue: null, title: '' }, 'or what the caller names');
});

if (failures.length) {
  throw new Error(failures.length + ' store.mjs test(s) failed: ' + failures.join(', '));
}
console.log('all store.mjs tests passed');

test('noticeBlocks: the notices a block a crate entry and a licence text, the blocks the text as served', () => {
  // docs/design/2026-11-10-sound-page-volume-password-notices.md, 5: each
  // block laid out only near view (content-visibility), so About opens
  // without laying out 440 KB at once.
  const rule = '='.repeat(78);
  const text = 'Third-party notices\n===================\n\nAn opening paragraph\nof two lines.\n\nCrates (2)\n----------\n\n'
    + 'anstream 1.0.0\n    Licence: MIT\n\nanstyle 1.0.14\n    Licence: MIT\n\n\nTexts (2)\n---------\n\n'
    + rule + '\n[1] LICENSE-MIT of anstream\n' + rule + '\n\nPermission is granted.\n\nParagraph two.\n\n'
    + rule + '\n[2] LICENSE-APACHE of anstyle\n' + rule + '\n\nApache.\n';
  const blocks = store.noticeBlocks(text);
  eq(blocks.join(''), text, 'put together, the text as served');
  eq(blocks.map((b) => b.split('\n').find((l) => l.trim())), ['Third-party notices', 'An opening paragraph', 'Crates (2)', 'anstream 1.0.0', 'anstyle 1.0.14',
    'Texts (2)', rule, rule], 'a block a paragraph before the texts, a block a licence text after');
  eq(blocks.slice(-2).map((b) => b.includes('[1]') || b.includes('[2]')), [true, true], 'each licence text whole, its paragraphs with it');
  for (const odd of ['', null, undefined, 7]) eq(store.noticeBlocks(odd), odd === '' ? [] : [], JSON.stringify(odd));
  eq(store.noticeBlocks('one line, no end'), ['one line, no end'], 'a text with no line end is one block');
});
