// What the page remembers between visits, and the pure functions that read and
// write it. No DOM in here, so store.test.mjs can exercise every branch outside
// a browser; index.html keeps the wiring.
//
// localStorage rather than cookies: a cookie rides on every request to the
// proxy, caps out around 4 KB, and none of this is the server's business.
// Every read and write is wrapped, because storage throws rather than returns
// null in a private window or with site data blocked, and a settings file the
// user cannot see must never be what stops the page from loading.

import {
  backlogText, formatBytes, zoomed, ZOOM_ADVICE, SITE_BLOCKED, RESET_ADVICE, withResetAdvice, readProxyInfo,
  TAB_FULLSCREEN, normaliseAllScreensTab,
  CLIPBOARD_BOTH, CLIPBOARD_TO_REMOTE, CLIPBOARD_TO_LOCAL, CLIPBOARD_PAUSED, clipboardToLocal,
  CONTROLS_STRIP, CONTROLS_STRIP_BIDI, CONTROLS_KEEP, CLIPBOARD_MARKER_TITLE, CLIPBOARD_REFUSED_TITLE,
  CLIPBOARD_PENDING_TITLE, normaliseBarEdge, normaliseBarOrder, BAR_HINT_SESSIONS,
  VISUALS, VIS_PRESETS, normaliseVisual, mediaTypeWords, micFormatWords,
} from './input.mjs';

/// The one key these settings live under. localStorage is shared by everything
/// on this origin, which is also the origin the proxy serves /ws from.
export const PREFS_KEY = 'remo.prefs';

/// Bumped when a stored value changes its meaning. A version this code does
/// not know is replaced with the defaults rather than read as if it were this
/// one. A field added with its default is not a bump: `parsePrefs` has no
/// migration, so a bump would reset every field in every browser, where an
/// object stored before the field simply reads it as its default.
export const PREFS_VERSION = 1;

/// The themes, each a set of colours with a light and a dark version
/// (docs/design/2026-10-26-island.md, Look), with their words. Moss is the
/// default.
export const THEME_OPTIONS = [
  { value: 'moss', label: 'Moss' }, { value: 'adwaita', label: 'Adwaita' }, { value: 'silver', label: 'Silver' },
  { value: 'steel', label: 'Steel' }, { value: 'graphite', label: 'Graphite' }, { value: 'plum', label: 'Plum' },
];
export const THEMES = THEME_OPTIONS.map((o) => o.value);

/// A stored theme, or Moss for anything this build does not recognise: an
/// older or newer value, a hand-edited one, or a type that is not a string.
export function normaliseTheme(value) {
  return THEMES.indexOf(value) === -1 ? THEMES[0] : value;
}

/// Light or dark: `auto` follows the system through `prefers-color-scheme`;
/// the other two are the person overriding it. Until 2026-10-26 these were
/// the values of `theme`, which `parsePrefs` moves here.
export const LIGHT_DARK = ['auto', 'light', 'dark'];

/// A stored Light or dark, or `auto` for anything else.
export function normaliseLightDark(value) {
  return LIGHT_DARK.indexOf(value) === -1 ? 'auto' : value;
}

/// The archives several files copied on the remote desktop can come here
/// as (docs/design/2026-10-24-file-transfer-settings.md, 6), each with its
/// words in the window's Archive format: a zip, which opens on any
/// computer, first and the default, or a tar, for Linux and macOS tools.
/// Neither keeps more than the other: both keep the folders and long
/// UTF-8 names, and RDP sends no Unix permissions for a tar to keep, so it
/// writes 0644 and 0755 (the maintainer, 2026-10-27).
export const FILE_ARCHIVE_OPTIONS = [{ value: 'zip', label: 'Zip' }, { value: 'tar', label: 'Tar' }];

/// The largest text the clipboard carries either way, a connection's
/// choice (docs/design/2026-11-23-a-paste-in-slices.md, 14), in mebibytes
/// as the entry stores it: 2 unless chosen, which is core's
/// `DEFAULT_CLIPBOARD_TEXT_BYTES`, and 32 the most, core's
/// `MAX_CLIPBOARD_TEXT_BYTES`; remo-wasm's `page_spellings` holds the two
/// to core's. A size is the text as it crosses, two bytes a character and
/// two more a line break.
export const CLIPBOARD_LIMITS = [2, 8, 32];
export const CLIPBOARD_LIMIT_OPTIONS = CLIPBOARD_LIMITS.map((mib) => ({ value: String(mib), label: `${mib} MiB` }));

/// A stored `clipboardLimit`, or a control's value, as one of
/// `CLIPBOARD_LIMITS`: anything else, an entry saved before the setting
/// among them, is the first, 2.
export function normaliseClipboardLimit(value) {
  const mib = typeof value === 'string' && value.trim() !== '' ? Number(value) : value;
  return CLIPBOARD_LIMITS.includes(mib) ? mib : CLIPBOARD_LIMITS[0];
}

/// A limit in bytes, as `connect()`'s `clipboardTextLimit` and the
/// controller's `set_clipboard_text_limit` take it.
export function clipboardLimitBytes(value) {
  return normaliseClipboardLimit(value) * 1024 * 1024;
}
export const FILE_ARCHIVES = FILE_ARCHIVE_OPTIONS.map((o) => o.value);

/// What a browser that has never been here uses: follow the system, swap
/// nothing, Use all screens as its platform has it, reconnect by itself after
/// a lost connection (docs/design/2026-10-19-reconnect.md), no connection
/// chosen yet, and files brought here cleared once saved, several of them
/// bundled into one zip (docs/design/2026-10-24-file-transfer-settings.md, 6).
///
/// Every function here that reads or writes the prefs takes the platform as
/// its last argument, `mac` (the page's `isMac`), false when left out, since
/// `allScreensTab`'s default is the platform's (`normaliseAllScreensTab`).
/// What may be stored of what shows where the session bar hides; nothing
/// stored is the default, the tab, on every screen (barMarkShown in
/// input.mjs, docs/design/2026-10-29-hide-the-bar.md).
const BAR_MARKS = ['line', 'none'];

export function defaultPrefs(mac) {
  return {
    v: PREFS_VERSION, theme: THEMES[0], lightDark: 'auto', swapAltMeta: false,
    allScreensTab: normaliseAllScreensTab(undefined, mac), lastUsed: null,
    barEdge: 'top', barAlong: 0.5, barTabAt: null, barTabSize: 'normal', barHints: 0, barMark: null, barHide: false, barWho: true, barOrder: null, barClipboard: 'files', askDisconnect: false, pinchSmaller: false, sharpShrink: false,
    debugNewest: true, debugWrap: true, debugClock: false, decoder: DEFAULT_DECODER_HINT, monitorTipAll: true, fixIsoKeys: true,
    soundVisual: VISUALS[0].key, soundPresets: {}, topicSettings: SESSION_VIEWS.settings[0], topicSession: SESSION_VIEWS.session[0],
  };
}

/// The session window's two views and each one's topics, in their order
/// (the Island's In a session): the one list of which topic is whose, the
/// first of each where its button opens it until another was shown.
export const SESSION_VIEWS = Object.freeze({
  session: Object.freeze(['details', 'statistics', 'monitor', 'logs']),
  settings: Object.freeze(['display', 'sound', 'clipboard', 'devices', 'keyboard', 'connection', 'appearance', 'about']),
});

/// The words a setting read when you connect shows in a session in place
/// of its control: its value, and when it is set
/// (docs/design/2026-11-12-one-window.md, B).
export function connectFact(value) {
  return `${value} · Set when you connect`;
}

/// The topic `view`'s button opens the session window at: `stored`, the one
/// last shown, where the view offers it here (no Keyboard on a touch
/// screen, `touch`), its first otherwise
/// (docs/design/2026-11-10-sound-and-pointer-numbers.md, 8).
export function sessionTopicFor(view, stored, touch) {
  const topics = SESSION_VIEWS[view] || SESSION_VIEWS.settings;
  if (!topics.includes(stored) || (stored === 'keyboard' && touch)) return topics[0];
  return stored;
}

/// The stored presets, a known preset of a known visualizer each, the rest
/// left out.
function normaliseSoundPresets(value) {
  const out = {};
  if (!value || typeof value !== 'object' || Array.isArray(value)) return out;
  for (const [visual, preset] of Object.entries(value)) {
    const presets = VIS_PRESETS[visual];
    if (presets && presets.some((p) => p.key === preset)) out[visual] = preset;
  }
  return out;
}

/// A stored archive format, a zip for anything that is not one of
/// FILE_ARCHIVES exactly.
function normaliseFileArchive(value) {
  return FILE_ARCHIVES.includes(value) ? value : FILE_ARCHIVES[0];
}

/// The session bar's place along its edge, 0 to 1, the middle for anything
/// that is not a finite number.
function normaliseBarAlong(value) {
  return typeof value === 'number' && Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0.5;
}

/// The tab's own place along its edge, a share 0 to 1 of the room it slides
/// in, once it has been moved; null, the middle of the bar's stretch, for
/// anything else (docs/design/2026-10-29-hide-the-bar.md, "The tab,
/// smaller, and a handle").
function normaliseBarTabAt(value) {
  return typeof value === 'number' && Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : null;
}

/// How many sessions have shown the bar's hint, 0 for anything that is not
/// a whole number, at most BAR_HINT_SESSIONS.
function normaliseBarHints(value) {
  return Number.isInteger(value) ? Math.min(BAR_HINT_SESSIONS, Math.max(0, value)) : 0;
}

/// Parse what `serialisePrefs` wrote. Never throws and never returns a partial
/// object: anything unreadable, of the wrong version, or carrying a field of
/// the wrong type comes back as the defaults with each field repaired, so the
/// caller can use the result without checking it. An `allScreensTab` left
/// out, as `serialisePrefs` leaves the platform's default, reads as that.
export function parsePrefs(text, mac) {
  if (typeof text !== 'string') return defaultPrefs(mac);
  let raw;
  try {
    raw = JSON.parse(text);
  } catch (_) {
    return defaultPrefs(mac);
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return defaultPrefs(mac);
  if (raw.v !== PREFS_VERSION) return defaultPrefs(mac);
  return {
    v: PREFS_VERSION,
    theme: normaliseTheme(raw.theme),
    // An older build's theme was System, Light or Dark, so with no
    // lightDark of its own that is what it chose here.
    lightDark: normaliseLightDark('lightDark' in raw ? raw.lightDark : raw.theme),
    // Only true is on: `Boolean('false')` would be (BR-41).
    swapAltMeta: raw.swapAltMeta === true,
    allScreensTab: normaliseAllScreensTab(raw.allScreensTab, mac),
    lastUsed: Number.isInteger(raw.lastUsed) ? raw.lastUsed : null,
    barEdge: normaliseBarEdge(raw.barEdge),
    barAlong: normaliseBarAlong(raw.barAlong),
    barTabAt: normaliseBarTabAt(raw.barTabAt),
    // The tab's size, Normal unless Small was chosen
    // (docs/design/2026-10-29-hide-the-bar.md, "The tab's two sizes").
    barTabSize: raw.barTabSize === 'small' ? 'small' : 'normal',
    barHints: normaliseBarHints(raw.barHints),
    // What shows where the bar hides: the line, nothing, or the default, the
    // tab (null); an older build's switch on was the line.
    barMark: BAR_MARKS.includes(raw.barMark) ? raw.barMark : (raw.barLine === true ? 'line' : null),
    // Hide the session bar, off by default; an older build's barKeep, the
    // other way round, is not read (docs/design/2026-10-29-hide-the-bar.md).
    barHide: raw.barHide === true,
    // Who you are connected as on the bar unless switched off
    // (docs/design/2026-11-12-bar-name-and-marks.md).
    barWho: raw.barWho !== false,
    // The order of the bar's controls, null while it is the default
    // (docs/design/2026-11-14-bar-order-and-a-window-that-floats.md).
    barOrder: normaliseBarOrder(raw.barOrder),
    // When the clipboard button shows: for files, for every copy, or always
    // (docs/design/2026-10-29-clipboard-button.md); an older build's true,
    // the settings on the bar, is always.
    barClipboard: raw.barClipboard === 'copies' ? 'copies' : raw.barClipboard === 'always' || raw.barClipboard === true ? 'always' : 'files',
    // Ask before disconnecting (docs/design/2026-10-22-bar-popovers.md, 7).
    askDisconnect: raw.askDisconnect === true,
    // A touch screen's: whether a pinch may make the desktop smaller than
    // whole (docs/design/2026-10-20-phone-step-3.md, A view made smaller).
    pinchSmaller: raw.pinchSmaller === true,
    // A computer's: whether the page shrinks a desktop with more space
    // itself, by Lanczos, off unless switched on
    // (docs/design/2026-12-14-more-space-on-a-computer.md, 8).
    sharpShrink: raw.sharpShrink === true,
    // Logs' lines newest first (the maintainer's ask of 2026-10-28).
    // Newest first unless switched off (the maintainer's ask of 2026-11-11).
    debugNewest: raw.debugNewest !== false,
    // Logs' long lines wrapped unless switched off, one line each then
    // (the same day's).
    debugWrap: raw.debugWrap !== false,
    // Logs' times as the time of day each line came, off unless switched on
    // (docs/design/2026-12-18-logs-time-of-day.md).
    debugClock: raw.debugClock === true,
    // The decoder this browser asks for (docs/design/2026-10-30-decoder-setting.md).
    decoder: normaliseDecoder(raw.decoder),
    // Monitor's crosshair and tooltip on every chart unless set to the chart
    // under the pointer alone (the maintainer's asks of 2026-11-05).
    monitorTipAll: raw.monitorTipAll !== false,
    // Correct the § and < keys, on unless switched off
    // (docs/design/2026-11-05-mac-iso-keys.md).
    fixIsoKeys: raw.fixIsoKeys !== false,
    // The visualizer, its presets and the session window's last topics
    // (docs/design/2026-11-10-sound-and-pointer-numbers.md, 8).
    soundVisual: normaliseVisual(raw.soundVisual),
    soundPresets: normaliseSoundPresets(raw.soundPresets),
    topicSettings: SESSION_VIEWS.settings.includes(raw.topicSettings) ? raw.topicSettings : SESSION_VIEWS.settings[0],
    topicSession: SESSION_VIEWS.session.includes(raw.topicSession) ? raw.topicSession : SESSION_VIEWS.session[0],
  };
}

/// Reconnect automatically and the three file transfer settings were this
/// browser's until 2026-10-26 and are each connection's now
/// (docs/design/2026-10-26-island.md, Settings). What an older build left
/// in the stored prefs `text`, each read as it was read then (on unless
/// false, a zip unless tar), for the page to give every saved entry once;
/// null when there is none, or nothing readable.
export function settingsLeftInPrefs(text) {
  let raw;
  try {
    raw = typeof text === 'string' ? JSON.parse(text) : null;
  } catch (_) {
    return null;
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw) || raw.v !== PREFS_VERSION) return null;
  const left = {};
  if ('reconnect' in raw) left.reconnect = raw.reconnect !== false;
  if ('filesClearAfter' in raw) left.filesClearAfter = raw.filesClearAfter !== false;
  if ('filesBundle' in raw) left.filesBundle = raw.filesBundle !== false;
  if ('filesArchive' in raw) left.filesArchive = normaliseFileArchive(raw.filesArchive);
  return Object.keys(left).length ? left : null;
}

/// The stored form of `prefs`: the known fields and nothing else, whatever
/// the caller passes. A stray field here is a field that outlives the code that
/// understood it, and this object is one the page hands to the browser to keep.
///
/// `allScreensTab` is written only when it is not the platform's default, so
/// a browser that never chose follows its platform's default when a desk
/// pass changes it. Written at every save, it would pin the old default into
/// nearly every browser, since the prefs are saved whenever the theme, Swap
/// Alt/Meta or the connection shown changes. A browser that chose the default
/// on purpose follows a change too: the price of absence meaning the default.
export function serialisePrefs(prefs, mac) {
  const p = prefs || {};
  const out = { v: PREFS_VERSION, theme: normaliseTheme(p.theme) };
  // Written only when not the system's, as allScreensTab only when it is
  // not the default; the page's first script reads it before the paint.
  const lightDark = normaliseLightDark(p.lightDark);
  if (lightDark !== 'auto') out.lightDark = lightDark;
  out.swapAltMeta = Boolean(p.swapAltMeta);
  const tab = normaliseAllScreensTab(p.allScreensTab, mac);
  if (tab !== defaultPrefs(mac).allScreensTab) out.allScreensTab = tab;
  out.lastUsed = Number.isInteger(p.lastUsed) ? p.lastUsed : null;
  // The session bar's, each only when it is not the default, so a browser
  // that never moved the bar follows a change of default.
  const edge = normaliseBarEdge(p.barEdge);
  if (edge !== 'top') out.barEdge = edge;
  const along = normaliseBarAlong(p.barAlong);
  if (along !== 0.5) out.barAlong = along;
  const tabAt = normaliseBarTabAt(p.barTabAt);
  if (tabAt !== null) out.barTabAt = tabAt;
  if (p.barTabSize === 'small') out.barTabSize = 'small';
  const hints = normaliseBarHints(p.barHints);
  if (hints !== 0) out.barHints = hints;
  if (BAR_MARKS.includes(p.barMark)) out.barMark = p.barMark;
  if (p.barHide === true) out.barHide = true;
  if (p.barWho === false) out.barWho = false;
  const barOrder = normaliseBarOrder(p.barOrder);
  if (barOrder) out.barOrder = barOrder;
  if (p.barClipboard === 'copies' || p.barClipboard === 'always') out.barClipboard = p.barClipboard;
  if (p.askDisconnect === true) out.askDisconnect = true;
  if (p.pinchSmaller === true) out.pinchSmaller = true;
  if (p.sharpShrink === true) out.sharpShrink = true;
  if (p.debugNewest === false) out.debugNewest = false;
  if (DECODER_HINTS.includes(p.decoder) && p.decoder !== DEFAULT_DECODER_HINT) out.decoder = p.decoder;
  if (p.debugWrap === false) out.debugWrap = false;
  if (p.debugClock === true) out.debugClock = true;
  if (p.monitorTipAll === false) out.monitorTipAll = false;
  if (p.fixIsoKeys === false) out.fixIsoKeys = false;
  const visual = normaliseVisual(p.soundVisual);
  if (visual !== VISUALS[0].key) out.soundVisual = visual;
  const presets = Object.fromEntries(Object.entries(normaliseSoundPresets(p.soundPresets)).filter(([v, k]) => VIS_PRESETS[v][0].key !== k));
  if (Object.keys(presets).length) out.soundPresets = presets;
  if (SESSION_VIEWS.settings.includes(p.topicSettings) && p.topicSettings !== SESSION_VIEWS.settings[0]) out.topicSettings = p.topicSettings;
  if (SESSION_VIEWS.session.includes(p.topicSession) && p.topicSession !== SESSION_VIEWS.session[0]) out.topicSession = p.topicSession;
  return JSON.stringify(out);
}

/// The window's `localStorage`, or null where reading it throws. HTML 12.2.3
/// has the getter itself throw a SecurityError where site data is blocked, so
/// a bare `localStorage` in the page throws at the reference, before any try
/// around `getItem` can help (BR-3). Every function here takes null as a
/// storage that holds nothing and keeps nothing.
export function pageStorage(win) {
  try {
    return win.localStorage || null;
  } catch (_) {
    return null;
  }
}

/// Read the preferences out of `storage` (the page passes `pageStorage`'s).
/// A storage that throws on read -- a private window, blocked site data --
/// gives the defaults, the same as a browser that has never been here.
export function loadPrefs(storage, mac) {
  let text = null;
  try {
    text = storage.getItem(PREFS_KEY);
  } catch (_) {
    return defaultPrefs(mac);
  }
  return parsePrefs(text, mac);
}

/// Write the preferences into `storage`, reporting whether they landed. A
/// browser that refuses the write is not an error worth interrupting a session
/// for: the setting holds for this page and is gone on the next load.
export function savePrefs(storage, prefs, mac) {
  try {
    storage.setItem(PREFS_KEY, serialisePrefs(prefs, mac));
    return true;
  } catch (_) {
    return false;
  }
}

/// The hint under the window's switch for `allScreensTab`, `Use all screens:
/// Full screen on both screens`, which is on for `TAB_FULLSCREEN`: this
/// platform's default, made from `defaultPrefs` so the two cannot disagree,
/// and why a Mac's differs, said on every platform, since a default that
/// differs by platform with no word of it reads as a bug to whoever meets the
/// other one (the maintainer, 2026-10-27). The group's ? says the rest. That
/// it is this browser's, for every connection, is the heading over it.
export function allScreensTabHint(mac) {
  const why = "where Cmd+Tab can't return to a full-screen window";
  return defaultPrefs(mac).allScreensTab === TAB_FULLSCREEN
    ? `On by default, but off on a Mac, ${why}`
    : `Off by default on a Mac, ${why}`;
}

// ── Display size ───────────────────────────────────────────────────────────
// The desktop size to ask the server for. It belongs to a connection rather
// than to this browser -- a 4K desktop is right for one host and wrong for
// the next -- so it is stored with the connection, not in the preferences.

/// Not a fixed size: take the browser window instead.
export const FIT_TO_WINDOW = 'Fit to browser window';

/// The window's shape with more of the desktop on it: twice the window a
/// side (`fitTimes`). A touch screen's one larger choice, where a desktop
/// is shown whole and scaled to fit, so a larger one is more on the screen
/// with everything smaller, and a pinch zooms in
/// (docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md, 7 and 8;
/// the maintainer's ask of 2026-12-08, and their choice of one larger
/// choice the day after), and the largest of a computer's three, shown whole
/// there too (docs/design/2026-12-14-more-space-on-a-computer.md). A build
/// from before it reads a connection stored with it as `DEFAULT_DISPLAY`,
/// as it reads any choice it does not offer.
export const FIT_MORE_SPACE = 'Fit to browser window, more space';

/// A computer's two smaller amounts of more space, a quarter more and half
/// again the window a side (`fitTimes`), offered beside `FIT_MORE_SPACE`
/// for the maintainer to try and keep what suits
/// (docs/design/2026-12-14-more-space-on-a-computer.md, the maintainer's
/// ask of 2026-12-14). A touch screen is not offered them
/// (`moreSpaceHidden`). A build from before them reads a connection stored
/// with either as `DEFAULT_DISPLAY`.
export const FIT_LITTLE_MORE_SPACE = 'Fit to browser window, a little more space';
export const FIT_SOME_MORE_SPACE = 'Fit to browser window, some more space';

/// A choice offered once under a name that went, by the choice that asks
/// for the same desktop now (`normaliseDisplay`). For the one day both were
/// offered, 2026-12-08 on testhost's deployment, more space was one and a
/// half times the window and `Fit to browser window, most space` twice;
/// twice is what stayed, as more space, so a connection stored with most
/// space keeps the desktop it asked for.
const DISPLAY_RENAMED = new Map([['Fit to browser window, most space', FIT_MORE_SPACE]]);

/// How many times the window, a side, the desktop `choice` asks for is: 1
/// for Fit, 1.25, 1.5 and 2 for its amounts of more space, and `null` for a
/// choice that is not the window's. What makes a choice follow the window
/// (`followsWindow`) is that this is a number, and what makes a computer
/// show its desktop whole in the window is that it is over 1.
export function fitTimes(choice) {
  if (choice === FIT_TO_WINDOW) return 1;
  if (choice === FIT_LITTLE_MORE_SPACE) return 1.25;
  if (choice === FIT_SOME_MORE_SPACE) return 1.5;
  if (choice === FIT_MORE_SPACE) return 2;
  return null;
}

/// Whether Desktop size leaves `choice` out: a computer's two smaller
/// amounts of more space on a touch screen (`touch`), which has its one,
/// `FIT_MORE_SPACE`, unless the amount is the choice made (`chosen`), so the
/// list never shows nothing chosen. A computer is offered all three
/// (docs/design/2026-12-14-more-space-on-a-computer.md), and every other
/// choice is not this rule's.
export function moreSpaceHidden(choice, touch, chosen) {
  const smaller = choice === FIT_LITTLE_MORE_SPACE || choice === FIT_SOME_MORE_SPACE;
  return smaller && touch === true && chosen !== true;
}

/// The row of Desktop size's list a choice is drawn as: Fit's for Fit and
/// each amount of more space, which have no rows of their own, the More
/// space row under the list saying which amount
/// (docs/design/2026-12-14-more-space-on-a-computer.md, 9); every other
/// choice its own.
export function sizeRow(choice) {
  return fitTimes(choice) === null ? choice : FIT_TO_WINDOW;
}

/// The More space row's choices in the order it shows them, each by the
/// short name it shows, Fit itself being None (the same design, 9).
export const MORE_SPACE_NAMES = new Map([
  [FIT_TO_WINDOW, 'None'], [FIT_LITTLE_MORE_SPACE, 'A little'], [FIT_SOME_MORE_SPACE, 'Some'], [FIT_MORE_SPACE, 'More'],
]);

/// What the More space row offers where `chosen` is the choice running or
/// made: all four on a computer, None and More on a touch screen (`touch`)
/// with a computer's amount only while it is `chosen` (`moreSpaceHidden`).
export function moreSpaceAmounts(touch, chosen) {
  return [...MORE_SPACE_NAMES.keys()].filter((choice) => !moreSpaceHidden(choice, touch, choice === chosen));
}

/// What the More space row says under its title for the amount `choice`:
/// what None's desktop is, the window's size on a computer and the
/// screen's shape on a touch screen (`touch`), and for an amount what
/// everything on the desktop shrinks to, the effect for the person
/// (docs/design/2026-12-14-more-space-on-a-computer.md, 2 and 9), on a
/// computer softer on this screen where `shown`, how many of this screen's
/// pixels show each of the desktop's at the density it would be asked at,
/// is not pixel for pixel (`moreSpaceSoft`; the same design, 6), and on a
/// touch screen that a pinch zooms in. '' for every other choice.
export function sizeLine(choice, touch, shown) {
  const onTouch = touch === true;
  if (choice === FIT_TO_WINDOW) return onTouch ? 'The desktop has the shape of this screen' : 'The desktop is the size of this window';
  const soft = !onTouch && moreSpaceSoft(shown) ? ' and softer on this screen' : '';
  if (choice === FIT_LITTLE_MORE_SPACE) return 'Everything at 80 % of its size' + soft;
  if (choice === FIT_SOME_MORE_SPACE) return 'Everything at two thirds of its size' + soft;
  if (choice === FIT_MORE_SPACE) return 'Everything at half its size' + (onTouch ? ', and a pinch zooms in' : soft);
  return '';
}

/// A desktop shrunk by more than a hundredth to fit, which a pixel short
/// over a window's width is not, is softer: a line or a letter's stroke of
/// one pixel drawn in less than one cannot stay sharp. So is one enlarged by
/// more than the twentieth the density steps take as sharp
/// (`DENSE_ENOUGH`), as with Use full resolution off on a high-resolution
/// screen. A `shown` that is not a number claims nothing.
const SHRUNK_SOFT = 0.99;
function moreSpaceSoft(shown) {
  if (typeof shown !== 'number' || !Number.isFinite(shown) || shown <= 0) return false;
  return shown < SHRUNK_SOFT || shown > 1 / DENSE_ENOUGH + 1e-9;
}

/// Split the browser window at its centre into two remote monitors, sent at
/// login (docs/design/2026-09-25-browser-multi-monitor.md, step 3). Not a
/// size either: what it asks for is a layout, `displayLayout`'s. A build
/// from before it reads a connection stored with it as `DEFAULT_DISPLAY`,
/// as it reads any choice it does not offer.
export const TWO_MONITORS = 'Two monitors in this window';

/// The tab fullscreen on its own screen and a companion window fullscreen on
/// the other, one remote monitor each (item 5 of
/// docs/design/2026-09-25-browser-multi-monitor.md, "Use all screens").
/// Not a size and not a layout this file builds: the layout is core's,
/// measured from the two windows once they settle, through the wasm's
/// `Desk`, so `displayLayout` and `displaySize` have no branch for it, and
/// `displayChoiceFor` never names it. Stored in a connection's `display`
/// like any other choice; a build from before it reads it as
/// `DEFAULT_DISPLAY`.
export const ALL_SCREENS = 'Use all screens';

/// The choice a connection that has never said otherwise is offered.
export const DEFAULT_DISPLAY = '1280 × 800';

/// The fixed sizes the Display control offers, smallest first: the only
/// choices a size can be named by (`displayChoiceFor`).
export const FIXED_CHOICES = ['1024 × 768', DEFAULT_DISPLAY, '1440 × 900', '1920 × 1080'];

/// What the Display control offers, in the order it offers it: the fixed
/// sizes, then those that are not a size: Fit and its amounts of more
/// space, smallest first, which are the window's, then `TWO_MONITORS` and
/// after it `ALL_SCREENS`.
export const DISPLAY_CHOICES = [...FIXED_CHOICES, FIT_TO_WINDOW, FIT_LITTLE_MORE_SPACE, FIT_SOME_MORE_SPACE,
  FIT_MORE_SPACE, TWO_MONITORS, ALL_SCREENS];

/// A stored choice, or `DEFAULT_DISPLAY` for anything this build does not
/// offer: a hand-edited value, or a size an older version of the list had.
/// A choice whose name went is the one that asks for its desktop now
/// (`DISPLAY_RENAMED`).
export function normaliseDisplay(value) {
  const choice = DISPLAY_RENAMED.get(value) ?? value;
  return DISPLAY_CHOICES.indexOf(choice) === -1 ? DEFAULT_DISPLAY : choice;
}

/// The size any other choice falls back to.
const DEFAULT_SIZE = { width: 1280, height: 800 };

// desktopWidth and desktopHeight are 16-bit (MS-RDPBCGR 2.2.1.3.2), and a
// desktop below this is not usable at all, so a window smaller than one gets
// the floor rather than a session it cannot work in.
const MIN = { width: 640, height: 480 };
const MAX = { width: 8192, height: 8192 };

/// The fixed choice that asks for `width` x `height`, or `null` when no
/// offered size is that one.
///
/// The session bar's control moves when a resize confirms a request, not
/// when a choice is made, so it has to turn a size the server gave back
/// into the choice to display. `null` is the honest answer for a fitted
/// desktop (whatever the window was), for two monitors' union, which a
/// two-monitor session never names by its size (`settleResize`), and for a
/// size a server clamped to on its own: moving the control to a choice the
/// user never made would be the page inventing an intent.
///
/// A fixed choice's own numbers are read at a ratio of 1, where every rule
/// of core's is the identity, so this needs no wasm (R4 of
/// docs/design/2026-10-02-page-geometry-onto-core.md).
export function displayChoiceFor(width, height) {
  if (!Number.isFinite(width) || !Number.isFinite(height)) return null;
  for (const choice of FIXED_CHOICES) {
    const size = policy(choiceSize(choice, null));
    if (size.width === width && size.height === height) return choice;
  }
  return null;
}

/// The desktop size for `choice`, `{ width, height, scale }` in device
/// pixels, given the `viewport` the page measured (`{width, height}` in CSS
/// px, usually the space the canvas gets), `ratio`, the display's
/// `devicePixelRatio` as the page read it, and `pixels`, the wasm's
/// `desktop_pixels` (a fake in the tests).
///
/// A fixed choice is the pair it names, and `FIT_TO_WINDOW` the viewport,
/// both in CSS px. `touch`, the screen is a touch screen, where a desktop
/// is shown whole and scaled to fit: there Fit keeps the window's shape
/// (`choiceSize`), and only `true` says so. A fixed choice names an *apparent* size, the way macOS's
/// "Looks like 1920 x 1080" does: on a display with two pixels per point it
/// is asked for at twice that, with a scale factor to match, so it reads the
/// same and is drawn sharp, and `ratio` of 1 gives the literal reading
/// back. Anything unreadable -- an older stored value, a viewport the page
/// could not measure -- is the default size rather than an error, because
/// this is on the path to a connection the user asked for.
///
/// That CSS size times the ratio is core's (`pixels`: `PixelRatio::from_f64`
/// of the ratio, then `device_size`, rounded to the nearest device pixel,
/// D1 and R2), and so is the scale. The page's policy goes on top of the
/// answer (R4): the 640 x 480 floor, the 8192 ceiling, and both sides
/// rounded down to even, since an odd width has no representation in
/// H.264's 4:2:0 chroma planes and a server that pads to even leaves the
/// picture on a different grid from the mouse.
///
/// `TWO_MONITORS` has no branch here: it is a layout (`displayLayout`), and
/// its desktop is the wasm's `layout_desktop` of it, so it falls back as any
/// choice that is not a size does.
export function displaySize(choice, viewport, ratio, pixels, touch) {
  const css = choiceSize(choice, viewport, touch === true);
  const device = pixels(css.width, css.height, ratio);
  return { ...policy(device), scale: device.scale };
}

// ── A touch screen's density ───────────────────────────────────────────────
// docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md. A touch
// screen shows its desktop whole, fitted into the window, and a pinch
// enlarges it. With Use full resolution on, the desktop is asked for with as
// many pixels to each pixel of what it looks like as the display has for it
// there, at rest and again where a zoom stops, so what a zoom shows is the
// remote desktop's own drawing and not a picture enlarged. The measure is
// core's (the wasm's desktop_density); which density is asked for it, here,
// is the page's policy, as the floor and the ceiling are.

/// The densities a touch screen's desktop is asked at, pixels to each pixel
/// of what it looks like, least first: the scales a Windows server has for a
/// display, 100 % to 500 % (MS-RDPEDISP 2.2.2.2.1's DesktopScaleFactor).
/// Measured 2026-12-08 on Windows 11 and on gnome-remote-desktop 51: each
/// takes every one of these mid-session and draws the same desktop with that
/// many pixels; a scale between two of them Windows takes as one of its own
/// (140 % as 150 %, 206 % as 200 %), which with the pixels asked for is
/// another desktop, more or less of everything, so none is asked for.
export const DENSITY_STEPS = [1, 1.25, 1.5, 1.75, 2, 2.25, 2.5, 3, 3.5, 4, 4.5, 5];

/// The most pixels a touch screen's desktop is asked for, a 4K screen's:
/// the whole desktop is drawn, sent and decoded at the density a zoom asks
/// for, though the zoom shows a part of it, so past this a zoom enlarges the
/// picture as it did. A start, the size this tree's own measurements of a
/// large desktop were made at; what a phone's decoder makes of it is the
/// phone's to say (the design, What is not measured).
export const DENSE_PIXELS_MOST = 3840 * 2160;

/// A picture enlarged by no more than a twentieth is taken as sharp: the
/// step asked for is the least that leaves the display no shorter of pixels
/// than that.
const DENSE_ENOUGH = 0.95;

/// A density running is given up for a lower one only once the desktop has
/// a quarter more pixels a side than are shown of it: each change has the
/// remote desktop draw itself again, about half a second, so a step that
/// saves little is not worth one.
const DENSE_SPARE = 1.25;

/// The densest of `DENSITY_STEPS` a desktop that looks `looks`, `{ width,
/// height }`, is asked at: the most whose pixels are within
/// `DENSE_PIXELS_MOST`, and never under the desktop as it is.
export function densestStep(looks) {
  let most = DENSITY_STEPS[0];
  for (const step of DENSITY_STEPS) {
    if (looks.width * step * looks.height * step <= DENSE_PIXELS_MOST) most = step;
  }
  return most;
}

/// The density to ask for a desktop that looks `looks`: `needed`, the
/// display's pixels to each of its own as it is now shown (the wasm's
/// `desktop_density`), and `running`, the density the desktop on screen was
/// asked at, or `null` for a desktop not there yet.
///
/// The least step that is enough for what is shown, held to the densest the
/// desktop may have. With one running, that step when it is more, since the
/// picture is short of pixels; when it is less, only once the desktop has
/// `DENSE_SPARE` times the pixels a side that are shown; otherwise the one
/// running. Where nothing is measured (a stage not laid out) the one
/// running, or the desktop as it is.
export function densityFor(needed, running, looks) {
  const now = Number.isFinite(running) && running > 0 ? running : null;
  if (!Number.isFinite(needed) || needed <= 0) return now ?? DENSITY_STEPS[0];
  const enough = DENSITY_STEPS.find((step) => step >= needed * DENSE_ENOUGH) ?? DENSITY_STEPS[DENSITY_STEPS.length - 1];
  const want = Math.min(enough, densestStep(looks));
  if (now === null || want > now) return want;
  return want < now && needed * DENSE_SPARE <= now ? want : now;
}

/// The desktop that looks `looks` at `ratio` pixels to each of its own, `{
/// width, height, scale }`: core's pixels and scale (`pixels`, the wasm's
/// `desktop_pixels`) under the page's policy, as `displaySize` makes a
/// choice's. `looks` is `displaySize`'s answer at a ratio of 1, so the floor
/// is on what the desktop looks like, and Fit on a phone's narrow window is
/// the desktop it always was, with more pixels.
export function denseSize(looks, ratio, pixels) {
  const device = pixels(looks.width, looks.height, ratio);
  return { ...policy(device), scale: device.scale };
}

/// The CSS size `choice` names: a fixed choice's pair, Fit's `viewport`,
/// that viewport as many times over as Fit with more space asks
/// (`fitTimes`), or the default size for anything unreadable.
///
/// Fit with more space keeps the window's shape, which is what it is for:
/// where its times of the window are under the smallest desktop on a side,
/// it is as many times the window as that side asks, both ways, so a
/// narrow phone's is still the phone's shape. So does Fit itself on a touch
/// screen (`shaped`), where a desktop is shown whole and scaled to fit: a
/// phone's window of 448 x 857 has 640 x 1224, which fills it, where the
/// floor's width with the window's height, 640 x 856, left black over and
/// under the picture (docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md,
/// 8). A computer's Fit is the window as it is, each side held to the floor
/// by `policy`, as it always was: a desktop larger than its window only
/// scrolls there. In whole CSS px, which is what core is asked about.
function choiceSize(choice, viewport, shaped = false) {
  const times = fitTimes(choice);
  if (times !== null) {
    const stage = measuredViewport(viewport);
    if (!stage) return DEFAULT_SIZE;
    if (times === 1 && !shaped) return stage;
    const by = Math.max(times, MIN.width / stage.width, MIN.height / stage.height);
    return { width: Math.round(stage.width * by), height: Math.round(stage.height * by) };
  }
  if (typeof choice !== 'string') return DEFAULT_SIZE;
  const parts = choice.split('×');
  if (parts.length !== 2) return DEFAULT_SIZE;
  const width = parseInt(parts[0].trim(), 10);
  const height = parseInt(parts[1].trim(), 10);
  if (!Number.isFinite(width) || !Number.isFinite(height)) return DEFAULT_SIZE;
  return { width, height };
}

/// `viewport` as whole CSS px, or `null` for one the page could not
/// measure. The page measures whole numbers (`innerWidth`), and
/// `desktop_pixels` takes a whole number a `u32` holds and refuses
/// anything else, which here would be an error where the default size will
/// do.
function measuredViewport(viewport) {
  const w = viewport && Number(viewport.width);
  const h = viewport && Number(viewport.height);
  const measured = (v) => Number.isInteger(v) && v > 0 && v <= 0xffffffff;
  return measured(w) && measured(h) ? { width: w, height: h } : null;
}

/// The page's policy on a desktop core gave it (R4): each side floored,
/// held to 640 x 480 .. 8192 x 8192, and rounded down to even.
function policy(size) {
  return { width: even(size.width, MIN.width, MAX.width), height: even(size.height, MIN.height, MAX.height) };
}

/// `value` clamped into [`lo`, `hi`] and rounded down to an even number.
function even(value, lo, hi) {
  const clamped = Math.min(hi, Math.max(lo, Math.floor(value)));
  return clamped - (clamped % 2);
}


// ── Several monitors ───────────────────────────────────────────────────────
// A session can be started with a layout: connect()'s `monitors`, an array
// of { left, top, width, height, primary, scale } in device pixels. Every
// size path the page has -- the Size control, Fit to browser window, the
// density switch, and the rescale after each resize -- asks MS-RDPEDISP for
// one monitor (core's request_desktop_size), which would fold a layout of
// several into one. The layout is set up before connecting
// (docs/design/2026-09-25-browser-multi-monitor.md, decision 2), and only Use
// all screens' window mode changes it mid-session, through the Desk and never
// through those paths (item 7, docs/design/2026-09-29-use-all-screens-follow.md),
// so with several monitors none of them asks for anything.

/// The monitors connect() is given for `choice`, or `null` for a choice of
/// one desktop, which is every choice but `TWO_MONITORS`; connect() reads
/// `null` as absent, so such a login is the one it always was. `viewport`,
/// `ratio` and `pixels` are `displaySize`'s.
///
/// `TWO_MONITORS` splits `viewport` at its centre, in device pixels (R5 of
/// docs/design/2026-10-02-page-geometry-onto-core.md): core is asked once,
/// for the whole stage (`pixels`), and each half is its width halved, under
/// Fit's policy (`even`, the 640 floor and the 8192 ceiling), at its height
/// under the same. Halving the stage in CSS px first would drop up to half a
/// CSS px before core rounds, which at 250% made a 1285 CSS px stage's
/// halves 1604 where they are 1606. The left one is the primary at (0, 0),
/// because a reader starts there and GNOME puts its top bar and the
/// greeter's dialog on the primary; the right one sits against it at
/// (width, 0). That placement is the page's rule for splitting one window,
/// not core's placement of measured displays. It is a layout the server
/// takes: each side in 200..=8192 and no two monitors overlapping, which
/// gnome-remote-desktop ends the connection over (grd-rdp-monitor-config.c),
/// the primary at (0, 0) (MS-RDPBCGR 2.2.1.3.6.1), and a union of at most
/// 16,384 x 8,192, inside 2.2.1.3.6's 32,766, which the wasm checks again
/// in `layout_desktop` and `connect()`.
///
/// Each monitor carries the scale core gives for the stage, the percent
/// connect()'s own `scale` takes, so "Use full resolution" is still one
/// switch, applied to both.
export function displayLayout(choice, viewport, ratio, pixels) {
  if (choice !== TWO_MONITORS) return null;
  // An unmeasured stage falls back as Fit does, each half to its default
  // size, so the stage is two of them side by side.
  const stage = measuredViewport(viewport) || { width: 2 * DEFAULT_SIZE.width, height: DEFAULT_SIZE.height };
  const whole = pixels(stage.width, stage.height, ratio);
  const width = even(whole.width / 2, MIN.width, MAX.width);
  const height = even(whole.height, MIN.height, MAX.height);
  const scale = whole.scale;
  return [
    { left: 0, top: 0, width, height, primary: true, scale },
    { left: width, top: 0, width, height, primary: false, scale },
  ];
}

/// Why the page may not ask for another desktop size in a session whose
/// layout is `layout`, or `''` when it may.
///
/// A session with no layout, or a layout of one monitor, is one desktop:
/// connect() sends a single monitor as the desktop it is, so a one-monitor
/// request has nothing to fold. The reason is what the Size control and the
/// density switch show, so a control that is off says why rather than
/// looking broken. It says what the control cannot do, and not that
/// nothing changes the layout: in Use all screens' window mode the tab's
/// monitor follows its window (item 7,
/// docs/design/2026-09-29-use-all-screens-follow.md), which changes no
/// count of monitors.
export function sizeLocked(layout) {
  const count = Array.isArray(layout) ? layout.length : 0;
  if (count <= 1) return '';
  return `This session has ${count} monitors, so its size can't change here. Reconnect to change it.`;
}

/// How the session window's Desktop size offers `value`, `TWO_MONITORS` or
/// `ALL_SCREENS`, in a session running the choice `running`: `{ hidden,
/// disabled }`.
///
/// Both are a layout sent at sign-in (decision 2 of the multi-monitor
/// design), so a session never switches to one, and the list shows each
/// only as the choice the session runs
/// (docs/design/2026-10-29-screens-choices.md): a session of one desktop
/// shows neither, and a session of several shows its own, with the whole
/// control off and saying why (`sizeLocked`).
export function layoutChoiceInSession(value, running) {
  const other = value !== running;
  return { hidden: other, disabled: other };
}

/// Whether the card's window leaves `TWO_MONITORS` out of Desktop size: on
/// a touch screen (`touch`), where a phone's window split in two would give
/// each remote monitor half of a small screen, unless it is the choice on
/// the card (`chosen`), so the list never shows nothing chosen
/// (docs/design/2026-10-26-island.md, On a phone). Elsewhere it splits this
/// window, so one screen runs it.
export function twoMonitorsHidden(touch, chosen) {
  return touch === true && chosen !== true;
}

/// Why `ALL_SCREENS` cannot run here, or `''` when nothing the page could
/// read without prompting says so. The reason is short, because it goes in
/// the option's own text (`Use all screens (not in this browser)`) as well
/// as after `Use all screens: ` in #status when Connect refuses.
///
/// `env` is what the page read:
/// - `getScreenDetails`: `window.getScreenDetails` exists. Firefox and Safari
///   have no Window Management API, and neither do phones and tablets.
/// - `topLevel`: `window.top === window`. A frame would need
///   `allow="window-management; fullscreen"`. Keyboard Lock in the tab needs
///   a top-level context too, but that is the fullscreen choice's reason
///   only (`allScreensTab`): the window mode locks Esc in the companion
///   alone, which `window.open` always makes a top-level window.
/// - `fullscreenEnabled`: `document.fullscreenEnabled`, false where the
///   policy disallows `fullscreen` (Fullscreen LS); and
///   `windowManagementAllowed`, `document.featurePolicy.allowsFeature(
///   'window-management')`, left undefined where there is no featurePolicy.
///   Checked before `isExtended`, which a disallowing policy also makes
///   false (Window Management 3.1.1): this is what tells a policy apart
///   from a single screen.
/// - `isExtended`: `screen.isExtended`.
/// - `permission`: the `window-management` permission's state, or undefined
///   where it could not be queried; only `denied` is a reason, since
///   Connect asks for it.
/// - `screens`: how many screens `ScreenDetails` holds, once granted. C takes
///   exactly two: choosing which of three is "the other" would take
///   geometry the page does not get from core.
/// - `ratios`: `[{ window, screen }]` for each window at Connect (`zoomed`).
///   The option is filled before the screens' ratios are known, so it
///   leaves them out and zoom is checked only at Connect.
///
/// The checks run in that order, and the first that fails is the answer.
export function allScreensUnavailable(env) {
  const e = env && typeof env === 'object' ? env : {};
  if (e.getScreenDetails !== true) return 'not in this browser';
  if (e.topLevel !== true) return 'not in an embedded page';
  if (e.fullscreenEnabled !== true || e.windowManagementAllowed === false) return 'not allowed on this page';
  if (e.isExtended !== true) return 'needs a second screen';
  if (e.permission === 'denied') return SITE_BLOCKED;
  if (Number.isInteger(e.screens) && e.screens < 2) return 'needs a second screen';
  if (Number.isInteger(e.screens) && e.screens > 2) return 'two screens at most';
  if (zoomed(e.ratios)) return ZOOM_ADVICE;
  return '';
}

/// `allScreensUnavailable`'s reasons that nothing the person does on this
/// page changes: the browser, a frame, the page's policy, one screen.
const ALL_SCREENS_OUT_OF_REACH = new Set([
  'not in this browser', 'not in an embedded page', 'not allowed on this page', 'needs a second screen',
]);

/// How the card's window offers `ALL_SCREENS`, given `unavailable`
/// (`allScreensUnavailable`'s answer) and whether it is the choice on the
/// card (`chosen`): `{ label, disabled, title, hidden }`
/// (docs/design/2026-10-29-screens-choices.md).
///
/// Off with the reason in its own text when it cannot run, since a greyed
/// entry with no reason reads as broken. Hidden where the reason is out of
/// the person's reach (`ALL_SCREENS_OUT_OF_REACH`); shown off where they
/// can act, blocked in this site's settings or more than two screens. A
/// connection saved with it keeps it even so, and it shows while chosen,
/// so the list never shows nothing chosen; Connect is what refuses (item
/// 5, "When it is offered").
export function allScreensChoice(unavailable, chosen) {
  if (!unavailable) return { label: ALL_SCREENS, disabled: false, title: '', hidden: false };
  // The zoom's instruction is a sentence of its own, too long for an option:
  // the option names it, the tooltip says how.
  const short = unavailable === ZOOM_ADVICE ? 'set the page zoom to 100%' : unavailable;
  return {
    label: `${ALL_SCREENS} (${short})`, disabled: true, title: unavailableTitle(unavailable),
    hidden: chosen !== true && ALL_SCREENS_OUT_OF_REACH.has(unavailable),
  };
}

function unavailableTitle(unavailable) {
  return "Use all screens isn't available here: " + withResetAdvice(unavailable);
}

/// Why Chrome's automatic clipboard mode cannot run here, or `''` when
/// nothing the page could read without prompting says so. Short, as
/// `allScreensUnavailable`'s reasons are: it goes in the option's own text,
/// `(not in this browser)`, with `withResetAdvice` for the title, and in
/// `clipboardConnect`'s status line at Connect.
///
/// `env` is what the page read:
/// - `clipboardChange`: `'onclipboardchange' in navigator.clipboard`,
///   Chrome's, 144 and later on desktop. The event is the Clipboard API's
///   (Clipboard API and events ED, 5.2.1), fired only at the document with
///   system focus and held for it until it gains focus (5.2.1.1, 5.2.1.2).
///   The gesture-free reads and writes the mode rests on are Chrome's
///   behaviour, not the spec's: a read needs activation and a Paste
///   element the browser or the system supplies (9.1.1), and a write
///   without activation asks for a permission (9.2.1).
/// - `permission`: the state `navigator.permissions.query({ name:
///   'clipboard-read' })` gave, or undefined where it threw, as it does in
///   Safari (measured) and Firefox.
/// - `topLevel`: `window.top === window`.
/// - `policyAllowed`: `document.featurePolicy.allowsFeature(
///   'clipboard-read')` and the same of `'clipboard-write'`, left undefined
///   where there is no featurePolicy. Checked before the grant, since such
///   a policy reads as denied too, and the reset that advice names would
///   not help (a decision: the design lists three reasons, and this is the
///   fourth `allScreensUnavailable` has for the same case).
///
/// The checks run in that order, and the first that fails is the answer.
export function clipboardAutoUnavailable(env) {
  const e = env && typeof env === 'object' ? env : {};
  if (e.clipboardChange !== true) return 'not in this browser';
  if (!['granted', 'prompt', 'denied'].includes(e.permission)) return 'not in this browser';
  if (e.topLevel !== true) return 'not in an embedded page';
  if (e.policyAllowed === false) return 'not allowed on this page';
  if (e.permission === 'denied') return SITE_BLOCKED;
  return '';
}

/// What automatic mode claims, and no more: gesture-free reads and writes
/// are Chrome's behaviour while the page has focus, not the Clipboard
/// API's (the design's "Chrome's automatic mode", "What it claims").
export const CLIPBOARD_AUTO_HINT = 'Copies cross without a key press while this tab has focus';

/// The same on a touch screen, with what the switch is there
/// (`clipboardAutoOption`).
export const CLIPBOARD_AUTO_HINT_TOUCH = `${CLIPBOARD_AUTO_HINT}. Without a keyboard, a copy made here is sent only with this on.`;

/// How the window offers Chrome's automatic mode, Sync automatically,
/// given `unavailable`, `clipboardAutoUnavailable`'s answer: `{ shown,
/// disabled, hint }`. Hidden in a browser without it (the maintainer,
/// 2026-10-27: Firefox and Safari had a switch that was always off), so
/// its title names no browser, Edge and the other Chromium browsers having
/// it too. Where it cannot run for another reason, one that can be put
/// right, it is off with the reason as its subtitle, a sentence, and for a
/// grant the site's settings block, how to lift the block (`RESET_ADVICE`);
/// where it can run, the hint says what it claims. A connection saved with
/// it keeps it even so; Connect is what runs the keys instead, and says
/// why (`clipboardConnect`).
///
/// On a touch screen (`touch` true) the hint also says what the switch is
/// there: without it a copy made here is sent in the paste event alone, a
/// keyboard's paste chord, which a phone has not, so it is the one way a
/// copy made on a phone reaches the remote desktop (the maintainer's phone,
/// 2026-12-07, its session on the keys and nothing saying what that meant;
/// `clipboardConnect`, input.mjs).
export function clipboardAutoOption(unavailable, touch) {
  if (!unavailable) return { shown: true, disabled: false, hint: touch === true ? CLIPBOARD_AUTO_HINT_TOUCH : CLIPBOARD_AUTO_HINT };
  if (unavailable === 'not in this browser') return { shown: false, disabled: true, hint: '' };
  const reason = sentenceCase(unavailable);
  const hint = unavailable === SITE_BLOCKED ? `${reason}. ${sentenceCase(RESET_ADVICE)}.` : reason;
  return { shown: true, disabled: true, hint };
}

/// The session bar's standing line in a Use all screens session (item 6,
/// docs/design/2026-09-28-use-all-screens-window.md, "The status line"), or
/// `''` for none: `hidden`, the text naming a hidden companion and the way
/// back to it, while there is one, else the scaled monitor's line while
/// `scaled`, the tab's view showing its part at another size than the
/// part's own with no change pending (item 7,
/// docs/design/2026-09-29-use-all-screens-follow.md, "The scaled line").
/// That line says what the server did, not why: the window's size was
/// asked for, and a reconnect is no longer the way to it. It comes from
/// state rather than being written once, because other writers clear the
/// status line (`connected` after every redirect, a settled resize, the
/// flow's `live`), and the page says it again after each of them.
export function standingLine(state) {
  const s = state && typeof state === 'object' ? state : {};
  if (typeof s.hidden === 'string' && s.hidden !== '') return s.hidden;
  if (s.scaled === true) return "the monitor in this window is scaled to fit it: the server did not give it the window's size";
  return '';
}

/// `where`, a window Cmd+Tab left hidden, and on macOS (`mac`) how to
/// bring it back: choosing it by its `title` from Chrome's window list on
/// the Dock icon was the one recovery measured (spike 2, both runs). Only
/// macOS has that Dock and those Spaces. Both hidden windows' lines say it
/// through here, so the way back is spelled once.
export function dockHint(where, title, mac) {
  return mac ? `${where}: to bring it back, right-click Chrome in the Dock and choose "${title}"` : where;
}

/// The bar's line for a hidden companion (`{ closed, hidden, title }`), in
/// both modes (item 6, "Hidden windows"), or ''. Not while the tab is hidden
/// too (`tabHidden`), since nobody reads the bar then. `other` names the
/// companion's screen.
export function hiddenCompanionLine(companion, tabHidden, other, mac) {
  if (!companion || companion.closed || !companion.hidden || tabHidden) return '';
  return dockHint(`the window on ${other} is hidden`, companion.title, mac);
}

/// What the standing line does to the status line: the text to write, ''
/// to clear it, or null to leave it. `line` is standingLine's answer, `now`
/// what the status line says, `shown` the standing line last written and
/// `clipboard` the clipboard's last line, which reports one outcome and
/// gives way. Another writer's line stays until that writer clears it, and
/// a line already on the bar is left, since each writing is an activity
/// line and, for a notice, the dot rung and the bar brought out (R1-44 of
/// docs/audit/2026-11-06-release-review/).
export function standingWrite({ line, now, shown, clipboard }) {
  if (line === now) return null;
  if (line && (now === '' || now === shown || now === clipboard)) return line;
  if (!line && shown && now === shown) return '';
  return null;
}

/// Whether the desktop follows the browser window: `FIT_TO_WINDOW` or an
/// amount of more space chosen (`fitTimes`), in a session whose size
/// the page may change. Following is a one-monitor request after every
/// drag, and the canvas the resize handler stretches to the window would
/// stay stretched with no request to answer it.
export function followsWindow(choice, layout) {
  return fitTimes(choice) !== null && sizeLocked(layout) === '';
}

/// What the Desktop size list says of a choice whose request is under
/// way, and of one whose wait ended with no resize: the whole sentence,
/// its tooltip and its words for a screen reader, and the short words
/// shown at the row's end.
export const SIZE_ASKING = 'Asking the remote desktop for this size';
export const SIZE_KEPT = 'The remote desktop kept its size';
export const SIZE_ASKING_SHORT = 'Asking';
export const SIZE_KEPT_SHORT = 'Kept its size';

/// The note the session's Desktop size list shows at the end of one of
/// its choices' rows, as `{ choice, text, short, kind }`, or `null` for none
/// (docs/design/2026-11-16-what-a-server-has-started.md, 2): under the
/// choice of the request waiting for its resize (`asked`), that it is being
/// asked for (`asking`); else under the choice of the request whose wait
/// ended with none (`kept`), that the remote desktop kept its size.
///
/// Why the list says it: MS-RDPEDISP has no acknowledgement, so a server
/// that drops a request says nothing, as xrdp does at its own sign-in
/// window (SC-13 of docs/audit/2026-11-16-server-compatibility.md), and the
/// control goes back to the size running at once, so a pick showed nothing
/// where it was made. Nothing here says why a size was kept, which the
/// page does not know. It stands at the row's end, never on a line under
/// its title, so that the list does not move as it comes and goes (the
/// maintainer's ask of 2026-12-14).
export function sizeNotes(asked, kept) {
  const choiceOf = (request) => (request && typeof request === 'object' && typeof request.choice === 'string'
    ? request.choice : null);
  const asking = choiceOf(asked);
  if (asking !== null) return { choice: asking, text: SIZE_ASKING, short: SIZE_ASKING_SHORT, kind: 'asking' };
  const keptChoice = choiceOf(kept);
  if (keptChoice !== null) return { choice: keptChoice, text: SIZE_KEPT, short: SIZE_KEPT_SHORT, kind: 'kept' };
  return null;
}

/// What a resize the server reported settles for the session bar, as
/// `{ choice, ratio, status }`, each `null` for "leave it as it is": the
/// choice the Size control names, the pixel ratio the canvas is shown at,
/// and the status line's text.
///
/// `asked` is the request waiting for an answer (`{ choice, width, height,
/// scale, ratio }`, the scale a percent and the ratio the
/// `devicePixelRatio` it was asked at) or `null`; `width` x `height` is the
/// desktop the server chose, `parts` onResize's monitors, `layout` the
/// layout the session last asked for, and `expected` the parts that layout
/// makes when it is served as asked, the wasm's `layout_desktop`'s.
///
/// One desktop is settled by its size, as it always was: the size asked
/// for confirms the request, at the ratio it was asked at, the float itself
/// and never its scale over 100, which for 4/3 is 1.33 (R3); another size
/// is named when a fixed choice names it (`displayChoiceFor`), and said out
/// loud only when something was asked for. There is no acknowledgement in
/// MS-RDPEDISP, so this is the only way a request is known to have landed.
///
/// Several monitors are settled by their parts, never by the union's size:
/// two 960-wide monitors make a 1920 x 1080 desktop that is not the
/// one-monitor choice of that name. Every resize is held to the layout last
/// asked for, the login's or, in Use all screens' window mode, the one its
/// tab's window last asked for (item 7), and neither the choice nor the
/// ratio moves.
export function settleResize(asked, width, height, parts, layout, expected) {
  if (sizeLocked(layout) === '') {
    if (asked && asked.width === width && asked.height === height) {
      return { choice: asked.choice, ratio: asked.ratio, status: '' };
    }
    return {
      choice: displayChoiceFor(width, height),
      ratio: null,
      status: asked ? `the server chose ${width} × ${height}` : null,
    };
  }
  const served = Array.isArray(parts) ? parts.filter((p) => p) : [];
  let status = '';
  if (served.length < layout.length) {
    status = `the server gave ${served.length} of ${layout.length} monitors, ${width} × ${height}`;
  } else if (!partsAsAsked(expected, parts, layout.length)) {
    status = `the server chose ${width} × ${height} for the ${layout.length} monitors`;
  }
  return { choice: null, ratio: null, status };
}

/// Whether each of a layout's `count` monitors has its part in `parts`
/// where `expected` puts it, at the same place and size. The parts are
/// measured from the union's top-left corner, as `expected` is (the wasm's
/// `layout_desktop`, core's `served_parts`), so this compares and measures
/// nothing.
function partsAsAsked(expected, parts, count) {
  if (!Array.isArray(expected) || expected.length !== count) return false;
  return expected.every((e, i) => {
    const p = parts[i];
    return Boolean(e) && Boolean(p) && p.x === e.x && p.y === e.y
      && p.width === e.width && p.height === e.height;
  });
}


// ── Saved connections ──────────────────────────────────────────────────────
// A connection is the server the card's Connect to names (its host, port,
// user and domain), its name, colour and when it was last used, plus the
// settings that describe the server rather than the browser: Desktop size,
// Play remote audio, Use full resolution, the clipboard's switch,
// direction, automatic mode and control-character mode, how keys are sent,
// Reconnect automatically and the three file settings, since whether to
// trust a server with the clipboard is a property of the server. The
// sound's volume and Start muted are here too, though they describe the
// listening rather than the server: docs/design/2026-11-01-sound-settings.md
// (Option A) remembers them per connection, so a connection whose sound you
// never want starts muted.
// Swap Alt and Meta is not here: it describes the keyboard in front of you
// and belongs to this browser's prefs above.
//
// A password is never one of these fields, and neither is anything the
// clipboard carries. The card clears Password when an entry is chosen, and
// serialiseConnection builds its object from the known keys alone, each
// read from a closed set but for the card's own text fields, so nothing a
// caller passes can put either into storage.

/// The second key the page writes, beside `PREFS_KEY`.
export const CONNECTIONS_KEY = 'remo.connections';

/// Bumped when the shape below changes; an unknown version is replaced with
/// an empty list rather than read as if it were this one.
export const CONNECTIONS_VERSION = 1;

/// The port an entry that names no usable one is offered. 3389 is RDP's
/// registered port (MS-RDPBCGR 2.1).
export const DEFAULT_PORT = 3389;

/// A browser that has never saved a connection.
export function defaultConnections() {
  return { v: CONNECTIONS_VERSION, items: [] };
}

/// The clipboard's directions, as `clipboardDirection` stores them.
export const CLIPBOARD_DIRECTIONS = [CLIPBOARD_BOTH, CLIPBOARD_TO_REMOTE, CLIPBOARD_TO_LOCAL];

/// Each direction in words: Statistics' row, and with a capital the
/// Direction select's options.
const DIRECTION_NAMES = new Map([
  [CLIPBOARD_BOTH, 'both ways'],
  [CLIPBOARD_TO_REMOTE, 'only to the remote desktop'],
  [CLIPBOARD_TO_LOCAL, 'only from the remote desktop'],
  // Never stored, never offered: the session's own pause, which Statistics
  // still names (docs/design/2026-10-22-clipboard-paused.md).
  [CLIPBOARD_PAUSED, 'paused'],
]);

/// The Direction select's options, in `CLIPBOARD_DIRECTIONS`' order, both
/// ways first: one list for the card's window and the session window
/// (`clipboardDirectionControl`).
export const CLIPBOARD_DIRECTION_OPTIONS = CLIPBOARD_DIRECTIONS.map((value) => {
  const name = DIRECTION_NAMES.get(value);
  return { value, label: name.charAt(0).toUpperCase() + name.slice(1) };
});

/// The session window's Direction, for the session's
/// clipboard `state`, `{ asked, channel }`: whether its login asked for
/// the channel, and whether the login got it, as the wasm reported
/// (`clipboardChannelReport`), `undefined` until it has. Answers `{
/// disabled, title, options }`. On only for a session that has the
/// channel. Without it the select is off, since a direction needs a
/// channel, and each option says why in its own text as well as the
/// title, since a select's choices were once a native menu on macOS,
/// which shows no title, and a greyed entry with no reason reads as broken. A session that did not ask
/// `(reconnect to share)`, since the channel is named at login, with the
/// marker's title; one that asked and got none, `(no channel from the
/// server)`, with `CLIPBOARD_REFUSED_TITLE`, since a reconnect is not what
/// it needs and asking is not having; and one that asked and whose login
/// has not reported, a redirect's, `(waiting for sign-in)`, with
/// `CLIPBOARD_PENDING_TITLE`, since the last login's channel is not this
/// one's.
export function clipboardDirectionControl(state) {
  const s = state && typeof state === 'object' ? state : {};
  if (s.channel === true) return { disabled: false, title: '', options: CLIPBOARD_DIRECTION_OPTIONS };
  let why = ' (reconnect to share)';
  let title = CLIPBOARD_MARKER_TITLE;
  if (s.asked === true && s.channel === false) {
    why = ' (not offered by the server)';
    title = CLIPBOARD_REFUSED_TITLE;
  } else if (s.asked === true && s.channel === undefined) {
    why = ' (waiting for sign-in)';
    title = CLIPBOARD_PENDING_TITLE;
  }
  return {
    disabled: true,
    title,
    options: CLIPBOARD_DIRECTION_OPTIONS.map((o) => ({ value: o.value, label: o.label + why })),
  };
}

/// The hint under the Share clipboard switch, on the card and in the
/// dialog, for the Direction beside it, `direction`. Offering is sending
/// (grd fetches an offered text at once), so it says so; on a Mac (`mac`
/// true) it adds which paste is which, since Cmd+V shares this computer's
/// clipboard and Ctrl+V, AppKit's pageDown: and no paste, reaches the
/// remote as it is. Off a Mac Ctrl+V is both the local paste and the
/// remote chord, with nothing to tell apart. With text
/// coming to this computer only nothing is offered, and the paste chord is
/// sent as it always was, so it pastes the remote's clipboard; the copy
/// chords are what bring text here (`copyChord`), Ctrl+Shift+C as well
/// off a Mac, left out as a terminal's. Images and files cross under the
/// same switch and direction as text (D1 and D8 of
/// docs/design/2026-10-17-clipboard-images.md,
/// docs/design/2026-10-22-files-through-the-clipboard.md), so the hint
/// names all three.
export function clipboardSwitchHint(mac, direction) {
  const mod = mac === true ? 'Cmd' : 'Ctrl';
  if (direction === CLIPBOARD_TO_LOCAL) {
    return `${mod}+C and ${mod}+X on the remote desktop copy to this computer. ${mod}+V pastes the remote desktop's own clipboard.`;
  }
  const share = 'Copy and paste text, images and files with the remote desktop';
  return mac === true ? share + '. Cmd+V pastes from this computer, Ctrl+V from the remote desktop.' : share;
}

/// The clipboard's ? bubble, under the window's Sharing heading
/// (docs/design/2026-10-26-island.md, A ?), a paragraph an entry: what the
/// switch's subtitle has no room for. A remote copy comes here only after
/// a key or button press (core's copy intent) and is written here under
/// that press's activation (`remoteWrites`), outside Chrome's automatic
/// mode, which it names only where Sync automatically shows (`auto`
/// true, `clipboardAutoOption`'s `shown`); this computer's goes in the
/// paste event (`pasteChord`). It names no key to paste with: how a person
/// pastes on the remote desktop is theirs (the maintainer, 2026-11-04).
/// Remote files are brought by the clipboard popover, and dragged out
/// only in Chromium. On a touch screen (`touch` true) a paste on the remote
/// desktop makes no paste event here without a keyboard, so the words say
/// what does send a copy made here: Sync automatically where it shows,
/// nothing where the browser has none (the maintainer's phone, 2026-12-07).
export function clipboardHelp(auto, touch) {
  let here = 'A copy on this computer goes over when you paste it on the remote desktop.'
    + (auto === true ? ' With Sync automatically on, the browser lets copies cross without a key press while this tab has focus.' : '');
  if (touch === true) {
    here = auto === true
      ? 'Without a keyboard, a copy made here goes over only with Sync automatically on, which lets copies cross without a key press while this tab has focus.'
      : 'Without a keyboard, this browser cannot send a copy made here.';
  }
  return [
    "A copy on the remote desktop comes here when you make it with a key or a click, since a browser lets a page write this computer's clipboard only then. "
      + here,
    "Files copied on the remote desktop can't be pasted here, since a browser can't put files on this computer's clipboard. "
      + 'The clipboard button on the session bar brings them here to save. In Chrome you can also drag them into a folder. '
      + 'To send files there, drop them on the remote desktop.',
    'Largest text is the most text one copy may hold, either way. A larger text is not copied, and the session bar says so. '
      + 'A large text takes a moment to cross, and the paste waits for it. '
      + 'Pasting more than 8 MiB at once can interrupt the sound from the remote desktop for a moment.',
  ];
}

/// Appearance's Clipboard button's ? bubble, a paragraph an entry, in both
/// windows (docs/design/2026-10-29-clipboard-button.md): what the button's
/// box shows, and what each of Show the clipboard button's three choices
/// does (clipboardButtonShown). The row drags into a folder only where
/// `drags`, input.mjs's dragsFilesOut (Chromium), says so, and the words say
/// it nowhere else (R2-23 of docs/audit/2026-11-06-release-review/).
export function clipShowHelp(drags) {
  const files = drags === true ? 'Save and a row you can drag into a folder' : 'Save to your Downloads folder';
  return [
    "The clipboard button on the session bar opens a box with what is on the remote desktop's clipboard: what kind of copy it is and how big, "
      + `and for files, ${files}. A dot on the button means something new is there.`,
    'For files shows it only when there is something to do: files copied on the remote desktop waiting to be saved, '
      + 'your files on their way there, or control characters being kept.',
    'For new copies also shows it when anything is copied on the remote desktop, until you have opened its box and closed it again. '
      + 'Always keeps it on the bar, with the dot on each new copy.',
  ];
}

/// Keyboard's Modifier keys' ? bubble, a paragraph an entry, in the card's
/// window and the session window alike (the maintainer's ask of 2026-10-29,
/// docs/design/2026-10-26-island.md, A ?): what Swap Alt and Meta sends for
/// each key (SWAP_ALT_META in input.mjs), the keyboard it is for, and Keys,
/// whose Windows key and Alt+Tab are the remote desktop's whatever it says.
export function swapKeysHelp() {
  return [
    'Meta is the Cmd key on a Mac keyboard and the Windows key on a PC keyboard. '
      + 'With Swap Alt and Meta on, the remote desktop gets Alt when you press Meta, and the Windows key when you press Alt.',
    'On a Mac keyboard Cmd sits next to the space bar, where a PC keyboard has Alt. '
      + "Swapped, that key works as Alt and Option works as the Windows key, so the remote desktop's Alt shortcuts are where a PC keyboard has them. "
      + 'With a PC keyboard, leave it off.',
    'This computer keeps some shortcuts for itself, such as the one that switches windows. '
      + 'Keys on the session bar sends Alt+Tab and the Windows key to the remote desktop instead.',
  ];
}

/// Devices' ? bubble, on its Camera heading, before connecting and in a
/// session (docs/design/2026-12-03-camera-microphone-and-usb.md, 11): that
/// the two switches are the connection's and a new connection starts with
/// neither, what sharing gives the remote desktop and when the devices are
/// on, when the browser asks, and what USB can and cannot carry, a
/// paragraph each.
export function devicesHelp() {
  return [
    'Share camera and Share microphone are remembered for this connection. '
      + 'Each session starts with what you left on, and a connection you have not used before starts with neither.',
    "Sharing lets applications on the remote desktop use this computer's camera and microphone. "
      + 'They are turned on only while an application there uses them, and for a moment as you turn a switch on. '
      + 'The session bar shows a mark while anything is shared, with a light while it is in use.',
    'The browser asks before a camera or a microphone is first used. '
      + 'Where it asks every time, it asks as you connect.',
    'USB devices are shared for one session at a time, from here once you are connected. '
      + 'A browser cannot share a smart card reader.',
  ];
}

/// Devices' ? bubble on its Printer heading (docs/design/2026-12-27-printing-to-this-computer.md,
/// 4 and 5): what the switch gives, which remote desktops take a printer,
/// how the paper is chosen, and that nothing opens or saves by itself, a
/// paragraph each. The systems named are those measured in the lab.
export function printerHelp() {
  return [
    'Turn this on and the remote desktop has a printer named remo. '
      + 'What you print on it comes to this browser as a PDF, which you can open, save or print here.',
    'It works with Windows 10 and 11, and Windows Server 2016 and later. '
      + 'xrdp and GNOME Remote Desktop take no printer.',
    'The remote desktop sets the paper size, often US Letter. '
      + 'If you use A4, choose A4 in the print dialog.',
    'Nothing opens or is saved until you press a button. '
      + 'A print waits in this browser until you save it, dismiss it, or until the session ends.',
  ];
}

/// Devices' ? bubble on its Folder heading
/// (docs/design/2026-12-28-a-folder-of-this-computers.md): what sharing one
/// gives, who can read it and for how long, and where it is there, a
/// paragraph each. The systems named are those measured in the lab.
export function folderHelp() {
  return [
    'Choose a folder on this computer and you can open its files on the remote desktop without copying them there first. '
      + 'Nothing in it can be changed from there.',
    'While it is shared, every program on the remote desktop can read all of it, the folders inside it too. '
      + 'It is shared until you stop it or the session ends, and it is not remembered.',
    'Windows shows it under This PC. With xrdp it is in thinclient_drives in your home folder. '
      + 'GNOME Remote Desktop takes no folder.',
  ];
}

/// The ? on What opens (docs/design/2026-12-28-one-program-in-the-tab.md, 5):
/// what one program is, what it takes, and what closing it does.
export function opensHelp() {
  return [
    'One program fills this tab in place of the remote desktop, its menus and dialogs over it. Microsoft calls this RemoteApp.',
    'It takes a Windows computer whose administrator has allowed the program and given it a name, and that name goes here. '
      + 'Start it with is what would follow the program on a command line, such as a file to open. It is kept in this browser, so leave passwords out.',
    'When you close the program, the remote desktop disconnects you by itself. If you disconnect while it is open, it goes on running and is there when you come back.',
  ];
}

/// The session window's Sound ? bubble (docs/design/2026-11-10-sound-and-pointer-numbers.md,
/// 11): what the picture shows, how to choose its kind and look, when it
/// rests, and where sound is turned on, a paragraph each.
export function soundHelp() {
  return [
    'The visualizer is the sound the remote desktop sends, drawn as it plays. '
      + 'Low pitches are on the left and high ones on the right. '
      + 'It shows the sound before the volume here, so turning the volume down does not shrink it.',
    'Choose how it is drawn with the tabs over it, and its look from the thumbnails under it. '
      + 'Both are kept in this browser for every connection.',
    'The visualizer rests while the sound is muted here, while nothing is playing on the remote desktop, and before the remote desktop has set up sound. '
      + "Its volume and Mute are the speaker's on the session bar.",
    'A session has sound only when Play remote audio was on when it signed in. '
      + 'Turn it on in Settings under Sound before you connect.',
  ];
}

/// The bold line of Sound's ? bubble: what the visualizer is for, and only
/// that (the maintainer's asks; docs/design/2026-11-10-sound-page-volume-
/// password-notices.md, 1).
export function soundHelpNote() {
  return 'The visualizer has one job: to show that sound is flowing from the remote desktop to your browser. '
    + "It does nothing else. It's pretty neat, though, isn't it?";
}

/// The ? bubble's last line, thanks to the work the visualizer's look is
/// inspired by: drawn again, no code taken, so "inspired by", never "the
/// source" (the same design, 1). The link's words and address apart, for
/// the page to make the link.
export function soundHelpThanks() {
  // noreferrer, which implies noopener (HTML 4.6.6.13): the page's address
  // goes to no one.
  return { before: "Its look is inspired by Tsoding's ", link: { text: 'musializer', href: 'https://github.com/tsoding/musializer', rel: 'noreferrer' },
    after: '. Do check out the original.' };
}

/// What the box says where the picture was, with None chosen.
export const VISUAL_OFF_LINE = Object.freeze({ title: 'The visualizer is turned off', subtitle: 'Choose Glow, Bars or Mountains above to turn it back on' });

/// Keyboard's Mac keyboard ? bubble, in the card's window and the session
/// window alike (docs/design/2026-11-05-mac-iso-keys.md, The switch): what
/// macOS swaps, what Correct the § and < keys sends, how the page knows, and
/// when to turn it off.
export function isoKeysHelp() {
  return [
    'On a Mac keyboard with a key left of Z, macOS reports that key and the one left of 1 the other way round, '
      + 'so without this the remote desktop types § when you press < and < when you press §.',
    'With it on, the remote desktop gets the keys you press, and its own keyboard layout decides what they type, as for every other key. '
      + 'Whether your keyboard is affected is read from what the two keys type on this computer.',
    'If § and < come out the wrong way round with it on, turn it off. '
      + 'That can happen on a Mac keyboard with no key left of Z under a layout that puts < left of 1.',
  ];
}

// ── How keys are sent (docs/design/2026-11-04-typing-modes.md) ─────────────
/// Automatic's value, as an entry stores it. Not `auto`: that was the
/// default until 2026-12-07, and every entry carried it whether or not
/// anyone had chosen it, so it is read as the default is now, as any value
/// this build does not offer is; Automatic chosen since is told from it by
/// a spelling of its own, which an older build reads as its Automatic.
export const TYPING_AUTOMATIC = 'by-network';

/// How a connection sends keys unless its entry says another way: whole
/// key presses (the maintainer's word of 2026-12-07, the design's revision
/// of that day). Sent as typed, a key whose press crossed and whose release
/// went into a connection that had just dropped stayed down on the remote
/// desktop, which repeated it until the page was back: 50 to 80 spaces in
/// the maintainer's terminal over a VPN's drop, and 25 in the 1.2 s of a
/// reconnect on the lab's GNOME guest, where a whole key press typed one.
export const TYPING_DEFAULT = 'whole';

/// The four ways a connection sends keys, as its entry stores `typing`, in
/// the order Keyboard's Typing lists them, the default first, each with its
/// row's line.
export const TYPING_MODES = [
  { value: 'whole', label: 'Whole key presses', sub: 'Each key goes pressed and released at once, so a pause or a lost connection cannot repeat it' },
  { value: 'as-typed', label: 'As you type', sub: 'Each press and release goes the moment it happens, so a key you hold is held on the remote desktop too' },
  { value: TYPING_AUTOMATIC, label: 'Automatic', sub: 'As you type, and whole key presses while the network is unsteady' },
  { value: 'steady', label: 'When released', sub: 'Each key goes when you let go of it, a tenth of a second later' },
];
const TYPING_VALUES = TYPING_MODES.map((m) => m.value);

/// The round trip the remote desktop reports from which Automatic sends
/// whole key presses: GNOME repeats a key after 500 ms and a key is held
/// about 100 ms, so a release held back 400 ms repeats a letter.
export const TYPING_STALL_MS = 300;

/// How long the remote desktop must report steady round trips, and how
/// many fresh reports that must be at the least, before Automatic sends
/// keys as you type again: a shaky line comes and goes, and whole key
/// presses held a while longer cost nothing, where a switch back too soon
/// lets the next stall repeat a letter before it is seen.
export const TYPING_CALM_MS = 120_000;
export const TYPING_CALM_REPORTS = 60;

/// Automatic's rule over the round trips the remote desktop reports:
/// `state` (null at a Connect) and a reading `{ at, roundTrip, reports }`
/// (`round_trip_ms()`, `round_trip_reports()`) to `{ state, change }`, the
/// change 'stalled' or 'steady' when keys are to go another way. Only a
/// fresh report counts, the count moving on: grd measures nothing while the
/// desktop is still, and the last report then stands. The calm is timed
/// from the first fresh calm report after the stall, so a still desktop's
/// silence is no calm. A count that went down is a reconnect's new login,
/// counted from there, the stall kept.
export function autoTyping(state, reading) {
  const s = state && typeof state === 'object' ? state : { stalled: false, reports: 0, calmFrom: null, calm: 0 };
  const n = reading && reading.reports;
  if (!Number.isInteger(n) || n < 0) return { state: s, change: null };
  if (n < s.reports) return { state: { ...s, reports: n }, change: null };
  const fresh = n - s.reports;
  if (fresh === 0) return { state: s, change: null };
  if (typingStalls(reading.roundTrip)) {
    return { state: { stalled: true, reports: n, calmFrom: null, calm: 0 }, change: s.stalled ? null : 'stalled' };
  }
  if (!s.stalled) return { state: { ...s, reports: n }, change: null };
  const calmFrom = s.calmFrom === null ? reading.at : s.calmFrom;
  const calm = s.calm + fresh;
  if (reading.at - calmFrom >= TYPING_CALM_MS && calm >= TYPING_CALM_REPORTS) {
    return { state: { stalled: false, reports: n, calmFrom: null, calm: 0 }, change: 'steady' };
  }
  return { state: { ...s, reports: n, calmFrom, calm }, change: null };
}

/// Whether a round trip the remote desktop reported (`round_trip_ms()`) is
/// a stall Automatic answers.
export function typingStalls(roundTripMs) {
  return typeof roundTripMs === 'number' && roundTripMs >= TYPING_STALL_MS;
}

/// How keys go now for a connection whose `typing` is `chosen`: As you type
/// and When released as themselves; Automatic as you type until the session
/// has seen a stall, then whole key presses; and whole key presses for
/// Whole key presses and for anything else, the default. What keyTapGate
/// reads at each key.
export function typingMode(chosen, stalled) {
  if (chosen === 'as-typed' || chosen === 'steady') return chosen;
  if (chosen === TYPING_AUTOMATIC) return stalled === true ? 'whole' : 'as-typed';
  return TYPING_DEFAULT;
}

/// Statistics' words for how keys go now.
export function typingWords(chosen, stalled) {
  if (chosen === TYPING_AUTOMATIC) {
    return stalled === true ? 'Automatic, whole key presses while the network is unsteady' : 'Automatic, as you type';
  }
  const label = (value) => TYPING_MODES.find((m) => m.value === value).label;
  return label(TYPING_VALUES.includes(chosen) ? chosen : TYPING_DEFAULT);
}

/// Keyboard's Typing ? bubble, a paragraph an entry, in both windows: why a
/// letter repeats by itself (GNOME's 500 ms delay, a release held back by a
/// slow network or lost with a connection that dropped), then what each
/// mode does and costs, the default first as the list has them
/// (TYPING_STALL_MS, keyTapGate's whole presses as one Input PDU,
/// KEY_TAP_HOLD_MS for a key held back), and that Keys and the phone
/// keyboard send each character whole in any of them (sendTyped).
export function typingHelp() {
  return [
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
  ];
}

/// A stored direction, or both ways for anything else, so that turning the
/// switch off and on keeps a direction the user chose. A value a later
/// build adds reads as both ways here, which the switch still governs.
export function normaliseClipboardDirection(value) {
  return CLIPBOARD_DIRECTIONS.includes(value) ? value : CLIPBOARD_BOTH;
}

/// The control-character modes, as `clipboardControls` stores them, in the
/// order the selects offer them.
export const CLIPBOARD_CONTROLS = [CONTROLS_STRIP, CONTROLS_STRIP_BIDI, CONTROLS_KEEP];

/// A stored mode matched exactly, no trimming and no case folding, or
/// `strip` for anything else (decision 9): only the exact spelling `keep`
/// hands control characters on, as only an explicit `true` turns automatic
/// mode on. A value a later build adds reads as `strip`, at worst less
/// strict than that build meant and never laxer than the default.
function normaliseClipboardControls(value) {
  return CLIPBOARD_CONTROLS.includes(value) ? value : CONTROLS_STRIP;
}

/// Whether the Control characters select is shown for `form` (`{
/// clipboard, clipboardDirection }`): only while the switch is on and the
/// direction lets text come here, since the mode acts on remote text
/// alone. Otherwise it is hidden, not disabled (no space, no tab stop),
/// and keeps its value, so the mode chosen comes back with the switch or
/// the direction. The card's window passes its switch and direction as
/// they change; the session window passes whether the session has the
/// channel and its direction as it now is. Both are read as a stored entry
/// reads them.
export function clipboardControlsShown(form) {
  const f = form && typeof form === 'object' ? form : {};
  return f.clipboard === true && clipboardToLocal(normaliseClipboardDirection(f.clipboardDirection));
}

/// The options of the Control characters select, which is hidden: the
/// mode's one home behind the two switches (controlsSwitches in the page).
/// In `CLIPBOARD_CONTROLS`' order, the default first, each saying what it
/// does in its own text for whatever reads them.
export const CLIPBOARD_CONTROLS_OPTIONS = [
  { value: CONTROLS_STRIP, label: 'Remove control characters' },
  { value: CONTROLS_STRIP_BIDI, label: 'Remove control characters and reordering characters' },
  { value: CONTROLS_KEEP, label: 'Keep everything (unsafe in a terminal)' },
];

/// The two switches Control characters is drawn as
/// (docs/design/2026-10-21-no-native-dropdowns.md): Remove control
/// characters, off for `keep`, and Also remove reordering characters, for
/// `strip-bidi`. `value` is read as the stored field reads it, so anything
/// unreadable shows as `strip`, never `keep`.
export function switchesFromControls(value) {
  const mode = normaliseClipboardControls(value);
  return { remove: mode !== CONTROLS_KEEP, bidi: mode === CONTROLS_STRIP_BIDI };
}

/// The mode two switches stand for. Only a switch that is `true` is on, so
/// no stand-in for true can turn `keep` off by accident; off is `keep`
/// whatever the second switch says, since it is hidden then.
export function controlsFromSwitches(switches) {
  const s = switches && typeof switches === 'object' ? switches : {};
  if (s.remove !== true) return CONTROLS_KEEP;
  return s.bidi === true ? CONTROLS_STRIP_BIDI : CONTROLS_STRIP;
}

/// Remove control characters' subtitle for the mode `value`: what it does,
/// or while it is off what `keep` costs (decision 9, and "What `keep`
/// costs" in the clipboard design's Security section), which the page
/// draws in the warning colour.
export function controlsRemoveHint(value) {
  return normaliseClipboardControls(value) === CONTROLS_KEEP
    ? 'Unsafe: an escape sequence in copied text, pasted into a terminal, can run commands'
    : "Text copied from the remote desktop can't carry escape sequences that run commands in a terminal";
}

/// Also remove reordering characters' subtitle: what it removes, and its
/// cost. Named for what it removes, UAX #9's embeddings, overrides and
/// isolates, since "direction" under the clipboard's Direction read as
/// the clipboard's own (the maintainer, 2026-10-27).
export const CONTROLS_BIDI_HINT =
  "Text can't show in a different order than it was written. Some right-to-left text may change.";

/// `raw` as one stored entry: the known fields, each repaired to a usable
/// value, and nothing else. An `id` of 0 means "not stored yet";
/// `parseConnections` and `upsertConnection` are what hand out real ones.
export function normaliseConnection(raw) {
  const r = raw && typeof raw === 'object' ? raw : {};
  const host = text(r.host);
  return {
    id: Number.isInteger(r.id) && r.id > 0 ? r.id : 0,
    // A list of connections is read by name, so an entry always has one:
    // the host it calls is a better answer than a blank row.
    name: text(r.name) || host || 'untitled',
    host,
    port: normalisePort(r.port),
    user: text(r.user),
    domain: text(r.domain),
    display: normaliseDisplay(r.display),
    audio: r.audio === true,
    // Whether to ask for the desktop in the display's own pixels. Only an
    // explicit `false` turns it off: absent means an entry saved before the
    // field existed, and anything else is a hand-edited value, and in both
    // cases the default is the harmless one -- on an ordinary display it
    // asks for nothing at all, and on a high-DPI one it is the whole point.
    density: r.density !== false,
    // The clipboard is off unless an entry says true: absent is an entry
    // saved before the field, and off is the safe reading of it and of
    // anything else, as for clipboardAuto.
    clipboard: r.clipboard === true,
    clipboardDirection: normaliseClipboardDirection(r.clipboardDirection),
    clipboardAuto: r.clipboardAuto === true,
    // Kept whatever the switch and the direction say, so it comes back
    // with them.
    clipboardControls: normaliseClipboardControls(r.clipboardControls),
    // The largest text that crosses either way, in MiB: 2 unless the
    // entry names one of the sizes offered.
    clipboardLimit: normaliseClipboardLimit(r.clipboardLimit),
    // Whether a lost connection is reconnected by itself
    // (docs/design/2026-10-19-reconnect.md), and how files copied on the
    // remote desktop come here (docs/design/2026-10-24-file-transfer-settings.md,
    // 6): this browser's until 2026-10-26, each connection's since. On
    // unless switched off, and a zip unless tar.
    reconnect: r.reconnect !== false,
    filesClearAfter: r.filesClearAfter !== false,
    filesBundle: r.filesBundle !== false,
    filesArchive: normaliseFileArchive(r.filesArchive),
    // How keys are sent (docs/design/2026-11-04-typing-modes.md): whole
    // key presses unless the entry names another mode, an older build's
    // `auto`, its default, among what does not (TYPING_AUTOMATIC), and its
    // Steady typing switch, on, as When released.
    typing: TYPING_VALUES.includes(r.typing) ? r.typing : (r.steadyTyping === true ? 'steady' : TYPING_DEFAULT),
    // When its last session went live, in milliseconds since the epoch, 0
    // for never: what orders the card's chips and the Saved list
    // (docs/design/2026-10-26-island.md, Settings). Nothing secret.
    usedAt: Number.isInteger(r.usedAt) && r.usedAt > 0 ? r.usedAt : 0,
    // The colour the person picked, one of COLOUR_COUNT, or null until
    // they pick one, when the page takes one from the id.
    colour: Number.isInteger(r.colour) && r.colour >= 0 && r.colour < COLOUR_COUNT ? r.colour : null,
    // Playback volume 0-100 % (client-side gain; no protocol -- the server
    // keeps sending full-scale PCM and the page scales it, so it works against
    // grd today). Default 100; out of range or absent reads as 100
    // (docs/design/2026-11-01-sound-settings.md, A).
    volume: Number.isFinite(r.volume) && r.volume >= 0 && r.volume <= 100 ? Math.round(r.volume) : 100,
    // Whether the session starts with the bar's Mute on, read at go-live:
    // muted unless the connection says otherwise, so a connection never
    // heard starts muted, and the session's Mute writes what the person
    // left (docs/design/2026-11-10-sound-and-pointer-numbers.md, 5).
    startMuted: r.startMuted !== false,
    // Remember the volume: on unless stored false, so each session starts
    // as the last left it; off, every session starts muted
    // (docs/design/2026-11-10-sound-page-volume-password-notices.md, 2).
    rememberSound: r.rememberSound !== false,
    // Keep sound whole on a shaky connection, on unless stored off
    // (docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md, 3).
    soundWhole: r.soundWhole !== false,
    // Whether the connection shares this computer's camera and microphone
    // with the remote desktop, the two switches of Settings' Devices as the
    // person left them, and which camera and microphone
    // (docs/design/2026-12-03-camera-microphone-and-usb.md, 11). Shared
    // only where the entry says true: absent is an entry saved before the
    // field, and off is the safe reading of it and of anything else. No
    // picture and no sound is ever stored: these say whether and which.
    shareCamera: r.shareCamera === true,
    shareMicrophone: r.shareMicrophone === true,
    // Whether what is printed on the remote desktop comes here, off unless
    // stored on (docs/design/2026-12-27-printing-to-this-computer.md, 8).
    sharePrinter: r.sharePrinter === true,
    cameraDevice: normaliseDeviceId(r.cameraDevice),
    microphoneDevice: normaliseDeviceId(r.microphoneDevice),
    // What that camera gave when it was last read, so that a sign-in can
    // offer it to the remote desktop without turning it on.
    cameraTypes: normaliseCameraTypes(r.cameraTypes),
    // One program in place of the desktop, off unless stored on, with its
    // name and what to start it with, which stay when it is off
    // (docs/design/2026-12-28-one-program-in-the-tab.md, 5).
    openProgram: r.openProgram === true,
    programName: programText(r.programName, PROGRAM_NAME_UNITS),
    programArguments: programText(r.programArguments, PROGRAM_ARGUMENTS_UNITS),
  };
}

/// The longest name and arguments of a program, in UTF-16 units: MS-RDPERP
/// 2.2.2.3.1's fields hold 520 and 16,000 bytes, and core puts `||` before a
/// name.
export const PROGRAM_NAME_UNITS = 258;
export const PROGRAM_ARGUMENTS_UNITS = 8000;
function programText(value, most) {
  return typeof value === 'string' && value.length <= most && !value.includes('\0') ? value : '';
}

/// What opens, in the order of its choice (`openProgram`).
export const OPENS_OPTIONS = [{ value: 'desktop', label: 'Whole desktop' }, { value: 'program', label: 'One program' }];

/// What a connection with `settings` opens
/// (docs/design/2026-12-28-one-program-in-the-tab.md): `program`, connect()'s
/// key, or null for the whole desktop; `error`, why Connect cannot go on; and
/// `line`, what the setting says of itself, `warn` when it is not what the
/// person chose. One program needs one window, so Two monitors and Use all
/// screens open the whole desktop.
export function programAsked(settings) {
  const s = settings || {};
  const whole = { program: null, error: '', line: '', warn: false };
  if (s.openProgram !== true) return whole;
  if (s.display === TWO_MONITORS || s.display === ALL_SCREENS) {
    return { ...whole, line: 'With this Desktop size the whole desktop opens. Choose another under Display to open one program.', warn: true };
  }
  const name = programText(s.programName, PROGRAM_NAME_UNITS).trim();
  if (programTitle(name) === '') {
    return { ...whole, error: 'Name the program to open, or choose Whole desktop, in Settings, under Connection' };
  }
  return { program: { name, arguments: programText(s.programArguments, PROGRAM_ARGUMENTS_UNITS).trim() }, error: '', line: '', warn: false };
}

/// What the page calls the program `name`: the name without the `||` a
/// server's list is asked by, or the file's own out of a path to it.
export function programTitle(name) {
  const short = typeof name === 'string' ? name.trim().replace(/^\|+/, '') : '';
  const file = short.split(/[\\/]/).pop();
  return file.replace(/\.exe$/i, '').trim();
}

/// What a camera gave when the page last read it, as a connection keeps it
/// (docs/design/2026-12-03-camera-microphone-and-usb.md, 11): the sizes it
/// was offered at, each `[width, height, frames a second]`, largest first,
/// whole numbers within what a camera gives (16 to 8192 pixels a side, 1
/// to 240 frames), at most 8 of them. Sizes and a rate, never a picture.
/// Anything else stored reads as none, and the camera is read again. A new
/// list each time.
export function normaliseCameraTypes(value) {
  if (!Array.isArray(value) || value.length > 8) return [];
  const whole = (n, least, most) => Number.isInteger(n) && n >= least && n <= most;
  const sizes = value.filter((t) => Array.isArray(t) && t.length === 3 && whole(t[0], 16, 8192) && whole(t[1], 16, 8192) && whole(t[2], 1, 240));
  return sizes.length === value.length ? sizes.map((t) => t.slice()) : [];
}

/// A camera's or a microphone's id as a browser gives it (Media Capture and
/// Streams 9.2.1, MediaDeviceInfo's deviceId: an identifier of the device
/// for this origin, the same across the page's visits while the person
/// keeps the site's data), or '' for the browser's own choice: printable
/// characters with no blank, at most 256, as hexadecimal and base64 are and
/// Chrome's `default` is. Anything else stored reads as ''.
export function normaliseDeviceId(value) {
  return typeof value === 'string' && /^[\x21-\x7e]{1,256}$/.test(value) ? value : '';
}

/// How many colours a connection can have (docs/design/2026-10-26-island.md,
/// Colours): 16 hues at even steps round the wheel.
export const COLOUR_COUNT = 16;

/// The colour `entry` is drawn in: the one the person picked, or until
/// they pick one a colour taken from its id, which never changes, so it
/// stays the same through a rename, and neighbouring ids differ (7 has no
/// factor in common with 16).
export function connectionColour(entry) {
  const e = entry && typeof entry === 'object' ? entry : {};
  if (Number.isInteger(e.colour) && e.colour >= 0 && e.colour < COLOUR_COUNT) return e.colour;
  const id = Number.isInteger(e.id) && e.id > 0 ? e.id : 0;
  return (id * 7 + 3) % COLOUR_COUNT;
}

/// Each theme's connection colour: the one of the 16 hues nearest its
/// accent's OKLCH hue, its light and dark accents naming the same one;
/// none for Graphite, whose accent is black or white, with no hue
/// (docs/design/2026-11-11-theme-coloured-connections.md). A page test
/// holds the table to the page's accents.
export const THEME_HUES = Object.freeze({ moss: 5, adwaita: 11, silver: 11, steel: 10, graphite: null, plum: 13 });

/// The colour a new connection is saved with under `theme`: the theme's
/// own, else the nearest no saved connection in `items` uses (their colours
/// as connectionColour gives them, picked or from their ids), one step
/// either side, the cooler first, then two, and so on; with all 16 in use
/// the theme's own. Null under a theme that names none, the connection's
/// colour then coming from its id as before.
export function newConnectionColour(theme, items) {
  const base = Object.prototype.hasOwnProperty.call(THEME_HUES, theme) ? THEME_HUES[theme] : null;
  if (!Number.isInteger(base)) return null;
  const used = new Set((Array.isArray(items) ? items : []).filter(Boolean).map(connectionColour));
  for (let step = 0; step < COLOUR_COUNT; step++) {
    const offset = step === 0 ? 0 : (step % 2 ? -(step + 1) / 2 : step / 2);
    const colour = (((base + offset) % COLOUR_COUNT) + COLOUR_COUNT) % COLOUR_COUNT;
    if (!used.has(colour)) return colour;
  }
  return base;
}

/// What a group's chip of a connection's settings says (the maintainer's
/// ask of 2026-10-28): `entry`'s name, `hue` its colour of the 16 for the
/// dot, and as its tooltip that the settings are remembered for it as they
/// change. With no entry, `unsaved`'s words and no colour: a typed target's
/// settings are saved with the connection when its session goes live.
export function scopeChip(entry, unsaved = { name: 'New connection', title: 'Saved with the connection when its session goes live' }) {
  if (!entry || typeof entry !== 'object') return { name: unsaved.name, hue: null, title: unsaved.title };
  return { name: entry.name, hue: connectionColour(entry), title: `Remembered for ${entry.name} as you change them` };
}

/// The settings a connection carries, as opposed to what names the
/// computer (its name, target and domain), its colour and its use.
const ENTRY_SETTINGS = ['display', 'audio', 'volume', 'startMuted', 'rememberSound', 'soundWhole', 'density', 'clipboard', 'clipboardDirection', 'clipboardAuto', 'clipboardControls',
  'clipboardLimit',
  'reconnect', 'filesClearAfter', 'filesBundle', 'filesArchive', 'typing', 'shareCamera', 'shareMicrophone', 'sharePrinter', 'cameraDevice', 'microphoneDevice', 'cameraTypes',
  'openProgram', 'programName', 'programArguments'];

/// `items` most recently used first, those never used after them in the
/// order they were saved. The list passed in is left as it is.
export function byRecentUse(items) {
  const list = Array.isArray(items) ? items.filter(Boolean) : [];
  return list.map((entry, at) => [entry, at])
    .sort(([a, i], [b, j]) => (b.usedAt || 0) - (a.usedAt || 0) || i - j)
    .map(([entry]) => entry);
}

/// The card's chips (docs/design/2026-10-26-island.md, Before connecting):
/// at most `max`, the most recently used first, and the entry `chosenId`
/// names always among them, in the first place when it is older than the
/// rest.
export function chipsShown(items, chosenId, max) {
  const ordered = byRecentUse(items);
  const shown = ordered.slice(0, max);
  const chosen = ordered.find((e) => e.id === chosenId);
  if (!chosen || shown.includes(chosen)) return shown;
  return [chosen, ...ordered.filter((e) => e !== chosen).slice(0, max - 1)];
}

/// When an entry was last used, in the Saved list's words: today,
/// yesterday or so many days ago by the local calendar, and nothing for an
/// entry never used. A use after `now`, a clock set back, is today.
export function usedWords(usedAt, now) {
  if (!Number.isInteger(usedAt) || usedAt <= 0) return '';
  const day = (ms) => { const d = new Date(ms); return Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86400000; };
  const days = Math.max(0, Math.round(day(now) - day(usedAt)));
  if (days === 0) return 'Used today';
  if (days === 1) return 'Used yesterday';
  return `Used ${days} days ago`;
}

/// The entries the Saved list's Find a connection keeps for `query`: those
/// whose name or target, as the card's field writes it, holds the text
/// typed, trimmed and in any case. All of them for nothing typed.
export function savedMatches(items, query) {
  const list = Array.isArray(items) ? items.filter(Boolean) : [];
  const q = typeof query === 'string' ? query.trim().toLowerCase() : '';
  if (!q) return list;
  return list.filter((e) => (e.name + ' ' + connectionAddress(e)).toLowerCase().includes(q));
}

/// What a connection not yet saved starts with: the settings of the one
/// used last, or of the newest saved when none has been used, or the
/// defaults with nothing saved (docs/design/2026-10-26-island.md, Settings,
/// 3). Never its name, target, domain or colour.
export function newEntrySettings(items) {
  const list = Array.isArray(items) ? items.filter(Boolean) : [];
  const used = byRecentUse(list).find((e) => e.usedAt > 0);
  const last = normaliseConnection(used || list[list.length - 1] || {});
  // A new connection's first session is muted, whatever the last one was
  // left as (docs/design/2026-11-10-sound-page-volume-password-notices.md, 2).
  // Nor does it start with this computer's camera or microphone shared: a
  // computer connected to for the first time is given neither until the
  // person turns it on there; which camera and microphone they use is
  // carried (docs/design/2026-12-03-camera-microphone-and-usb.md, 11).
  // Nor does it open a program: another computer has other programs.
  return { ...Object.fromEntries(ENTRY_SETTINGS.map((key) => [key, last[key]])), startMuted: true, shareCamera: false, shareMicrophone: false, sharePrinter: false,
           openProgram: false, programName: '', programArguments: '' };
}

/// Whether a session of a connection with `settings` starts muted: as the
/// last one left it while Remember the volume is on, and muted while it is
/// off; a connection never heard is muted, its startMuted not yet written
/// false (docs/design/2026-11-10-sound-page-volume-password-notices.md, 2).
export function startsMuted(settings) {
  const s = settings && typeof settings === 'object' ? settings : {};
  return s.rememberSound === false || s.startMuted !== false;
}

/// Remember the volume's subtitle, by the switch as it stands.
export function rememberSoundLine(on) {
  return on ? 'Each session starts at the volume you left it at' : 'Each session starts with sound muted';
}

/// What tells one connection from another, as one string: its user, its
/// port and its host, a host's name the same in any case (RFC 4343). Two
/// targets with one key are one connection (entryFor, recordLive), and the
/// page keeps by it what it holds per connection and never stores (R1-42,
/// docs/audit/2026-11-06-release-review/). A list, since a user principal
/// name has an @ of its own and an IPv6 host has colons.
export function targetKey(target) {
  const t = normaliseConnection(target);
  return JSON.stringify([t.user, t.host.toLowerCase(), t.port]);
}

/// Whether `entry` calls the target `ran` names (targetKey).
function sameTarget(entry, ran) {
  return targetKey(entry) === targetKey(ran);
}

/// The saved connection in `items` that calls `target`, the card's field as
/// parseTarget reads it (or what a session ran with), or null; none for a
/// target that does not read. The one rule for which saved connection a
/// target is, read by the card as the field is typed and by recordLive at
/// go-live, so user@host:3389, a host in another case and a DOMAIN\ before
/// the user are the connection the field writes as user@host (R4-06,
/// docs/audit/2026-11-06-release-review/).
export function entryFor(items, target) {
  if (!target || typeof target !== 'object' || target.error) return null;
  const wanted = normaliseConnection(target);
  return (Array.isArray(items) ? items.filter(Boolean) : []).find((e) => sameTarget(e, wanted)) || null;
}

/// A session gone live at `now`, recorded (docs/design/2026-10-26-island.md,
/// Settings, 1): the entry that calls its target marked used, its settings
/// left as they were stored, or, when no entry calls it, a new one named
/// by its host with the settings the session ran with. `ran` is what the
/// card connected with; only the known keys are read from it, so nothing
/// else it carries reaches storage. `issued` is the list's next id never
/// given (nextConnectionId). `theme` colours a new entry, the theme's
/// nearest free colour (newConnectionColour). Returns the new list and the
/// entry.
export function recordLive(items, ran, now, issued, theme) {
  const list = Array.isArray(items) ? items.filter(Boolean) : [];
  const target = normaliseConnection(ran);
  const used = Number.isInteger(now) && now > 0 ? now : 0;
  const held = entryFor(list, target);
  if (held) {
    const entry = normaliseConnection(Object.assign({}, held, { usedAt: used }));
    return { items: list.map((e) => (e === held ? entry : e)), entry };
  }
  // A new connection is saved in the theme's nearest free colour, kept so a
  // later change of theme recolours nothing (newConnectionColour).
  const colour = newConnectionColour(theme, list);
  const made = upsertConnection(list, Object.assign({}, target, { id: 0, name: target.host, usedAt: used, colour }), issued);
  return { items: made.items, entry: made.saved };
}

/// Parse what `serialiseConnections` wrote. Never throws: anything unreadable
/// or of the wrong version is an empty list, an entry with no host is dropped
/// (nothing can be done with it), and every entry that survives carries an id
/// of its own, because `lastUsed` and every row action address one by id.
/// `next`, the first id never given, is kept only while it says more than
/// the ids do: after the highest was deleted (withItems).
export function parseConnections(text) {
  if (typeof text !== 'string') return defaultConnections();
  let raw;
  try {
    raw = JSON.parse(text);
  } catch (_) {
    return defaultConnections();
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return defaultConnections();
  if (raw.v !== CONNECTIONS_VERSION) return defaultConnections();
  if (!Array.isArray(raw.items)) return defaultConnections();

  const items = raw.items.map(normaliseConnection).filter((entry) => entry.host);
  // Every explicit id is claimed before any gap is filled, the first entry
  // of an id keeping it, so an entry without one never takes a later
  // entry's and leaves `lastUsed` pointing elsewhere (BR-21).
  const used = new Set();
  const owner = new Set();
  for (const entry of items) {
    if (entry.id && !used.has(entry.id)) { used.add(entry.id); owner.add(entry); }
  }
  let next = 1;
  for (const entry of items) {
    if (owner.has(entry)) continue;
    while (used.has(next)) next++;
    entry.id = next;
    used.add(next);
  }
  return withIssued(items, raw.next);
}

/// `items` as the stored list, with `issued`, the first id never given,
/// where it is a count past every id in them.
function withIssued(items, issued) {
  return Number.isSafeInteger(issued) && issued > nextConnectionId(items)
    ? { v: CONNECTIONS_VERSION, items, next: issued }
    : { v: CONNECTIONS_VERSION, items };
}

/// `connections` with `items` in place of its own, the ids it ever gave
/// still counted as given (T1-17 of docs/audit/2026-11-06-release-review/):
/// one past the highest in use gave a deleted highest id to the next new
/// connection, and another tab's live session, still holding that id,
/// wrote its session window's changes into it.
export function withItems(connections, items) {
  const was = connections && typeof connections === 'object' ? connections : defaultConnections();
  return withIssued(items, nextConnectionId(items, nextConnectionId(was.items, was.next)));
}

/// The stored form of `connections`. Every entry goes through
/// `normaliseConnection`, so the object handed to the browser holds the
/// known keys and no others -- a password, or anything the clipboard
/// carried, among them is what this key must never hold.
export function serialiseConnections(connections) {
  const items = connections && Array.isArray(connections.items) ? connections.items : [];
  return JSON.stringify(withIssued(items.map(normaliseConnection), connections ? connections.next : undefined));
}

/// Read the saved connections out of `storage`. A storage that throws gives
/// an empty list, the same as a browser that has never been here.
export function loadConnections(storage) {
  let stored = null;
  try {
    stored = storage.getItem(CONNECTIONS_KEY);
  } catch (_) {
    return defaultConnections();
  }
  return parseConnections(stored);
}

/// Write the saved connections into `storage`, reporting whether they landed.
export function saveConnections(storage, connections) {
  try {
    storage.setItem(CONNECTIONS_KEY, serialiseConnections(connections));
    return true;
  } catch (_) {
    return false;
  }
}

// ── Remote Desktop licences ─────────────────────────────────────────────────
// A Remote Desktop Session Host asks every client for a licence, and its
// company's licence server finds the ones it issued by an ID of the client's
// (docs/design/2026-12-28-remote-desktop-licensing.md). So this browser has
// one ID, random and the same at every connection, and keeps the licences it
// was issued, which it gives back when a server asks again. The bytes of a
// licence are core's to read and this page's to keep.

/// The one key they live under, apart from the settings: they are this
/// browser's identity to licence servers, not a choice of the person's.
export const LICENSES_KEY = 'remo.licenses';
const LICENSES_VERSION = 1;

/// The ends by which a server says the licence a client keeps is no good, as
/// core names them (MS-RDPBCGR 2.2.5.1.1): it "has been modified", "is in an
/// invalid format" or "could not be upgraded or renewed".
const LICENCE_NO_GOOD = ['ERRINFO_LICENSE_HWID_DOESNT_MATCH_LICENSE', 'ERRINFO_LICENSE_BAD_CLIENT_LICENSE', 'ERRINFO_LICENSE_CANT_UPGRADE_LICENSE'];

const toHex = (bytes) => Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
const fromHex = (hex) => new Uint8Array(hex.match(/../g).map((pair) => parseInt(pair, 16)));
const toBase64 = (bytes) => btoa(Array.from(bytes, (b) => String.fromCharCode(b)).join(''));
const fromBase64 = (text) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));

/// The stored text as `{ id, held }`: the ID as 32 hexadecimal digits and
/// the licences as byte arrays, or an `id` of null for anything this build
/// did not write, a licence without its ID being no use to anybody.
export function parseLicenses(text) {
  const none = { id: null, held: [] };
  let stored = null;
  try {
    stored = JSON.parse(text);
  } catch (_) {
    return none;
  }
  if (!stored || stored.v !== LICENSES_VERSION || typeof stored.id !== 'string' || !/^[0-9a-f]{32}$/.test(stored.id)) return none;
  const held = [];
  for (const licence of Array.isArray(stored.held) ? stored.held : []) {
    if (typeof licence !== 'string') continue;
    try {
      held.push(fromBase64(licence));
    } catch (_) { /* not base64: left out */ }
  }
  return { id: stored.id, held };
}

/// Write `licences`, `{ id, held }`, into `storage`, reporting whether they
/// landed: the ID and the licences' bytes, and nothing else.
export function saveLicenses(storage, licences) {
  try {
    storage.setItem(LICENSES_KEY, JSON.stringify({ v: LICENSES_VERSION, id: licences.id, held: licences.held.map(toBase64) }));
    return true;
  } catch (_) {
    return false;
  }
}

/// What keeps this browser's ID and licences, over `storage` (the page's,
/// null where it has none), with `random(n)` giving n random bytes and
/// `kept(held, issued)` the wasm's `licenses_kept`, which says what a new
/// licence takes the place of.
///
/// - `identity()` is `connect()`'s `license`: the stored ID and licences, or
///   an ID made now, which is stored only once a server asks for it.
/// - `heard(event)` takes `onLicense`'s events: `asked` stores the ID, before
///   the server is told it, unless another tab stored one meanwhile, and
///   `issued` stores the licence, if the ID it was issued to is the one kept.
/// - `ended(text)` takes a login's failure or a session's end: one that says
///   the licence this browser keeps is no good (`LICENCE_NO_GOOD`) drops the
///   licences, answering true, so that the next login asks for one and is not
///   refused again for the same. The ID stays, by which the licence server
///   finds the licence it issued.
///
/// Where nothing can be stored they are the page's for its life, so that a
/// reconnect does not use up another licence.
export function licenseKeeper({ storage, random, kept }) {
  // What this page goes by where the storage holds none, and whether that
  // was ever stored: if so and it is gone, the person cleared the site's
  // data, and this page's copy goes too.
  let own = null;
  let stored = false;
  const inStorage = () => {
    try {
      return parseLicenses(storage.getItem(LICENSES_KEY));
    } catch (_) {
      return parseLicenses(null);
    }
  };
  function current() {
    const found = inStorage();
    if (found.id) return found;
    if (!own || stored) own = { id: toHex(random(16)), held: [] };
    stored = false;
    return own;
  }
  function keep(licences) {
    own = licences;
    stored = saveLicenses(storage, own);
  }
  // The ID the login under way asks with.
  let asking = null;
  return {
    identity() {
      const { id, held } = current();
      asking = id;
      return { hardware: fromHex(id), name: `remo-${id.slice(0, 6)}`, held };
    },
    heard(event) {
      const now = current();
      if (now.id !== asking) return;
      if (event.kind === 'asked') keep(now);
      else if (event.kind === 'issued') keep({ id: now.id, held: kept(now.held, event.license) });
    },
    ended(text) {
      if (!LICENCE_NO_GOOD.some((name) => String(text).includes(name))) return false;
      const now = current();
      if (now.id !== asking || !now.held.length) return false;
      keep({ id: now.id, held: [] });
      return true;
    },
  };
}

/// The id for the next entry: one past the highest in use, and never below
/// `issued`, the list's first id never given (withItems), so never one a
/// delete left free. A reused id would point `lastUsed`, or another tab's
/// session, at a connection the user never chose.
export function nextConnectionId(items, issued) {
  let highest = 0;
  for (const it of Array.isArray(items) ? items : []) {
    if (it && Number.isInteger(it.id) && it.id > highest) highest = it.id;
  }
  return Number.isSafeInteger(issued) && issued > highest + 1 ? issued : highest + 1;
}

/// `entry` stored into `items`: replacing the entry with the same id, or
/// appended with a fresh one when its id names nothing here. Returns the new
/// list and the entry as stored, whose id is what the card selects afterwards.
/// `issued` is as nextConnectionId's. `items` is left as it was.
export function upsertConnection(items, entry, issued) {
  const list = Array.isArray(items) ? items : [];
  const wanted = entry && Number.isInteger(entry.id) ? entry.id : 0;
  const at = list.findIndex((it) => it && it.id === wanted);
  const saved = normaliseConnection(
    Object.assign({}, entry, { id: at === -1 ? nextConnectionId(list, issued) : wanted }),
  );
  const next = list.slice();
  if (at === -1) next.push(saved);
  else next[at] = saved;
  return { items: next, saved };
}

/// `items` with the entry `id` names changed by `change`, its other fields
/// as they are in `items`, or `items` itself, `saved` null, when no entry
/// has that id. The page hands it the list as stored at that moment, so a
/// change carries only what it changes, and an entry another tab of the
/// page deleted is not brought back by a change made from an older copy
/// (R4-04, docs/audit/2026-11-06-release-review/). `items` is left as it
/// was.
export function updateConnection(items, id, change) {
  const list = Array.isArray(items) ? items : [];
  const at = list.findIndex((it) => it && it.id === id);
  if (at === -1) return { items: list, saved: null };
  const saved = normaliseConnection(Object.assign({}, list[at], change, { id }));
  const next = list.slice();
  next[at] = saved;
  return { items: next, saved };
}

/// `items` without the entry `id` names. Deleting takes effect at once: four
/// fields of connection detail are not work worth an undo.
export function removeConnection(items, id) {
  return (Array.isArray(items) ? items : []).filter((it) => !it || it.id !== id);
}

/// The entry `id` names, or `null`. An id of the wrong type finds nothing
/// rather than matching by coercion: `'2'` is what a DOM value attribute
/// hands back, and it must not silently mean entry 2.
export function findConnection(items, id) {
  if (!Array.isArray(items) || !Number.isInteger(id)) return null;
  for (const it of items) if (it && it.id === id) return it;
  return null;
}

/// Who an entry logs in as, and where: `user@host`, `:port` added only when
/// one is given and is not the default. The card's Saved rows and the
/// session's own name (the bar, Use all screens' companion) use it.
///
/// It is also what the card's `Connect to` field shows for an entry, so it
/// is the writer `parseTarget` reads back: an IPv6 address is bracketed,
/// since unbracketed its last group would read as the port.
export function connectionAddress(entry) {
  if (!entry || typeof entry !== 'object') return '';
  const port = entry.port === undefined || entry.port === DEFAULT_PORT ? '' : ':' + entry.port;
  const user = text(entry.user);
  const host = text(entry.host);
  return (user ? user + '@' : '') + (host.includes(':') ? '[' + host + ']' : host) + port;
}

/// Whether `value`, as `parseTarget` reads it, names a port: a `:` after
/// the host, or after an IPv6 address's closing bracket. The card's field
/// shows a faint `:3389` after a text that names none.
export function targetPortGiven(value) {
  const t = typeof value === 'string' ? value : '';
  const rest = t.slice(t.lastIndexOf('@') + 1);
  return rest.startsWith('[') ? rest.includes(']:') : rest.includes(':');
}

/// The card's `Connect to` field read as `{ user, host,
/// port }`, or `{ error }` worded for the status line
/// (docs/design/2026-10-19-one-field-card.md). The user is everything before
/// the last `@`, so a user principal name keeps its own; the host is a name,
/// an IPv4 address or a bracketed IPv6 one, kept without its brackets as an
/// entry stores it; the port is 1 to 65535, digits only (BR-10, BR-41), and
/// `DEFAULT_PORT` when the text gives none. An unbracketed IPv6 address is
/// refused rather than guessed at: `fe80::1:3389` is a bare address or
/// another one with a port (BR-9). `connectionAddress` writes it back.
export function parseTarget(value) {
  const t = text(value);
  if (!t) return { error: 'Enter user@host to connect to' };
  const at = t.lastIndexOf('@');
  let user = at < 0 ? '' : t.slice(0, at).trim();
  const rest = at < 0 ? t : t.slice(at + 1).trim();
  // A leading DOMAIN\ is the domain, Windows' own spelling of an account,
  // which NTLM takes apart from the user name (MS-NLMP 3.1.5.1.2); the
  // Domain field yields to it for that Connect (D-17, 2026-10-31). A UPN
  // keeps its own @ above.
  let domain;
  const slash = user.indexOf('\\');
  if (slash >= 0) {
    if (user.lastIndexOf('\\') !== slash) return { error: 'Write the account as DOMAIN\\user' };
    domain = user.slice(0, slash).trim();
    user = user.slice(slash + 1).trim();
    if (!domain) return { error: 'Write the domain before the backslash, as DOMAIN\\user' };
    if (!user) return { error: 'Write the user after the backslash, as DOMAIN\\user' };
  }
  let host;
  let portText = null;
  if (rest.startsWith('[')) {
    const close = rest.indexOf(']');
    if (close < 0) return { error: 'An IPv6 address needs its closing bracket, as in [fe80::1]:3389' };
    host = rest.slice(1, close);
    const after = rest.slice(close + 1);
    if (after !== '') {
      if (!after.startsWith(':')) return { error: 'Write a port after the address, as in [fe80::1]:3389' };
      portText = after.slice(1);
    }
  } else {
    const colons = rest.split(':').length - 1;
    if (colons > 1) return { error: 'Put an IPv6 address in brackets, as in [fe80::1]:3389' };
    if (colons === 1) {
      host = rest.slice(0, rest.indexOf(':'));
      portText = rest.slice(rest.indexOf(':') + 1);
    } else {
      host = rest;
    }
  }
  if (!host) return { error: 'Enter a host after the @' };
  if (/\s/.test(host)) return { error: "A host can't contain spaces" };
  let port = DEFAULT_PORT;
  if (portText !== null) {
    // Digits alone, no leading zero, 1 to 65535: the proxy's one reader's
    // rule (remo-proxy/src/policy.rs), which HOST_PORT_FIXTURES hold both to.
    const n = /^\d{1,5}$/.test(portText) && !/^0\d/.test(portText) ? Number(portText) : NaN;
    if (!(n >= 1 && n <= 65535)) return { error: 'Enter a port from 1 to 65535' };
    port = n;
  }
  return domain === undefined ? { user, host, port } : { user, host, port, domain };
}

/// `phrase` with a capital at its start, for a reason shown on its own
/// rather than inside a sentence (docs/design/2026-10-19-wording.md).
function sentenceCase(phrase) {
  return phrase.charAt(0).toUpperCase() + phrase.slice(1);
}

/// A trimmed string, or `''` for anything that is not one.
function text(value) {
  return typeof value === 'string' ? value.trim() : '';
}

/// A port RDP can be reached on, or `DEFAULT_PORT`. The port is half of the
/// target the proxy resolves and checks against its allowlist, so a value
/// that is not a port at all must not reach it.
function normalisePort(value) {
  // Digits only: `Number()` alone reads '0x50' as 80 and '1e3' as 1000 (BR-41).
  const n = typeof value === 'string' ? (/^\d{1,5}$/.test(value.trim()) ? Number(value.trim()) : NaN) : value;
  return Number.isInteger(n) && n >= 1 && n <= 65535 ? n : DEFAULT_PORT;
}


// ── Statistics (docs/design/2026-10-29-one-log.md, step 3) ─────────────
// What the session window's Statistics shows, the `?debug=1` overlay's
// numbers until 2026-10-29 and Details' box. Everything here turns the
// numbers the page already has into the rows it draws, so its shape can be
// asserted without a canvas, a decoder or a session.

/// A duration as text, leaving out the units the session has not reached.
/// Anything that is not a millisecond count -- a clock the page has not
/// started -- reads as an em dash rather than NaN.
export function formatDuration(ms) {
  if (typeof ms !== 'number' || !Number.isFinite(ms) || ms < 0) return '—';
  const total = Math.floor(ms / 1000);
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  if (hours) return `${hours}h ${minutes}m ${seconds}s`;
  if (minutes) return `${minutes}m ${seconds}s`;
  return `${seconds}s`;
}

// ── What the page is (CLAUDE.md, Browser page) ───────────────────────────────

/// The build's version.json, as the Makefile writes it: `{ commit, short,
/// date, dirty }`, or null for anything that is not a commit's whole hex
/// name (a build outside a checkout writes a null one). Read with care for
/// all that it is the page's own file: what it holds is shown.
export function parseVersion(text) {
  let raw;
  try { raw = JSON.parse(text); } catch (_) { return null; }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const commit = typeof raw.commit === 'string' && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(raw.commit) ? raw.commit : null;
  if (!commit) return null;
  return {
    commit,
    short: commit.slice(0, 8),
    date: typeof raw.date === 'string' && raw.date ? raw.date : null,
    dirty: raw.dirty === true,
  };
}

/// Where remo's source is, for About's Source code: the repository's root,
/// whatever the build. The build's own commit, which a later push cannot
/// change, is the commit's link (commitLink), so About still offers the
/// source of what runs (AGPL-3.0 section 13;
/// docs/design/2026-11-11-about-links-and-a-fuller-visualizer.md, 2).
export const SOURCE_REPOSITORY = 'https://github.com/patchon/remo';
export function sourceLink() {
  return { href: SOURCE_REPOSITORY, text: 'GitHub', title: "remo's source on GitHub" };
}

/// About's commit (docs/design/2026-11-11-about-links-and-a-fuller-visualizer.md, 2): its first 12 characters,
/// linking the commit on GitHub, the whole hash and where it goes the
/// tooltip; null for a build that names no commit, which About says as a
/// dash with no link.
export function commitLink(version) {
  if (!version || !version.commit) return null;
  return { href: SOURCE_REPOSITORY + '/commit/' + version.commit, text: version.commit.slice(0, 12), title: 'Commit ' + version.commit + ' on GitHub' };
}

/// What the proxy takes from the page, from its proxy.json: whether it
/// logs the page's debug lines, `true` alone meaning yes, so anything
/// unreadable keeps the buttons that send them hidden. Read by input.mjs's
/// readProxyInfo, the one reading of the file, which also tells the proxy's
/// answer from a gateway's (gatewayAnswer).
export function parseProxyInfo(text) {
  const info = readProxyInfo(text);
  return { debugLines: info !== null && info.debugLines === true };
}

/// What is said under the card's note: remo and the commit's first 8,
/// marked for a build with local changes; nothing without a version.
// ── What the page says while it connects ────────────────────────────────────
// docs/design/2026-10-30-connect-progress.md: core's stages in a person's
// words, the Windows server's status codes in the spec's meaning, and the
// whimsy under them.

/// The stages core names (its `Stage::name`), each with its words. A guard
/// in the wasm crate holds this table to core's names.
export const STAGE_WORDS = {
  negotiating: 'Connecting to the server',
  securing: 'Securing the connection',
  authenticating: 'Signing in',
  connecting: 'Setting up the session',
  licensing: 'Setting up the session',
  activating: 'Setting up the session',
  ready: "Signed in, waiting for the server's desktop",
  'logged-on': 'Signed in to the server',
};
/// The page's own stages, from what it sees after the login.
export const PAGE_STAGE_WORDS = {
  proxy: 'Connecting through the proxy',
  redirecting: 'The server is handing the connection over',
  picture: 'Waiting for the first picture',
};
/// The Server Status Info PDU's codes (MS-RDPBCGR 2.2.5.2), each in the
/// spec's meaning, for a person.
export const SERVER_STATUS_WORDS = {
  0x401: 'Finding the destination computer',
  0x402: 'Preparing the destination computer',
  0x403: 'Preparing the destination computer to accept the connection',
  0x404: 'Redirecting to the destination computer',
  0x501: 'Loading the virtual machine',
  0x502: 'Waking the virtual machine',
  0x503: 'Starting the virtual machine',
  0x504: 'Starting to monitor the virtual machine',
  0x505: 'Monitoring the virtual machine again',
};
/// Logon Errors Info (2.2.10.1.1.4.1.1): the type's words, and the data's
/// where the type says the logon failed.
const LOGON_TYPE_WORDS = {
  0xFFFFFFF8: 'The server says the session is busy',
  0xFFFFFFF9: 'The server refused to disconnect the session',
  0xFFFFFFFA: 'The server says you have no permission',
  0xFFFFFFFB: 'The server asks about another session using this account',
  0xFFFFFFFC: 'The server asks about reconnecting to a session',
  0xFFFFFFFD: 'The server is ending the session',
  0xFFFFFFFE: 'The server is continuing the sign-in',
  0xFFFFFFFF: 'The server refused the sign-in',
};
const LOGON_DATA_WORDS = {
  0: 'The server refused the sign-in: the credentials are not right',
  1: 'The server refused the sign-in: the password must be changed first',
  2: 'The server refused the sign-in',
  3: 'The server shows a warning about the sign-in',
};

/// The words for a stage name as the wasm hands it on: a core stage, a
/// page stage, `status:<code>` for a Status Info PDU, `logon-error:<type>:<data>`
/// for a Logon Errors Info. A name not known is said as it came, so a new
/// stage is never silent.
export function stageWords(name) {
  if (typeof name !== 'string' || !name) return '';
  if (name in STAGE_WORDS) return STAGE_WORDS[name];
  if (name in PAGE_STAGE_WORDS) return PAGE_STAGE_WORDS[name];
  const status = /^status:(\d+)$/.exec(name);
  if (status) {
    const code = Number(status[1]);
    return SERVER_STATUS_WORDS[code] || `The server reports status ${code}`;
  }
  const logon = /^logon-error:(\d+):(\d+)$/.exec(name);
  if (logon) {
    const type = Number(logon[1]);
    const data = Number(logon[2]);
    if (type === 0xFFFFFFFF) return LOGON_TYPE_WORDS[type];
    if (type in LOGON_TYPE_WORDS) return LOGON_TYPE_WORDS[type];
    return LOGON_DATA_WORDS[data] || `The server reports a sign-in error ${type}`;
  }
  return name;
}

/// The whimsy: words under the stage line while nothing new has been heard
/// (the maintainer's ask of 2026-10-30, as a thinking Claude Code's).
/// Decoration that claims nothing of the server, so the line above it can
/// stay with what the page knows.
export const WHIMSY = [
  'Pondering', 'Rummaging', 'Percolating', 'Noodling', 'Herding packets', 'Warming up the pixels',
  'Counting monitors', 'Polishing the desktop', 'Untangling cables', 'Humming', 'Brewing', 'Tuning the colours',
  'Folding the napkins', 'Aligning the bits', 'Knocking politely', 'Waking the gears', 'Dusting the frame buffer',
  'Rehearsing the handshake', 'Lining up the pixels', 'Stretching', 'Clearing the throat', 'Tidying the queue',
  'Measuring twice', 'Whistling', 'Sharpening the cursor', 'Fluffing the clouds', 'Checking both ways', 'Nudging',
];
/// How long a stage line stands before the whimsy starts, and how often it
/// changes.
export const WHIMSY_AFTER_MS = 1500;
export const WHIMSY_EVERY_MS = 2500;

/// A whimsy word, never the one shown just before; `random` is a number in
/// [0, 1), `Math.random` in the page.
export function whimsyPick(previous, random) {
  const r = typeof random === 'number' && random >= 0 && random < 1 ? random : 0;
  const pool = WHIMSY.filter((w) => w !== previous && w + '…' !== previous);
  return pool[Math.floor(r * pool.length)] + '…';
}

/// WebCodecs' hardwareAcceleration values (7.9), a preference a browser
/// "is not required to honor", so the page names the request, never the
/// result (CLAUDE.md, Specs).
export const DECODER_HINTS = ['prefer-software', 'prefer-hardware', 'no-preference'];
/// What the page asks for without a word from the address: macOS
/// VideoToolbox takes this stream and outputs nothing, and the software
/// decoder is right everywhere.
export const DEFAULT_DECODER_HINT = 'prefer-software';

/// The Decoder setting's two choices (docs/design/2026-10-30-decoder-setting.md):
/// what this browser asks for, named as a request. `no-preference` is the
/// address's alone.
export const DECODER_CHOICES = [
  { value: 'prefer-software', label: 'Software' },
  { value: 'prefer-hardware', label: 'Hardware' },
];
/// A stored decoder choice, the default for anything not a hint exactly.
function normaliseDecoder(value) {
  return DECODER_HINTS.includes(value) ? value : DEFAULT_DECODER_HINT;
}

/// The decoder hint a session asks for: the address's `?decoder=<hint>`
/// first, for a measurement from the same page
/// (docs/design/2026-10-30-test-automation.md, M2), else the Decoder
/// setting's stored value, else the default. `hint`, `from` (`address`,
/// `setting` or `default`), and for an address value that is not a hint
/// a `reason` for Logs, naming the value as typed, cut to 40 characters,
/// the setting or the default asked instead.
export function decoderHint(search, stored) {
  let value = null;
  try {
    value = new URLSearchParams(typeof search === 'string' ? search : '').get('decoder');
  } catch (_) {
    value = null;
  }
  const storedOk = DECODER_HINTS.includes(stored);
  const fallback = { hint: storedOk ? stored : DEFAULT_DECODER_HINT, from: storedOk ? 'setting' : 'default', reason: null };
  if (value === null || value === '') return fallback;
  if (DECODER_HINTS.includes(value)) return { hint: value, from: 'address', reason: null };
  return { ...fallback,
    reason: `?decoder=${value.slice(0, 40)} is not one of ${DECODER_HINTS.join(', ')}; asking for ${fallback.hint}` };
}

export function versionLine(version) {
  if (!version) return '';
  return `remo ${version.short}${version.dirty ? ' (changed)' : ''}`;
}

/// A commit date as About says it, in local time to the minute.
export function versionDate(date) {
  const d = typeof date === 'string' ? new Date(date) : null;
  if (!d || Number.isNaN(d.getTime())) return '—';
  const two = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}`;
}

/// Statistics' sections, in the order it draws them, `{ title, rows }`,
/// each row `{ key, value, warn }`: Network, Video, Display and Input, then
/// Clipboard in a session that shares it (`clipboard`, clipboardRows) and
/// Screens in a Use all screens session (`screens`, screensRows).
///
/// `state` is what the page collected this tick (sessionNumbers); a field
/// it could not measure yet is missing, and its row answers an em dash
/// rather than NaN, since Statistics is drawn from the moment it opens,
/// before a decoder is configured or a picture drawn. `rates`, numbersRate's
/// `{ in, out, pictures }` once a second has been measured, adds each
/// total's rate. `frames` and `dropped` are summed over every surface,
/// `frames` with the pictures core painted itself (picturesShown), whose
/// codecs are `bitmapCodecs`; `surfaces`, the decoders' counts for each
/// live one, adds that surface's rows with two or more (surfaceRows).
export function statisticsGroups(state, rates) {
  const s = state && typeof state === 'object' ? state : {};
  const r = rates && typeof rates === 'object' ? rates : null;
  const total = (bytes, rate) => {
    const text = formatBytes(bytes);
    return r && text !== '—' && Number.isFinite(rate) ? `${text}, ${rateWords(rate)}` : text;
  };
  const groups = [
    {
      title: 'Network',
      rows: [
        // The round trip last reported, in words
        // (docs/design/2026-11-11-quiet-connection-and-rating.md, 2).
        (() => {
          const rt = s.roundTrip && typeof s.roundTrip === 'object' ? s.roundTrip : {};
          const c = connectionRating(rt.ms, rt.ageMs, s.quiet === true, rt.level, rt.via);
          return row('Connection', c.text, c.warn, c.tone);
        })(),
        row('Received', total(s.bytesIn, r && r.in)),
        row('Sent', total(s.bytesOut, r && r.out)),
        // The one row that can be a problem, marked so a screenshot says
        // which number was wrong, at the session bar's threshold, so the bar
        // and Statistics never disagree.
        row('Queued', formatBytes(s.queuedBytes), backlogText(s.queuedBytes) !== ''),
        row('Redirects', count(s.redirects)),
        // Each measurement there is, named for what it is
        // (docs/design/2026-11-17-a-round-trip-of-our-own.md, 2).
        ...roundTripRows(s.pathRoundTrip, s.serverRoundTrip),
      ],
    },
    {
      title: 'Video',
      rows: [
        row('Pictures', picturesText(s.frames, s.dropped, r && r.pictures)),
        ...surfaceRows(s.surfaces),
        row('Decoding', typeof s.decodeMs === 'number' && Number.isFinite(s.decodeMs) ? s.decodeMs.toFixed(1) + ' ms a picture' : '—'),
        row('Codec', codecText(s.codec, s.bitmapCodecs)),
        // WebCodecs' hardwareAcceleration is a hint (7.9), so the row names
        // the request, never the result (CLAUDE.md, Specs).
        row('Decoder hint', shown(s.decoder)),
      ],
    },
    {
      title: 'Display',
      rows: [
        row('Desktop', size(s.width, s.height)),
        // The scale the desktop was asked at, where it has one: its pixels
        // to each pixel of what it looks like, which on a touch screen
        // follows the zoom
        // (docs/design/2026-12-08-a-zoom-of-the-desktops-own-pixels.md).
        ...(Number.isFinite(s.scale) && s.scale > 0 ? [row('Scale', scaleWords(s.scale, s.looks))] : []),
        // The visual viewport (visibleArea), under the desktop it shows.
        row('Visible area', shown(s.visible)),
      ],
    },
    {
      title: 'Input',
      rows: [
        row('Held keys', count(s.heldKeys)),
        // "none" rather than an em dash: an empty list is an answer, and the
        // codes are what you came to read if a key does nothing.
        row('Unmapped key codes', Array.isArray(s.unmapped) ? (s.unmapped.length ? s.unmapped.join(', ') : 'none') : '—'),
        // Key events the page itself handled late
        // (docs/design/2026-10-28-steady-typing.md).
        row('Keys handled late', lateKeysText(s.lateKeys)),
        // How keys go now (docs/design/2026-11-04-typing-modes.md): with
        // Automatic, whether the session has seen the network stall.
        row('Typing', s.typing && typeof s.typing === 'object' ? typingWords(s.typing.chosen, s.typing.stalled) : '—'),
        // The pointer's, when the page hands them
        // (docs/design/2026-11-10-sound-and-pointer-numbers.md, 4).
        ...pointerRows(s.pointer, r),
      ],
    },
  ];
  // The session's sound, after Video, when it asked for sound (the same
  // design, 3).
  if (s.sound && typeof s.sound === 'object' && !Array.isArray(s.sound)) {
    groups.splice(2, 0, { title: 'Sound', rows: soundRows(s.sound, r) });
  }
  if (s.clipboard && typeof s.clipboard === 'object' && !Array.isArray(s.clipboard)) {
    groups.push({ title: 'Clipboard', rows: clipboardRows(s.clipboard) });
  }
  // What this computer shares with the remote desktop, while anything is
  // (docs/design/2026-12-03-camera-microphone-and-usb.md, 2).
  if (s.devices && typeof s.devices === 'object' && !Array.isArray(s.devices)) {
    const rows = devicesRows(s.devices);
    if (rows.length) groups.push({ title: 'Devices', rows });
  }
  if (s.screens && typeof s.screens === 'object' && !Array.isArray(s.screens)) {
    groups.push({ title: 'Screens', rows: screensRows(s.screens) });
  }
  return groups;
}

/// Statistics' Devices rows (the design, 2: states, formats, counts, sizes
/// and rates, never what a device carries): the camera's state, the media
/// type the remote desktop asked for, the samples sent with their keyframes
/// and bytes, and how long one took to encode; the microphone's state, the
/// format it records in, the packets sent, of which silence, their bytes and
/// the level now; the USB devices shared, their requests and the bytes each
/// way; the printer's state, and how many prints came and their bytes; the
/// folder's state, how much of it was opened and the bytes read. Each
/// part only where `devices` has it, which is while it is shared.
function devicesRows(d) {
  const part = (v) => (v && typeof v === 'object' && !Array.isArray(v) ? v : null);
  const rows = [];
  const c = part(d.camera);
  if (c) {
    rows.push(
      row('Camera', shown(c.state)),
      row('Camera format', mediaTypeWords(c.mediaType)),
      row('Camera samples', `${count(c.samples)}, ${count(c.keyframes)} keyframes, ${formatBytes(c.bytes)}`),
      row('Camera encoding', Number.isFinite(c.encodeMs) && c.encodeMs >= 0 ? `${c.encodeMs.toFixed(1)} ms a sample` : '—'),
    );
  }
  const m = part(d.microphone);
  if (m) {
    const level = typeof m.level === 'number' && m.level >= 0 ? levelAboveFloor(m.level > 0 ? 20 * Math.log10(m.level) : -Infinity) : null;
    rows.push(
      row('Microphone', shown(m.state)),
      row('Microphone format', micFormatWords(m.format)),
      row('Microphone packets', `${count(m.packets)}, ${count(m.silence)} of silence, ${formatBytes(m.bytes)}`),
      row('Microphone level', level === null ? '—' : valueWords(level, 'db')),
    );
  }
  const u = part(d.usb);
  if (u) {
    rows.push(
      row('USB devices', count(u.devices)),
      row('USB requests', count(u.requests)),
      row('USB in / out', `${formatBytes(u.bytesIn)} / ${formatBytes(u.bytesOut)}`),
    );
  }
  const p = part(d.printer);
  if (p) {
    rows.push(
      row('Printer', shown(p.state)),
      row('Prints received', `${count(p.prints)}, ${formatBytes(p.bytes)}`),
    );
  }
  const f = part(d.folder);
  if (f) {
    rows.push(
      row('Folder', shown(f.state)),
      row('Files opened / folders listed', `${count(f.files)} / ${count(f.folders)}`),
      row('Read from the folder', formatBytes(f.bytes)),
    );
  }
  return rows;
}

/// Statistics' Sound rows: the state in the visualizer's words
/// (soundVisualState), the last block's format, the audio bytes received
/// and their rate, the blocks played, dropped and why, and played faster
/// or slower, how often the queue ran dry and the longest gap heard, the lead
/// buffered, the lead aimed for and how late blocks came, and the level
/// now (docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md, 4).
function soundRows(sound, rates) {
  const received = formatBytes(sound.bytes);
  const rate = rates && received !== '—' && Number.isFinite(rates.sound) ? `${received}, ${rateWords(rates.sound)}` : received;
  return [
    row('State', shown(sound.state)),
    row('Format', soundFormatText(sound.codec, sound.rate, sound.channels, sound.bits)),
    row('Received', rate),
    row('Blocks played', count(sound.played)),
    row('Blocks dropped', droppedText(sound.dropped)),
    row('Played faster', count(sound.faster)),
    row('Played slower', count(sound.slower)),
    row('Ran dry', dryText(sound.dry, sound.longestGapMs, sound.silentMs)),
    row('Buffered', msText(sound.bufferedMs)),
    row('Target', soundTargetText(sound.targetMs, sound.whole)),
    row('Arriving late', soundLateText(sound.lateMs)),
    row('Level', levelText(sound.levelL, sound.levelR, sound.channels)),
  ];
}

/// A lead in whole ms, or a dash for none known.
function msText(ms) {
  return Number.isFinite(ms) && ms >= 0 ? `${Math.round(ms)} ms` : '—';
}

/// How often the queue ran dry, the silence the gaps left in all where it
/// is known (docs/design/2026-12-11-a-paste-that-cuts-the-sound.md), and the
/// longest.
function dryText(dry, longestMs, silentMs) {
  if (!Number.isInteger(dry) || dry < 0) return '—';
  if (!(dry > 0 && Number.isFinite(longestMs) && longestMs >= 1)) return String(dry);
  if (!(Number.isFinite(silentMs) && silentMs >= 1)) return `${dry}, the longest ${Math.round(longestMs)} ms`;
  // One gap is its own longest.
  return dry === 1 ? `1, ${Math.round(silentMs)} ms of silence` : `${dry}, ${Math.round(silentMs)} ms of silence, the longest ${Math.round(longestMs)} ms`;
}

/// The lead the queue aims for: fixed with Keep sound whole off, grown
/// over the lookahead by sound that came late.
function soundTargetText(ms, whole) {
  if (!Number.isFinite(ms) || ms < 0) return '—';
  const t = Math.round(ms);
  if (whole === false) return `${t} ms, fixed`;
  return t > AUDIO_LOOKAHEAD_SHOWN_MS ? `${t} ms, grown by late sound` : `${t} ms`;
}
/// input.mjs's AUDIO_LOOKAHEAD_MS, the target's floor, as Statistics says
/// it (store.mjs imports nothing of input.mjs; held to it by a test).
export const AUDIO_LOOKAHEAD_SHOWN_MS = 150;

/// How late blocks came over the last 20 s, over the least late.
function soundLateText(ms) {
  if (!Number.isFinite(ms) || ms < 0) return '—';
  return ms < 1 ? 'On time' : `up to ${Math.round(ms)} ms in the last 20 s`;
}

/// A block's format: Opus's or PCM's depth, the rate in kHz and the
/// channels, or a dash before a block has come.
function soundFormatText(codec, rate, channels, bits) {
  if (!Number.isFinite(rate) || rate <= 0 || !Number.isInteger(channels) || channels <= 0) return '—';
  const tail = `${Number((rate / 1000).toFixed(2))} kHz, ${channels} channel${channels === 1 ? '' : 's'}`;
  if (codec === 'opus') return `Opus, ${tail}`;
  return Number.isInteger(bits) && bits > 0 ? `PCM ${bits}-bit, ${tail}` : `PCM, ${tail}`;
}

/// The blocks dropped, and why, each reason with any.
function droppedText(dropped) {
  if (!dropped || typeof dropped !== 'object') return '—';
  const reasons = [['shed', 'to catch up'], ['quiet', 'in quiet stretches'], ['held', 'held by the browser'], ['refused', 'refused by the browser']]
    .map(([key, words]) => [Number.isInteger(dropped[key]) && dropped[key] > 0 ? dropped[key] : 0, words]);
  const total = reasons.reduce((n, [k]) => n + k, 0);
  if (!total) return '0';
  return `${total}: ` + reasons.filter(([k]) => k > 0).map(([k, words]) => `${k} ${words}`).join(', ');
}

/// The level now: left and right, or the one channel's, in dBFS.
function levelText(left, right, channels) {
  const l = valueWords(left, 'db');
  if (l === '—') return '—';
  const r = valueWords(right, 'db');
  if (channels === 1 || r === '—') return l;
  return `${l} left, ${r} right`;
}

/// Statistics' pointer rows, when the page hands the pointer's numbers:
/// the buttons held, where the last move went on the desktop, the events
/// handled late, the moves (and their rate), wheel steps and presses sent,
/// and on a touch screen, where `gesture` is given, the last gesture.
function pointerRows(pointer, rates) {
  if (!pointer || typeof pointer !== 'object' || Array.isArray(pointer)) return [];
  const moves = count(pointer.moves);
  const rows = [
    row('Held buttons', Array.isArray(pointer.held) ? (pointer.held.length ? pointer.held.join(', ') : 'none') : '—'),
    row('Pointer', pointerText(pointer.x, pointer.y, pointer.width, pointer.height)),
    row('Pointer handled late', lateKeysText(pointer.late)),
    row('Moves sent', rates && moves !== '—' && Number.isFinite(rates.moves) ? `${moves}, ${Math.round(rates.moves)} a second` : moves),
    row('Wheel steps sent', count(pointer.wheel)),
    row('Presses sent', pressesText(pointer.presses, pointer.lastPressAgoMs)),
  ];
  if ('gesture' in pointer) rows.push(row('Last gesture', typeof pointer.gesture === 'string' && pointer.gesture ? pointer.gesture : 'None yet'));
  return rows;
}

/// The button presses sent and how long ago the last went, to a tenth of a
/// second under a minute (docs/design/2026-11-10-sound-and-pointer-numbers.md,
/// 13): a Send of Statistics just after a click that did nothing reads it
/// as that click, which a count alone would not say.
function pressesText(presses, agoMs) {
  if (!Number.isInteger(presses) || presses < 0) return '—';
  if (!presses || typeof agoMs !== 'number' || !Number.isFinite(agoMs) || agoMs < 0) return String(presses);
  const ago = agoMs < 60_000 ? `${(Math.floor(agoMs / 100) / 10).toFixed(1)} s` : formatDuration(agoMs);
  return `${presses}, the last ${ago} ago`;
}

/// Where the last move went: the desktop's pixel, and the desktop it is on
/// where that is known.
function pointerText(x, y, width, height) {
  if (!Number.isFinite(x) || !Number.isFinite(y)) return '—';
  const at = `${Math.round(x)}, ${Math.round(y)}`;
  return Number.isFinite(width) && Number.isFinite(height) ? `${at} on ${width} × ${height}` : at;
}

/// The most bytes of one line the page sends to the proxy's journal: the
/// proxy's `NOTE_MAX_BYTES`, to which the wasm's `debug_line` cuts a longer
/// one at a character boundary
/// (docs/design/2026-10-28-debug-lines-to-the-proxy.md). The proxy's
/// grammar test holds this copy to its constant.
export const DEBUG_LINE_BYTES = 300;

/// Statistics as lines for the proxy's journal, sent at the pane's Send
/// (docs/design/2026-10-30-test-automation.md, M1), so a phone's numbers
/// need no screenshot: one line a section, its title in lower case, then
/// its rows as `key value` in the pane's order with `; ` between them, a
/// row the pane marks as a warning ending ` [warn]`, so the journal says
/// what the pane says and nothing else. A section whose rows do not fit
/// one line of `maxBytes` (UTF-8) goes on under its own title again, no
/// row parted; a row longer than a line by itself is sent as it is, for
/// the sender to cut. A section without rows writes no line. Anything that
/// is not a list of sections, or a row without a key, is passed over.
export function statisticsLines(groups, maxBytes = DEBUG_LINE_BYTES) {
  const encoder = new TextEncoder();
  const bytes = (text) => encoder.encode(text).length;
  const lines = [];
  for (const group of Array.isArray(groups) ? groups : []) {
    if (!group || typeof group !== 'object' || typeof group.title !== 'string' || !Array.isArray(group.rows)) continue;
    const prefix = group.title.toLowerCase() + ': ';
    let line = '';
    for (const r of group.rows) {
      if (!r || typeof r !== 'object' || typeof r.key !== 'string') continue;
      const item = r.key + ' ' + (typeof r.value === 'string' ? r.value : '—') + (r.warn ? ' [warn]' : '');
      const joined = line ? line + '; ' + item : prefix + item;
      if (line && bytes(joined) > maxBytes) {
        lines.push(line);
        line = prefix + item;
      } else {
        line = joined;
      }
    }
    if (line) lines.push(line);
  }
  return lines;
}

/// How often Statistics' stream sends a line while it is on.
export const STREAM_EVERY_MS = 5000;

/// The lines the proxy's journal takes from a page in one session, the
/// proxy's `MAX_DEBUG_LINES` (held to it by the proxy's grammar test), which
/// the page counts against so a stream stops itself and says why rather
/// than going on unheard (docs/design/2026-10-30-test-automation.md, 1b).
export const DEBUG_LINES_A_SESSION = 200;

/// The stream's line: the numbers that move, as the pane says them, in the
/// order of the pane. `state` is `statisticsState()`'s, `rates`
/// `numbersRate`'s over the stream's own interval or null before one has
/// passed; a number not known is left out, the line never empty.
///
/// A session that asked for sound ends the line with the sound's numbers
/// (the maintainer's ask of 2026-11-24, after a large paste whose cost to
/// the sound could not be read off the pane's totals afterwards): the
/// blocks played, those dropped and why, how often the queue ran dry, each
/// a total, so that two lines say what the time between them cost, and
/// the lead buffered now. The line stays within `maxBytes` (UTF-8): where
/// the reasons would take it past, the dropped blocks are said by their
/// count alone.
export function streamLine(state, rates, maxBytes = DEBUG_LINE_BYTES) {
  // What gives way first: the dropped blocks' reasons, then what Keep sound
  // whole adds to the sound, then the round trip to the proxy.
  const levels = [{ reasons: true, more: true, path: true }, { reasons: false, more: true, path: true },
    { reasons: false, more: false, path: true }, { reasons: false, more: false, path: false }];
  let line = '';
  for (const level of levels) {
    line = streamLineWith(state, rates, level);
    if (new TextEncoder().encode(line).length <= maxBytes) break;
  }
  return line;
}

function streamLineWith(state, rates, { reasons, more, path }) {
  const s = state && typeof state === 'object' ? state : {};
  const r = rates && typeof rates === 'object' ? rates : null;
  const parts = [];
  const pictures = picturesText(s.frames, s.dropped, r && r.pictures);
  if (pictures !== '—') parts.push(pictures);
  if (typeof s.decodeMs === 'number' && Number.isFinite(s.decodeMs)) parts.push('decode ' + s.decodeMs.toFixed(1) + ' ms');
  if (r && Number.isFinite(r.in)) parts.push('received ' + formatBytes(r.in) + ' a second');
  if (r && Number.isFinite(r.out)) parts.push('sent ' + formatBytes(r.out) + ' a second');
  if (Number.isFinite(Number(s.queuedBytes)) && s.queuedBytes !== undefined && s.queuedBytes !== null) parts.push('queued ' + formatBytes(s.queuedBytes));
  // Two lines say how many presses went between them, so a click that did
  // nothing can be found in the stream
  // (docs/design/2026-11-10-sound-and-pointer-numbers.md, 13).
  const presses = s.pointer && typeof s.pointer === 'object' ? s.pointer.presses : undefined;
  if (Number.isInteger(presses) && presses >= 0) parts.push(`presses ${presses}`);
  // It crosses in the stream with the picture, so it says how far behind
  // the connection is (docs/design/2026-12-03-sound-whole-on-a-shaky-connection.md, 4).
  const proxy = path ? roundTripRows(s.pathRoundTrip, null)[0] : undefined;
  if (proxy) parts.push('round trip to the proxy ' + proxy.value);
  const sound = streamSound(s.sound, reasons, more);
  if (sound) parts.push(sound);
  return 'stats: ' + (parts.length ? parts.join('; ') : 'nothing yet');
}

/// The sound's part of the stream's line, in the pane's words for each
/// number, or nothing for a session without sound or with none known yet;
/// with `more`, also the blocks played faster and slower, the silence the
/// gaps left and the longest, the target and how late blocks came.
function streamSound(sound, reasons, more) {
  if (!sound || typeof sound !== 'object' || Array.isArray(sound)) return '';
  const parts = [];
  if (Number.isFinite(sound.played)) parts.push(`${sound.played} played`);
  const dropped = droppedText(sound.dropped);
  if (dropped !== '—') parts.push('dropped ' + (reasons ? dropped : dropped.split(':')[0]));
  if (more && Number.isInteger(sound.faster) && sound.faster > 0) parts.push(`played faster ${sound.faster}`);
  if (more && Number.isInteger(sound.slower) && sound.slower > 0) parts.push(`played slower ${sound.slower}`);
  const dry = more ? dryText(sound.dry, sound.longestGapMs, sound.silentMs) : Number.isFinite(sound.dry) ? String(sound.dry) : '—';
  if (dry !== '—') parts.push(`ran dry ${dry}`);
  if (Number.isFinite(sound.bufferedMs) && sound.bufferedMs >= 0) parts.push(`buffered ${Math.round(sound.bufferedMs)} ms`);
  if (more) {
    const target = soundTargetText(sound.targetMs, sound.whole);
    if (target !== '—') parts.push(`target ${target}`);
    if (Number.isFinite(sound.lateMs) && sound.lateMs >= 1) parts.push(`late up to ${Math.round(sound.lateMs)} ms`);
  }
  return parts.length ? 'sound ' + parts.join('; ') : '';
}

/// What the stream does at a tick, by how many debug lines the page has
/// sent on this socket: `line` while there is room for this line and the
/// stop line after it, `last` for the one line left, which says why the
/// stream stops, and `stopped` when the room is used.
export function streamStep(sent, cap = DEBUG_LINES_A_SESSION) {
  const n = Number.isFinite(sent) && sent > 0 ? Math.floor(sent) : 0;
  if (n >= cap) return 'stopped';
  return n === cap - 1 ? 'last' : 'line';
}

/// The stream's last line, sent in the room the page keeps for it.
export function streamStopLine(cap = DEBUG_LINES_A_SESSION) {
  return `stats: stopped, the server's log takes ${cap} lines a session`;
}

/// The pictures shown, a second once measured, and how many were skipped,
/// as far as each is known.
function picturesText(frames, dropped, rate) {
  const parts = [];
  if (Number.isFinite(frames)) parts.push(`${frames} shown`);
  if (Number.isFinite(rate)) parts.push(`${Math.round(rate)} a second`);
  if (Number.isFinite(dropped) && dropped > 0) parts.push(`${dropped} skipped`);
  return parts.length ? parts.join(', ') : '—';
}

/// A list of codec names as the page holds it, `, ` between them, as its
/// names; anything that is no text is none.
function codecNames(list) {
  return typeof list === 'string' && list ? list.split(',').map((c) => c.trim()).filter(Boolean) : [];
}

/// Every stream H.264 (an avc1 codec string, WebCodecs' AVC registration)
/// is said so, with the strings; anything else as the decoder was
/// configured with it. After them the codecs of the pictures core painted
/// itself, `bitmapCodecs`, in the names core gives them
/// (`picture_codecs()`): a session drawn in those alone names those alone.
function codecText(codec, bitmapCodecs) {
  const codecs = codecNames(codec);
  const decoded = !codecs.length ? [] : [codecs.every((c) => c.startsWith('avc1')) ? `H.264 (${codecs.join(', ')})` : codecs.join(', ')];
  const all = [...decoded, ...codecNames(bitmapCodecs)];
  return all.length ? all.join(', ') : '—';
}

/// The pictures a session has shown: the ones decoded here (`decoded`, the
/// H.264 pictures the page's decoders drew) and the ones core painted
/// itself (`painted`, the wasm's `pictures_painted()`: a frame of bitmaps
/// each), together, each as far as it is a count; `undefined` when neither
/// is. Statistics' and Monitor's Pictures and the end note's are this
/// (SC-18 of docs/audit/2026-11-16-server-compatibility.md: a session
/// drawn in bitmap codecs read 0 shown).
export function picturesShown(decoded, painted) {
  const counts = [decoded, painted].filter((n) => Number.isFinite(n) && n >= 0);
  return counts.length ? counts.reduce((sum, n) => sum + n, 0) : undefined;
}

/// The clipboard group (docs/design/2026-09-28-clipboard.md, "What the page
/// shows"). `c` is `{ channel, auto, direction, controls }`, the
/// session's, `channel` whether its login got the channel it asked for
/// (the wasm's report, `clipboardChannelReport`), the counts
/// `clipboardTally` keeps, and `writes`, `remoteWrites`' counts. The
/// channel row comes first, since a session that asked and got none shares
/// nothing whatever the rows after it say. Counts, sizes and the modes
/// only: every field is read as a count, as bytes, or from a closed set, so
/// a text handed in under any name is never shown (CLAUDE.md, Working
/// rules). The one row that warns is the writes', while the browser has
/// refused one, since a remote copy that never reached this computer is
/// what someone opens Statistics to find. Images have rows of their own
/// after the texts' (docs/design/2026-10-17-clipboard-images.md, D7), and
/// their writes warn as the texts' do.
function clipboardRows(c) {
  const w = c.writes && typeof c.writes === 'object' ? c.writes : {};
  const wi = w.images && typeof w.images === 'object' ? w.images : {};
  // Open and not started: the server has sent no Monitor Ready, as xrdp at
  // its own sign-in window (SC-10 of docs/audit/2026-11-16-server-compatibility.md).
  const open = c.started === false ? 'open, not started by the remote desktop' : 'open';
  const channel = c.channel === true ? open : c.channel === false ? 'none from the server' : '—';
  return [
    row('Channel', channel),
    row('Mode', typeof c.auto === 'boolean' ? (c.auto ? 'automatic (Chrome)' : 'keys') : '—'),
    row('Direction', DIRECTION_NAMES.get(c.direction) || '—'),
    row('Control characters', CLIPBOARD_CONTROLS.includes(c.controls) ? c.controls : '—'),
    row('Largest text', CLIPBOARD_LIMITS.includes(c.limit) ? `${c.limit} MiB` : '—'),
    row('Offers', `${count(c.offersSent)} sent, ${count(c.offersAlreadyThere)} already there,`
      + ` ${count(c.offersAlreadyOffered)} already offered, ${count(c.offersRefused)} refused`),
    row('Texts in', `${count(c.textsIn)}, ${count(c.textsNotCopied)} not copied`),
    row('In / out', `${formatBytes(c.bytesIn)} / ${formatBytes(c.bytesOut)}`),
    row('Writes', `${count(w.made)} made, ${count(w.held)} held, ${count(w.dropped)} dropped,`
      + ` ${count(w.failed)} failed`, w.failed > 0),
    row('Images', `${count(c.imagesIn)} in, ${count(c.imagesOut)} out, ${count(c.imagesAlreadyThere)} already there,`
      + ` ${count(c.imagesAlreadyOffered)} already offered, ${count(c.imagesRefused)} refused,`
      + ` ${count(c.imagesNotCopied)} not copied`),
    row('Image in / out', `${formatBytes(c.imageBytesIn)} / ${formatBytes(c.imageBytesOut)}`),
    row('Image writes', `${count(wi.made)} made, ${count(wi.held)} held, ${count(wi.dropped)} dropped,`
      + ` ${count(wi.failed)} failed`, wi.failed > 0),
    ...autoStepsRows(c.autoSteps),
  ];
}

/// What automatic mode did with each copy made on this computer that it
/// heard of, since the page started, where the page hands its counts
/// (`autoSteps`): whether this browser says when a copy is made here
/// (`clipboardchange`) and whether the page may read the clipboard without
/// asking; the copies heard, and of them those heard while the session was
/// coming back, in a window without the focus, or with no session to offer
/// them to; the reads made, and of them those made once a session was back,
/// refused by the browser, offered, or found to be the page's own write.
/// Counts and outcomes alone, as everything of the clipboard's here.
///
/// For a phone, whose copy made in another app did not reach the remote
/// desktop and where nothing said which of these had not happened (the
/// maintainer, 2026-12-07; docs/design/2026-10-19-reconnect.md, A copy
/// made on the way back): sent with the pane, they say.
function autoStepsRows(a) {
  if (!a || typeof a !== 'object' || Array.isArray(a)) return [];
  const says = typeof a.events === 'boolean' ? (a.events ? 'says when a copy is made here' : 'does not say when a copy is made here') : '—';
  const reading = { granted: 'allowed', prompt: 'not allowed yet', denied: 'blocked' }[a.permission] || 'unknown';
  return [
    row('This browser', `${says}, reading the clipboard ${reading}`),
    row('Copies heard', `${count(a.heard)}, ${count(a.kept)} while reconnecting, ${count(a.unfocused)} without the focus,`
      + ` ${count(a.off)} with no session to offer them to`),
    row('Clipboard reads', `${count(a.read)}, ${count(a.caughtUp)} once reconnected, ${count(a.refused)} refused,`
      + ` ${count(a.offered)} offered, ${count(a.own)} this page's own writes`),
  ];
}

/// The clipboard's counts for Statistics, kept from what `onClipboard`
/// reports (the wasm's `{ kind: 'offer', outcome, bytes, image }`, `{ kind:
/// 'text', text }`, `{ kind: 'image', bytes, ... }` and `{ kind:
/// 'not-copied', reason, bytes }`), plus a paste the page refused itself,
/// which it reports as an offer too large. Images are counted apart from
/// texts, by the size the wasm reports with them, and never by a byte of
/// them; a copy not made is a text's but `unsupported`, which only an image
/// can be (docs/design/2026-10-17-clipboard-images.md, D7). An offer the
/// remote clipboard holds already (`still-offered`) is counted as already
/// offered, neither sent nor refused, since nothing went and the paste is
/// served by the offer made before (docs/design/2026-12-11-an-offer-sent-once.md).
/// `event(ev)` counts one, `counts()` answers them for `statisticsGroups`, and
/// `clear()` starts a new session from nothing. It keeps no text. A
/// delivered one carries no size, so it is sized by `measure`, the wasm's
/// `clipboard_text_bytes`: the page has no size rule of its own (CLAUDE.md,
/// "exists once"), and one it wrote would run low by two bytes a line
/// break, which core sends as CR-LF. A text the measure cannot size is
/// counted with no bytes, since a count must never stop the text's write.
export function clipboardTally({ measure } = {}) {
  const zero = () => ({
    offersSent: 0, offersAlreadyThere: 0, offersAlreadyOffered: 0, offersRefused: 0, textsIn: 0, textsNotCopied: 0,
    bytesIn: 0, bytesOut: 0, imagesIn: 0, imagesOut: 0, imagesAlreadyThere: 0, imagesAlreadyOffered: 0, imagesRefused: 0,
    imagesNotCopied: 0, imageBytesIn: 0, imageBytesOut: 0,
  });
  let c = zero();
  const size = (b) => (Number.isFinite(b) && b > 0 ? b : 0);
  function measured(text) {
    if (typeof measure !== 'function') return 0;
    try {
      return size(measure(text));
    } catch (_) {
      return 0;
    }
  }
  return {
    event(ev) {
      if (!ev || typeof ev !== 'object') return;
      if (ev.kind === 'offer' && ev.image === true) {
        if (ev.outcome === 'sent') {
          c.imagesOut++;
          c.imageBytesOut += size(ev.bytes);
        } else if (ev.outcome === 'already-there') {
          c.imagesAlreadyThere++;
        } else if (ev.outcome === 'still-offered') {
          c.imagesAlreadyOffered++;
        } else {
          c.imagesRefused++;
        }
      } else if (ev.kind === 'image') {
        c.imagesIn++;
        c.imageBytesIn += size(ev.bytes);
      } else if (ev.kind === 'not-copied' && ev.reason === 'unsupported') {
        c.imagesNotCopied++;
      } else if (ev.kind === 'offer') {
        if (ev.outcome === 'sent') {
          c.offersSent++;
          c.bytesOut += size(ev.bytes);
        } else if (ev.outcome === 'already-there') {
          c.offersAlreadyThere++;
        } else if (ev.outcome === 'still-offered') {
          c.offersAlreadyOffered++;
        } else if (ev.outcome !== 'given-up') {
          // A large text given up for a newer offer was refused by nothing:
          // the newer one is counted by its own outcome.
          c.offersRefused++;
        }
      } else if (ev.kind === 'text') {
        c.textsIn++;
        if (typeof ev.text === 'string') c.bytesIn += measured(ev.text);
      } else if (ev.kind === 'not-copied') {
        c.textsNotCopied++;
      }
    },
    counts() {
      return { ...c };
    },
    clear() {
      c = zero();
    },
  };
}

/// How much each of a session's counts grew a second between two readings
/// `{ at, bytesIn, bytesOut, frames }` (`at` in ms): `{ in, out, pictures }`,
/// or undefined when it cannot be said, with one reading, no time between
/// them, a count not measured, or one that went down, as the pictures do
/// when a redirect's decoders start over.
/// How much a count grew a second from `a` to `b` over `seconds`, or NaN
/// for a count not measured or one that went down: the one rule Statistics'
/// rates and Monitor's share.
function growth(a, b, seconds) {
  if ((typeof a !== 'number' && typeof a !== 'bigint') || (typeof b !== 'number' && typeof b !== 'bigint')) return NaN;
  const d = Number(b) - Number(a);
  return d >= 0 ? d / seconds : NaN;
}

export function numbersRate(before, after) {
  if (!before || !after) return undefined;
  const seconds = (after.at - before.at) / 1000;
  if (!(seconds > 0)) return undefined;
  const grew = (a, b) => growth(a, b, seconds);
  const rate = { in: grew(before.bytesIn, after.bytesIn), out: grew(before.bytesOut, after.bytesOut), pictures: grew(before.frames, after.frames) };
  if (!Object.values(rate).every(Number.isFinite)) return undefined;
  // The sound's bytes and the moves sent, each where both readings have it
  // (docs/design/2026-11-10-sound-and-pointer-numbers.md), saying nothing of
  // the rest.
  const sound = grew(before.soundBytes, after.soundBytes);
  if (Number.isFinite(sound)) rate.sound = sound;
  const moves = grew(before.moves, after.moves);
  if (Number.isFinite(moves)) rate.moves = moves;
  return rate;
}

/// A rate in bytes a second as the page writes one, in Statistics' rows and
/// over Monitor's charts alike: `formatBytes`'s words and "a second", or a
/// dash for a rate not measured.
export function rateWords(rate) {
  return typeof rate === 'number' && Number.isFinite(rate) && rate >= 0 ? `${formatBytes(rate)} a second` : '—';
}

// ── Monitor (docs/design/2026-11-04-monitor.md) ────────────────────────────
/// How long Monitor's readings are kept: its minute, the half second the
/// newest point is drawn late, and the second a rate is measured over.
export const MONITOR_KEEP_MS = 62_000;
/// The minute Monitor's charts show, and how late the newest point is
/// drawn, so it enters from the right edge rather than appearing at it.
export const MONITOR_WINDOW_MS = 60_000;
export const MONITOR_DELAY_MS = 500;

const countOf = (v) => {
  if (typeof v !== 'number' && typeof v !== 'bigint') return NaN;
  const n = Number(v);
  return Number.isFinite(n) && n >= 0 ? n : NaN;
};

/// `samples` with one more reading of the session, `{ at, bytesIn, bytesOut,
/// frames, dropped, queued, decodeMs, soundBytes, soundPlayed, soundDropped,
/// buffered, levelL, levelR, moves }` (`at` in ms, `bytes_in` a bigint), kept
/// as `{ at, in, out, frames, dropped, queued, decode, sound, played,
/// soundDropped, buffered, levelL, levelR, moves }` in numbers, a value not
/// measured null (the sound's and the pointer's:
/// docs/design/2026-11-10-sound-and-pointer-numbers.md), those older than MONITOR_KEEP_MS before it
/// dropped. A reading without both byte totals, or no later than the last,
/// changes nothing; one whose total went down is a new session's, and the
/// readings start over with it.
export function monitorTake(samples, reading) {
  const kept = Array.isArray(samples) ? samples : [];
  if (!reading || typeof reading !== 'object' || !Number.isFinite(reading.at)) return kept;
  const value = (v) => { const n = countOf(v); return Number.isFinite(n) ? n : null; };
  const next = { at: reading.at, in: countOf(reading.bytesIn), out: countOf(reading.bytesOut),
    frames: value(reading.frames), dropped: value(reading.dropped), queued: value(reading.queued), decode: value(reading.decodeMs),
    sound: value(reading.soundBytes), played: value(reading.soundPlayed), soundDropped: value(reading.soundDropped),
    buffered: value(reading.buffered), levelL: value(reading.levelL), levelR: value(reading.levelR), moves: value(reading.moves) };
  if (!Number.isFinite(next.in) || !Number.isFinite(next.out)) return kept;
  const last = kept[kept.length - 1];
  if (last && next.at <= last.at) return kept;
  if (last && (next.in < last.in || next.out < last.out)) return [next];
  const from = next.at - MONITOR_KEEP_MS;
  const out = kept.filter((r) => r.at >= from);
  out.push(next);
  return out;
}

/// Each reading's point, `{ at, in, out, pictures, skipped, queued, decode,
/// sound, played, soundDropped, buffered, levelL, levelR, moves }`: bytes,
/// pictures shown and skipped, the sound's bytes and blocks played and
/// dropped, and the moves sent, each a second over the latest reading a
/// second or more before it, by numbersRate's rule (growth), and the queue,
/// the decode time, the sound's lead and its levels as read; a series not measured, or a count
/// that went down (the pictures at a redirect), null there. A reading with
/// none that far back has no point yet.
export function monitorRates(samples) {
  const kept = Array.isArray(samples) ? samples : [];
  const rates = [];
  let j = -1;
  for (let i = 0; i < kept.length; i++) {
    while (j + 1 < i && kept[i].at - kept[j + 1].at >= 1000) j++;
    if (j < 0 || kept[i].at - kept[j].at < 1000) continue;
    const [a, b] = [kept[j], kept[i]];
    const seconds = (b.at - a.at) / 1000;
    const grew = (key) => { const g = a[key] === null || b[key] === null ? NaN : growth(a[key], b[key], seconds); return Number.isFinite(g) ? g : null; };
    const at = { at: b.at, in: grew('in'), out: grew('out'), pictures: grew('frames'), skipped: grew('dropped'), queued: b.queued ?? null, decode: b.decode ?? null,
      sound: grew('sound'), played: grew('played'), soundDropped: grew('soundDropped'),
      buffered: b.buffered ?? null, levelL: b.levelL ?? null, levelR: b.levelR ?? null, moves: grew('moves') };
    if (at.in !== null && at.out !== null) rates.push(at);
  }
  return rates;
}

/// `events` with one more `{ at, value }` that happened at a moment of its
/// own (a round trip the remote desktop reported, a key a picture
/// answered), kept in time order, those older than MONITOR_KEEP_MS before
/// the newest dropped. A value or a moment not measured changes nothing.
export function monitorEvents(events, event) {
  const kept = Array.isArray(events) ? events : [];
  if (!event || typeof event !== 'object' || !Number.isFinite(event.at) || !(Number.isFinite(event.value) && event.value >= 0)) return kept;
  const out = kept.concat([{ at: event.at, value: event.value }]).sort((x, y) => x.at - y.at);
  const from = out[out.length - 1].at - MONITOR_KEEP_MS;
  return out.filter((e) => e.at >= from);
}

/// How long a key waits for a picture to answer it before it is forgotten,
/// a key that changed nothing on the remote desktop.
export const KEY_PICTURE_MAX_MS = 5000;

/// The keys waiting for a picture with one more pressed at `at` (the
/// browser's own time of the press), at most 64, the oldest let go.
export function keyPressed(waiting, at) {
  const kept = Array.isArray(waiting) ? waiting : [];
  if (!Number.isFinite(at)) return kept;
  return kept.concat([at]).slice(-64);
}

/// A picture at `at` answers every key waiting: `{ answered, waiting }`,
/// each answered key `{ at: its press, value: how long until the picture }`,
/// a key KEY_PICTURE_MAX_MS or more old forgotten, unanswered.
export function keysAnswered(waiting, at) {
  const kept = Array.isArray(waiting) ? waiting : [];
  return { answered: kept.filter((k) => at - k < KEY_PICTURE_MAX_MS && at >= k).map((k) => ({ at: k, value: at - k })), waiting: [] };
}

const RATE_UNITS = ['B', 'KiB', 'MiB', 'GiB', 'TiB'];

/// A chart's scale for rates up to `max` bytes a second: `{ top, ticks }`,
/// each tick `{ value, text }` above 0, the last at the top. The steps are
/// 1, 2, 2.5 or 5 times a power of ten in the unit formatBytes would print
/// `max` in, two to four of them; a top of 1024 or more of its unit is said
/// in the next. Nothing measured, or nothing at all, is a 1 KiB scale.
export function rateScale(max) {
  const m = typeof max === 'number' && Number.isFinite(max) && max > 0 ? max : 1024;
  let unit = 0;
  while (m >= 1024 ** (unit + 1) && unit < RATE_UNITS.length - 1) unit++;
  for (;;) {
    const size = 1024 ** unit;
    const v = m / size;
    const rough = v / 3;
    const mag = 10 ** Math.floor(Math.log10(rough));
    const norm = rough / mag;
    const step = (norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 2.5 ? 2.5 : norm <= 5 ? 5 : 10) * mag;
    const n = Math.ceil(v / step - 1e-9);
    const top = n * step;
    if (top >= 1024 && unit < RATE_UNITS.length - 1) { unit++; continue; }
    const ticks = [];
    for (let k = 1; k <= n; k++) {
      const inUnit = Number((k * step).toFixed(6));
      ticks.push({ value: inUnit * size, text: `${inUnit} ${RATE_UNITS[unit]}` });
    }
    return { top: ticks[ticks.length - 1].value, ticks };
  }
}

/// A chart's scale for values up to `max` of `kind`: 'bytes' (a rate or a
/// size) as rateScale, 'ms' and 'count' on decimal steps of 1, 2, 2.5 or 5
/// times a power of ten, two to four of them, with nothing measured a
/// floor of 100 ms or 10.
export function valueScale(max, kind) {
  if (kind === 'bytes') return rateScale(max);
  // A level, its whole range whatever the minute's most, so a quiet minute
  // is drawn low rather than stretched to the top.
  if (kind === 'db') return { top: LEVEL_FLOOR_DB, ticks: [20, 40, 60].map((value) => ({ value, text: `${value - LEVEL_FLOOR_DB} dB` })) };
  const floor = kind === 'ms' ? 100 : 10;
  const v = typeof max === 'number' && Number.isFinite(max) && max > 0 ? max : floor;
  const rough = v / 3;
  const mag = 10 ** Math.floor(Math.log10(rough));
  const norm = rough / mag;
  const step = (norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 2.5 ? 2.5 : norm <= 5 ? 5 : 10) * mag;
  const n = Math.ceil(v / step - 1e-9);
  const ticks = [];
  for (let k = 1; k <= n; k++) {
    const value = Number((k * step).toFixed(6));
    ticks.push({ value, text: kind === 'ms' ? `${value} ms` : `${value}` });
  }
  return { top: ticks[ticks.length - 1].value, ticks };
}

/// A value as the page writes one of `kind`: 'rate' bytes a second, 'bytes'
/// a size, 'ms' milliseconds (one decimal under 10), 'count' a count a
/// second; a dash for one not measured.
export function valueWords(value, kind) {
  if (typeof value !== 'number' || !Number.isFinite(value) || value < 0) return '—';
  if (kind === 'bytes') return formatBytes(value);
  if (kind === 'ms') return value < 10 ? `${value.toFixed(1)} ms` : `${Math.round(value)} ms`;
  if (kind === 'count') return `${Math.round(value)} a second`;
  if (kind === 'db') return value > 0 ? `${Math.round(Math.min(value, LEVEL_FLOOR_DB) - LEVEL_FLOOR_DB) || 0} dB` : 'Silence';
  return rateWords(value);
}

/// How far below full scale a sound level is drawn: Monitor keeps a level
/// as its height above -60 dBFS, so its charts, which draw a value from 0
/// up, hold it (docs/design/2026-11-10-sound-and-pointer-numbers.md, 2).
export const LEVEL_FLOOR_DB = 60;

/// A level in dBFS as Monitor keeps it: its height above -LEVEL_FLOOR_DB,
/// 0 at or under the floor (silence, -Infinity, included) and
/// LEVEL_FLOOR_DB at full scale or over; null for one not measured.
export function levelAboveFloor(db) {
  if (typeof db !== 'number' || Number.isNaN(db)) return null;
  return Math.max(0, Math.min(LEVEL_FLOOR_DB, db + LEVEL_FLOOR_DB));
}

/// The chart's points for `key` ('in' or 'out') of `rates`, `[x, y]` in a
/// `width` by `height` box whose right edge is `now` less the half second
/// the newest is drawn late and whose left edge the minute before: from
/// the last point at or left of the box's left edge to the newest, each held to the box's
/// top, `top` bytes a second.
export function monitorLine(rates, key, { now, width, height, top }) {
  const list = (Array.isArray(rates) ? rates : []).filter((r) => Number.isFinite(r[key]));
  const right = now - MONITOR_DELAY_MS;
  const x = (at) => width * (1 - (right - at) / MONITOR_WINDOW_MS);
  let first = 0;
  for (let i = 0; i < list.length; i++) if (x(list[i].at) <= 0) first = i;
  return list.slice(first).map((r) => [x(r.at), height * (1 - Math.min(r[key], top) / top)]);
}

/// A curve through `points` (`[x, y]`, x rising) as path commands, `['M',
/// x, y]` then `['C', c1x, c1y, c2x, c2y, x, y]` a point: a cubic Hermite
/// curve whose slopes are Fritsch and Carlson's, so each piece stays
/// between its two points (monotone), flat at a peak or a trough, and a
/// rate is never drawn past what was measured.
export function monotonePath(points) {
  const p = Array.isArray(points) ? points : [];
  if (!p.length) return [];
  const out = [['M', p[0][0], p[0][1]]];
  if (p.length === 1) return out;
  const n = p.length;
  const d = [];
  for (let i = 0; i < n - 1; i++) d.push((p[i + 1][1] - p[i][1]) / (p[i + 1][0] - p[i][0]));
  const m = new Array(n);
  m[0] = d[0];
  m[n - 1] = d[n - 2];
  for (let i = 1; i < n - 1; i++) m[i] = d[i - 1] * d[i] <= 0 ? 0 : (d[i - 1] + d[i]) / 2;
  for (let i = 0; i < n - 1; i++) {
    if (d[i] === 0) { m[i] = 0; m[i + 1] = 0; continue; }
    const a = m[i] / d[i], b = m[i + 1] / d[i];
    // Slopes past three times the secant's would swing past a point.
    const h = a * a + b * b;
    if (h > 9) { const t = 3 / Math.sqrt(h); m[i] = t * a * d[i]; m[i + 1] = t * b * d[i]; }
  }
  for (let i = 0; i < n - 1; i++) {
    const [x0, y0] = p[i], [x1, y1] = p[i + 1];
    const dx = (x1 - x0) / 3;
    out.push(['C', x0 + dx, y0 + m[i] * dx, x1 - dx, y1 - m[i + 1] * dx, x1, y1]);
  }
  return out;
}

/// The height of a `monotonePath` curve at `x`, or undefined past its
/// ends: each piece's control points sit at thirds of its width, so x is
/// linear in the curve's parameter and the height is the cubic's at
/// `(x - x0) / (x1 - x0)`. The crosshair's dots ride the line by it.
export function pathYAt(path, x) {
  const p = Array.isArray(path) ? path : [];
  if (!p.length || !Number.isFinite(x)) return undefined;
  if (p.length === 1) return x === p[0][1] ? p[0][2] : undefined;
  for (let i = 1; i < p.length; i++) {
    const [x0, y0] = p[i - 1][0] === 'M' ? [p[i - 1][1], p[i - 1][2]] : [p[i - 1][5], p[i - 1][6]];
    const [, , c1y, , c2y, x1, y1] = p[i];
    if (x < x0 || x > x1) continue;
    const t = x1 === x0 ? 0 : (x - x0) / (x1 - x0);
    const u = 1 - t;
    return u * u * u * y0 + 3 * u * u * t * c1y + 3 * u * t * t * c2y + t * t * t * y1;
  }
  return undefined;
}

/// The clock times under a chart: `{ at, x }`, `at` in epoch ms on whole
/// steps of the clock and `x` across `width`, for a window of `windowMs`
/// ending at `rightWall`. The step is the first of 5, 10, 15, 30 and 60
/// seconds that leaves `minGap` between two labels, or a minute when none
/// does; the ticks slide left as time passes, as the line does.
export function timeTicks(rightWall, windowMs, width, minGap) {
  if (!Number.isFinite(rightWall) || !(windowMs > 0) || !(width > 0)) return [];
  const steps = [5000, 10_000, 15_000, 30_000, 60_000];
  const step = steps.find((s) => (s / windowMs) * width >= minGap) || steps[steps.length - 1];
  const left = rightWall - windowMs;
  const ticks = [];
  for (let at = Math.floor(left / step) * step + step; at <= rightWall; at += step) {
    if (at > left) ticks.push({ at, x: width * (1 - (rightWall - at) / windowMs) });
  }
  return ticks;
}

/// How old the remote desktop's last round trip may be and still be drawn
/// as the round trip now: grd reports about once a second while what it
/// measures comes back (docs/design/2026-11-04-monitor.md).
export const RTT_QUIET_MS = 2500;
/// How far apart grd's measurements may be: a ping every 70 ms or 700 ms,
/// so the oldest it waits for has waited at least the silence less this.
export const RTT_MEASURE_EVERY_MS = 1000;

/// The Round trip chart's line from the last report to the moment `at`
/// (the chart's right edge): `{ waiting, rising, value, since, points }`,
/// `points` the tail's corners `{ at, value }` from the last report on, or
/// undefined with no report. A report RTT_QUIET_MS old or less is held flat
/// to `at`. Older, the server is waiting for what it measured: while it
/// still asks (`measuring`, its round-trip requests still coming), the round
/// trip now is at least the silence less RTT_MEASURE_EVERY_MS, rising from
/// where that passes the last value (`rising`); with no request coming
/// either, the last value held. grd reports only what comes back in time,
/// so during a stall toward it the line would otherwise stop where the
/// stall begins (measured on testhost 2026-11-04: requests every 0.7 s even
/// idle, a report every 1.4 s, and during a stall the requests went on and
/// the reports stopped).
export function roundTripTail(events, at, measuring) {
  const list = Array.isArray(events) ? events : [];
  const last = list[list.length - 1];
  if (!last) return undefined;
  const since = at - last.at;
  const from = { at: last.at, value: last.value };
  if (!(since > 0)) return { waiting: false, rising: false, value: last.value, since, points: [from] };
  if (since <= RTT_QUIET_MS) return { waiting: false, rising: false, value: last.value, since, points: [from, { at, value: last.value }] };
  if (measuring !== true) return { waiting: true, rising: false, value: last.value, since, points: [from, { at, value: last.value }] };
  const value = Math.max(last.value, since - RTT_MEASURE_EVERY_MS);
  const kneeAt = last.at + last.value + RTT_MEASURE_EVERY_MS;
  const points = kneeAt < at ? [from, { at: kneeAt, value: last.value }, { at, value }] : [from, { at, value }];
  return { waiting: true, rising: true, value, since, points };
}

/// The rate nearest the moment `at`, for the crosshair, or undefined.
export function nearestRate(rates, at) {
  let best;
  for (const r of Array.isArray(rates) ? rates : []) {
    if (!best || Math.abs(r.at - at) < Math.abs(best.at - at)) best = r;
  }
  return best;
}

/// The most `key` reached since `since`, or undefined with no rate then.
export function monitorPeak(rates, key, since) {
  let most;
  for (const r of Array.isArray(rates) ? rates : []) if (r.at >= since && Number.isFinite(r[key]) && !(most >= r[key])) most = r[key];
  return most;
}

/// How long ago the crosshair's moment was, in the page's words.
export function monitorAgo(ms) {
  const s = Math.floor(ms / 1000);
  if (!(s >= 1)) return 'Now';
  return s === 1 ? '1 second ago' : `${s} seconds ago`;
}

/// A chart's name for assistive technology: its title, the rate now and
/// the most since `since`, the start of its minute.
export function monitorLabel(title, rates, key, since, kind = 'rate', nowWords = null) {
  const list = (Array.isArray(rates) ? rates : []).filter((r) => Number.isFinite(r[key]));
  if (!list.length) return `${title} in the last minute: nothing measured yet`;
  // The chart's own words for now, where it has them (the round trip
  // waiting for a report), lowered to run on in the sentence.
  const now = nowWords ? nowWords.charAt(0).toLowerCase() + nowWords.slice(1) : valueWords(list[list.length - 1][key], kind);
  return `${title} in the last minute: ${now} now, at most ${valueWords(monitorPeak(list, key, since), kind)}`;
}

/// Statistics' late keys: how many, and the longest wait, in whole ms.
function lateKeysText(late) {
  if (!late || !Number.isInteger(late.count) || late.count < 0) return '—';
  if (late.count === 0) return '0';
  return `${late.count}, longest ${Math.round(late.longestMs)} ms`;
}

/// How many readings must each see the server ask for a round trip
/// unprompted before its own measurement is the connection's: the watch's
/// own evidence of a server on a clock of its own (LINK_ASKED_TICKS).
export const ROUND_TRIP_OWN_TICKS = 3;

/// The half-second tick's reading of both round trips, the server's own
/// and the page's to the proxy, as one
/// (docs/design/2026-11-17-a-round-trip-of-our-own.md, The page). `state`
/// is null at a go-live; `reading` is `{ serverMs, reports, unprompted,
/// pathMs, answers, waitingMs }`: the server's latest report and how many
/// it has sent (round_trip_ms(), round_trip_reports()), how many requests
/// it sent unprompted (round_trip_requests_unprompted()), the path's
/// latest answer and how many (path_round_trip_ms(), path_round_trips()),
/// and how long a ping has waited (path_waiting_ms()). Answers `{ state,
/// source, value, typing }`:
///
/// - `source`, whose measurement is the connection's: `'server'` once the
///   server has asked unprompted on ROUND_TRIP_OWN_TICKS readings this
///   login, as gnome-remote-desktop does; else `'path'` once the proxy has
///   answered, which is xrdp's, measuring nothing, and a Windows server's,
///   whose reports are rare and blind to a stall; else `'server'` with a
///   report and null with none.
/// - `value`, that source's fresh round trip this reading, or undefined.
/// - `typing`, autoTyping's reading: the worst fresh round trip of either
///   kind, a ping that has waited TYPING_STALL_MS among them once the proxy
///   has answered at all, and a count that moves with each.
///
/// A count below the last read is a new login's or a new connection's,
/// counted from there.
export function roundTripFeed(state, reading) {
  const s = state && typeof state === 'object' ? state : { reports: 0, unprompted: 0, own: 0, answers: 0, fed: 0 };
  const r = reading && typeof reading === 'object' ? reading : {};
  const n = (value) => (Number.isInteger(value) && value >= 0 ? value : 0);
  const ms = (value) => (typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : undefined);
  const reports = n(r.reports), unprompted = n(r.unprompted), answers = n(r.answers);
  // A new login counts from 0, its server's clock to be seen again, and
  // so does a new connection's path.
  const relogin = reports < s.reports || unprompted < s.unprompted;
  const before = relogin ? { reports: 0, unprompted: 0, own: 0 } : s;
  const own = before.own + (unprompted > before.unprompted ? 1 : 0);
  const serverFresh = reports > before.reports && ms(r.serverMs) !== undefined;
  const pathFresh = answers > (answers < s.answers ? 0 : s.answers) && ms(r.pathMs) !== undefined;
  const source = own >= ROUND_TRIP_OWN_TICKS ? 'server' : answers > 0 ? 'path' : reports > 0 ? 'server' : null;
  const fresh = [];
  if (serverFresh) fresh.push(r.serverMs);
  if (pathFresh) fresh.push(r.pathMs);
  const waiting = ms(r.waitingMs);
  if (answers > 0 && waiting !== undefined && waiting >= TYPING_STALL_MS) fresh.push(waiting);
  const fed = s.fed + fresh.length;
  return {
    state: { reports, unprompted, own, answers, fed },
    source,
    value: source === 'server' ? (serverFresh ? r.serverMs : undefined) : source === 'path' ? (pathFresh ? r.pathMs : undefined) : undefined,
    typing: { roundTrip: fresh.length ? Math.max(...fresh) : undefined, reports: fed },
  };
}

/// Statistics' rows for each round trip there is: the page's own to the
/// proxy (`path`, `{ ms, ageMs, waitingMs }`, a ping that has waited 2 s
/// or more said with it) and the server's (`server`, `{ ms, ageMs }`, its
/// age once RATING_OLD_MS old, as a Windows server's often is).
function roundTripRows(path, server) {
  const rows = [];
  const known = (m) => m && typeof m === 'object' && typeof m.ms === 'number' && Number.isFinite(m.ms) && m.ms >= 0;
  if (known(path)) {
    const waits = typeof path.waitingMs === 'number' && path.waitingMs >= 2000 ? `, no answer for ${Math.floor(path.waitingMs / 1000)} s` : '';
    rows.push(row('Round trip to the proxy', `${Math.round(path.ms)} ms${waits}`, waits !== ''));
  }
  if (known(server)) rows.push(row('Round trip the server reports', `${Math.round(server.ms)} ms${agoWords(server.ageMs)}`));
  return rows;
}

/// `, N s ago` and its like for an age of RATING_OLD_MS or more, else
/// nothing.
function agoWords(ageMs) {
  if (!(typeof ageMs === 'number' && ageMs >= RATING_OLD_MS)) return '';
  const sec = Math.floor(ageMs / 1000);
  return sec < 60 ? `, ${sec} s ago` : sec < 3600 ? `, ${Math.floor(sec / 60)} min ago` : `, ${Math.floor(sec / 3600)} h ago`;
}

/// The bounds of connectionRating's words, each the round trip under which
/// it is said, in ms; past the last, Bad (TYPING_STALL_MS, so Statistics and
/// Automatic typing agree on what is unsteady).
const RATINGS = [[15, 'Local'], [30, 'Excellent'], [80, 'Good'], [150, 'Fair'], [TYPING_STALL_MS, 'Poor']];
/// How old a report is before its age is said with it.
const RATING_OLD_MS = 10000;

/// Statistics' Connection row: the round trip the remote desktop last
/// reported (`rttMs`, `ageMs` since it came) in words, and whether it warns
/// (Poor, Bad, Not answering); Not answering while the connection is
/// `quiet` (docs/design/2026-11-11-quiet-connection-and-rating.md, 2).
/// `via` is whose measurement it is, roundTripFeed's source: `'path'` is
/// the page's own, to the proxy and back, which the words then say.
export function connectionRating(rttMs, ageMs, quiet = false, level, via) {
  if (quiet) return { text: 'Not answering', warn: true, tone: 'bad' };
  if (typeof rttMs !== 'number' || !Number.isFinite(rttMs) || rttMs < 0) return { text: 'Not measured yet', warn: false, tone: null };
  // Rated as written, so the word and the number never disagree, unless
  // signalStep's hysteresis holds a level (`level`, its index in
  // LEVEL_WORDS), which the bar and Statistics then both say.
  const ms = Math.round(rttMs);
  const found = RATINGS.find(([under]) => ms < under);
  const word = Number.isInteger(level) && LEVEL_WORDS[level] ? LEVEL_WORDS[level] : found ? found[1] : 'Bad';
  const ago = agoWords(ageMs);
  const warn = word === 'Poor' || word === 'Bad';
  // Its colour: good to Good, fair Fair, bad from Poor
  // (docs/design/2026-11-12-signal-and-quiet-name.md, 3).
  // A round trip the page measured itself is to the proxy and back, and
  // says so (docs/design/2026-11-17-a-round-trip-of-our-own.md, 2).
  const where = via === 'path' ? ' to the proxy' : '';
  return { text: `${word} (${ms} ms${where}${ago})`, warn, tone: warn ? 'bad' : word === 'Fair' ? 'fair' : 'good' };
}

/// The bar's signal: how many of its four bars are lit and their colour,
/// from connectionRating's word, and its words for the signal's name
/// (docs/design/2026-11-12-signal-and-quiet-name.md, 2).
const SIGNAL_BARS = { Local: 4, Excellent: 4, Good: 3, Fair: 2, Poor: 1, Bad: 1 };
export function connectionSignal(rttMs, ageMs, quiet = false, level, via) {
  const r = connectionRating(rttMs, ageMs, quiet, level, via);
  return { bars: SIGNAL_BARS[r.text.split(' ')[0]] || 0, tone: r.tone, label: r.text };
}

/// The levels best first, and the round trip under which each is said
/// (RATINGS', Bad past them all).
const LEVEL_WORDS = ['Local', 'Excellent', 'Good', 'Fair', 'Poor', 'Bad'];
const LEVEL_BOUNDS = [...RATINGS.map(([under]) => under), Infinity];
const levelOf = (ms) => LEVEL_BOUNDS.findIndex((under) => Math.round(ms) < under);
/// The smoothing's gain, RFC 6298 2.3's α; how far past a bound a level
/// changes; how long a better level waits.
export const SIGNAL_GAIN = 1 / 8;
export const SIGNAL_MARGIN = 0.15;
export const SIGNAL_RISE_MS = 5000;

/// The signal's state after a tick at `at` (ms), `rttMs` a fresh report or
/// null: the round trip smoothed as RFC 6298 2.3's SRTT (the first report
/// taken as it is), its level down at once when the smoothed value is
/// SIGNAL_MARGIN past the level's bound, and up once it has been
/// SIGNAL_MARGIN inside a better level for SIGNAL_RISE_MS. `{ srtt, at,
/// level, betterSince }`, `at` the last report's time; null before one
/// (docs/design/2026-11-12-signal-and-quiet-name.md, Smoothed).
export function signalStep(state, at, rttMs) {
  const fresh = typeof rttMs === 'number' && Number.isFinite(rttMs) && rttMs >= 0;
  if (!state) return fresh ? { srtt: rttMs, at, level: levelOf(rttMs), betterSince: null } : null;
  const srtt = fresh ? state.srtt + SIGNAL_GAIN * (rttMs - state.srtt) : state.srtt;
  let { level, betterSince } = state;
  if (srtt >= LEVEL_BOUNDS[level] * (1 + SIGNAL_MARGIN)) {
    level = levelOf(srtt);
    betterSince = null;
  } else if (level > 0 && srtt < LEVEL_BOUNDS[level - 1] * (1 - SIGNAL_MARGIN)) {
    if (betterSince === null) betterSince = at;
    else if (at - betterSince >= SIGNAL_RISE_MS) { level = levelOf(srtt); betterSince = null; }
  } else {
    betterSince = null;
  }
  return { srtt, at: fresh ? at : state.at, level, betterSince };
}

function row(key, value, warn, tone) {
  // A tone, where a row has one, colours its value (connectionRating's).
  return tone === undefined ? { key, value, warn: Boolean(warn) } : { key, value, warn: Boolean(warn), tone };
}

/// The screens group of a Use all screens session, read at the desk with
/// DevTools never attached (item 5, "Checked at the desk"). `screens` is
/// `{ companionOpen, windows, tabHiddenMs, layout, desktop, parts, views }`:
/// whether the companion is open; `[tab, companion]`, each `{ fullscreen,
/// visible, keys }`, keys being how many that window's view holds; how
/// long the tab has been hidden, `null` while it is visible; the layout
/// last asked for, connect()'s or one the window mode's tab asked for
/// since (item 7), and its desktop, `{ width, height }`, the wasm's
/// `layout_desktop` of it, which the page keeps beside it; onResize's
/// parts; and each view's `{ pictures, bitmaps }` drawn. Views are numbered
/// as the Desk numbers them, the tab 0.
///
/// None of it warns. A hidden tab and a closed companion are what the desk
/// check sets out to cause; Statistics shows them and judges nothing.
function screensRows(sc) {
  const windows = Array.isArray(sc.windows) ? sc.windows : [];
  const layout = Array.isArray(sc.layout) ? sc.layout.filter(isMonitor) : [];
  const parts = Array.isArray(sc.parts) ? sc.parts : [];
  const views = Array.isArray(sc.views) ? sc.views : [];
  const d = sc.desktop;
  const u = layout.length && d && Number.isFinite(d.width) && Number.isFinite(d.height) ? d : null;
  return [
    row('Companion', typeof sc.companionOpen === 'boolean' ? (sc.companionOpen ? 'open' : 'closed') : '—'),
    row('Tab window', windowState(windows[0])),
    row('Companion window', windowState(windows[1])),
    row('Tab hidden', sc.tabHiddenMs === null ? 'no' : formatDuration(sc.tabHiddenMs)),
    row('Layout sent', u ? `${u.width} × ${u.height}, ${layout.length} monitors` : '—'),
    ...layout.map((m, i) => row(`Monitor ${i}`, `${m.left}, ${m.top}, ${m.width} × ${m.height}`
      + (m.primary === true ? ', primary' : '')
      + (Number.isFinite(m.scale) && m.scale > 0 ? `, ${m.scale}%` : ''))),
    ...parts.map((p, i) => row(`Part ${i}`, isPart(p) ? `${p.x}, ${p.y}, ${p.width} × ${p.height}` : 'none')),
    ...views.map((v, i) => row(`View ${i}`, v && typeof v === 'object'
      ? `${count(v.pictures)} pictures, ${count(v.bitmaps)} bitmaps` : '—')),
  ];
}

function windowState(w) {
  if (!w || typeof w !== 'object') return '—';
  const flag = (value, yes, no) => (typeof value === 'boolean' ? (value ? yes : no) : '—');
  return `${flag(w.fullscreen, 'fullscreen', 'not fullscreen')}, ${flag(w.visible, 'visible', 'hidden')},`
    + ` ${count(w.keys)} keys held`;
}

function isMonitor(m) {
  return Boolean(m) && [m.left, m.top, m.width, m.height].every(Number.isFinite);
}

function isPart(p) {
  return Boolean(p) && [p.x, p.y, p.width, p.height].every(Number.isFinite);
}

/// Two rows for each surface, in id order, when `surfaces` (the page's
/// `[{ surfaceId, frames, dropped, lastPictureAgoMs }]`) holds more than
/// one: its frames and drops, and how long since its last picture. grd
/// paces each monitor by its own surface's acknowledgements, so one can
/// freeze while the other keeps the summed count rising, and these rows are
/// where that shows. With one surface they would repeat the summed row, so
/// there are none and Video is what it was.
///
/// None of them warns: a monitor whose picture does not change gets no
/// frames, and at grd's greeter only the primary's changes, so an old
/// picture is the normal case there, not a fault Statistics can judge.
function surfaceRows(surfaces) {
  const list = Array.isArray(surfaces)
    ? surfaces.filter((x) => x && typeof x === 'object' && !Array.isArray(x)) : [];
  if (list.length < 2) return [];
  return list
    .slice()
    .sort((a, b) => a.surfaceId - b.surfaceId)
    .flatMap((x) => {
      const name = `Surface ${count(x.surfaceId)}`;
      return [
        row(name, frames(x.frames, x.dropped)),
        row(`${name} last picture`, pictureAge(x.lastPictureAgoMs)),
      ];
    });
}

/// How long ago a view last painted one of a surface's pictures. `null` is
/// the page's answer for a surface none of whose pictures a view has
/// painted: one waiting for its first keyframe, one whose decoder failed,
/// or one whose pictures fall where no view shows them (the debug line
/// says which); anything else that is not an age is not known.
function pictureAge(ms) {
  if (ms === null) return 'none yet';
  const text = formatDuration(ms);
  return text === '—' ? text : `${text} ago`;
}

/// A count the page measured, or an em dash for one it did not.
function count(value) {
  return Number.isFinite(value) ? String(value) : '—';
}

/// A string the page knows, or an em dash for one it does not.
function shown(value) {
  return typeof value === 'string' && value ? value : '—';
}

/// Statistics' Scale: the percent, and what the desktop looks like where
/// the page knows, `175 %, looks like 640 × 856`.
function scaleWords(scale, looks) {
  const percent = `${Math.round(scale * 100)} %`;
  return looks && Number.isFinite(looks.width) && Number.isFinite(looks.height)
    ? `${percent}, looks like ${size(looks.width, looks.height)}` : percent;
}

function size(width, height) {
  return Number.isFinite(width) && Number.isFinite(height) ? `${width} × ${height}` : '—';
}

/// One surface's pictures shown and skipped.
function frames(drawn, dropped) {
  if (!Number.isFinite(drawn)) return '—';
  return `${drawn} shown, ${Number.isFinite(dropped) ? dropped : 0} skipped`;
}

/// The third-party notices as blocks, put together the text as served: a
/// block a paragraph until the licence texts (the opening, a heading, a
/// crate entry), then a block a licence text, from the rule over its
/// header. The page draws each with content-visibility: auto, so opening
/// About lays out what is in view and not the whole 440 KB at once
/// (docs/design/2026-11-10-sound-page-volume-password-notices.md, 5).
export function noticeBlocks(text) {
  if (typeof text !== 'string' || text === '') return [];
  const lines = text.match(/[^\n]*\n|[^\n]+$/g) || [];
  const rule = /^={20,}\n$/;
  const blocks = [];
  let block = '';
  let texts = false;
  let blankBefore = false;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const textHeader = rule.test(line) && /^\[\d+\]/.test(lines[i + 1] || '');
    if (textHeader) texts = true;
    const starts = textHeader || (!texts && blankBefore && line.trim() !== '');
    if (starts && block) { blocks.push(block); block = ''; }
    block += line;
    blankBefore = line.trim() === '';
  }
  if (block) blocks.push(block);
  return blocks;
}
